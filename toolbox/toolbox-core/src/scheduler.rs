//! B5 调度器：按「每天几点」或「每隔多久」自动跑插件动作。
//!
//! 只在 GUI 进程里运行（CLI 是一次性进程，没有"等时间"的意义）。
//!
//! # 三条设计取舍
//!
//! 1. **状态在磁盘上**（`%APPDATA%\WinToolbox\schedules.json`），调度线程每 15 秒
//!    重读一次文件。这样界面保存后立刻生效，用户手改文件也能被尊重，不需要两套内存状态。
//! 2. **错过当天不补跑前几天**：`daily` 只在"今天还没跑过、且现在已过时间点"时触发，
//!    所以 22:00 的任务在 23:00 启动会补一次；但 03:00 启动不会把昨天的补出来。
//!    间隔任务只补一次，不补 N 次——补 N 次的语义对用户毫无意义，只会瞬间刷屏。
//! 3. **危险动作要单独授权**（`allowDanger`）：否则"建一个定时任务"就成了绕过
//!    GUI/CLI 确认闸的后门。授权后每次执行都会在日志里留一条 warn。
//!
//! 动作串行执行（同一个调度线程里），所以两个任务不会同时跑；这也顺带避免了
//! 同一个插件被两路动作同时调用。

use crate::config::atomic_replace;
use crate::host::PluginHost;
use crate::logging;
use crate::paths;
use plugin_api::{PluginError, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

/// 调度线程的轮询间隔。15 秒对"分钟级"的定时足够，也不会让文件读得太勤。
const TICK: Duration = Duration::from_secs(15);

// ─────────────────────── 数据模型 ───────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Schedule {
    pub id: String,
    /// 显示名，例如「每天 22:00 收获汇报」
    pub name: String,
    pub plugin_id: String,
    pub action: String,
    /// `null` = 用插件已保存的配置（最常见）；非 null 则逐次覆盖
    pub args: Value,
    pub trigger: Trigger,
    pub enabled: bool,
    /// 危险动作的无人值守授权。建任务时由用户显式勾选。
    pub allow_danger: bool,
    /// 上次执行的本地时间（`2026-10-25 22:00:03`），仅用于界面展示
    pub last_run: Option<String>,
    /// `ok` / `failed: ...` / `skipped: ...`
    pub last_status: Option<String>,
    /// 上次执行的 epoch 秒，间隔任务据此算下次
    pub last_run_epoch: Option<u64>,
    /// 上次执行的本地日期（`20261025`），每日任务据此防重复
    pub last_run_day: Option<String>,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            plugin_id: String::new(),
            action: String::new(),
            args: Value::Null,
            trigger: Trigger::Daily { time: "22:00".into() },
            enabled: true,
            allow_danger: false,
            last_run: None,
            last_status: None,
            last_run_epoch: None,
            last_run_day: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Trigger {
    /// 每天固定时刻（本地时间，`HH:MM`）
    Daily { time: String },
    /// 每隔 N 分钟（1–10080，即最多一周）
    Interval { minutes: u32 },
}

impl Trigger {
    pub fn text(&self) -> String {
        match self {
            Self::Daily { time } => format!("每天 {time}"),
            Self::Interval { minutes } => {
                if *minutes % 60 == 0 {
                    format!("每 {} 小时", minutes / 60)
                } else {
                    format!("每 {minutes} 分钟")
                }
            }
        }
    }
}

/// 本地时间快照。只取调度要用的字段，不引 chrono。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

impl LocalTime {
    /// `20261025`：每日任务用它判断"今天跑过没有"。
    pub fn day_key(&self) -> String {
        format!("{:04}{:02}{:02}", self.year, self.month, self.day)
    }

    pub fn stamp(&self) -> String {
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }

    /// 比"时刻"晚多少分钟（当天内。跨天由调用方先判日期）。
    fn minutes_of_day(&self) -> u32 {
        self.hour as u32 * 60 + self.minute as u32
    }
}

pub fn local_time() -> LocalTime {
    let mut st = windows_sys::Win32::Foundation::SYSTEMTIME {
        wYear: 0,
        wMonth: 0,
        wDayOfWeek: 0,
        wDay: 0,
        wHour: 0,
        wMinute: 0,
        wSecond: 0,
        wMilliseconds: 0,
    };
    // GetLocalTime 不会失败，也没有副作用
    unsafe { GetLocalTime(&mut st) };
    LocalTime {
        year: st.wYear,
        month: st.wMonth,
        day: st.wDay,
        hour: st.wHour,
        minute: st.wMinute,
        second: st.wSecond,
    }
}

pub fn epoch_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// `"22:00"` → `(22, 0)`。接受 `9:05` 这种少一位小时的写法。
pub fn parse_hhmm(text: &str) -> Option<(u32, u32)> {
    let (h, m) = text.trim().split_once(':')?;
    let h: u32 = h.trim().parse().ok()?;
    let m: u32 = m.trim().parse().ok()?;
    if h > 23 || m > 59 {
        return None;
    }
    Some((h, m))
}

// ─────────────────────── 是否到点 ───────────────────────

/// 到点了吗。
///
/// - `daily`：今天还没跑过，且现在已过时间点（所以当晚补启动能补一次）
/// - `interval`：从没跑过，或距上次已够久
pub fn is_due(s: &Schedule, now: &LocalTime, now_epoch: u64) -> bool {
    if !s.enabled {
        return false;
    }
    match &s.trigger {
        Trigger::Daily { time } => {
            let Some((h, m)) = parse_hhmm(time) else {
                return false;
            };
            if s.last_run_day.as_deref() == Some(now.day_key().as_str()) {
                return false;
            }
            now.minutes_of_day() >= h * 60 + m
        }
        Trigger::Interval { minutes } => {
            let minutes = (*minutes).max(1) as u64;
            match s.last_run_epoch {
                None => true,
                Some(last) => now_epoch >= last + minutes * 60,
            }
        }
    }
}

/// 给界面看的下次时间。`None` 表示这个任务不会自己跑（停用或时间格式坏了）。
pub fn next_run_text(s: &Schedule, now: &LocalTime, now_epoch: u64) -> Option<String> {
    if !s.enabled {
        return None;
    }
    match &s.trigger {
        Trigger::Daily { time } => {
            let (h, m) = parse_hhmm(time)?;
            let target = h * 60 + m;
            let ran_today = s.last_run_day.as_deref() == Some(now.day_key().as_str());
            let today_ok = !ran_today && now.minutes_of_day() < target;
            if today_ok {
                return Some(format!("今天 {h:02}:{m:02}"));
            }
            let (y, mo, d) = next_day(now.year, now.month, now.day);
            Some(format!("{y:04}-{mo:02}-{d:02} {h:02}:{m:02}"))
        }
        Trigger::Interval { minutes } => {
            let minutes = (*minutes).max(1) as u64;
            match s.last_run_epoch {
                None => Some("启动后立即".into()),
                Some(last) => {
                    let due = last + minutes * 60;
                    if due <= now_epoch {
                        Some("即将执行".into())
                    } else {
                        let mins = (due - now_epoch).div_ceil(60);
                        Some(format!("约 {mins} 分钟后"))
                    }
                }
            }
        }
    }
}

fn next_day(year: u16, month: u16, day: u16) -> (u16, u16, u16) {
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 31,
    };
    if day < days_in_month {
        (year, month, day + 1)
    } else if month < 12 {
        (year, month + 1, 1)
    } else {
        (year + 1, 1, 1)
    }
}

// ─────────────────────── 校验 ───────────────────────

/// 保存前校验：插件/动作必须存在，参数按插件 schema 校验，危险动作必须显式授权。
///
/// 放在宿主侧而不是前端：定时任务是"无人值守地调用插件"，这一层漏了就等于后门。
pub fn validate(host: &PluginHost, s: &Schedule) -> Result<()> {
    if s.name.trim().is_empty() {
        return Err(PluginError::invalid("name", "给这个定时任务起个名字"));
    }
    if s.plugin_id.trim().is_empty() {
        return Err(PluginError::invalid("pluginId", "请选择要运行的插件"));
    }

    let detail = host.detail(&s.plugin_id).map_err(|_| {
        PluginError::invalid("pluginId", format!("没有 id 为 `{}` 的插件", s.plugin_id))
    })?;
    let action = detail
        .manifest
        .actions
        .iter()
        .find(|a| a.name == s.action)
        .ok_or_else(|| {
            PluginError::invalid(
                "action",
                format!("插件 `{}` 没有动作 `{}`", s.plugin_id, s.action),
            )
        })?;

    // 运行期查询/控制动作做成定时任务没有意义：progress 是轮询用的，cancel 是打断别的任务的
    if matches!(s.action.as_str(), "progress" | "cancel") {
        return Err(PluginError::invalid(
            "action",
            "`progress` / `cancel` 是运行期的查询与控制动作，不能做成定时任务",
        ));
    }

    if action.danger && !s.allow_danger {
        return Err(PluginError::invalid(
            "allowDanger",
            format!("`{}` 是危险动作，定时执行必须显式勾选允许", s.action),
        ));
    }

    if !s.args.is_null() {
        plugin_api::schema::check_str(
            &serde_json::to_string(&detail.config_schema)
                .map_err(|e| PluginError::internal(e.to_string()))?,
            &s.args,
        )?;
    }

    match &s.trigger {
        Trigger::Daily { time } => {
            if parse_hhmm(time).is_none() {
                return Err(PluginError::invalid("trigger", "时间格式应为 HH:MM，例如 22:00"));
            }
        }
        Trigger::Interval { minutes } => {
            if !(1..=10080).contains(minutes) {
                return Err(PluginError::invalid(
                    "trigger",
                    "间隔应在 1 分钟到 10080 分钟（一周）之间",
                ));
            }
        }
    }
    Ok(())
}

// ─────────────────────── 存储 ───────────────────────

/// `%APPDATA%\WinToolbox\schedules.json`
pub struct ScheduleStore {
    root: PathBuf,
}

impl ScheduleStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn from_env() -> Result<Self> {
        Ok(Self::new(paths::data_root()?))
    }

    pub fn path(&self) -> PathBuf {
        self.root.join("schedules.json")
    }

    /// 读永不失败：文件坏了就当"没有任务"（并记一条 warn），调度器不该因为
    /// 一个手滑的逗号就整体不起作用。
    pub fn load(&self) -> Vec<Schedule> {
        let path = self.path();
        let Ok(bytes) = std::fs::read(&path) else {
            return Vec::new();
        };
        let text = crate::config::strip_bom(&bytes);
        match serde_json::from_slice::<ScheduleFile>(text) {
            Ok(file) => file.schedules,
            Err(e) => {
                logging::warn(
                    "scheduler",
                    format!("任务文件无法解析（{}），按没有任务处理: {e}", path.display()),
                );
                Vec::new()
            }
        }
    }

    pub fn save(&self, list: &[Schedule]) -> Result<()> {
        let path = self.path();
        if let Some(dir) = path.parent() {
            paths::ensure_dir(dir)?;
        }
        let file = ScheduleFile {
            version: 1,
            schedules: list.to_vec(),
        };
        let bytes = serde_json::to_vec_pretty(&file).map_err(|e| PluginError::Io {
            message: format!("序列化任务失败: {e}"),
        })?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, &bytes).map_err(|e| PluginError::Io {
            message: format!("写任务临时文件失败 {}: {e}", tmp.display()),
        })?;
        if let Err(e) = atomic_replace(&tmp, &path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        Ok(())
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct ScheduleFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    schedules: Vec<Schedule>,
}

// ─────────────────────── 运行器 ───────────────────────

pub struct Scheduler {
    host: Arc<PluginHost>,
    store: ScheduleStore,
    stop: Arc<AtomicBool>,
    /// 有动作正在跑。tick 与「立即执行」共用一把闸：两个 ffmpeg 同时压同一个盘
    /// 只会互相拖慢，而"跳过这一轮"下一轮自会再来。
    busy: AtomicBool,
    handle: Mutex<Option<thread::JoinHandle<()>>>,
}

/// 拿到 `busy` 的 RAII 凭据：panic/提前 return 都会释放，不会把调度器永久卡住。
struct BusyGuard<'a>(&'a AtomicBool);

impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl Scheduler {
    pub fn new(host: Arc<PluginHost>, store: ScheduleStore) -> Self {
        Self {
            host,
            store,
            stop: Arc::new(AtomicBool::new(false)),
            busy: AtomicBool::new(false),
            handle: Mutex::new(None),
        }
    }

    fn try_busy(&self) -> Option<BusyGuard<'_>> {
        if self.busy.swap(true, Ordering::SeqCst) {
            None
        } else {
            Some(BusyGuard(&self.busy))
        }
    }

    pub fn store(&self) -> &ScheduleStore {
        &self.store
    }

    pub fn list(&self) -> Vec<Value> {
        let now = local_time();
        let epoch = epoch_now();
        self.store
            .load()
            .iter()
            .map(|s| view(&self.host, s, &now, epoch))
            .collect()
    }

    /// 起后台线程。启动后先等 3 秒，别跟窗口首帧抢资源。
    pub fn start(self: &Arc<Self>) {
        if self.handle.lock().expect("scheduler 锁中毒").is_some() {
            return;
        }
        let me = Arc::clone(self);
        let handle = thread::spawn(move || {
            for _ in 0..6 {
                if me.stop.load(Ordering::Relaxed) {
                    return;
                }
                thread::sleep(Duration::from_millis(500));
            }
            while !me.stop.load(Ordering::Relaxed) {
                me.tick();
                // 分片睡眠：退出时不用等满 15 秒
                for _ in 0..(TICK.as_millis() / 500) as u32 {
                    if me.stop.load(Ordering::Relaxed) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(500));
                }
            }
        });
        *self.handle.lock().expect("scheduler 锁中毒") = Some(handle);
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.lock().expect("scheduler 锁中毒").take() {
            let _ = handle.join();
        }
    }

    /// 检查一轮。命中就串行执行并落盘。
    pub fn tick(&self) {
        // 上一轮还在跑（长动作）或用户在手动执行：这一轮直接跳过，下一轮再来
        let Some(_guard) = self.try_busy() else {
            logging::debug("scheduler", "上一轮任务还没结束，跳过本轮检查");
            return;
        };
        let now = local_time();
        let epoch = epoch_now();
        let mut list = self.store.load();
        let mut changed = false;

        for s in list.iter_mut() {
            if !is_due(s, &now, epoch) {
                continue;
            }
            let outcome = self.execute(s);
            let status = match &outcome {
                Ok(_) => "ok".to_string(),
                Err(e) => format!("failed: {e}"),
            };
            if let Err(e) = &outcome {
                logging::warn("scheduler", format!("任务「{}」失败：{e}", s.name));
            } else {
                logging::info(
                    "scheduler",
                    format!("任务「{}」完成：{} · {}", s.name, s.plugin_id, s.action),
                );
            }
            s.last_run = Some(now.stamp());
            s.last_status = Some(status);
            s.last_run_epoch = Some(epoch);
            s.last_run_day = Some(now.day_key());
            changed = true;
        }

        if changed {
            if let Err(e) = self.store.save(&list) {
                logging::error("scheduler", format!("保存任务执行状态失败：{e}"));
            }
        }
    }

    /// 手动跑一次（界面上的「立即执行」）。忽略 `enabled`，但危险动作仍要授权。
    pub fn run_now(&self, id: &str) -> Result<Value> {
        let Some(_guard) = self.try_busy() else {
            return Err(PluginError::Conflict {
                message: "调度器正在执行另一个任务，等它结束再试".into(),
            });
        };
        let now = local_time();
        let epoch = epoch_now();
        let mut list = self.store.load();
        let Some(s) = list.iter_mut().find(|s| s.id == id) else {
            return Err(PluginError::invalid("id", format!("没有 id 为 `{id}` 的定时任务")));
        };
        if !s.allow_danger {
            // 手动执行同样走一遍授权检查：插件可能在建任务之后才标 danger
            let detail = self.host.detail(&s.plugin_id)?;
            if detail
                .manifest
                .actions
                .iter()
                .any(|a| a.name == s.action && a.danger)
            {
                return Err(PluginError::invalid(
                    "allowDanger",
                    "这是危险动作，先勾选「允许无人值守执行」",
                ));
            }
        }

        let outcome = self.execute(s);
        let (status, message) = match &outcome {
            Ok(v) => ("ok".to_string(), summarize(v)),
            Err(e) => ("failed".to_string(), e.clone()),
        };
        s.last_run = Some(now.stamp());
        s.last_status = Some(if status == "ok" {
            "ok".to_string()
        } else {
            format!("failed: {message}")
        });
        s.last_run_epoch = Some(epoch);
        s.last_run_day = Some(now.day_key());
        self.store.save(&list)?;

        match outcome {
            Ok(v) => Ok(json!({ "status": "ok", "message": message, "result": v })),
            Err(e) => Err(PluginError::business("SCHEDULE_RUN_FAILED", e)),
        }
    }

    /// 真正调插件。`args` 为 null 时用插件已保存的配置（与 CLI 口径一致）。
    fn execute(&self, s: &Schedule) -> std::result::Result<Value, String> {
        if !s.allow_danger {
            // 授权在保存时校验过；这里再兜一层，防止有人手改 schedules.json
            match self.host.detail(&s.plugin_id) {
                Ok(d) if d.manifest.actions.iter().any(|a| a.name == s.action && a.danger) => {
                    return Err("危险动作未授权（手改过任务文件？）".into())
                }
                _ => {}
            }
        }

        let args = if s.args.is_null() {
            self.host
                .config(&s.plugin_id)
                .unwrap_or(Value::Null)
        } else {
            s.args.clone()
        };
        let args = if args.is_null() { json!({}) } else { args };

        self.host
            .run_action(&s.plugin_id, &s.action, args)
            .map_err(|e| e.to_string())
    }
}

impl Drop for Scheduler {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// 给界面的任务视图：原始字段 + 危险标记 + 下次时间。
pub fn view(host: &PluginHost, s: &Schedule, now: &LocalTime, epoch: u64) -> Value {
    let danger = host
        .detail(&s.plugin_id)
        .ok()
        .and_then(|d| d.manifest.actions.iter().find(|a| a.name == s.action).map(|a| a.danger))
        .unwrap_or(false);

    json!({
        "schedule": s,
        "triggerText": s.trigger.text(),
        "nextRun": next_run_text(s, now, epoch),
        "danger": danger,
    })
}

fn summarize(v: &Value) -> String {
    if let Some(msg) = v.get("message").and_then(Value::as_str) {
        return msg.to_string();
    }
    let text = v.to_string();
    if text.chars().count() > 160 {
        text.chars().take(160).collect::<String>() + "…"
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ConfigStore;

    fn at(hour: u16, minute: u16) -> LocalTime {
        LocalTime { year: 2026, month: 10, day: 25, hour, minute, second: 0 }
    }

    fn daily(time: &str) -> Schedule {
        Schedule {
            trigger: Trigger::Daily { time: time.into() },
            ..Default::default()
        }
    }

    fn interval(minutes: u32) -> Schedule {
        Schedule {
            trigger: Trigger::Interval { minutes },
            ..Default::default()
        }
    }

    fn store(name: &str) -> ScheduleStore {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(name);
        let _ = std::fs::remove_dir_all(&root);
        ScheduleStore::new(root)
    }

    fn host(name: &str) -> PluginHost {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(name);
        let _ = std::fs::remove_dir_all(&root);
        PluginHost::with_plugins(ConfigStore::new(root), vec![crate::host::tests::mock_task_plugin()])
    }

    #[test]
    fn hhmm_parsing() {
        assert_eq!(parse_hhmm("22:00"), Some((22, 0)));
        assert_eq!(parse_hhmm(" 9:05 "), Some((9, 5)));
        assert_eq!(parse_hhmm("24:00"), None);
        assert_eq!(parse_hhmm("22:60"), None);
        assert_eq!(parse_hhmm("2200"), None);
    }

    /// 每日任务：到点前不跑、到点后跑、同一天只跑一次。
    #[test]
    fn daily_runs_once_after_time() {
        let mut s = daily("22:00");
        assert!(!is_due(&s, &at(21, 59), 0), "还没到点");
        assert!(is_due(&s, &at(22, 0), 0), "到点该跑");

        s.last_run_day = Some("20261025".into());
        assert!(!is_due(&s, &at(22, 30), 0), "当天已经跑过");
        // 第二天同一时刻又能跑
        let tomorrow = LocalTime { year: 2026, month: 10, day: 26, hour: 22, minute: 0, second: 0 };
        assert!(is_due(&s, &tomorrow, 0));
    }

    /// 当晚补启动：22:00 的任务在 23:00 启动时补一次（这是刻意的）。
    #[test]
    fn daily_catches_up_later_same_day() {
        let s = daily("22:00");
        assert!(is_due(&s, &at(23, 30), 0));
    }

    /// 停用的任务永远不跑。
    #[test]
    fn disabled_never_due() {
        let s = Schedule { enabled: false, ..daily("00:00") };
        assert!(!is_due(&s, &at(23, 59), 0));
        assert!(next_run_text(&s, &at(23, 59), 0).is_none());
    }

    #[test]
    fn interval_runs_after_elapsed() {
        let mut s = interval(30);
        assert!(is_due(&s, &at(12, 0), 1_000), "从没跑过 → 立即");

        s.last_run_epoch = Some(1_000);
        assert!(!is_due(&s, &at(12, 0), 1_000 + 29 * 60), "不到 30 分钟");
        assert!(is_due(&s, &at(12, 0), 1_000 + 30 * 60), "满 30 分钟该跑");
    }

    #[test]
    fn next_run_text_is_readable() {
        let s = daily("22:00");
        assert_eq!(next_run_text(&s, &at(9, 0), 0).unwrap(), "今天 22:00");
        // 已过点 → 明天
        assert_eq!(next_run_text(&s, &at(23, 0), 0).unwrap(), "2026-10-26 22:00");

        let s = interval(60);
        assert_eq!(next_run_text(&s, &at(9, 0), 0).unwrap(), "启动后立即");
        let mut s = interval(60);
        s.last_run_epoch = Some(1_000);
        assert_eq!(
            next_run_text(&s, &at(9, 0), 1_000 + 30 * 60).unwrap(),
            "约 30 分钟后"
        );
    }

    /// 月末/年末跨天：12 月 31 日之后是明年 1 月 1 日（每日任务算"明天"时用到）。
    #[test]
    fn next_day_handles_month_and_year_rollover() {
        assert_eq!(next_day(2026, 10, 25), (2026, 10, 26));
        assert_eq!(next_day(2026, 10, 31), (2026, 11, 1));
        assert_eq!(next_day(2026, 12, 31), (2027, 1, 1));
        assert_eq!(next_day(2024, 2, 28), (2024, 2, 29), "闰年");
        assert_eq!(next_day(2026, 2, 28), (2026, 3, 1));
    }

    #[test]
    fn store_roundtrip_and_missing_file() {
        let st = store("sched-roundtrip");
        assert!(st.load().is_empty(), "文件不存在 → 空列表");

        let list = vec![
            Schedule { id: "a".into(), name: "任务A".into(), plugin_id: "window-closer".into(), action: "scan".into(), ..Default::default() },
            Schedule { id: "b".into(), name: "任务B".into(), plugin_id: "mock-task".into(), action: "scan".into(), trigger: Trigger::Interval { minutes: 45 }, ..Default::default() },
        ];
        st.save(&list).unwrap();
        assert_eq!(st.load(), list);
        assert!(!st.path().with_extension("json.tmp").exists(), "临时文件要清掉");
    }

    /// 手改坏的任务文件不该让调度器整体停摆。
    #[test]
    fn corrupt_file_loads_as_empty() {
        let st = store("sched-corrupt");
        std::fs::create_dir_all(st.path().parent().unwrap()).unwrap();
        std::fs::write(st.path(), b"{ not json").unwrap();
        assert!(st.load().is_empty());
    }

    /// 校验：插件/动作必须存在，progress/cancel 不许排期。
    #[test]
    fn validate_checks_plugin_and_action() {
        let h = host("sched-validate-host");
        let s = Schedule { name: "x".into(), plugin_id: "nope".into(), action: "run".into(), ..Default::default() };
        assert_eq!(validate(&h, &s).unwrap_err().exit_code(), 2);

        let s = Schedule { name: "x".into(), plugin_id: "mock-task".into(), action: "nope".into(), ..Default::default() };
        assert_eq!(validate(&h, &s).unwrap_err().exit_code(), 2);

        for bad in ["progress", "cancel"] {
            let s = Schedule { name: "x".into(), plugin_id: "mock-task".into(), action: bad.into(), ..Default::default() };
            let err = validate(&h, &s).unwrap_err();
            assert!(err.to_payload().message.contains("不能做成定时任务"), "{err}");
        }
    }

    /// 危险动作必须显式授权，否则保存被拒（不能靠"建个任务"绕过确认闸）。
    #[test]
    fn validate_requires_danger_authorization() {
        let h = host("sched-validate-danger");
        let mut s = Schedule {
            name: "每天执行".into(),
            plugin_id: "mock-task".into(),
            action: "run".into(),
            ..Default::default()
        };
        let err = validate(&h, &s).unwrap_err();
        assert_eq!(err.to_payload().field.as_deref(), Some("allowDanger"), "{err}");

        s.allow_danger = true;
        validate(&h, &s).unwrap();
    }

    #[test]
    fn validate_rejects_bad_trigger() {
        let h = host("sched-validate-trigger");
        let base = Schedule {
            name: "x".into(),
            plugin_id: "mock-task".into(),
            action: "scan".into(),
            ..Default::default()
        };

        let mut s = base.clone();
        s.trigger = Trigger::Daily { time: "25:00".into() };
        assert_eq!(validate(&h, &s).unwrap_err().to_payload().field.as_deref(), Some("trigger"));

        let mut s = base.clone();
        s.trigger = Trigger::Interval { minutes: 0 };
        assert!(validate(&h, &s).is_err());

        let mut s = base;
        s.trigger = Trigger::Interval { minutes: 10081 };
        assert!(validate(&h, &s).is_err(), "超过一周要拒绝");
    }

    /// 视图：带危险标记与下次时间，前端直接渲染。
    #[test]
    fn view_marks_danger_and_next_run() {
        let h = host("sched-view");
        let s = Schedule {
            name: "危险任务".into(),
            plugin_id: "mock-task".into(),
            action: "run".into(),
            allow_danger: true,
            ..Default::default()
        };
        let v = view(&h, &s, &at(9, 0), 0);
        assert_eq!(v["danger"], true);
        assert_eq!(v["triggerText"], "每天 22:00");
        assert_eq!(v["nextRun"], "今天 22:00");
    }

    /// 闸是互斥的：tick 在跑时「立即执行」应该被拒，反之亦然。
    /// 释放（guard drop）之后要能重新拿到——否则一次 panic 就把调度器永久卡死。
    #[test]
    fn busy_gate_is_exclusive_and_releases() {
        let s = Scheduler::new(Arc::new(host("sched-busy")), store("sched-busy-store"));

        let first = s.try_busy();
        assert!(first.is_some());
        assert!(s.try_busy().is_none(), "第二次必须拿不到");

        drop(first);
        assert!(s.try_busy().is_some(), "释放后应能重新拿到");
    }
}
