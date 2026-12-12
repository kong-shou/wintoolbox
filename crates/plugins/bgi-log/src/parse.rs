//! BetterGI 日志解析：从一条条日志记录里还原「任务」与「告警」。
//!
//! # 解析模型（与旧 Python 版一致，便于和历史基线对比）
//!
//! - **记录**：以 `[HH:MM:SS.mmm] [LVL]` 开头的行开始，后续行属于同一条记录，
//!   直到下一条 header。正文里的关键词告警归到**最内层活动任务**。
//! - **任务栈**：`→ 开始执行…` 压栈，`→ 脚本执行结束: "名字"` 按名字从栈顶往下找并弹出。
//!   没等到结束的就是「未闭合」。
//! - **容器剔除**：同组内被其它已闭合任务的时间区间完全包含的，是父任务（容器），
//!   不计入分母，否则一次嵌套会让"失败占比"看起来变好。
//! - **云游戏窗口**：含「打开地图失败」的任务按开始时间排序，相邻间隔 >300s 断开，
//!   连续 ≥5 条算一段——那是云游戏掉线，不是坏路线。

use regex::Regex;
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// 红色告警：关键词 → 告警名。**顺序与旧工具一致**，历史基线才可比。
pub const ABNORMAL: &[(&str, &[&str])] = &[
    ("脚本未正常走完", &["此追踪脚本未正常走完！"]),
    (
        "打开地图失败",
        &[
            "打开大地图失败，重试 3 次",
            "打开大地图失败，请检查按键绑定中「打开地图」按键设置是否和原神游戏中一致！",
        ],
    ),
    (
        "传送失败，跳过路径",
        &[
            r#"执行地图追踪时候发生错误: "传送失败""#,
            r#"执行脚本时发生异常: "传送失败""#,
            r#"执行脚本时发生异常: "单次传送超过"#,
            r#"执行地图追踪时候发生错误: "单次传送超过"#,
        ],
    ),
    (
        "传送点不存在或未激活",
        &[
            "选项列表不存在传送点",
            "传送点未激活或不存在  重试",
            "点击传送点后未出现交互面板，可能是传送点未激活",
        ],
    ),
    ("传送等待超时", &["传送等待超时，换台电脑吧"]),
    ("识别大地图位置失败", &["识别大地图位置失败"]),
    ("队伍角色识别失败", &["队伍角色识别失败"]),
    (
        "切换队伍失败",
        &["切换队伍失败，无法执行此路径！请检查配置组中的地图追踪配置！"],
    ),
    ("自动重启bgi", &["调度器任务出现未预期的异常，自动重启bgi"]),
    (
        "任务启动失败",
        &["任务启动失败：当前存在正在运行中的独立任务，请不要重复执行任务！"],
    ),
    ("战斗时游泳，回七天神像", &["战斗过程检测到游泳，前往七天神像重试"]),
    (
        "游戏窗口分辨率错误",
        &["游戏窗口分辨率小于 1920x1080 ！无法使用地图追踪功能！"],
    ),
    ("进入钓鱼模式失败", &["进入钓鱼模式失败"]),
    ("路径点执行超时", &["执行超时，放弃此次追踪"]),
    ("用户终止运行", &["用户取消，终止运行", "取消自动任务"]),
    ("游戏窗口大小发生变化", &["游戏窗口大小发生变化"]),
    (
        "路径识别失败，放弃部份路径",
        &["，重试多次后仍然失败，放弃此路径点！"],
    ),
];

pub const RETRY_LINE: &str = "记录恢复点位，地图追踪将到达上次点位之前将跳过走路之外的操作";
pub const STUCK_ALERT: &str = "路线多次卡死，放弃此路线！";
pub const STUCK_THRESHOLD: u32 = 2;
pub const WINDOW_HINT: &str = "打开地图失败";

#[derive(Debug, Clone)]
pub struct Task {
    pub name: String,
    pub t0: f64,
    pub t1: Option<f64>,
    pub dur: Option<f64>,
    pub gid: String,
    pub grp: String,
    pub alerts: BTreeMap<String, u32>,
    pub retry: u32,
    pub stuck: u32,
}

impl Task {
    pub fn has_alerts(&self) -> bool {
        !self.alerts.is_empty()
    }
}

/// 关键词 → 告警名。按长度倒序构造交替正则，保证长关键词优先（与旧脚本相同）。
fn keyword_re() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    CELL.get_or_init(|| {
        let mut kws: Vec<&str> = ABNORMAL.iter().flat_map(|(_, k)| k.iter().copied()).collect();
        kws.sort_by_key(|k| std::cmp::Reverse(k.chars().count()));
        let pattern = kws
            .iter()
            .map(|k| regex::escape(k))
            .collect::<Vec<_>>()
            .join("|");
        Regex::new(&pattern).expect("告警关键词正则构造失败")
    })
}

fn keyword_to_alert(kw: &str) -> Option<&'static str> {
    ABNORMAL
        .iter()
        .find(|(_, kws)| kws.iter().any(|k| *k == kw))
        .map(|(name, _)| *name)
}

fn re_head() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    CELL.get_or_init(|| {
        Regex::new(r"^\[(\d\d):(\d\d):(\d\d)\.(\d+)\] \[(INF|DBG|WRN|ERR|FTL)\]")
            .expect("head 正则写错")
    })
}

fn re_start() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    CELL.get_or_init(|| {
        Regex::new(
            r#"→ 开始执行(?:地图|路径)追踪任务: "(.+?)"|assets/(.+?\.json)|→ 开始执行JS脚本: "(.+?)"|→ 开始执行键鼠脚本: "(.+?)""#,
        )
        .expect("start 正则写错")
    })
}

fn re_end() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    CELL.get_or_init(|| {
        Regex::new(r#"→ 脚本执行结束: "(.+?)""#).expect("end 正则写错")
    })
}

fn re_group() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    CELL.get_or_init(|| {
        Regex::new(r#"配置组 "(.*?)" 加载完成"#).expect("group 正则写错")
    })
}

fn re_group_end() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    CELL.get_or_init(|| {
        Regex::new(r#"配置组 "(.*?)" 执行结束"#).expect("group_end 正则写错")
    })
}

fn hms(h: &str, m: &str, s: &str, ms: &str) -> f64 {
    let h: f64 = h.parse().unwrap_or(0.0);
    let m: f64 = m.parse().unwrap_or(0.0);
    let s: f64 = s.parse().unwrap_or(0.0);
    let frac = format!("0.{ms}");
    let frac: f64 = frac.parse().unwrap_or(0.0);
    h * 3600.0 + m * 60.0 + s + frac
}

/// 一天日志的解析结果。
pub struct ParsedDay {
    /// 剔除容器后的已闭合任务（分母口径）
    pub base: Vec<Task>,
    /// 未闭合任务
    pub unclosed: Vec<Task>,
    pub container_count: usize,
}

/// 单遍解析一个日志文件。
pub fn parse_day(text: &str) -> ParsedDay {
    let mut tasks: Vec<Task> = Vec::new();
    let mut active: Vec<usize> = Vec::new(); // tasks 的下标栈
    let mut gstack: Vec<(String, String)> = Vec::new(); // (gid, 组名)
    let mut groups: BTreeMap<String, String> = BTreeMap::new();
    let mut gid_seq: u32 = 0;
    let mut solo_seq: u32 = 0;

    // 逐记录：先把文本切成 (秒, 正文行)
    let mut cur: Option<(f64, Vec<&str>)> = None;
    let mut records: Vec<(f64, Vec<&str>)> = Vec::new();
    for raw in text.lines() {
        let line = raw.strip_prefix('\u{feff}').unwrap_or(raw);
        if let Some(c) = re_head().captures(line) {
            if let Some(rec) = cur.take() {
                records.push(rec);
            }
            let sec = hms(
                c.get(1).map(|m| m.as_str()).unwrap_or("0"),
                c.get(2).map(|m| m.as_str()).unwrap_or("0"),
                c.get(3).map(|m| m.as_str()).unwrap_or("0"),
                c.get(4).map(|m| m.as_str()).unwrap_or("0"),
            );
            cur = Some((sec, Vec::new()));
        } else if let Some((_, body)) = cur.as_mut() {
            let s = line.trim();
            if !s.is_empty() {
                body.push(s);
            }
        }
    }
    if let Some(rec) = cur.take() {
        records.push(rec);
    }

    for (sec, body) in records {
        let joined = body.join("\n");

        if let Some(c) = re_group().captures(&joined) {
            gid_seq += 1;
            let gid = gid_seq.to_string();
            let name = c.get(1).map(|m| m.as_str()).unwrap_or("").to_string();
            groups.insert(gid.clone(), name.clone());
            gstack.push((gid, name));
            continue;
        }
        if re_group_end().is_match(&joined) && !gstack.is_empty() {
            gstack.pop();
            continue;
        }

        if let Some(c) = re_start().captures(&joined) {
            // 取第一个非空分组
            let name = (1..=4)
                .filter_map(|i| c.get(i))
                .map(|m| m.as_str())
                .find(|s| !s.is_empty())
                .unwrap_or("(未知任务)")
                .to_string();
            let (gid, grp) = match gstack.last() {
                Some((gid, name)) => (gid.clone(), name.clone()),
                None => {
                    solo_seq += 1;
                    (format!("solo{solo_seq}"), "(组外)".to_string())
                }
            };
            tasks.push(Task {
                name,
                t0: sec,
                t1: None,
                dur: None,
                gid,
                grp,
                alerts: BTreeMap::new(),
                retry: 0,
                stuck: 0,
            });
            active.push(tasks.len() - 1);
        }

        // 告警归到最内层活动任务
        if let Some(&idx) = active.last() {
            for line in &body {
                for m in keyword_re().find_iter(line) {
                    if let Some(alert) = keyword_to_alert(m.as_str()) {
                        *tasks[idx].alerts.entry(alert.to_string()).or_insert(0) += 1;
                    }
                }
                if line.contains(RETRY_LINE) {
                    tasks[idx].retry += 1;
                }
                if line.contains("次卡死") {
                    tasks[idx].stuck += 1;
                }
            }
        }

        if let Some(c) = re_end().captures(&joined) {
            let name = c.get(1).map(|m| m.as_str()).unwrap_or("");
            if let Some(pos) = active.iter().rposition(|&i| tasks[i].name == name) {
                let idx = active.remove(pos);
                let t = &mut tasks[idx];
                t.t1 = Some(sec);
                t.dur = Some((sec - t.t0).max(0.0));
                if t.retry > STUCK_THRESHOLD {
                    t.alerts.insert(STUCK_ALERT.to_string(), t.retry);
                }
            }
        }
    }

    for &idx in &active {
        let retry = tasks[idx].retry;
        if retry > STUCK_THRESHOLD {
            tasks[idx].alerts.insert(STUCK_ALERT.to_string(), retry);
        }
    }

    let (mut closed, mut unclosed) = (Vec::new(), Vec::new());
    for t in tasks {
        if t.dur.is_some() {
            closed.push(t);
        } else {
            unclosed.push(t);
        }
    }
    let (base, container_count) = drop_containers(closed);

    ParsedDay {
        base,
        unclosed,
        container_count,
    }
}

/// 剔除父任务（容器）：同组内被其它已闭合任务的时间区间完全包含。
pub fn drop_containers(tasks: Vec<Task>) -> (Vec<Task>, usize) {
    let mut by: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, t) in tasks.iter().enumerate() {
        by.entry(t.gid.clone()).or_default().push(i);
    }

    let mut keep = Vec::new();
    let mut removed = 0usize;
    for (_, idxs) in by {
        for &i in &idxs {
            let t = &tasks[i];
            let (t0, t1) = (t.t0, t.t1.unwrap_or(0.0));
            let contained = idxs.iter().any(|&j| {
                j != i
                    && tasks[j].dur.is_some()
                    && tasks[j].t0 >= t0 - 1.0
                    && tasks[j].t1.unwrap_or(0.0) <= t1 + 1.0
            });
            if contained {
                removed += 1;
            } else {
                keep.push(tasks[i].clone());
            }
        }
    }
    (keep, removed)
}

#[derive(Debug, Clone, Copy)]
pub struct CloudWindow {
    pub start: f64,
    pub end: f64,
    pub count: usize,
    pub dur: f64,
}

/// 云游戏崩溃窗口：含「打开地图失败」的任务按开始时间排序，间隔 >300s 断开，连续 ≥5 条成段。
pub fn detect_cloud_windows(bad: &[Task]) -> Vec<CloudWindow> {
    let mut map_fail: Vec<&Task> = bad
        .iter()
        .filter(|t| t.alerts.contains_key(WINDOW_HINT))
        .collect();
    map_fail.sort_by(|a, b| a.t0.partial_cmp(&b.t0).unwrap_or(std::cmp::Ordering::Equal));

    let mut windows: Vec<CloudWindow> = Vec::new();
    if map_fail.is_empty() {
        return windows;
    }
    let push = |cur: &[&Task], out: &mut Vec<CloudWindow>| {
        if cur.len() >= 5 {
            let start = cur[0].t0;
            let end = cur.iter().map(|t| t.t1.unwrap_or(t.t0)).fold(start, f64::max);
            out.push(CloudWindow {
                start,
                end,
                count: cur.len(),
                dur: cur.iter().map(|t| t.dur.unwrap_or(0.0)).sum(),
            });
        }
    };

    let mut cur: Vec<&Task> = vec![map_fail[0]];
    for t in &map_fail[1..] {
        if t.t0 - cur.last().unwrap().t0 > 300.0 {
            push(&cur, &mut windows);
            cur = vec![t];
        } else {
            cur.push(t);
        }
    }
    push(&cur, &mut windows);
    windows
}

/// 任务是否落在某个云游戏窗口内。
pub fn in_window(t: &Task, windows: &[CloudWindow]) -> bool {
    windows
        .iter()
        .any(|w| w.start <= t.t0 && t.t0 <= w.end)
}

pub fn hhmmss(sec: f64) -> String {
    let s = sec as i64;
    format!("{:02}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
}

pub fn fmtdur(sec: f64) -> String {
    let s = sec as i64;
    if s >= 3600 {
        format!("{}h{:02}m", s / 3600, (s % 3600) / 60)
    } else if s >= 60 {
        format!("{}m{:02}s", s / 60, s % 60)
    } else {
        format!("{s}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 真实日志的排布：`[时间] [级别] 类名` 是 header 行，**正文在下一行**。
    /// 早期测试把正文写在 header 行里，解析器找不到任务（这不是 bug，是样本不真实）。
    fn entry(time: &str, level: &str, body: &[&str]) -> String {
        let mut s = format!("[{time}] [{level}] BetterGenshinImpact.Some.Type");
        for b in body {
            s.push('\n');
            s.push_str(b);
        }
        s
    }

    fn join(parts: Vec<String>) -> String {
        parts.join("\n")
    }

    #[test]
    fn parses_group_task_and_alert() {
        let text = join(vec![
            entry("10:00:00.000", "INF", &[r#"配置组 "日常" 加载完成"#]),
            entry("10:00:01.000", "INF", &[r#"→ 开始执行地图追踪任务: "路线A""#]),
            entry("10:00:10.000", "WRN", &["打开大地图失败，重试 3 次"]),
            entry("10:00:30.000", "INF", &[r#"→ 脚本执行结束: "路线A""#]),
            entry("10:00:31.000", "INF", &[r#"配置组 "日常" 执行结束"#]),
        ]);
        let day = parse_day(&text);
        assert_eq!(day.base.len(), 1, "应解析出一个任务");
        let t = &day.base[0];
        assert_eq!(t.name, "路线A");
        assert_eq!(t.grp, "日常");
        assert_eq!(t.dur, Some(29.0));
        assert_eq!(t.alerts.get("打开地图失败"), Some(&1));
    }

    #[test]
    fn retry_above_threshold_becomes_stuck_alert() {
        let mut parts = vec![entry(
            "10:00:00.000",
            "INF",
            &[r#"→ 开始执行地图追踪任务: "卡死路线""#],
        )];
        for i in 0..3 {
            parts.push(entry(
                &format!("10:00:{:02}.000", i + 1),
                "INF",
                &[RETRY_LINE],
            ));
        }
        parts.push(entry("10:00:10.000", "INF", &[r#"→ 脚本执行结束: "卡死路线""#]));
        let day = parse_day(&join(parts));
        assert_eq!(day.base[0].retry, 3);
        assert_eq!(day.base[0].alerts.get(STUCK_ALERT), Some(&3));
    }

    #[test]
    fn unclosed_task_is_reported() {
        let text = join(vec![
            entry("10:00:00.000", "INF", &[r#"→ 开始执行地图追踪任务: "没跑完""#]),
            entry("10:00:05.000", "ERR", &["此追踪脚本未正常走完！"]),
        ]);
        let day = parse_day(&text);
        assert_eq!(day.base.len(), 0);
        assert_eq!(day.unclosed.len(), 1);
        assert_eq!(day.unclosed[0].name, "没跑完");
        assert!(day.unclosed[0].alerts.contains_key("脚本未正常走完"));
    }

    #[test]
    fn container_task_is_dropped() {
        // 外层 0-100s 包住内层 10-20s → 外层是容器（必须同一配置组内才会互相比较）
        let text = join(vec![
            entry("09:59:59.000", "INF", &[r#"配置组 "日常" 加载完成"#]),
            entry("10:00:00.000", "INF", &[r#"→ 开始执行地图追踪任务: "外层""#]),
            entry("10:00:10.000", "INF", &[r#"→ 开始执行地图追踪任务: "内层""#]),
            entry("10:00:20.000", "INF", &[r#"→ 脚本执行结束: "内层""#]),
            entry("10:01:40.000", "INF", &[r#"→ 脚本执行结束: "外层""#]),
        ]);
        let day = parse_day(&text);
        assert_eq!(day.container_count, 1);
        assert_eq!(day.base.len(), 1);
        assert_eq!(day.base[0].name, "内层");
    }

    #[test]
    fn cloud_window_needs_five_consecutive_map_failures() {
        let mut tasks = Vec::new();
        for i in 0..5 {
            let mut t = Task {
                name: format!("t{i}"),
                t0: 36000.0 + i as f64 * 100.0,
                t1: Some(36000.0 + i as f64 * 100.0 + 50.0),
                dur: Some(50.0),
                gid: "1".into(),
                grp: "日常".into(),
                alerts: BTreeMap::new(),
                retry: 0,
                stuck: 0,
            };
            t.alerts.insert(WINDOW_HINT.to_string(), 1);
            tasks.push(t);
        }
        let ws = detect_cloud_windows(&tasks);
        assert_eq!(ws.len(), 1);
        assert_eq!(ws[0].count, 5);
        assert_eq!(detect_cloud_windows(&tasks[..4]).len(), 0);

        // 间隔 >300s 断成多段，各不足 5 条
        let mut spaced = tasks.clone();
        for (i, t) in spaced.iter_mut().enumerate() {
            t.t0 = 36000.0 + i as f64 * 1000.0;
        }
        assert_eq!(detect_cloud_windows(&spaced).len(), 0);
    }

    #[test]
    fn time_helpers() {
        assert_eq!(hhmmss(3661.0), "01:01:01");
        assert_eq!(fmtdur(59.0), "59s");
        assert_eq!(fmtdur(61.0), "1m01s");
        assert_eq!(fmtdur(3661.0), "1h01m");
    }
}
