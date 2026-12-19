//! 窗口清理器：发现指定窗口后关闭或最小化。
//!
//! 从 `WindowCloser/monitor.py`（220 行）移植。行为对应关系：
//!
//! | 原 Python | 这里 |
//! |---|---|
//! | `EnumWindows` + `IsWindowVisible` + 非空标题 | `toolbox_win::list_windows()`，同一个三段过滤 |
//! | `match_mode`: contains / startswith / exact | 同名，大小写不敏感（与原实现一致） |
//! | `action`: close（`PostMessage(WM_CLOSE)`）/ minimize（`SetWindowPlacement`） | 同名 |
//! | `done` 集合 + `boot_id` 持久化 | 进程内 `done`，每次 `start` 清空 |
//! | 每秒轮询，全部处理完退出 | 相同，间隔 1000 ms |
//! | 命名互斥量单实例 | 不需要：宿主保证 `PluginHost::start` 不重复启动 |
//!
//! # 为什么不持久化 `done`
//!
//! 原脚本跨开机记录"已处理"，是为了避免用户手动重新打开窗口后又被关掉。
//! 但那个语义只在"常驻守护"下成立；本工程的插件由宿主启停，一次 `start`
//! 对应一次明确的清理意图。持久化反而会导致"我点了启动却什么都没发生"——
//! 因为上次开机的 done 还在。取舍在这里：崩溃/重启后可能重复处理一次，
//! 也不会误伤用户主动打开的窗口。

use plugin_api::{
    Action, Category, Concurrency, Manifest, Plugin, PluginCtx, PluginError, PluginState, Preview,
    Result,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowPlacement, PostMessageW, SetWindowPlacement, SW_SHOWMINIMIZED, WINDOWPLACEMENT,
    WM_CLOSE,
};

pub fn plugin() -> Box<dyn Plugin> {
    Box::new(WindowCloser::default())
}

static MANIFEST: Manifest = Manifest {
    id: "window-closer",
    name: "窗口清理器",
    version: env!("CARGO_PKG_VERSION"),
    category: Category::Guard,
    icon: "window-closer.svg",
    concurrency: Concurrency::Exclusive,
    autostart: false,
    daemon: true,
    actions: &[
        Action {
            name: "start",
            label: "启动监控",
            danger: false,
            requires_host: true,
        },
        Action {
            name: "stop",
            label: "停止",
            danger: false,
            requires_host: true,
        },
        Action {
            name: "scan",
            label: "扫描窗口",
            danger: false,
            requires_host: false,
        },
    ],
    config_schema: include_str!("../schema.json"),
};

const POLL_INTERVAL: Duration = Duration::from_millis(1000);

// ─────────────────────── 窗口匹配 ───────────────────────
//
// 枚举本身在 `toolbox-win`：宿主（窗口选择器）和本插件都要用，
// 而插件不能依赖 `toolbox-core`（core 依赖插件，会循环）。

fn title_matches(window_title: &str, pattern: &str, mode: &str) -> bool {
    let t = window_title.trim();
    let p = pattern.trim();
    if p.is_empty() {
        return false;
    }
    match mode {
        "exact" => t == p,
        "startswith" => t.to_lowercase().starts_with(&p.to_lowercase()),
        // 默认 contains
        _ => t.to_lowercase().contains(&p.to_lowercase()),
    }
}

/// 关闭或最小化。
///
/// 最小化用 `SetWindowPlacement` 而不是 `WM_SYSCOMMAND`：WPF/WinForms 的窗口
/// 会拦截 `WM_SYSCOMMAND`，原 Python 版就是踩了这个坑才改用 place placement。
fn do_action(hwnd: isize, action: &str) {
    let h = hwnd as *mut core::ffi::c_void;
    unsafe {
        if action == "minimize" {
            let mut wp: WINDOWPLACEMENT = std::mem::zeroed();
            wp.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
            if GetWindowPlacement(h, &mut wp) != 0 {
                wp.showCmd = SW_SHOWMINIMIZED as u32;
                SetWindowPlacement(h, &wp);
            }
        } else {
            PostMessageW(h, WM_CLOSE, 0, 0);
        }
    }
}

// ─────────────────────── 配置 ───────────────────────

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Target {
    title: String,
    #[serde(default = "d_mode")]
    match_mode: String,
    #[serde(default = "d_action")]
    action: String,
    #[serde(default = "d_true")]
    enabled: bool,
}

fn d_mode() -> String {
    "contains".into()
}
fn d_action() -> String {
    "close".into()
}
fn d_true() -> bool {
    true
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Params {
    #[serde(default)]
    targets: Vec<Target>,
}

impl Params {
    fn from_value(v: Value) -> Result<Self> {
        if v.is_null() {
            return Ok(Self { targets: vec![] });
        }
        serde_json::from_value(v).map_err(|e| PluginError::invalid("args", e.to_string()))
    }

    /// 过滤掉未启用、标题为空的目标（原脚本同样过滤）。
    fn active(&self) -> Vec<&Target> {
        self.targets
            .iter()
            .filter(|t| t.enabled && !t.title.trim().is_empty())
            .collect()
    }
}

// ─────────────────────── 插件本体 ───────────────────────

#[derive(Default)]
struct WindowCloser {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    state: Option<PluginState>,
    handle: Option<JoinHandle<()>>,
}

impl Inner {
    fn state(&self) -> PluginState {
        self.state.clone().unwrap_or(PluginState::Stopped)
    }
}

static STOP: AtomicBool = AtomicBool::new(false);

impl WindowCloser {
    fn begin(&self, p: Params) -> Result<PluginState> {
        {
            let g = self.inner.lock().expect("inner 锁中毒");
            if g.handle.is_some() {
                return Err(PluginError::Conflict {
                    message: "窗口清理器已在运行".into(),
                });
            }
        }

        if p.active().is_empty() {
            return Err(PluginError::invalid(
                "targets",
                "没有启用的目标窗口，请先在配置里添加至少一项并填写标题".to_string(),
            ));
        }

        STOP.store(false, Ordering::Relaxed);
        let targets: Vec<Target> = p.active().into_iter().cloned().collect();

        let handle = thread::spawn(move || {
            let mut done: Vec<String> = Vec::new();

            loop {
                if STOP.load(Ordering::Relaxed) {
                    return;
                }

                // 全部处理完就退出
                if targets.iter().all(|t| done.iter().any(|d| d == &t.title)) {
                    return;
                }

                let windows = toolbox_win::list_windows();
                for t in &targets {
                    if done.iter().any(|d| d == &t.title) {
                        continue;
                    }
                    if let Some(w) = windows
                        .iter()
                        .find(|w| title_matches(&w.title, &t.title, &t.match_mode))
                    {
                        do_action(w.hwnd, &t.action);
                        done.push(t.title.clone());
                    }
                }

                // 100 ms 分段等待，让 STOP 能及时生效
                for _ in 0..(POLL_INTERVAL.as_millis() / 100) {
                    if STOP.load(Ordering::Relaxed) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            }
        });

        let mut g = self.inner.lock().expect("inner 锁中毒");
        g.handle = Some(handle);
        g.state = Some(PluginState::Running);
        Ok(PluginState::Running)
    }

    fn end(&self) -> Result<PluginState> {
        let handle = {
            let mut g = self.inner.lock().expect("inner 锁中毒");
            let handle = g.handle.take().ok_or_else(|| {
                PluginError::invalid("state", "窗口清理器当前未在运行".to_string())
            })?;
            g.state = Some(PluginState::Stopping);
            handle
        };

        STOP.store(true, Ordering::Relaxed);
        let _ = handle.join();

        let mut g = self.inner.lock().expect("inner 锁中毒");
        g.state = Some(PluginState::Stopped);
        Ok(PluginState::Stopped)
    }

    /// 只读扫描：列出当前窗口，以及与目标匹配的项。不产生任何副作用。
    fn scan(&self, p: &Params) -> Value {
        let windows = toolbox_win::list_windows();
        let matched: Vec<Value> = p
            .active()
            .iter()
            .filter_map(|t| {
                windows
                    .iter()
                    .find(|w| title_matches(&w.title, &t.title, &t.match_mode))
                    .map(|w| {
                        json!({
                            "target": t.title,
                            "hwnd": w.hwnd,
                            "windowTitle": w.title,
                            "process": w.process,
                        })
                    })
            })
            .collect();

        json!({
            "windowCount": windows.len(),
            "windows": windows,
            "matched": matched,
        })
    }
}

impl Plugin for WindowCloser {
    fn manifest(&self) -> &Manifest {
        &MANIFEST
    }

    fn state(&self) -> PluginState {
        self.inner.lock().expect("inner 锁中毒").state()
    }

    fn start(&self, ctx: PluginCtx) -> Result<()> {
        let p = Params::from_value(ctx.config.get())?;
        self.begin(p)?;
        Ok(())
    }

    fn stop(&self) -> Result<()> {
        self.end().map(|_| ())
    }

    fn action(&self, name: &str, args: Value) -> Result<Value> {
        match name {
            "start" => {
                let st = self.begin(Params::from_value(args)?)?;
                Ok(json!({ "state": st }))
            }
            "stop" => {
                let st = self.end()?;
                Ok(json!({ "state": st }))
            }
            "scan" => Ok(self.scan(&Params::from_value(args)?)),
            other => Err(PluginError::invalid(
                "action",
                format!("未知动作 `{other}`"),
            )),
        }
    }

    fn preview(&self, _name: &str, _args: Value) -> Result<Preview> {
        Ok(Preview {
            summary: "只会向匹配到的窗口发送关闭/最小化消息，不修改文件".into(),
            items: Vec::new(),
            total_bytes: 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_is_daemon_with_scan() {
        assert_eq!(MANIFEST.id, "window-closer");
        assert!(MANIFEST.daemon);
        let names: Vec<&str> = MANIFEST.actions.iter().map(|a| a.name).collect();
        assert_eq!(names, vec!["start", "stop", "scan"]);
    }

    #[test]
    fn schema_uses_array_of_object() {
        let parsed: Value = serde_json::from_str(MANIFEST.config_schema).unwrap();
        let targets = &parsed["properties"]["targets"];
        assert_eq!(targets["type"], "array");
        assert_eq!(targets["items"]["type"], "object");
        // 行标题取这个字段
        assert_eq!(targets["itemTitleField"], "title");
        // 字段顺序即界面顺序
        let keys: Vec<&str> = targets["items"]["properties"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, vec!["title", "matchMode", "action", "enabled"]);
    }

    #[test]
    fn match_contains_is_case_insensitive() {
        assert!(title_matches("Genshin Impact", "genshin", "contains"));
        assert!(!title_matches("Genshin Impact", "genshin", "exact"));
        assert!(title_matches("Genshin Impact", "Genshin Imp", "startswith"));
        assert!(!title_matches("Genshin Impact", "Impact", "startswith"));
    }

    #[test]
    fn empty_pattern_never_matches() {
        // 空标题若被当成"匹配所有窗口"，会一次性关掉桌面上全部窗口
        assert!(!title_matches("任意窗口", "", "contains"));
        assert!(!title_matches("任意窗口", "   ", "contains"));
    }

    #[test]
    fn active_filters_disabled_and_blank() {
        let p = Params::from_value(json!({
            "targets": [
                { "title": "A", "enabled": true },
                { "title": "B", "enabled": false },
                { "title": "  ", "enabled": true }
            ]
        }))
        .unwrap();
        let active = p.active();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].title, "A");
        // 省略 matchMode/action 时用默认值
        assert_eq!(active[0].match_mode, "contains");
        assert_eq!(active[0].action, "close");
    }

    /// 没有可用目标时启动必须是参数错误，不能悄悄起一个空转线程。
    #[test]
    fn start_without_targets_is_invalid() {
        let p = WindowCloser::default();
        let e = p.begin(Params { targets: vec![] }).unwrap_err();
        assert_eq!(e.exit_code(), 2);
    }

    #[test]
    fn stop_without_start_is_invalid() {
        let e = WindowCloser::default().end().unwrap_err();
        assert_eq!(e.exit_code(), 2);
    }

    #[test]
    fn scan_returns_json_shape() {
        let p = WindowCloser::default();
        let out = p.scan(&Params { targets: vec![] });
        assert!(out["windowCount"].is_number());
        assert!(out["windows"].is_array());
        assert!(out["matched"].is_array());
    }
}
