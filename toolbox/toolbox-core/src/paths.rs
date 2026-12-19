//! 数据目录解析。
//!
//! 全部路径由本模块统一产出，插件**不得**自己拼路径。
//! 这样旧脚本里"状态文件相对于脚本目录"的问题（原交接文档风险 3）从根上消失。

use plugin_api::{PluginError, Result};
use std::path::{Path, PathBuf};

const APP_DIR: &str = "WinToolbox";

/// `%APPDATA%\WinToolbox`
pub fn data_root() -> Result<PathBuf> {
    let appdata = std::env::var_os("APPDATA")
        .ok_or_else(|| PluginError::env_missing("环境变量 APPDATA 缺失", "无法确定数据目录位置"))?;
    Ok(PathBuf::from(appdata).join(APP_DIR))
}

/// `%APPDATA%\WinToolbox\plugins\<id>\config.json`
pub fn plugin_config_path(id: &str) -> Result<PathBuf> {
    Ok(data_root()?
        .join("plugins")
        .join(validate_id(id)?)
        .join("config.json"))
}

/// `%APPDATA%\WinToolbox\data\<id>`
pub fn plugin_data_dir(id: &str) -> Result<PathBuf> {
    Ok(data_root()?.join("data").join(validate_id(id)?))
}

/// `%APPDATA%\WinToolbox\logs`
pub fn log_dir() -> Result<PathBuf> {
    Ok(data_root()?.join("logs"))
}

/// 递归创建目录。
pub fn ensure_dir(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path).map_err(|e| PluginError::Io {
        message: format!("创建目录失败 {}: {e}", path.display()),
    })
}

/// 真实写一个探测文件再删掉——比检查只读属性可靠（能发现权限、配额、占用问题）。
pub fn probe_writable(dir: &Path) -> Result<()> {
    ensure_dir(dir)?;
    let probe = dir.join("write-probe.tmp");
    std::fs::write(&probe, b"ok").map_err(|e| PluginError::Io {
        message: format!("目录不可写 {}: {e}", dir.display()),
    })?;
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

/// 插件 id 只允许小写字母、数字、连字符。
///
/// 这是安全边界：id 会拼进文件路径，放任 `..` 或 `\` 会造成目录穿越。
pub fn validate_id(id: &str) -> Result<&str> {
    let ok = !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !id.starts_with('-')
        && !id.ends_with('-');
    if ok {
        Ok(id)
    } else {
        Err(PluginError::invalid(
            "id",
            format!("插件 id 不合法：`{id}`（只允许小写字母、数字、连字符）"),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_normal_ids() {
        for id in ["my-tool", "window-closer", "a1", "x"] {
            assert!(validate_id(id).is_ok(), "{id}");
        }
    }

    #[test]
    fn rejects_traversal_and_separators() {
        for id in ["..", "../x", "a/b", "a\\b", "", "UPPER", "-lead", "trail-", "a b"] {
            assert!(validate_id(id).is_err(), "{id} 应被拒绝");
        }
    }

    #[test]
    fn data_root_under_appdata() {
        let root = data_root().unwrap();
        assert!(root.ends_with(APP_DIR));
    }

    #[test]
    fn probe_writable_creates_and_cleans() {
        // 不用系统 TEMP：本机在 %TEMP% 下创建目录会报 os error 5（拒绝访问），
        // 疑似 Defender ASR 拦截，与产品逻辑无关。改用工程内 target/ 下的临时目录。
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(format!("probe-{}", std::process::id()));
        probe_writable(&dir).unwrap();
        assert!(!dir.join("write-probe.tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
