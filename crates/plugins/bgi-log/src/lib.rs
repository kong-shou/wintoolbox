//! BGI 日志日报：统计「失败时间占比」、云游戏崩溃窗口、重灾配置组、同日重复失败路线。
//!
//! # 与旧 Python 版的关系
//!
//! 解析模型、告警关键词、云游戏窗口判定、失败占比口径全部照搬（见 `parse.rs` 顶部注释），
//! 这样结果能**和历史基线（17 天均值 10.80%）直接对比**。
//!
//! # 唯一故意改掉的地方：清理
//!
//! 旧脚本的日常运行会先 `auto_cleanup`，**默认删除 >20MB 的日志**——这是危险默认值。
//! 这里只有只读的 `checkLogs`（列出将跳过/可清理的文件），**没有任何删除动作**。

mod parse;

use parse::{detect_cloud_windows, fmtdur, hhmmss, in_window, Task};
use plugin_api::{
    Action, Category, Concurrency, LogLevel, Manifest, Plugin, PluginCtx, PluginError, PluginEvent,
    PluginState, Preview, Result,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

pub fn plugin() -> Box<dyn Plugin> {
    Box::new(BgiLog::default())
}

static MANIFEST: Manifest = Manifest {
    id: "bgi-log",
    name: "BGI 日志日报",
    version: env!("CARGO_PKG_VERSION"),
    category: Category::Report,
    icon: "bgi-log.svg",
    concurrency: Concurrency::Exclusive,
    autostart: false,
    daemon: false,
    actions: &[
        Action {
            name: "report",
            label: "生成日报",
            danger: false,
            requires_host: false,
        },
        Action {
            name: "checkLogs",
            label: "日志体检",
            danger: false,
            requires_host: false,
        },
    ],
    config_schema: include_str!("../schema.json"),
};

const DEFAULT_LOG_DIR: &str = r"D:\Program Files\BetterGI\log";
const DEFAULT_MAX_PROCESS_MB: f64 = 10.0;
const DEFAULT_DELETE_OVER_MB: f64 = 20.0;

/// 17 天基线（2026-09-16~10-06），判定口径要用到。
const BASELINE_MEAN: f64 = 10.8;
const BASELINE_MAX: f64 = 21.56;
const BASELINE_LOCAL_HIGH: f64 = 7.0;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Params {
    log_dir: String,
    /// 空 = 昨天；`latest` = 最新一天；`YYYYMMDD` = 指定日期
    date: String,
    /// 单个日志超过这个大小就不解析（旧策略：>10MB 跳过）
    max_process_mb: f64,
    /// 日志体检里"可清理"的阈值（>20MB）——只用于列出，不删除
    delete_over_mb: f64,
    write_report: bool,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            log_dir: DEFAULT_LOG_DIR.into(),
            date: String::new(),
            max_process_mb: DEFAULT_MAX_PROCESS_MB,
            delete_over_mb: DEFAULT_DELETE_OVER_MB,
            write_report: true,
        }
    }
}

#[derive(Default)]
struct BgiLog {
    ctx: Mutex<Option<PluginCtx>>,
}

impl BgiLog {
    fn ctx(&self) -> Result<PluginCtx> {
        self.ctx
            .lock()
            .expect("ctx 锁中毒")
            .clone()
            .ok_or_else(|| PluginError::internal("宿主未注入数据目录（插件初始化失败）"))
    }

    fn report(&self, p: &Params) -> Result<Value> {
        let ctx = self.ctx()?;
        let dir = checked_dir(&p.log_dir)?;
        let date = resolve_date(&p.date, dir)?;

        let path = dir.join(format!("better-genshin-impact{date}.log"));
        if !path.exists() {
            return Ok(json!({
                "status": "no_log",
                "message": format!("没有 {date} 的日志文件"),
                "date": date,
            }));
        }

        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let size_mb = size as f64 / 1048576.0;
        if size_mb > p.max_process_mb {
            return Ok(json!({
                "status": "skipped_too_big",
                "date": date,
                "fileSizeMB": round1(size_mb),
                "maxProcessMB": p.max_process_mb,
                "message": format!(
                    "日志 {size_mb:.1} MB 超过解析上限 {:.0} MB，已跳过（旧策略同样是跳过）",
                    p.max_process_mb
                ),
            }));
        }

        let text = std::fs::read_to_string(&path).map_err(|e| PluginError::Io {
            message: format!("读取日志失败 {}: {e}", path.display()),
        })?;

        let day = parse::parse_day(&text);
        let summary = summarize(&date, &path, size_mb, &day);

        let mut report_path = String::new();
        if p.write_report {
            let reports = ctx.data_dir.join("reports");
            std::fs::create_dir_all(&reports).map_err(|e| PluginError::Io {
                message: format!("创建报告目录失败: {e}"),
            })?;
            let target = reports.join(format!("log_{date}.md"));
            std::fs::write(&target, render_markdown(&summary)).map_err(|e| PluginError::Io {
                message: format!("写报告失败: {e}"),
            })?;
            report_path = target.display().to_string();
        }

        ctx.sink.emit(PluginEvent::Log {
            level: LogLevel::Info,
            message: format!(
                "{date} 日报：失败占比 {:.2}%（{}，{} 个任务）",
                summary.ratio, summary.verdict, summary.task_count
            ),
        });

        let mut out = summary.to_json();
        out["status"] = json!("ok");
        out["report"] = json!(report_path);
        Ok(out)
    }

    fn check_logs(&self, p: &Params) -> Result<Value> {
        let dir = checked_dir(&p.log_dir)?;
        let mut files: Vec<(String, f64)> = Vec::new();
        for entry in std::fs::read_dir(dir).map_err(|e| PluginError::Io {
            message: format!("读取日志目录失败: {e}"),
        })? {
            let Ok(entry) = entry else { continue };
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !is_log_name(name) {
                continue;
            }
            let mb = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) as f64 / 1048576.0;
            files.push((name.to_string(), mb));
        }
        files.sort_by(|a, b| a.0.cmp(&b.0));

        let skipped: Vec<Value> = files
            .iter()
            .filter(|(_, mb)| *mb > p.max_process_mb)
            .map(|(n, mb)| json!({ "name": n, "sizeMB": round1(*mb) }))
            .collect();
        let cleanable: Vec<Value> = files
            .iter()
            .filter(|(_, mb)| *mb > p.delete_over_mb)
            .map(|(n, mb)| json!({ "name": n, "sizeMB": round1(*mb) }))
            .collect();
        let total_mb: f64 = files.iter().map(|(_, mb)| mb).sum();

        // 只列清单，绝不删除：旧脚本的 auto_cleanup 默认删 >20MB，这里刻意不做
        Ok(json!({
            "status": "ok",
            "count": files.len(),
            "totalMB": round1(total_mb),
            "maxProcessMB": p.max_process_mb,
            "deleteOverMB": p.delete_over_mb,
            "skippedBySize": skipped,
            "cleanupCandidates": cleanable,
            "note": "本插件不删除任何日志文件；cleanupCandidates 只是清单，清理请手动做",
        }))
    }
}

/// 报告与 JSON 用的是同一份数据。
struct Summary {
    date: String,
    file: String,
    file_size_mb: f64,
    task_count: usize,
    unclosed_count: usize,
    container_count: usize,
    total_dur: f64,
    bad_count: usize,
    bad_dur: f64,
    ratio: f64,
    stuck_task_count: usize,
    stuck_msgs: u32,
    local_ratio: f64,
    windows: Vec<parse::CloudWindow>,
    /// 告警名 → (任务数, 次数, 累计时长)
    alerts: BTreeMap<String, (usize, u32, f64)>,
    /// (组名, 总时长, 失败数, 失败时长)
    groups: Vec<(String, f64, usize, f64)>,
    unclosed: Vec<(String, f64, String)>,
    /// (任务名, 次数, 首次时间, 最大连续, 告警集合)
    repeats: Vec<(String, usize, String, usize, Vec<String>)>,
    verdict: String,
}

impl Summary {
    fn to_json(&self) -> Value {
        let alerts: BTreeMap<&String, Value> = self
            .alerts
            .iter()
            .map(|(k, (tasks, occ, dur))| {
                (
                    k,
                    json!({ "tasks": tasks, "occurrences": occ, "dur": round1(*dur) }),
                )
            })
            .collect();
        let groups: Vec<Value> = self
            .groups
            .iter()
            .map(|(name, total, bad, badd)| {
                json!({
                    "name": name,
                    "total": round1(*total),
                    "badCount": bad,
                    "badDur": round1(*badd),
                    "ratio": if *total > 0.0 { round2(badd / total * 100.0) } else { 0.0 },
                })
            })
            .collect();
        let windows: Vec<Value> = self
            .windows
            .iter()
            .map(|w| {
                json!({
                    "start": hhmmss(w.start),
                    "end": hhmmss(w.end),
                    "count": w.count,
                    "dur": round1(w.dur),
                })
            })
            .collect();
        let unclosed: Vec<Value> = self
            .unclosed
            .iter()
            .map(|(name, t0, grp)| json!({ "name": name, "time": hhmmss(*t0), "grp": grp }))
            .collect();
        let repeats: Vec<Value> = self
            .repeats
            .iter()
            .map(|(name, count, first, max_run, alerts)| {
                json!({
                    "name": name, "count": count, "firstTime": first,
                    "maxConsecutive": max_run, "alerts": alerts,
                })
            })
            .collect();

        json!({
            "date": self.date,
            "file": self.file,
            "fileSizeMB": round1(self.file_size_mb),
            "taskCount": self.task_count,
            "unclosedCount": self.unclosed_count,
            "containerCount": self.container_count,
            "totalDurSec": round1(self.total_dur),
            "badCount": self.bad_count,
            "badDurSec": round1(self.bad_dur),
            "ratio": round2(self.ratio),
            "localRatio": round2(self.local_ratio),
            "stuckTaskCount": self.stuck_task_count,
            "stuckMsgs": self.stuck_msgs,
            "windows": windows,
            "alerts": alerts,
            "groups": groups,
            "unclosed": unclosed,
            "sameDayRepeats": repeats,
            "verdict": self.verdict,
        })
    }
}

fn summarize(date: &str, path: &Path, size_mb: f64, day: &parse::ParsedDay) -> Summary {
    let base = &day.base;
    let total_dur: f64 = base.iter().map(|t| t.dur.unwrap_or(0.0)).sum();
    let bad: Vec<&Task> = base.iter().filter(|t| t.has_alerts()).collect();
    let bad_dur: f64 = bad.iter().map(|t| t.dur.unwrap_or(0.0)).sum();
    let ratio = if total_dur > 0.0 {
        bad_dur / total_dur * 100.0
    } else {
        0.0
    };

    let windows = detect_cloud_windows(base);
    let local: Vec<&Task> = base.iter().filter(|t| !in_window(t, &windows)).collect();
    let local_tot: f64 = local.iter().map(|t| t.dur.unwrap_or(0.0)).sum();
    let local_bad: f64 = local
        .iter()
        .filter(|t| t.has_alerts())
        .map(|t| t.dur.unwrap_or(0.0))
        .sum();
    let local_ratio = if local_tot > 0.0 {
        local_bad / local_tot * 100.0
    } else {
        0.0
    };

    let mut alerts: BTreeMap<String, (usize, u32, f64)> = BTreeMap::new();
    for t in &bad {
        for (name, cnt) in &t.alerts {
            let e = alerts.entry(name.clone()).or_insert((0, 0, 0.0));
            e.0 += 1;
            e.1 += cnt;
            e.2 += t.dur.unwrap_or(0.0);
        }
    }
    let mut alert_list: Vec<(String, (usize, u32, f64))> = alerts.into_iter().collect();
    alert_list.sort_by(|a, b| {
        b.1 .2
            .partial_cmp(&a.1 .2)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(b.1 .0.cmp(&a.1 .0))
    });
    let alerts: BTreeMap<String, (usize, u32, f64)> = alert_list.into_iter().collect();

    // 与旧脚本口径一致：卡死任务 = 出现过「次卡死」提示的任务（不是带 STUCK_ALERT 的）
    let stuck_task_count = bad.iter().filter(|t| t.stuck > 0).count();
    let stuck_msgs: u32 = bad.iter().map(|t| t.stuck).sum();

    let mut grp_tot: BTreeMap<String, f64> = BTreeMap::new();
    let mut grp_bad: BTreeMap<String, (usize, f64)> = BTreeMap::new();
    for t in base {
        *grp_tot.entry(t.grp.clone()).or_insert(0.0) += t.dur.unwrap_or(0.0);
    }
    for t in &bad {
        let e = grp_bad.entry(t.grp.clone()).or_insert((0, 0.0));
        e.0 += 1;
        e.1 += t.dur.unwrap_or(0.0);
    }
    let mut groups: Vec<(String, f64, usize, f64)> = grp_tot
        .iter()
        .map(|(name, total)| {
            let (bad_n, badd) = grp_bad.get(name).copied().unwrap_or((0, 0.0));
            (name.clone(), *total, bad_n, badd)
        })
        .collect();
    groups.sort_by(|a, b| b.3.partial_cmp(&a.3).unwrap_or(std::cmp::Ordering::Equal));

    let unclosed: Vec<(String, f64, String)> = day
        .unclosed
        .iter()
        .map(|t| (t.name.clone(), t.t0, t.grp.clone()))
        .collect();

    // 同日重复失败：排掉云游戏窗口内的，次数 ≥2 才记
    let mut by_name: BTreeMap<&str, Vec<&Task>> = BTreeMap::new();
    for t in base {
        by_name.entry(t.name.as_str()).or_default().push(t);
    }
    let mut repeats: Vec<(String, usize, String, usize, Vec<String>)> = Vec::new();
    for (name, seq) in by_name {
        let outside: Vec<&&Task> = seq
            .iter()
            .filter(|t| t.has_alerts() && !in_window(t, &windows))
            .collect();
        if outside.len() < 2 {
            continue;
        }
        let mut max_run = 0usize;
        let mut cur = 0usize;
        for t in &seq {
            if t.has_alerts() && !in_window(t, &windows) {
                cur += 1;
                max_run = max_run.max(cur);
            } else {
                cur = 0;
            }
        }
        let mut names: Vec<String> = Vec::new();
        for t in &outside {
            for a in t.alerts.keys() {
                if !names.contains(a) {
                    names.push(a.clone());
                }
            }
        }
        let first = hhmmss(outside[0].t0);
        repeats.push((name.to_string(), outside.len(), first, max_run, names));
    }
    repeats.sort_by(|a, b| b.3.cmp(&a.3).then(b.1.cmp(&a.1)));

    let verdict = verdict(ratio, !windows.is_empty());
    let file = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();

    Summary {
        date: date.to_string(),
        file,
        file_size_mb: size_mb,
        task_count: base.len(),
        unclosed_count: day.unclosed.len(),
        container_count: day.container_count,
        total_dur,
        bad_count: bad.len(),
        bad_dur,
        ratio,
        stuck_task_count,
        stuck_msgs,
        local_ratio,
        windows,
        alerts,
        groups,
        unclosed,
        repeats,
        verdict,
    }
}

fn verdict(ratio: f64, has_window: bool) -> String {
    if has_window {
        let level = if ratio > BASELINE_MAX {
            "异常"
        } else if ratio > BASELINE_LOCAL_HIGH {
            "偏高"
        } else {
            "正常"
        };
        return format!("{level}（云游戏窗口主导）");
    }
    if ratio <= BASELINE_LOCAL_HIGH {
        "正常".into()
    } else if ratio <= BASELINE_MEAN {
        "略偏高".into()
    } else if ratio <= BASELINE_MAX {
        "偏高".into()
    } else {
        "异常".into()
    }
}

fn render_markdown(s: &Summary) -> String {
    let mut out: Vec<String> = Vec::new();
    out.push(format!("# BetterGI 日志日报  {}", s.date));
    out.push(String::new());
    out.push(format!(
        "- 结论：**{}**（失败时间占比 {:.2}%）",
        s.verdict, s.ratio
    ));
    out.push(String::new());

    out.push("## 当天数据".into());
    out.push(String::new());
    out.push("| 指标 | 值 |".into());
    out.push("|---|---:|".into());
    out.push(format!("| 任务数（去容器） | {} |", s.task_count));
    out.push(format!("| 失败任务数 | {} |", s.bad_count));
    out.push(format!(
        "| 总时长 / 失败时长 | {} / {} |",
        fmtdur(s.total_dur),
        fmtdur(s.bad_dur)
    ));
    out.push(format!("| 失败时间占比 | {:.2}% |", s.ratio));
    out.push(format!(
        "| 本地口径占比（剔除云游戏窗口） | {:.2}% |",
        s.local_ratio
    ));
    out.push(format!("| 未闭合任务 | {} |", s.unclosed_count));
    out.push(format!(
        "| 卡死任务 / 卡死提示 | {} / {} |",
        s.stuck_task_count, s.stuck_msgs
    ));
    out.push(format!("| 日志大小 | {:.1} MB |", s.file_size_mb));
    out.push(String::new());

    if !s.alerts.is_empty() {
        out.push("## 重点告警".into());
        out.push(String::new());
        out.push("| 告警 | 任务数 | 次数 | 累计时长 |".into());
        out.push("|---|---:|---:|---:|".into());
        for (name, (tasks, occ, dur)) in s.alerts.iter().take(8) {
            out.push(format!("| {name} | {tasks} | {occ} | {} |", fmtdur(*dur)));
        }
        out.push(String::new());
    }

    if !s.windows.is_empty() {
        out.push("## 云游戏崩溃窗口".into());
        out.push(String::new());
        for w in &s.windows {
            out.push(format!(
                "- {} ~ {}（{} 条任务，{}）——窗口内失败归因云游戏，不算坏路线",
                hhmmss(w.start),
                hhmmss(w.end),
                w.count,
                fmtdur(w.dur)
            ));
        }
        out.push(String::new());
    }

    if !s.groups.is_empty() {
        out.push("## 重灾配置组".into());
        out.push(String::new());
        out.push("| 配置组 | 任务时长 | 失败数 | 失败时长 | 占比 |".into());
        out.push("|---|---:|---:|---:|---:|".into());
        for (name, total, bad_n, badd) in s.groups.iter().take(3) {
            let ratio = if *total > 0.0 {
                badd / total * 100.0
            } else {
                0.0
            };
            out.push(format!(
                "| {name} | {} | {bad_n} | {} | {ratio:.2}% |",
                fmtdur(*total),
                fmtdur(*badd)
            ));
        }
        out.push(String::new());
    }

    if !s.unclosed.is_empty() {
        out.push("## 未闭合任务".into());
        out.push(String::new());
        for (name, t0, grp) in s.unclosed.iter().take(8) {
            out.push(format!("- {} {name}（{grp}）", hhmmss(*t0)));
        }
        out.push(String::new());
    }

    if !s.repeats.is_empty() {
        out.push("## 同日重复失败".into());
        out.push(String::new());
        for (name, count, first, max_run, alerts) in s.repeats.iter().take(6) {
            out.push(format!(
                "- {name}：{count} 次（首次 {first}，最多连续 {max_run}），告警：{}",
                alerts.join("、")
            ));
        }
        out.push(String::new());
    }

    out.push("## 基线对比".into());
    out.push(String::new());
    out.push(format!(
        "- 17 天基线（2026-09-16~10-06）：均值 {:.2}%，区间 4.21%~{:.2}%；本地（无云游戏窗口）约 3%~7.00%",
        BASELINE_MEAN, BASELINE_MAX
    ));
    out.push("- 本插件不删除任何日志；旧脚本「>20MB 自动删除」的默认行为没有移植。".into());
    out.join("\n")
}

// ─────────────────────── 日期与路径 ───────────────────────

fn checked_dir(raw: &str) -> Result<&Path> {
    let dir = Path::new(raw.trim());
    if !dir.is_dir() {
        return Err(PluginError::env_missing(
            format!("BetterGI 日志目录不存在：{}", dir.display()),
            "在插件配置里填 BetterGI 的 log 目录",
        ));
    }
    Ok(dir)
}

fn is_log_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("better-genshin-impact") else {
        return false;
    };
    let Some(stem) = rest.strip_suffix(".log") else {
        return false;
    };
    stem.len() == 8 && stem.chars().all(|c| c.is_ascii_digit())
}

/// 解析 `date` 参数：空 = 昨天，`latest` = 最新日志，`YYYYMMDD` = 指定日。
fn resolve_date(raw: &str, dir: &Path) -> Result<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(yesterday_stamp());
    }
    if raw.eq_ignore_ascii_case("latest") {
        let mut latest: Option<String> = None;
        for entry in std::fs::read_dir(dir).map_err(|e| PluginError::Io {
            message: format!("读取日志目录失败: {e}"),
        })? {
            let Ok(entry) = entry else { continue };
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if !is_log_name(&name) {
                continue;
            }
            let stamp = name
                .trim_start_matches("better-genshin-impact")
                .trim_end_matches(".log")
                .to_string();
            if latest.as_ref().is_none_or(|l| stamp > *l) {
                latest = Some(stamp);
            }
        }
        return latest.ok_or_else(|| PluginError::invalid("date", "目录里没有任何日志文件"));
    }
    if raw.len() == 8 && raw.chars().all(|c| c.is_ascii_digit()) {
        return Ok(raw.to_string());
    }
    Err(PluginError::invalid(
        "date",
        "日期格式应为 YYYYMMDD，或留空（昨天）/ latest（最新日志）",
    ))
}

/// 本地时间的昨天，`YYYYMMDD`。用 days-from-civil 换算，不引日期库。
fn yesterday_stamp() -> String {
    let (y, m, d) = local_ymd();
    let days = days_from_civil(y, m, d) - 1;
    let (y2, m2, d2) = civil_from_days(days);
    format!("{y2:04}{m2:02}{d2:02}")
}

fn local_ymd() -> (i32, u32, u32) {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;

    let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut st) };
    if st.wYear == 0 {
        return (1970, 1, 1);
    }
    (st.wYear as i32, st.wMonth as u32, st.wDay as u32)
}

/// 公历 → 距 1970-01-01 的天数（Howard Hinnant 算法）。
fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = (if m <= 2 { y - 1 } else { y }) as i64;
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as i32, m as u32, d as u32)
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

impl Plugin for BgiLog {
    fn manifest(&self) -> &Manifest {
        &MANIFEST
    }

    fn state(&self) -> PluginState {
        PluginState::Stopped
    }

    fn init(&self, ctx: PluginCtx) -> Result<()> {
        *self.ctx.lock().expect("ctx 锁中毒") = Some(ctx);
        Ok(())
    }

    fn start(&self, ctx: PluginCtx) -> Result<()> {
        self.init(ctx)
    }

    fn stop(&self) -> Result<()> {
        Ok(())
    }

    fn action(&self, name: &str, args: Value) -> Result<Value> {
        let p: Params = serde_json::from_value(args)
            .map_err(|e| PluginError::invalid("args", e.to_string()))?;
        match name {
            "report" => self.report(&p),
            "checkLogs" => self.check_logs(&p),
            other => Err(PluginError::invalid("action", format!("未知动作 `{other}`"))),
        }
    }

    fn preview(&self, name: &str, _args: Value) -> Result<Preview> {
        let summary = match name {
            "report" => "只读日志并写一份 Markdown 日报；不删除、不修改任何日志文件",
            "checkLogs" => "只读：列出超过解析上限的日志与可清理候选，不做任何删除",
            _ => "只读动作",
        };
        Ok(Preview {
            summary: summary.into(),
            items: Vec::new(),
            total_bytes: 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_has_only_readonly_actions() {
        assert_eq!(MANIFEST.id, "bgi-log");
        assert_eq!(MANIFEST.category, Category::Report);
        let names: Vec<&str> = MANIFEST.actions.iter().map(|a| a.name).collect();
        assert_eq!(names, vec!["report", "checkLogs"]);
        // 刻意没有任何删除类（danger）动作
        assert!(MANIFEST.actions.iter().all(|a| !a.danger));
    }

    #[test]
    fn schema_defaults_match_old_script() {
        let parsed: Value = serde_json::from_str(MANIFEST.config_schema).unwrap();
        assert_eq!(parsed["properties"]["maxProcessMB"]["default"], 10.0);
        assert_eq!(parsed["properties"]["deleteOverMB"]["default"], 20.0);
        assert_eq!(parsed["properties"]["date"]["default"], "");
    }

    #[test]
    fn verdict_thresholds() {
        assert_eq!(verdict(3.0, false), "正常");
        assert_eq!(verdict(7.0, false), "正常");
        assert_eq!(verdict(9.0, false), "略偏高");
        assert_eq!(verdict(15.0, false), "偏高");
        assert_eq!(verdict(30.0, false), "异常");
        assert!(verdict(9.0, true).contains("云游戏窗口主导"));
        assert!(verdict(30.0, true).starts_with("异常"));
    }

    #[test]
    fn civil_date_math_roundtrip() {
        let d = days_from_civil(2026, 10, 25) - 1;
        assert_eq!(civil_from_days(d), (2026, 10, 24));
        assert_eq!(civil_from_days(days_from_civil(2026, 3, 1) - 1), (2026, 2, 28));
        assert_eq!(civil_from_days(days_from_civil(2027, 1, 1) - 1), (2026, 12, 31));
        // 闰年
        assert_eq!(civil_from_days(days_from_civil(2028, 3, 1) - 1), (2028, 2, 29));
    }

    #[test]
    fn log_name_filter() {
        assert!(is_log_name("better-genshin-impact20261024.log"));
        assert!(!is_log_name("better-genshin-impact.log"));
        assert!(!is_log_name("better-genshin-impact20261.log"));
        assert!(!is_log_name("other20261024.log"));
    }

    #[test]
    fn date_argument_validation() {
        let dir = std::env::temp_dir();
        assert_eq!(resolve_date("20261024", &dir).unwrap(), "20261024");
        assert!(resolve_date("2026-10-24", &dir).is_err());
        assert!(resolve_date("abc", &dir).is_err());
    }

    #[test]
    fn markdown_has_core_sections() {
        let summary = Summary {
            date: "20261024".into(),
            file: "better-genshin-impact20261024.log".into(),
            file_size_mb: 3.7,
            task_count: 40,
            unclosed_count: 1,
            container_count: 2,
            total_dur: 3600.0,
            bad_count: 4,
            bad_dur: 360.0,
            ratio: 10.0,
            stuck_task_count: 1,
            stuck_msgs: 2,
            local_ratio: 10.0,
            windows: Vec::new(),
            alerts: BTreeMap::new(),
            groups: vec![("日常".into(), 3600.0, 4, 360.0)],
            unclosed: vec![("没跑完".into(), 100.0, "日常".into())],
            repeats: Vec::new(),
            verdict: "略偏高".into(),
        };
        let md = render_markdown(&summary);
        assert!(md.contains("# BetterGI 日志日报  20261024"));
        assert!(md.contains("失败时间占比 10.00%"));
        assert!(md.contains("## 当天数据"));
        assert!(md.contains("## 重灾配置组"));
        assert!(md.contains("## 未闭合任务"));
        assert!(md.contains("## 基线对比"));
        assert!(md.contains("本插件不删除任何日志"));
    }
}
