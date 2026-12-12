//! __NAME__ 插件（由 `cargo xtask new-plugin` 生成）。
//!
//! 改这三处就能变成真实插件：
//!   1. `MANIFEST` 里的 category / actions / daemon
//!   2. `action()` 的分支
//!   3. `schema.json` 里的配置字段
//!
//! 不要改的：`plugin()` 的签名、`manifest()` 的返回值类型。

use plugin_api::{
    Action, Category, Concurrency, Manifest, Plugin, PluginCtx, PluginError, PluginState, Preview,
    Result,
};
use serde::Deserialize;
use serde_json::{json, Value};

/// xtask 会在 `registry.rs` 里插入 `plugins.push(__MOD__::plugin());`
pub fn plugin() -> Box<dyn Plugin> {
    Box::new(TemplatePlugin)
}

static MANIFEST: Manifest = Manifest {
    id: "__ID__",
    name: "__NAME__",
    version: env!("CARGO_PKG_VERSION"),
    category: Category::Other,
    icon: "__ID__.svg",
    concurrency: Concurrency::Exclusive,
    autostart: false,
    daemon: false,
    actions: &[Action {
        name: "run",
        label: "运行",
        danger: false,
        requires_host: false,
    }],
    // schema 单独放文件而不是写进 Rust 字符串：避免转义，便于编辑器校验
    config_schema: include_str!("../schema.json"),
};

struct TemplatePlugin;

impl Plugin for TemplatePlugin {
    fn manifest(&self) -> &Manifest {
        &MANIFEST
    }

    fn state(&self) -> PluginState {
        PluginState::Stopped
    }

    fn start(&self, _ctx: PluginCtx) -> Result<()> {
        Ok(())
    }

    fn stop(&self) -> Result<()> {
        Ok(())
    }

    fn action(&self, name: &str, args: Value) -> Result<Value> {
        match name {
            "run" => {
                let params: Params = serde_json::from_value(args)
                    .map_err(|e| PluginError::invalid("args", e.to_string()))?;
                Ok(json!({
                    "echo": params.message,
                    "count": params.count,
                }))
            }
            other => Err(PluginError::invalid(
                "action",
                format!("未知动作 `{other}`"),
            )),
        }
    }

    fn preview(&self, _name: &str, _args: Value) -> Result<Preview> {
        Ok(Preview {
            summary: "该动作不产生任何文件改动".into(),
            items: Vec::new(),
            total_bytes: 0,
        })
    }
}

#[derive(Deserialize)]
struct Params {
    #[serde(default = "default_message")]
    message: String,
    #[serde(default = "default_count")]
    count: u32,
}

fn default_message() -> String {
    "hello".into()
}

fn default_count() -> u32 {
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_id_matches() {
        assert_eq!(MANIFEST.id, "__ID__");
        assert!(!MANIFEST.actions.is_empty());
    }

    #[test]
    fn schema_is_valid_json() {
        let parsed: Value = serde_json::from_str(MANIFEST.config_schema).unwrap();
        assert_eq!(parsed["type"], "object");
    }

    #[test]
    fn run_echoes_params() {
        let p = TemplatePlugin;
        let out = p
            .action("run", json!({ "message": "hi", "count": 3 }))
            .unwrap();
        assert_eq!(out["echo"], "hi");
        assert_eq!(out["count"], 3);
    }

    #[test]
    fn unknown_action_is_invalid_params() {
        let e = TemplatePlugin.action("nope", json!({})).unwrap_err();
        assert_eq!(e.exit_code(), 2);
    }

    #[test]
    fn preview_has_no_items() {
        let pv = TemplatePlugin.preview("run", json!({})).unwrap();
        assert!(pv.items.is_empty());
    }
}
