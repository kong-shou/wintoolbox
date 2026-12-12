//! 插件运行时。
//!
//! # 不得依赖 `tauri`
//!
//! `toolbox-app`（GUI）与 `toolbox-cli`（命令行）复用本 crate。
//! 一旦这里引入 tauri，CLI 就编译不出来。事件一律走 [`plugin_api::EventSink`]。

pub mod autostart;
pub mod backup;
pub mod config;
pub mod dynplug;
pub mod env;
pub mod host;
pub mod logging;
pub mod paths;
pub mod registry;
pub mod scheduler;
pub mod settings;
pub mod winreg;

pub use plugin_api as api;
