//! `toolbox plugin ...`：插件查询与调用。
//!
//! `run` 是自动化任务（定时提醒、批处理）调插件的主入口：
//! stdout 只出一行结果 JSON，退出码按契约区分失败原因。

use crate::output;
use clap::Subcommand;
use plugin_api::{PluginError, Result};
use serde_json::{json, Value};
use toolbox_core::host::PluginHost;

#[derive(Subcommand)]
pub enum PluginCmd {
    /// 列出全部插件及其状态
    #[command(alias = "ls")]
    List,
    /// 查看插件详情：manifest + 状态 + 配置 schema
    Info {
        /// 插件 id，例如 bgi-harvest
        id: String,
    },
    /// 执行插件动作，结果 JSON 打到 stdout
    Run {
        /// 插件 id
        id: String,
        /// 动作名（`plugin info <id>` 里能看到）
        action: String,
        /// 参数 JSON。省略则用该插件已保存的配置（没保存过就用插件默认值）
        #[arg(long)]
        args: Option<String>,
        /// 危险动作必须显式确认（缺这个参数会以退出码 3 结束）
        #[arg(long)]
        yes: bool,
        /// 只预演、不执行：输出插件 `preview()` 的清单（危险动作不需要 `--yes`）
        #[arg(long)]
        dry_run: bool,
    },
}

pub fn run(cmd: PluginCmd, pretty: bool) -> i32 {
    match cmd {
        PluginCmd::List => list(pretty),
        PluginCmd::Info { id } => info(&id, pretty),
        PluginCmd::Run {
            id,
            action,
            args,
            yes,
            dry_run,
        } => run_action(&id, &action, args.as_deref(), yes, dry_run, pretty),
    }
}

fn list(pretty: bool) -> i32 {
    let host = match PluginHost::with_default_store() {
        Ok(h) => h,
        Err(e) => return output::fail(&e, pretty),
    };

    // 走宿主而不是直接读注册表：这样停用状态（PluginState::Disabled）也会体现出来
    let items = host.list();
    output::ok(
        &json!({
            "count": items.len(),
            "plugins": items,
        }),
        pretty,
    );
    0
}

fn info(id: &str, pretty: bool) -> i32 {
    let Some(plugin) = toolbox_core::registry::find(id) else {
        return output::fail(
            &PluginError::invalid("id", format!("没有 id 为 `{id}` 的插件")),
            pretty,
        );
    };

    let m = plugin.manifest();
    let schema: serde_json::Value =
        serde_json::from_str(m.config_schema).unwrap_or(serde_json::Value::Null);

    output::ok(
        &json!({
            "manifest": m,
            "state": plugin.state(),
            "configSchema": schema,
        }),
        pretty,
    );
    0
}

fn run_action(
    id: &str,
    action: &str,
    raw_args: Option<&str>,
    yes: bool,
    dry_run: bool,
    pretty: bool,
) -> i32 {
    let host = match PluginHost::with_default_store() {
        Ok(h) => h,
        Err(e) => return output::fail(&e, pretty),
    };

    // 先看动作声明：不存在就拦下。危险动作的确认闸在 `--dry-run` 之后——
    // 预演不执行任何东西，要求 `--yes` 只会逼人去"先真跑一次"。
    let Some(plugin) = toolbox_core::registry::find(id) else {
        return output::fail(
            &PluginError::invalid("id", format!("没有 id 为 `{id}` 的插件")),
            pretty,
        );
    };
    let manifest = plugin.manifest();
    let Some(def) = manifest.actions.iter().find(|a| a.name == action) else {
        return output::fail(
            &PluginError::invalid(
                "action",
                format!("插件 `{id}` 没有声明动作 `{action}`"),
            ),
            pretty,
        );
    };

    // 参数：显式 --args 优先；否则用已保存配置；都没有就 {}
    let saved = host.config(id).unwrap_or(Value::Null);
    let args = match resolve_args(raw_args, &saved) {
        Ok(v) => v,
        Err(e) => return output::fail(&e, pretty),
    };

    if dry_run {
        return match host.preview(id, action, args) {
            Ok(pv) => {
                output::ok(&pv, pretty);
                0
            }
            Err(e) => output::fail(&e, pretty),
        };
    }

    if def.danger && !yes {
        return output::fail(
            &PluginError::ConfirmRequired {
                action: action.to_string(),
            },
            pretty,
        );
    }

    match host.run_action(id, action, args) {
        Ok(out) => {
            output::ok(&out, pretty);
            0
        }
        Err(e) => output::fail(&e, pretty),
    }
}

/// 决定这次动作的参数。抽成函数是为了能脱离进程测试三种来源。
fn resolve_args(raw: Option<&str>, saved: &Value) -> Result<Value> {
    match raw {
        Some(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return Err(PluginError::invalid("args", "--args 不能是空字符串"));
            }
            serde_json::from_str(trimmed)
                .map_err(|e| PluginError::invalid("args", format!("--args 不是合法 JSON: {e}")))
        }
        None if saved.is_null() => Ok(json!({})),
        None => Ok(saved.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_args_win_over_saved_config() {
        let saved = json!({ "logDir": "D:\\saved" });
        let got = resolve_args(Some(r#"{"logDir":"D:\\explicit"}"#), &saved).unwrap();
        assert_eq!(got["logDir"], "D:\\explicit");
    }

    #[test]
    fn falls_back_to_saved_config() {
        let saved = json!({ "logDir": "D:\\saved" });
        assert_eq!(resolve_args(None, &saved).unwrap(), saved);
    }

    #[test]
    fn no_saved_config_uses_empty_object() {
        // {} 让插件自己的 serde 默认值生效（bgi-harvest 的 logDir 有默认）
        assert_eq!(resolve_args(None, &Value::Null).unwrap(), json!({}));
    }

    #[test]
    fn malformed_json_is_invalid_params() {
        let e = resolve_args(Some("{not json"), &Value::Null).unwrap_err();
        assert_eq!(e.exit_code(), 2);
        assert!(e.to_payload().message.contains("不是合法 JSON"));
    }

    #[test]
    fn empty_args_string_is_rejected() {
        let e = resolve_args(Some("   "), &Value::Null).unwrap_err();
        assert_eq!(e.exit_code(), 2);
    }
}
