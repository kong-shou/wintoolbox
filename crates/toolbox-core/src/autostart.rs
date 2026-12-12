//! 开机自启与旧启动项迁移（B6）。
//!
//! # 为什么自己写而不用 `tauri-plugin-autostart`
//!
//! 需求不止"加一个 Run 值"：还要**列出并清理旧脚本留下的入口**、展示注册表里
//! 实际写的是什么（用户要能核对路径），以及"debug 二进制不该进自启"这类判断。
//! 官方插件只提供 enable/disable + is_enabled，剩下的都得再写一遍。
//! 直接读写 HKCU 只要几十行，还省一个依赖。
//!
//! # 三条边界
//!
//! 1. **只写 HKCU**，不碰 HKLM（写机器级需要管理员，工具箱按普通权限运行）。
//! 2. 旧启动项**只检测、不自动删**：那是用户机器上的既有配置，清理必须是显式动作。
//! 3. 值名固定为 `WinToolbox`，重复 enable 是覆盖写，不会堆出多份。

use crate::logging;
use crate::winreg::{self, Hive};
use plugin_api::{PluginError, Result};
use serde::Serialize;
use std::path::Path;

/// `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// 我们自己占的值名。旧脚本各用各的名字，所以不会互相覆盖。
pub const VALUE_NAME: &str = "WinToolbox";

/// 旧脚本/旧版本可能留下的 Run 值名。
const LEGACY_RUN_VALUES: &[&str] = &["WindowCloser", "ControllerMedia", "WindowCloserMonitor"];
/// 旧脚本可能留下的计划任务名。
const LEGACY_TASKS: &[&str] = &["WindowCloserUI", "WindowCloserMonitor"];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutostartState {
    pub enabled: bool,
    /// 注册表里实际写着的命令行（可能指向旧路径，用户要能看见）
    pub command: Option<String>,
}

/// 一个旧入口。`kind` 是 `run-value` 或 `scheduled-task`。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyEntry {
    pub kind: String,
    pub name: String,
    pub detail: String,
}

pub fn state() -> AutostartState {
    let command = winreg::read_string(Hive::CurrentUser, RUN_KEY, VALUE_NAME);
    AutostartState {
        enabled: command.is_some(),
        command,
    }
}

/// 把当前 exe 写进 Run。路径带空格，必须加引号，否则 Windows 会把空格前那段当程序。
pub fn enable(exe: &Path) -> Result<AutostartState> {
    let quoted = format!("\"{}\"", exe.display());
    winreg::set_string(Hive::CurrentUser, RUN_KEY, VALUE_NAME, &quoted)
        .map_err(|e| io_err("写入自启项", e))?;
    logging::info("app", format!("开机自启已开启：{quoted}"));
    Ok(state())
}

pub fn disable() -> Result<AutostartState> {
    winreg::delete_value(Hive::CurrentUser, RUN_KEY, VALUE_NAME)
        .map_err(|e| io_err("删除自启项", e))?;
    logging::info("app", "开机自启已关闭");
    Ok(state())
}

/// 有没有旧入口。只读，不动任何东西。
pub fn detect_legacy() -> Vec<LegacyEntry> {
    let mut out = Vec::new();

    for name in LEGACY_RUN_VALUES {
        if let Some(command) = winreg::read_string(Hive::CurrentUser, RUN_KEY, name) {
            out.push(LegacyEntry {
                kind: "run-value".into(),
                name: (*name).to_string(),
                detail: command,
            });
        }
    }

    for task in LEGACY_TASKS {
        if task_exists(task) {
            out.push(LegacyEntry {
                kind: "scheduled-task".into(),
                name: (*task).to_string(),
                detail: "计划任务".into(),
            });
        }
    }

    out
}

/// 删除检测到的旧入口，返回成功的名字。
///
/// 每个入口单独判成败：某个计划任务删不掉（权限/正被占用）不该中断其余清理。
pub fn clean_legacy() -> Result<Vec<String>> {
    let mut removed = Vec::new();

    for name in LEGACY_RUN_VALUES {
        if winreg::read_string(Hive::CurrentUser, RUN_KEY, name).is_none() {
            continue;
        }
        match winreg::delete_value(Hive::CurrentUser, RUN_KEY, name) {
            Ok(()) => {
                logging::info("app", format!("已清理旧自启项 `{name}`"));
                removed.push((*name).to_string());
            }
            Err(e) => logging::warn("app", format!("清理旧自启项 `{name}` 失败: {e}")),
        }
    }

    for task in LEGACY_TASKS {
        if !task_exists(task) {
            continue;
        }
        // schtasks 是系统自带命令；/F 跳过确认。失败只记日志，不抛给界面
        match std::process::Command::new("schtasks")
            .args(["/Delete", "/TN", task, "/F"])
            .creation_flags_no_window()
            .output()
        {
            Ok(out) if out.status.success() => {
                logging::info("app", format!("已删除旧计划任务 `{task}`"));
                removed.push((*task).to_string());
            }
            Ok(out) => logging::warn(
                "app",
                format!(
                    "删除旧计划任务 `{task}` 失败: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ),
            ),
            Err(e) => logging::warn("app", format!("调用 schtasks 失败: {e}")),
        }
    }

    Ok(removed)
}

fn task_exists(name: &str) -> bool {
    std::process::Command::new("schtasks")
        .args(["/Query", "/TN", name])
        .creation_flags_no_window()
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn io_err(what: &str, e: std::io::Error) -> PluginError {
    PluginError::Io {
        message: format!("{what}失败: {e}"),
    }
}

/// 让 `Command` 不弹控制台窗口。schtasks 是控制台程序，从 GUI 调用会闪一下黑框。
trait NoWindow {
    fn creation_flags_no_window(&mut self) -> &mut Self;
}

impl NoWindow for std::process::Command {
    fn creation_flags_no_window(&mut self) -> &mut Self {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        self.creation_flags(CREATE_NO_WINDOW)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_name_is_stable() {
        // 值名一改，老用户的自启项就对不上了
        assert_eq!(VALUE_NAME, "WinToolbox");
        assert_eq!(RUN_KEY, r"Software\Microsoft\Windows\CurrentVersion\Run");
    }

    /// 只读检测必须能在任何机器上跑完（有没有旧入口都合法）。
    #[test]
    fn detect_legacy_is_safe() {
        let entries = detect_legacy();
        for e in &entries {
            assert!(e.kind == "run-value" || e.kind == "scheduled-task");
            assert!(!e.name.is_empty());
        }
    }

    #[test]
    fn state_reads_without_side_effects() {
        let s = state();
        assert_eq!(s.enabled, s.command.is_some());
    }
}
