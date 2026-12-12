//! 插件契约。
//!
//! 这是宿主（`toolbox-app` / `toolbox-cli`）与 11 个插件之间**唯一的交点**。
//!
//! # 两条不可违反的约束
//!
//! 1. **不得依赖 `tauri`**。CLI 需要复用同一套插件逻辑；一旦绑上 Tauri 事件系统，
//!    `toolbox-cli` 就无法编译。事件一律通过 [`EventSink`] 抽象。
//! 2. **表面积与扩展性成反比**。任何往本 crate 加东西的提案，都要先问：
//!    "能不能放进插件自己的 crate?" 目标总行数 400 行以内。
//!
//! # 两个让契约保持小巧的取舍
//!
//! - 参数与返回值用 [`serde_json::Value`] 透传，不为每个插件的 action 定义结构体。
//!   代价是失去编译期参数校验，用 [`schema::validate`] 在运行时兜。
//! - 不包装系统能力。插件是同进程 Rust 代码，直接用 `std` / `windows-sys` / `Command`。

pub mod ffi;
pub mod schema;

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;

pub type Result<T> = std::result::Result<T, PluginError>;

// ─────────────────────────── 身份 ───────────────────────────

/// 插件身份。编译期常量，不是配置文件。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Manifest {
    /// 唯一标识，与 crate 名一致（`window-closer`）。
    pub id: &'static str,
    /// 侧栏显示名。
    pub name: &'static str,
    /// 展示用，实际跟随主程序版本。
    pub version: &'static str,
    pub category: Category,
    /// assets 下的 svg 文件名。
    pub icon: &'static str,
    pub concurrency: Concurrency,
    /// 是否随宿主启动。
    pub autostart: bool,
    /// 是否常驻型（有钩子/线程/外部会话）。CLI 在 GUI 运行时对它走信号通道。
    pub daemon: bool,
    pub actions: &'static [Action],
    /// 配置字段描述（JSON 字符串），配合 `include_str!("../schema.json")`。
    /// 单独放文件而不是写进 Rust 字符串字面量：避免转义，便于编辑器校验。
    pub config_schema: &'static str,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Action {
    pub name: &'static str,
    pub label: &'static str,
    /// 危险动作：CLI 下必须显式 `--yes`，GUI 下必须二次确认。
    pub danger: bool,
    /// 必须由宿主进程执行（daemon 插件的启停类动作）。
    pub requires_host: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Category {
    Guard,
    Report,
    Media,
    Input,
    System,
    Other,
}

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Self::Guard => "守卫",
            Self::Report => "报告",
            Self::Media => "媒体",
            Self::Input => "输入",
            Self::System => "系统",
            Self::Other => "其他",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Concurrency {
    /// 同一插件同时只允许一个实例（命名互斥体保护）。
    Exclusive,
    Parallel,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", content = "detail", rename_all = "kebab-case")]
pub enum PluginState {
    Disabled,
    Stopped,
    Starting,
    Running,
    Stopping,
    Error(String),
    Finished,
}

impl PluginState {
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Starting | Self::Running | Self::Stopping)
    }
}

// ─────────────────────────── 上下文 ───────────────────────────

/// 宿主注入给插件的一切依赖。
///
/// 插件**不得**使用全局可变状态，所有外部依赖都从这里拿。
#[derive(Clone)]
pub struct PluginCtx {
    /// `%APPDATA%\WinToolbox\data\<id>`
    pub data_dir: PathBuf,
    pub config: Arc<dyn ConfigAccess>,
    pub sink: Arc<dyn EventSink>,
}

/// 配置读写。宿主代为落盘（原子写 + 防抖），插件不直接碰 `config.json`。
pub trait ConfigAccess: Send + Sync {
    fn get(&self) -> serde_json::Value;
    fn set(&self, value: serde_json::Value) -> Result<()>;
}

/// 事件出口。GUI 转发给前端，CLI 写 stderr。
pub trait EventSink: Send + Sync {
    fn emit(&self, event: PluginEvent);
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum PluginEvent {
    Progress {
        percent: f32,
        message: String,
    },
    Log {
        level: LogLevel,
        message: String,
    },
    StateChanged {
        state: PluginState,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

// ─────────────────────────── dry-run ───────────────────────────

/// 高危动作的预演结果。`Plugin::preview` 返回它，宿主展示给用户确认。
///
/// 字段是 camelCase：这份结构体直接序列化给前端（`plugin_preview` IPC），
/// 形状由 `preview_serializes_camel_case` 测试钉住。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub summary: String,
    pub items: Vec<PreviewItem>,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewItem {
    pub path: PathBuf,
    pub bytes: u64,
    pub action: PreviewAction,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", content = "target", rename_all = "kebab-case")]
pub enum PreviewAction {
    Delete,
    Move(PathBuf),
    Overwrite,
}

// ─────────────────────────── 错误 ───────────────────────────

/// 插件错误。变体与 CLI 退出码一一对应（见技术方案 6.4）。
#[derive(Debug, Clone)]
pub enum PluginError {
    /// 缺外部依赖：ffmpeg / adb / 目标目录不存在。退出码 4。
    EnvMissing { what: String, hint: String },
    /// 参数不合法。退出码 2。
    InvalidParams { field: String, reason: String },
    /// 实例冲突。退出码 5。
    Conflict { message: String },
    /// 危险动作缺少确认（CLI 下缺 `--yes`）。退出码 3。
    ConfirmRequired { action: String },
    /// 业务失败。退出码 1。
    Business {
        code: String,
        message: String,
        hint: Option<String>,
    },
    Io { message: String },
    /// 兜底：panic 转成这个。退出码 6。
    Internal { message: String },
}

impl PluginError {
    pub fn env_missing(what: impl Into<String>, hint: impl Into<String>) -> Self {
        Self::EnvMissing {
            what: what.into(),
            hint: hint.into(),
        }
    }

    pub fn invalid(field: impl Into<String>, reason: impl Into<String>) -> Self {
        Self::InvalidParams {
            field: field.into(),
            reason: reason.into(),
        }
    }

    pub fn business(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Business {
            code: code.into(),
            message: message.into(),
            hint: None,
        }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        if let Self::Business { hint: h, .. } = &mut self {
            *h = Some(hint.into());
        }
        self
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::Internal {
            message: message.into(),
        }
    }

    /// CLI 退出码。
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Business { .. } | Self::Io { .. } => 1,
            Self::InvalidParams { .. } => 2,
            Self::ConfirmRequired { .. } => 3,
            Self::EnvMissing { .. } => 4,
            Self::Conflict { .. } => 5,
            Self::Internal { .. } => 6,
        }
    }

    pub fn to_payload(&self) -> ErrorPayload {
        match self {
            Self::EnvMissing { what, hint } => ErrorPayload {
                code: "ENV_MISSING".into(),
                message: what.clone(),
                hint: Some(hint.clone()),
                field: None,
            },
            Self::InvalidParams { field, reason } => ErrorPayload {
                code: "INVALID_PARAMS".into(),
                message: reason.clone(),
                hint: Some(format!("检查字段 `{field}` 的取值，或先运行 describe 查看参数格式")),
                field: Some(field.clone()),
            },
            Self::Conflict { message } => ErrorPayload {
                code: "CONFLICT".into(),
                message: message.clone(),
                hint: Some("已有实例在运行，等待完成或停止后再试".into()),
                field: None,
            },
            Self::ConfirmRequired { action } => ErrorPayload {
                code: "CONFIRM_REQUIRED".into(),
                message: format!("动作 `{action}` 是危险动作"),
                hint: Some("确认影响后加 --yes 重新执行；GUI 下会弹二次确认".into()),
                field: None,
            },
            Self::Business {
                code,
                message,
                hint,
            } => ErrorPayload {
                code: code.clone(),
                message: message.clone(),
                hint: hint.clone(),
                field: None,
            },
            Self::Io { message } => ErrorPayload {
                code: "IO_ERROR".into(),
                message: message.clone(),
                hint: None,
                field: None,
            },
            Self::Internal { message } => ErrorPayload {
                code: "INTERNAL".into(),
                message: message.clone(),
                hint: Some("这是内部错误，请附带日志上报".into()),
                field: None,
            },
        }
    }
}

impl std::fmt::Display for PluginError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let p = self.to_payload();
        write!(f, "[{}] {}", p.code, p.message)
    }
}

impl std::error::Error for PluginError {}

impl From<std::io::Error> for PluginError {
    fn from(e: std::io::Error) -> Self {
        Self::Io {
            message: e.to_string(),
        }
    }
}

/// 错误的结构化形态。GUI 与 CLI 共用，直接序列化给前端或 stdout。
#[derive(Debug, Clone, Serialize)]
pub struct ErrorPayload {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}

// ─────────────────────────── 主契约 ───────────────────────────

pub trait Plugin: Send + Sync {
    fn manifest(&self) -> &Manifest;
    fn state(&self) -> PluginState;

    /// 注入依赖，**不启动任何东西**。
    ///
    /// 宿主在构造后对每个插件调用一次。为什么需要它：`action()` 没有 `PluginCtx`，
    /// 而插件（如 bgi-harvest）需要自己的数据目录来存状态和报告。
    /// 不要在这里起线程或装钩子——那是 [`Plugin::start`] 的职责。
    fn init(&self, _ctx: PluginCtx) -> Result<()> {
        Ok(())
    }

    /// 还没保存过配置时，界面表单的初始值。默认 `None` = 用 schema 默认值。
    ///
    /// 用途：插件的外部配置文件已经存在（如 controller-media 的 INI），
    /// 让界面一打开就显示真实值，而不是 schema 默认值——否则第一次「保存即应用」
    /// 会用默认值把用户已有的配置覆盖掉。**只读，不得写盘**。
    fn initial_config(&self) -> Option<serde_json::Value> {
        None
    }

    /// 配置已落盘后调用。默认什么都不做。
    ///
    /// 需要"一个保存按钮就把所有东西应用好"的插件在这里做副作用（写 INI、重启进程、
    /// 重建热键监听）。宿主会把它放到阻塞线程池里跑，失败会把错误回给界面，
    /// 但**配置本身已经保存**——提示语要说清这一点。
    fn config_saved(&self, _ctx: PluginCtx, _config: &serde_json::Value) -> Result<()> {
        Ok(())
    }

    /// 宿主注入依赖。不启动后台线程的插件可以空实现。
    fn start(&self, ctx: PluginCtx) -> Result<()>;

    /// 释放资源：停线程、摘钩子、结束 adb 会话。
    fn stop(&self) -> Result<()>;

    /// 执行动作。`args` 由宿主按 `config_schema` 校验后传入。
    fn action(&self, name: &str, args: serde_json::Value) -> Result<serde_json::Value>;

    /// 高危动作预演。**必须实现**，且不得产生任何写入副作用。
    ///
    /// 写进 trait 而不是靠约定：忘记做 dry-run 会变成编译错误而不是事故。
    fn preview(&self, name: &str, args: serde_json::Value) -> Result<Preview>;
}

// ─────────────────────────── 测试 ───────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_match_contract() {
        assert_eq!(PluginError::business("X", "m").exit_code(), 1);
        assert_eq!(PluginError::invalid("f", "r").exit_code(), 2);
        assert_eq!(
            PluginError::ConfirmRequired {
                action: "compress".into()
            }
            .exit_code(),
            3
        );
        assert_eq!(PluginError::env_missing("ffmpeg", "装一下").exit_code(), 4);
        assert_eq!(
            PluginError::Conflict {
                message: "busy".into()
            }
            .exit_code(),
            5
        );
        assert_eq!(PluginError::internal("boom").exit_code(), 6);
    }

    #[test]
    fn io_error_converts() {
        let e: PluginError = std::io::Error::new(std::io::ErrorKind::NotFound, "nope").into();
        assert_eq!(e.exit_code(), 1);
    }

    #[test]
    fn payload_omits_empty_fields() {
        let p = PluginError::internal("boom").to_payload();
        let s = serde_json::to_string(&p).unwrap();
        assert!(s.contains("\"code\":\"INTERNAL\""));
        assert!(!s.contains("\"field\""));
    }

    #[test]
    fn state_active() {
        assert!(PluginState::Running.is_active());
        assert!(!PluginState::Stopped.is_active());
    }

    /// 跨 IPC 的形状守卫：前端按 `totalBytes` / `items[].action.kind` 读。
    /// 改字段名必须两处一起改（README「GUI ↔ Rust 的 JSON 形状」）。
    #[test]
    fn preview_serializes_camel_case() {
        let pv = Preview {
            summary: "将合并 1 对".into(),
            items: vec![PreviewItem {
                path: PathBuf::from(r"D:\out\a.mp4"),
                bytes: 1024,
                action: PreviewAction::Overwrite,
            }],
            total_bytes: 1024,
        };
        let v = serde_json::to_value(&pv).unwrap();
        assert_eq!(v["totalBytes"], 1024, "{v}");
        assert_eq!(v["items"][0]["bytes"], 1024);
        assert_eq!(v["items"][0]["action"]["kind"], "overwrite");
        // 顶层不得出现 snake_case 残留
        assert!(v.get("total_bytes").is_none(), "{v}");
    }
}
