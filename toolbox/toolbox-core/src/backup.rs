//! 配置备份与恢复（A7 的「数据」区）。
//!
//! # 为什么放在 core 而不是 GUI 命令里
//!
//! 恢复会**覆盖用户配置**，是最容易出事的一段逻辑，必须能脱离 Tauri 测试。
//! 放 core 之后，`host.rs` 那套临时目录 + 真实 `PluginHost` 的测试手法可以直接复用。
//!
//! # 恢复时的三道闸
//!
//! 1. `format` 必须对得上（防止用户选错文件）；
//! 2. 每个插件配置都走 `host.save_config`，也就是**按当前 schema 重新校验**——
//!    旧备份里已废弃的字段会被拦下，而不是悄悄写进配置文件；
//! 3. 备份里有、当前版本没有的插件：跳过并记录，不中断整个恢复。

use crate::host::PluginHost;
use crate::logging;
use crate::settings::AppSettings;
use plugin_api::{PluginError, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const FORMAT: &str = "wintoolbox-backup";
pub const VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Backup {
    pub format: String,
    pub version: u32,
    pub exported_at: String,
    pub app_version: String,
    pub settings: AppSettings,
    /// 插件 id → 已保存的配置（未保存过的插件不出现）
    pub plugins: BTreeMap<String, serde_json::Value>,
}

/// 恢复结果。`skipped` 是备份里有、当前版本没有的插件 id。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyReport {
    pub applied: usize,
    pub skipped: Vec<String>,
}

/// 收集设置与全部已保存的插件配置。
pub fn build(host: &PluginHost, settings: AppSettings) -> Result<Backup> {
    let mut plugins = BTreeMap::new();
    for info in host.list() {
        let id = info.manifest.id;
        let value = host.config(id)?;
        // 没保存过配置的插件不写进备份：恢复时"空"和"有值"是两种意图
        if !value.is_null() {
            plugins.insert(id.to_string(), value);
        }
    }

    Ok(Backup {
        format: FORMAT.into(),
        version: VERSION,
        exported_at: logging::now_local(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        settings,
        plugins,
    })
}

/// 写文件（pretty JSON，用户可能要手改）。
pub fn write_file(backup: &Backup, path: &Path) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(backup).map_err(|e| PluginError::Io {
        message: format!("序列化备份失败: {e}"),
    })?;
    std::fs::write(path, bytes).map_err(|e| PluginError::Io {
        message: format!("写入备份文件失败 {}: {e}", path.display()),
    })?;
    Ok(())
}

/// 读文件并校验 `format`。
pub fn read_file(path: &Path) -> Result<Backup> {
    let bytes = std::fs::read(path).map_err(|e| PluginError::Io {
        message: format!("读取备份文件失败 {}: {e}", path.display()),
    })?;
    let backup: Backup = serde_json::from_slice(&bytes).map_err(|e| {
        PluginError::invalid("file", format!("不是有效的备份文件: {e}"))
    })?;

    if backup.format != FORMAT {
        return Err(PluginError::invalid(
            "file",
            format!("备份格式不匹配（期望 {FORMAT}，实际 {}）", backup.format),
        ));
    }
    Ok(backup)
}

/// 把备份写回宿主。调用方负责在此之前把 `settings` 落盘。
///
/// 顺序：先插件、后设置。插件校验失败时直接返回错误，此时设置还没动——
/// 不会出现"外观改了、配置没恢复"的半成品状态。
pub fn apply(host: &PluginHost, backup: &Backup) -> Result<ApplyReport> {
    let mut applied = 0usize;
    let mut skipped = Vec::new();

    for (id, value) in &backup.plugins {
        if host.detail(id).is_err() {
            logging::warn("app", format!("恢复时跳过未知插件 `{id}`"));
            skipped.push(id.clone());
            continue;
        }
        host.save_config(id, value)?;
        applied += 1;
    }

    logging::info(
        "app",
        format!(
            "已从备份恢复 {applied} 个插件配置{}（备份来自 v{} / {}）",
            if skipped.is_empty() {
                String::new()
            } else {
                format!("，跳过 {} 个未知插件", skipped.len())
            },
            backup.app_version,
            backup.exported_at
        ),
    );

    Ok(ApplyReport { applied, skipped })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ConfigStore;
    use serde_json::json;
    use std::path::PathBuf;

    fn host(name: &str) -> PluginHost {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(name);
        let _ = std::fs::remove_dir_all(&root);
        PluginHost::new(ConfigStore::new(root))
    }

    fn tmp_file(name: &str) -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join("backup-files");
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn build_skips_plugins_without_config() {
        let h = host("backup-build");
        let backup = build(&h, AppSettings::default()).unwrap();
        assert_eq!(backup.format, FORMAT);
        assert_eq!(backup.version, VERSION);
        assert!(backup.plugins.is_empty(), "还没有保存过配置: {:?}", backup.plugins);

        h.save_config(
            "window-closer",
            &json!({ "targets": [{ "title": "Notepad", "action": "minimize" }] }),
        )
        .unwrap();

        let backup = build(&h, AppSettings::default()).unwrap();
        assert_eq!(backup.plugins.len(), 1);
        assert!(backup.plugins.contains_key("window-closer"));
    }

    #[test]
    fn file_roundtrip_preserves_settings_and_plugins() {
        let h = host("backup-roundtrip");
        h.save_config(
            "window-closer",
            &json!({ "targets": [{ "title": "Notepad", "action": "minimize" }] }),
        )
        .unwrap();
        let settings = AppSettings {
            theme: crate::settings::Theme::Dark,
            accent: crate::settings::Accent::Teal,
            ..Default::default()
        };

        let backup = build(&h, settings.clone()).unwrap();
        let path = tmp_file("roundtrip.json");
        write_file(&backup, &path).unwrap();

        let back = read_file(&path).unwrap();
        assert_eq!(back.settings, settings);
        assert_eq!(
            back.plugins["window-closer"]["targets"][0]["title"],
            json!("Notepad")
        );
    }

    #[test]
    fn apply_writes_configs_and_skips_unknown_plugins() {
        let h = host("backup-apply");
        let mut plugins = BTreeMap::new();
        plugins.insert(
            "window-closer".to_string(),
            json!({ "targets": [{ "title": "Notepad", "action": "close" }] }),
        );
        plugins.insert("legacy-plugin".to_string(), json!({ "x": 1 }));

        let backup = Backup {
            format: FORMAT.into(),
            version: VERSION,
            exported_at: "2026-10-25 15:00:00.000".into(),
            app_version: "0.1.0".into(),
            settings: AppSettings::default(),
            plugins,
        };

        let report = apply(&h, &backup).unwrap();
        assert_eq!(report.applied, 1);
        assert_eq!(report.skipped, vec!["legacy-plugin".to_string()]);
        assert_eq!(
            h.config("window-closer").unwrap()["targets"][0]["title"],
            json!("Notepad")
        );
    }

    /// 旧备份里越界的值必须被 schema 拦下，而不是悄悄写进配置文件。
    #[test]
    fn apply_rejects_values_that_violate_current_schema() {
        let h = host("backup-apply-bad");
        let mut plugins = BTreeMap::new();
        plugins.insert(
            "window-closer".to_string(),
            json!({ "targets": [{ "title": "", "action": "close" }] }),
        );
        let backup = Backup {
            format: FORMAT.into(),
            version: VERSION,
            exported_at: String::new(),
            app_version: "0.0.1".into(),
            settings: AppSettings::default(),
            plugins,
        };

        let err = apply(&h, &backup).unwrap_err();
        assert_eq!(err.exit_code(), 2);
        // 失败的配置不能落地
        assert!(h.config("window-closer").unwrap().is_null());
    }

    #[test]
    fn read_rejects_incomplete_json() {
        let path = tmp_file("incomplete.json");
        std::fs::write(&path, br#"{"format":"wintoolbox-backup"}"#).unwrap();
        let err = read_file(&path).unwrap_err();
        assert_eq!(err.exit_code(), 2, "字段不全应报参数错误: {err}");
        assert!(err.to_payload().message.contains("不是有效的备份文件"));
    }

    #[test]
    fn read_rejects_wrong_format_tag() {
        let path = tmp_file("wrong-format.json");
        let h = host("backup-wrong-format");
        let mut backup = build(&h, AppSettings::default()).unwrap();
        backup.format = "another-tool".into();
        write_file(&backup, &path).unwrap();

        let err = read_file(&path).unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(err.to_payload().message.contains("格式不匹配"));
    }
}
