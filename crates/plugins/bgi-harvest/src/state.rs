//! 增量统计状态。
//!
//! 记住"上次读到哪个日志的哪个字节"，下次从这里接着读。三条约束：
//!
//! 1. **状态可重建**：文件坏了/丢了就退回默认并记 warn，最坏是重算一遍，
//!    绝不能让插件因为状态损坏而报错退出。
//! 2. **不依赖脚本目录**：路径由宿主注入的 `data_dir` 决定（旧 Python 用 `BASE_DIR`，
//!    装进 Program Files 就写不进去了——交接文档风险 3）。
//! 3. 写入走临时文件 + rename（Windows 上 std 的 rename 会替换目标），
//!    避免半个 JSON 留在磁盘上。

use plugin_api::{PluginError, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct State {
    /// 上次统计到的日志文件名（不是全路径，日志目录可迁移）
    pub last_log: String,
    /// 该文件已消费到的字节偏移
    pub last_offset: u64,
    /// 累计拾取（本工具口径）
    pub cum_items: BTreeMap<String, u32>,
    pub last_run: String,
    /// 是否已从旧 Python 脚本的 state.json 导入过一次累计
    #[serde(default)]
    pub legacy_import: bool,
}

pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join("state.json")
}

/// 读状态。任何异常都退回默认值，只记日志。
pub fn load(data_dir: &Path) -> State {
    let p = path(data_dir);
    match std::fs::read(&p) {
        Ok(bytes) => match serde_json::from_slice::<State>(&bytes) {
            Ok(st) => st,
            Err(e) => {
                eprintln!("[bgi-harvest] 状态文件解析失败，按空状态处理：{e}");
                State::default()
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => State::default(),
        Err(e) => {
            eprintln!("[bgi-harvest] 状态文件读取失败，按空状态处理：{e}");
            State::default()
        }
    }
}

pub fn save(data_dir: &Path, st: &State) -> Result<()> {
    std::fs::create_dir_all(data_dir).map_err(io_err)?;
    let target = path(data_dir);
    let bytes = serde_json::to_vec_pretty(st).map_err(|e| PluginError::Io {
        message: format!("序列化状态失败: {e}"),
    })?;
    let tmp = target.with_extension("json.tmp");
    std::fs::write(&tmp, &bytes).map_err(io_err)?;
    // Windows 上 std::fs::rename 用 MOVEFILE_REPLACE_EXISTING，可直接覆盖
    std::fs::rename(&tmp, &target).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        io_err(e)
    })
}

fn io_err(e: std::io::Error) -> PluginError {
    PluginError::Io {
        message: e.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(name);
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn missing_file_is_default() {
        let st = load(&dir("bgi-harvest-state-missing"));
        assert!(st.last_log.is_empty());
        assert_eq!(st.last_offset, 0);
        assert!(st.cum_items.is_empty());
    }

    #[test]
    fn roundtrip_overwrites_and_leaves_no_tmp() {
        let d = dir("bgi-harvest-state-roundtrip");
        let mut st = State {
            last_log: "better-genshin-impact20261024.log".into(),
            last_offset: 12345,
            ..Default::default()
        };
        st.cum_items.insert("珊瑚真珠".into(), 3);
        save(&d, &st).unwrap();

        let back = load(&d);
        assert_eq!(back.last_log, st.last_log);
        assert_eq!(back.last_offset, 12345);
        assert_eq!(back.cum_items["珊瑚真珠"], 3);
        assert!(!d.join("state.json.tmp").exists());

        // 覆盖写
        st.last_offset = 999;
        save(&d, &st).unwrap();
        assert_eq!(load(&d).last_offset, 999);
    }

    #[test]
    fn corrupt_file_falls_back_to_default() {
        let d = dir("bgi-harvest-state-corrupt");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(path(&d), b"{ not json").unwrap();
        let st = load(&d);
        assert!(st.last_log.is_empty(), "坏状态应退回默认而不是 panic");
    }
}
