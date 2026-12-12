//! 插件配置读写。
//!
//! # 为什么不用 `std::fs::rename` 做原子替换
//!
//! POSIX 的 rename 会覆盖目标，Windows 的不会——目标存在时直接报错。
//! 所以这里用 `MoveFileExW(MOVEFILE_REPLACE_EXISTING)`，写入要么是新内容，
//! 要么是旧内容，不会出现"文件存在但内容截断"的中间态。

use crate::paths;
use plugin_api::{PluginError, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// `%APPDATA%\WinToolbox\plugins\<id>\config.json`
#[derive(Clone)]
pub struct ConfigStore {
    root: PathBuf,
}

impl ConfigStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn from_env() -> Result<Self> {
        Ok(Self::new(paths::data_root()?.join("plugins")))
    }

    fn file(&self, id: &str) -> Result<PathBuf> {
        paths::validate_id(id)?;
        Ok(self.root.join(id).join("config.json"))
    }

    /// 配置不存在时返回 `Null`（而不是报错）——首次运行的正常状态。
    pub fn load(&self, id: &str) -> Result<Value> {
        let path = self.file(id)?;
        match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(strip_bom(&bytes)).map_err(|e| PluginError::Io {
                message: format!("配置文件损坏 {}: {e}", path.display()),
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Value::Null),
            Err(e) => Err(PluginError::Io {
                message: format!("读取配置失败 {}: {e}", path.display()),
            }),
        }
    }

    /// 先按 schema 校验，再原子写入。
    pub fn save(&self, id: &str, schema_json: &str, value: &Value) -> Result<()> {
        plugin_api::schema::check_str(schema_json, value)?;
        self.write(id, value)
    }

    /// 不校验直接写。供插件内部改自己的配置使用（插件知道自己写什么）；
    /// 界面与命令行一律走 [`Self::save`]。
    pub fn save_raw(&self, id: &str, value: &Value) -> Result<()> {
        self.write(id, value)
    }

    fn write(&self, id: &str, value: &Value) -> Result<()> {
        let path = self.file(id)?;
        if let Some(dir) = path.parent() {
            paths::ensure_dir(dir)?;
        }

        let bytes = serde_json::to_vec_pretty(value).map_err(|e| PluginError::Io {
            message: format!("序列化配置失败: {e}"),
        })?;

        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, &bytes).map_err(|e| PluginError::Io {
            message: format!("写临时文件失败 {}: {e}", tmp.display()),
        })?;

        if let Err(e) = atomic_replace(&tmp, &path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        Ok(())
    }
}

/// 去掉 UTF-8 BOM。
///
/// `serde_json` 不认 BOM：带 BOM 的文件会被判成"第 1 行第 1 列就非法"。
/// 而 PowerShell 的 `Set-Content -Encoding utf8`、记事本的"UTF-8 带 BOM"都会写它——
/// 用户手改一次配置就会踩到。这里统一剥掉，宁可宽容也不要让设置无缘无故被重置。
pub(crate) fn strip_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes)
}

pub(crate) fn atomic_replace(tmp: &Path, dst: &Path) -> Result<()> {    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };

    let wide = |p: &Path| -> Vec<u16> {
        p.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    };
    let src = wide(tmp);
    let target = wide(dst);

    let ok = unsafe {
        MoveFileExW(
            src.as_ptr(),
            target.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok == 0 {
        return Err(PluginError::Io {
            message: format!(
                "替换配置文件失败 {}: {}",
                dst.display(),
                std::io::Error::last_os_error()
            ),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_store(name: &str) -> ConfigStore {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(name);
        let _ = std::fs::remove_dir_all(&root);
        ConfigStore::new(root)
    }

    const SCHEMA: &str = r#"{
        "type": "object",
        "properties": {
            "message": { "type": "string", "minLength": 1 },
            "count": { "type": "number", "minimum": 1, "maximum": 10 }
        }
    }"#;

    #[test]
    fn load_missing_returns_null() {
        let s = temp_store("cfg-missing");
        assert_eq!(s.load("demo").unwrap(), Value::Null);
    }

    #[test]
    fn save_then_load_roundtrip() {
        let s = temp_store("cfg-roundtrip");
        let v = json!({ "message": "hi", "count": 3 });
        s.save("demo", SCHEMA, &v).unwrap();
        assert_eq!(s.load("demo").unwrap(), v);
    }

    #[test]
    fn save_overwrites_existing() {
        let s = temp_store("cfg-overwrite");
        s.save("demo", SCHEMA, &json!({ "message": "a", "count": 1 }))
            .unwrap();
        s.save("demo", SCHEMA, &json!({ "message": "b", "count": 2 }))
            .unwrap();
        assert_eq!(s.load("demo").unwrap()["message"], "b");
        // 临时文件必须被清理
        assert!(!s.file("demo").unwrap().with_extension("json.tmp").exists());
    }

    #[test]
    fn save_rejects_invalid_by_schema() {
        let s = temp_store("cfg-invalid");
        let err = s
            .save("demo", SCHEMA, &json!({ "message": "", "count": 99 }))
            .unwrap_err();
        assert_eq!(err.exit_code(), 2);
        // 校验失败不应留下文件
        assert_eq!(s.load("demo").unwrap(), Value::Null);
    }

    #[test]
    fn save_rejects_bad_id() {
        let s = temp_store("cfg-badid");
        assert!(s.save("../evil", SCHEMA, &json!({})).is_err());
    }
}
