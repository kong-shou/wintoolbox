//! BGI 每日收获：从 BetterGI 日志增量统计拾取 / 路线 / 钓鱼 / 耗时，并出 Markdown 报告。
//!
//! # 三个动作
//!
//! | 动作 | 作用 | 是否写盘 |
//! |---|---|---|
//! | `scan` | 预演：按当前进度读日志、算统计、回 JSON | **不写**（不推状态、不出报告） |
//! | `run` | 真统计：同一套计算 + 写报告 + 推进状态 | 写报告与状态 |
//! | `listLogs` | 列出可用日志（文件名 + 大小） | 不写 |
//!
//! # 为什么保留「上次读到哪里」而不是「按日期」
//!
//! BetterGI 的日志按天一个文件，但一个文件里跨了多次游戏时段；游戏可能一天跑很多次，
//! 也可能隔几天不跑。用「日志文件 + 字节偏移」续读，天然支持多天积压，
//! 也避免"今天没玩但昨天跑了"时漏统计（旧版按天重读就漏过）。
//!
//! 指定日期（`date` = YYYYMMDD）是另一条路径：**整日重算且不推进状态**，
//! 用于回看/对账（与旧脚本 `--date` 语义一致）。

mod parse;
mod state;
mod taxonomy;

use plugin_api::{
    Action, Category, Concurrency, LogLevel, Manifest, Plugin, PluginCtx, PluginError, PluginEvent,
    PluginState, Preview, Result,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub fn plugin() -> Box<dyn Plugin> {
    Box::new(BgiHarvest::default())
}

static MANIFEST: Manifest = Manifest {
    id: "bgi-harvest",
    name: "BGI 每日收获",
    version: env!("CARGO_PKG_VERSION"),
    category: Category::Report,
    icon: "bgi-harvest.svg",
    concurrency: Concurrency::Exclusive,
    autostart: false,
    daemon: false,
    actions: &[
        Action {
            name: "scan",
            label: "预览统计",
            danger: false,
            requires_host: false,
        },
        Action {
            name: "run",
            label: "统计并出报告",
            danger: false,
            requires_host: false,
        },
        Action {
            name: "listLogs",
            label: "列出日志",
            danger: false,
            requires_host: false,
        },
    ],
    config_schema: include_str!("../schema.json"),
};

const DEFAULT_LOG_DIR: &str = r"D:\Program Files\BetterGI\log";
/// 旧 Python 脚本留下的累计状态，迁移时只读一次。
///
/// 不内置任何本机路径：默认空 = 只从 0 开始累计，需要迁移的机器自己在配置里填一次。
const DEFAULT_LEGACY_STATE: &str = "";

// ─────────────────────── 配置 ───────────────────────

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Params {
    /// BetterGI 的日志目录（插件只读它）
    log_dir: String,
    /// `YYYYMMDD`：整日重算且不推进状态；留空 = 增量
    date: String,
    /// 忽略进度、重算最新日志（不推进状态之外的其它语义变化）
    rebuild: bool,
    /// 是否写 Markdown 报告（预览永远不写）
    write_report: bool,
    /// 旧 Python 脚本的 state.json：仅在首次统计时导入一次历史累计
    legacy_state_file: String,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            log_dir: DEFAULT_LOG_DIR.into(),
            date: String::new(),
            rebuild: false,
            write_report: true,
            legacy_state_file: DEFAULT_LEGACY_STATE.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// 接着上次的偏移读（日常）
    Incremental,
    /// 从最新日志开头整份读（首次、rebuild、上次日志被清理）
    Full,
    /// 指定日期整日（不推进状态）
    Date,
}

impl Mode {
    fn as_str(self) -> &'static str {
        match self {
            Self::Incremental => "incremental",
            Self::Full => "full",
            Self::Date => "date",
        }
    }
}

// ─────────────────────── 插件本体 ───────────────────────

#[derive(Default)]
struct BgiHarvest {
    /// 宿主在 `init` 注入：数据目录、配置访问、事件出口
    ctx: Mutex<Option<PluginCtx>>,
}

impl BgiHarvest {
    fn ctx(&self) -> Result<PluginCtx> {
        self.ctx
            .lock()
            .expect("ctx 锁中毒")
            .clone()
            .ok_or_else(|| PluginError::internal("宿主未注入数据目录（插件初始化失败）"))
    }

    fn emit(&self, ctx: &PluginCtx, level: LogLevel, message: String) {
        ctx.sink.emit(PluginEvent::Log { level, message });
    }

    fn scan(&self, p: &Params) -> Result<Value> {
        let ctx = self.ctx()?;
        let st = state::load(&ctx.data_dir);
        let has_state = state::path(&ctx.data_dir).exists();
        let found = match self.collect(p, &st, has_state)? {
            Collected::NoLogs => {
                return Ok(json!({ "status": "no_log", "message": no_log_message(p) }))
            }
            Collected::NoNew => {
                return Ok(json!({ "status": "no_new", "message": NO_NEW_MESSAGE }))
            }
            Collected::Found(found) => found,
        };

        let summary = summarize(&found.segment, &st, !p.rebuild);
        Ok(json!({
            "status": summary.status,
            "mode": found.mode.as_str(),
            "logFile": found.log_names.join(","),
            "timeSpan": found.segment.time_span,
            "totalPickups": found.segment.total_pickups,
            "routes": found.segment.routes,
            "fishAttempts": found.segment.fish_attempts.values().sum::<u32>(),
            "fishReelOk": found.segment.fish_reel_ok,
            "scriptMinutes": found.segment.script_minutes,
            "groups": found.segment.groups,
            "historyTotal": summary.history_total,
            "categories": summary.categories,
            "unresolved": found.segment.unresolved.values().sum::<u32>(),
            "resolved": found.segment.resolved_kind,
            "warning": found.warning,
        }))
    }

    fn run(&self, p: &Params) -> Result<Value> {
        let ctx = self.ctx()?;
        let mut st = state::load(&ctx.data_dir);
        let mut has_state = state::path(&ctx.data_dir).exists();

        // 首次运行：把旧 Python 脚本的累计导进来，避免历史从 0 起算。
        // 只导一次（导入后 state 文件就存在了，且有 legacy_import 标记兜底）。
        if !has_state && !p.legacy_state_file.trim().is_empty() {
            let legacy = Path::new(p.legacy_state_file.trim());
            if import_legacy(legacy, &mut st)? {
                state::save(&ctx.data_dir, &st)?;
                has_state = true;
                self.emit(
                    &ctx,
                    LogLevel::Info,
                    format!(
                        "已从旧脚本导入历史累计：{} 种物品 / {} 次",
                        st.cum_items.len(),
                        st.cum_items.values().sum::<u32>()
                    ),
                );
            }
        }

        let found = match self.collect(p, &st, has_state)? {
            Collected::NoLogs => {
                return Ok(json!({ "status": "no_log", "message": no_log_message(p) }))
            }
            Collected::NoNew => {
                return Ok(json!({ "status": "no_new", "message": NO_NEW_MESSAGE }))
            }
            Collected::Found(found) => found,
        };

        let seg = &found.segment;
        if seg.is_empty_harvest() {
            // 没有收获内容：照旧推进状态（否则同一段日志会被反复扫），但不写报告
            if found.mode != Mode::Date {
                let mut next = st.clone();
                advance(&mut next, &found, &st, !p.rebuild);
                state::save(&ctx.data_dir, &next)?;
            }
            return Ok(json!({
                "status": "no_new",
                "mode": found.mode.as_str(),
                "message": format!("新增日志段无有效收获内容（跨度 {}）", seg.time_span),
                "unresolved": seg.unresolved.values().sum::<u32>(),
            }));
        }

        let by_cat = categorize(&seg.items);
        let summary = summarize(seg, &st, !p.rebuild);

        let mut report_path = String::new();
        if p.write_report {
            let reports = ctx.data_dir.join("reports");
            std::fs::create_dir_all(&reports).map_err(|e| PluginError::Io {
                message: format!("创建报告目录失败 {}: {e}", reports.display()),
            })?;
            let stamp = file_stamp();
            let path = reports.join(format!("daily_{stamp}.md"));
            let md = build_report(seg, &by_cat, &found.log_names, summary.history_total, &stamp);
            std::fs::write(&path, md).map_err(|e| PluginError::Io {
                message: format!("写报告失败 {}: {e}", path.display()),
            })?;
            report_path = path.display().to_string();
        }

        if found.mode != Mode::Date {
            let mut next = st.clone();
            advance(&mut next, &found, &st, !p.rebuild);
            state::save(&ctx.data_dir, &next)?;
        }

        self.emit(
            &ctx,
            LogLevel::Info,
            format!(
                "统计完成：拾取 {} 次 / 路线 {} 条 / 耗时 {:.1} 分钟（{}）",
                seg.total_pickups, seg.routes, seg.script_minutes, found.mode.as_str()
            ),
        );

        Ok(json!({
            "status": "ok",
            "mode": found.mode.as_str(),
            "runAt": now_string(),
            "logFile": found.log_names.join(","),
            "report": report_path,
            "timeSpan": seg.time_span,
            "totalPickups": seg.total_pickups,
            "routes": seg.routes,
            "fishAttempts": seg.fish_attempts.values().sum::<u32>(),
            "fishReelOk": seg.fish_reel_ok,
            "scriptMinutes": seg.script_minutes,
            "groups": seg.groups,
            "historyTotal": summary.history_total,
            "categories": summary.categories,
            "unresolved": seg.unresolved.values().sum::<u32>(),
            "resolved": seg.resolved_kind,
            "warning": found.warning,
        }))
    }

    /// 读日志 → 解析。三种结果：没有日志文件、有文件但没新内容、解析到内容。
    fn collect(&self, p: &Params, st: &state::State, has_state: bool) -> Result<Collected> {
        let dir = Path::new(p.log_dir.trim());
        if !dir.is_dir() {
            return Err(PluginError::env_missing(
                format!("BetterGI 日志目录不存在：{}", dir.display()),
                "在插件配置里填 BetterGI 的 log 目录（通常在世界树根目录下）",
            ));
        }

        let (plan, mode) = plan_logs(dir, p, st, has_state);
        if plan.is_empty() {
            return Ok(Collected::NoLogs);
        }

        let resolver = taxonomy::Resolver::new(Some(dir));
        let mut texts: Vec<String> = Vec::new();
        let mut log_names: Vec<String> = Vec::new();
        let mut consumed: Vec<(PathBuf, u64)> = Vec::new();
        let mut warning = String::new();

        for (path, offset) in &plan {
            let Ok(meta) = std::fs::metadata(path) else {
                continue;
            };
            let size = meta.len();
            let mut from = *offset;
            if size < from {
                // 日志被截断或轮转：从头读，并明确告诉用户
                from = 0;
                warning = "日志出现截断/轮转，已从文件开头重新读取".into();
            }
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            if size == from {
                consumed.push((path.clone(), size));
                continue;
            }
            match read_from(path, from) {
                Ok(text) => {
                    texts.push(text);
                    log_names.push(name);
                    consumed.push((path.clone(), size));
                }
                Err(e) => {
                    warning = format!("读取 {} 失败：{e}", path.display());
                }
            }
        }

        if texts.iter().all(|t| t.trim().is_empty()) {
            // 有日志文件、但上次已读到末尾：这是"没有新增"，不是"没有日志"
            return Ok(Collected::NoNew);
        }

        let joined = texts.join("\n");
        let segment = parse::parse(&joined, &resolver);

        Ok(Collected::Found(Found {
            segment,
            log_names,
            consumed,
            mode,
            warning,
        }))
    }
}

/// `collect` 的三种结果。**区分"没有日志"和"没有新内容"**：
/// 前者是配置/环境问题，后者是正常现象（游戏今天还没跑），不该给用户看"找不到日志"。
enum Collected {
    NoLogs,
    NoNew,
    Found(Found),
}

const NO_NEW_MESSAGE: &str = "自上次统计以来日志无新增内容（游戏未运行或日志未更新）";

/// 一次统计读到了什么。
struct Found {
    segment: parse::Segment,
    log_names: Vec<String>,
    consumed: Vec<(PathBuf, u64)>,
    mode: Mode,
    warning: String,
}

struct Summary {
    status: &'static str,
    history_total: u32,
    categories: BTreeMap<String, Value>,
}

fn summarize(seg: &parse::Segment, st: &state::State, add_cum: bool) -> Summary {
    let mut cum = st.cum_items.clone();
    if add_cum {
        for (name, cnt) in &seg.items {
            *cum.entry(name.clone()).or_insert(0) += cnt;
        }
    }
    let history_total: u32 = cum.values().sum();

    let by_cat = categorize(&seg.items);
    let mut categories: BTreeMap<String, Value> = BTreeMap::new();
    for (key, counter) in &by_cat {
        let title = if key.0 == key.1 {
            key.0.clone()
        } else {
            format!("{}·{}", key.0, key.1)
        };
        let mut items: Vec<(&String, &u32)> = counter.iter().collect();
        items.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        categories.insert(
            title,
            json!({
                "times": counter.values().sum::<u32>(),
                "kinds": counter.len(),
                "top": items.iter().take(5).map(|(n, c)| json!({"name": n, "count": c})).collect::<Vec<_>>(),
            }),
        );
    }

    Summary {
        status: "ok",
        history_total,
        categories,
    }
}

/// 把这一段的物品并进累计，并把读取位置推进到最后消费的文件末尾。
///
/// `add_cum = false` 用于 `rebuild`：重算只重置读取起点，**不能**把同一段再累加一次，
/// 否则历史累计每重算一次就虚增一遍（实测踩到：同一天 15 次被算成 45）。
fn advance(next: &mut state::State, found: &Found, prev: &state::State, add_cum: bool) {
    if add_cum {
        for (name, cnt) in &found.segment.items {
            *next.cum_items.entry(name.clone()).or_insert(0) += cnt;
        }
    }
    if let Some((path, offset)) = found.consumed.last() {
        next.last_log = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        next.last_offset = *offset;
    } else {
        next.last_log = prev.last_log.clone();
        next.last_offset = prev.last_offset;
    }
    next.last_run = now_string();
}

// ─────────────────────── 日志选择 ───────────────────────

fn is_log_name(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let Some(rest) = name.strip_prefix("better-genshin-impact") else {
        return false;
    };
    let Some(stem) = rest.strip_suffix(".log") else {
        return false;
    };
    stem.len() == 8 && stem.chars().all(|c| c.is_ascii_digit())
}

fn list_logs(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = match std::fs::read_dir(dir) {
        Ok(rd) => rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| is_log_name(p))
            .collect(),
        Err(_) => Vec::new(),
    };
    out.sort();
    out
}

fn plan_logs(
    dir: &Path,
    p: &Params,
    st: &state::State,
    has_state: bool,
) -> (Vec<(PathBuf, u64)>, Mode) {
    let logs = list_logs(dir);
    if logs.is_empty() {
        return (Vec::new(), Mode::Incremental);
    }

    if !p.date.trim().is_empty() {
        let target = dir.join(format!("better-genshin-impact{}.log", p.date.trim()));
        return if target.exists() {
            (vec![(target, 0)], Mode::Date)
        } else {
            (Vec::new(), Mode::Date)
        };
    }

    if p.rebuild || !has_state || st.last_log.is_empty() {
        return (vec![(logs[logs.len() - 1].clone(), 0)], Mode::Full);
    }

    // 上次统计的日志还在吗？不在（被清理/换机器）就从最新日志开头算起
    let Some(idx) = logs
        .iter()
        .position(|p| p.file_name().and_then(|n| n.to_str()) == Some(st.last_log.as_str()))
    else {
        return (vec![(logs[logs.len() - 1].clone(), 0)], Mode::Full);
    };

    let mut plan = vec![(logs[idx].clone(), st.last_offset)];
    for later in &logs[idx + 1..] {
        plan.push((later.clone(), 0));
    }
    (plan, Mode::Incremental)
}

fn read_from(path: &Path, offset: u64) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    f.seek(SeekFrom::Start(offset))?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf)?;
    // 日志是 UTF-8（旧 Python 也是 errors="replace"），坏字节只影响单行
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// 从旧 Python 脚本的 state.json 导入累计与读取位置。
///
/// 只在**插件自己还没有状态**时调用一次。旧文件里的 last_log 是全路径，
/// 这里只取文件名（插件按文件名记进度，目录可迁移）；last_offset 语义相同，直接沿用，
/// 这样增量会从旧脚本停在的位置继续，不会把最后一天再算一遍。
fn import_legacy(path: &Path, st: &mut state::State) -> Result<bool> {
    let guard = st.clone();
    if guard.legacy_import {
        return Ok(false);
    }
    let Ok(bytes) = std::fs::read(path) else {
        return Ok(false);
    };
    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
        return Ok(false);
    };

    let mut cum: BTreeMap<String, u32> = BTreeMap::new();
    if let Some(items) = value.get("cum_items").and_then(|v| v.as_object()) {
        for (name, count) in items {
            if let Some(n) = count.as_u64() {
                if n > 0 {
                    cum.insert(name.clone(), n as u32);
                }
            }
        }
    }

    let last_log = value
        .get("last_log")
        .and_then(|v| v.as_str())
        .map(|s| {
            Path::new(s)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(s)
                .to_string()
        })
        .unwrap_or_default();
    let last_offset = value.get("last_offset").and_then(|v| v.as_u64()).unwrap_or(0);

    if cum.is_empty() && last_log.is_empty() {
        return Ok(false);
    }

    st.cum_items = cum;
    st.last_log = last_log;
    st.last_offset = last_offset;
    st.legacy_import = true;
    Ok(true)
}

fn no_log_message(p: &Params) -> String {
    if p.date.trim().is_empty() {
        format!("日志目录 {} 中没有 better-genshin-impact*.log", p.log_dir)
    } else {
        format!("没有 {} 当天的日志文件", p.date)
    }
}

// ─────────────────────── 分类与报告 ───────────────────────

/// 物品 → (页签, 类型) → 该分类下每个物品的次数。
fn categorize(items: &BTreeMap<String, u32>) -> BTreeMap<(String, String), BTreeMap<String, u32>> {
    let tax = taxonomy::Taxonomy::get();
    let mut out: BTreeMap<(String, String), BTreeMap<String, u32>> = BTreeMap::new();
    for (name, cnt) in items {
        let key = tax.classify(name);
        *out.entry(key).or_default().entry(name.clone()).or_insert(0) += cnt;
    }
    // 按背包页签顺序 + 材料类型顺序重排（BTreeMap 的字面序没有意义）
    let mut keys: Vec<(String, String)> = out.keys().cloned().collect();
    tax.sort_keys(&mut keys);
    let mut ordered = BTreeMap::new();
    for k in keys {
        if let Some(v) = out.remove(&k) {
            ordered.insert(k, v);
        }
    }
    ordered
}

fn build_report(
    seg: &parse::Segment,
    by_cat: &BTreeMap<(String, String), BTreeMap<String, u32>>,
    log_names: &[String],
    history_total: u32,
    stamp: &str,
) -> String {
    let mut out: Vec<String> = Vec::new();
    out.push(format!("# BetterGI 每日收获  {stamp}"));
    out.push(String::new());
    out.push(format!(
        "- 日志文件: {}",
        if log_names.is_empty() {
            "（无）".to_string()
        } else {
            log_names
                .iter()
                .map(|n| format!("`{n}`"))
                .collect::<Vec<_>>()
                .join("、")
        }
    ));
    out.push(format!("- 统计时间段: {}", seg.time_span));
    out.push(format!("- 拾取总次数: **{}**", seg.total_pickups));
    out.push(format!("- 采集路线数: {}", seg.routes));
    out.push(format!(
        "- 钓鱼: 尝试 {} 次 / 收杆成功 {} 次",
        seg.fish_attempts.values().sum::<u32>(),
        seg.fish_reel_ok
    ));
    out.push(format!("- 脚本累计耗时: {:.1} 分钟", seg.script_minutes));
    if !seg.groups.is_empty() {
        let groups = seg
            .groups
            .iter()
            .map(|(k, v)| format!("{k}×{v}"))
            .collect::<Vec<_>>()
            .join("、");
        out.push(format!("- 执行配置组: {groups}"));
    }
    out.push(format!("- 历史累计拾取: {history_total} 次"));
    out.push(String::new());

    out.push("## 分类明细".into());
    out.push(String::new());
    for ((tab, typ), counter) in by_cat {
        let total: u32 = counter.values().sum();
        let title = if tab == typ {
            tab.clone()
        } else {
            format!("{tab} · {typ}")
        };
        out.push(format!("### {title}（{total} 次 / {} 种）", counter.len()));
        out.push(String::new());
        out.push("| 物品 | 数量 |".into());
        out.push("|---|---:|".into());
        let mut rows: Vec<(&String, &u32)> = counter.iter().collect();
        rows.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        for (name, cnt) in rows {
            out.push(format!("| {name} | {cnt} |"));
        }
        out.push(String::new());
    }

    if !seg.unresolved.is_empty() {
        let dropped: u32 = seg.unresolved.values().sum();
        let mut rows: Vec<(&String, &u32)> = seg.unresolved.iter().collect();
        rows.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        let sample = rows
            .iter()
            .take(8)
            .map(|(n, c)| format!("{n}({c})"))
            .collect::<Vec<_>>()
            .join("、");
        out.push("## 已忽略的非物品交互".into());
        out.push(String::new());
        out.push(format!(
            "共 {dropped} 条（NPC 名字、对话选项等，与拾取共用日志前缀）：{sample}"
        ));
        out.push(String::new());
    }

    out.push("> 分类口径：一级按游戏背包页签（武器/圣遗物/养成道具/材料/任务道具/宝箱）；".into());
    out.push("> 材料二级按游戏内「类型」文本；物品名以 BetterGI 拾取白名单校验并做 OCR 纠错，".into());
    out.push("> 未匹配的交互文本（NPC、对话选项）不计入统计。".into());
    out.join("\n")
}

// ─────────────────────── 时间（Windows 本地时间） ───────────────────────

fn now_local() -> Option<(i32, i32, i32, i32, i32, i32)> {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;

    let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut st) };
    if st.wYear == 0 {
        return None;
    }
    Some((
        st.wYear as i32,
        st.wMonth as i32,
        st.wDay as i32,
        st.wHour as i32,
        st.wMinute as i32,
        st.wSecond as i32,
    ))
}

/// `2026-10-25 15:20:00`；取不到系统时间时退回 `?`。
fn now_string() -> String {
    match now_local() {
        Some((y, m, d, hh, mm, ss)) => {
            format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}")
        }
        None => "?".into(),
    }
}

/// 报告文件名用的紧凑时间戳：`20261025_152000`。
fn file_stamp() -> String {
    match now_local() {
        Some((y, m, d, hh, mm, ss)) => format!("{y:04}{m:02}{d:02}_{hh:02}{mm:02}{ss:02}"),
        None => "unknown".into(),
    }
}

// ─────────────────────── Plugin 实现 ───────────────────────

impl Plugin for BgiHarvest {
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
        // 非常驻插件：start 只保证依赖在
        self.init(ctx)
    }

    fn stop(&self) -> Result<()> {
        Ok(())
    }

    fn action(&self, name: &str, args: Value) -> Result<Value> {
        let p: Params = serde_json::from_value(args)
            .map_err(|e| PluginError::invalid("args", e.to_string()))?;

        match name {
            "scan" => self.scan(&p),
            "run" => self.run(&p),
            "listLogs" => {
                let dir = Path::new(p.log_dir.trim());
                let logs = list_logs(dir);
                let files: Vec<Value> = logs
                    .iter()
                    .map(|path| {
                        let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                        json!({
                            "name": path.file_name().and_then(|n| n.to_str()).unwrap_or(""),
                            "sizeMB": format!("{:.1}", size as f64 / 1048576.0),
                        })
                    })
                    .collect();
                Ok(json!({ "count": files.len(), "files": files }))
            }
            other => Err(PluginError::invalid(
                "action",
                format!("未知动作 `{other}`"),
            )),
        }
    }

    fn preview(&self, name: &str, _args: Value) -> Result<Preview> {
        let summary = match name {
            "run" => "只读取 BetterGI 日志，写一份 Markdown 报告到插件数据目录；不会改动游戏或日志文件",
            "scan" => "只读：按当前进度解析日志，不写报告、不推进进度",
            "listLogs" => "只读：列出日志文件",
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
    fn manifest_is_report_plugin_with_three_actions() {
        assert_eq!(MANIFEST.id, "bgi-harvest");
        assert_eq!(MANIFEST.category, Category::Report);
        assert!(!MANIFEST.daemon);
        let names: Vec<&str> = MANIFEST.actions.iter().map(|a| a.name).collect();
        assert_eq!(names, vec!["scan", "run", "listLogs"]);
    }

    #[test]
    fn schema_is_valid_and_has_log_dir() {
        let parsed: Value = serde_json::from_str(MANIFEST.config_schema).unwrap();
        assert_eq!(parsed["type"], "object");
        assert_eq!(parsed["properties"]["logDir"]["widget"], "path-picker");
        assert_eq!(parsed["properties"]["logDir"]["format"], "directory");
    }

    #[test]
    fn log_name_filter() {
        assert!(is_log_name(Path::new("better-genshin-impact20261024.log")));
        assert!(!is_log_name(Path::new("better-genshin-impact20261.log")));
        assert!(!is_log_name(Path::new("better-genshin-impact.log")));
        assert!(!is_log_name(Path::new("other20261024.log")));
        assert!(!is_log_name(Path::new("better-genshin-impact20261024.txt")));
    }

    #[test]
    fn plan_picks_latest_without_state() {
        let dir = fixture_dir("plan-latest");
        std::fs::write(dir.join("better-genshin-impact20261023.log"), b"a").unwrap();
        std::fs::write(dir.join("better-genshin-impact20261024.log"), b"b").unwrap();

        let (plan, mode) = plan_logs(&dir, &Params::default(), &state::State::default(), false);
        assert_eq!(mode, Mode::Full);
        assert_eq!(plan.len(), 1);
        assert_eq!(file_of(&plan[0].0), "better-genshin-impact20261024.log");
        assert_eq!(plan[0].1, 0);
    }

    #[test]
    fn plan_resumes_from_offset_and_appends_later_logs() {
        let dir = fixture_dir("plan-resume");
        for d in ["20261023", "20261024", "20261025"] {
            std::fs::write(dir.join(format!("better-genshin-impact{d}.log")), b"x").unwrap();
        }
        let st = state::State {
            last_log: "better-genshin-impact20261024.log".into(),
            last_offset: 42,
            ..Default::default()
        };
        let (plan, mode) = plan_logs(&dir, &Params::default(), &st, true);
        assert_eq!(mode, Mode::Incremental);
        assert_eq!(plan.len(), 2, "当前文件 + 之后的新文件: {plan:?}");
        assert_eq!(file_of(&plan[0].0), "better-genshin-impact20261024.log");
        assert_eq!(plan[0].1, 42);
        assert_eq!(plan[1].1, 0);
    }

    #[test]
    fn plan_falls_back_when_last_log_vanished() {
        let dir = fixture_dir("plan-vanished");
        std::fs::write(dir.join("better-genshin-impact20261025.log"), b"x").unwrap();
        let st = state::State {
            last_log: "better-genshin-impact20260101.log".into(),
            last_offset: 999,
            ..Default::default()
        };
        let (plan, mode) = plan_logs(&dir, &Params::default(), &st, true);
        assert_eq!(mode, Mode::Full);
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].1, 0, "上次日志不在了要从头读，不能沿用旧偏移");
    }

    #[test]
    fn plan_date_mode_targets_exact_file() {
        let dir = fixture_dir("plan-date");
        std::fs::write(dir.join("better-genshin-impact20261023.log"), b"x").unwrap();
        let p = Params {
            date: "20261023".into(),
            ..Default::default()
        };
        let (plan, mode) = plan_logs(&dir, &p, &state::State::default(), true);
        assert_eq!(mode, Mode::Date);
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].1, 0);

        let p2 = Params {
            date: "20260101".into(),
            ..Default::default()
        };
        let (plan, _) = plan_logs(&dir, &p2, &state::State::default(), true);
        assert!(plan.is_empty(), "没有该日期的日志");
    }

    #[test]
    fn missing_dir_is_env_missing() {
        let p = Params {
            log_dir: r"Z:\definitely-not-here".into(),
            ..Default::default()
        };
        let plugin = BgiHarvest::default();
        plugin.init(TestCtx::new().into()).expect("注入测试上下文");
        let e = plugin.scan(&p).unwrap_err();
        assert_eq!(e.exit_code(), 4, "目录不存在应是环境错误: {e}");
    }

    /// 有日志文件但上次已读到末尾：必须报 `no_new`，不能报"没有日志"。
    #[test]
    fn eof_state_reports_no_new_not_no_log() {
        let data = fixture_dir("eof-data");
        let logs = fixture_dir("eof-logs");
        let name = "better-genshin-impact20261024.log";
        std::fs::write(logs.join(name), b"[10:00:00.000] hi\n").unwrap();
        let size = std::fs::metadata(logs.join(name)).unwrap().len();

        // 状态已经指向文件末尾
        state::save(
            &data,
            &state::State {
                last_log: name.into(),
                last_offset: size,
                ..Default::default()
            },
        )
        .unwrap();

        let plugin = BgiHarvest::default();
        plugin
            .init(
                PluginCtx {
                    data_dir: data,
                    config: std::sync::Arc::new(EmptyConfig),
                    sink: std::sync::Arc::new(EmptySink),
                },
            )
            .unwrap();

        let out = plugin
            .scan(&Params {
                log_dir: logs.to_string_lossy().into_owned(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(out["status"], "no_new", "{out}");
        assert!(out["message"].as_str().unwrap().contains("无新增内容"));
    }


    #[test]
    fn legacy_state_imports_once() {
        let dir = fixture_dir("legacy-import");
        let legacy = dir.join("legacy.json");
        std::fs::write(
            &legacy,
            br#"{"cum_items":{"\u73ca\u745a\u771f\u73e0":3,"\u5893\u5893\u6843":2},"last_log":"D:\\x\\better-genshin-impact20261024.log","last_offset":1234}"#,
        )
        .unwrap();

        let mut st = state::State::default();
        assert!(import_legacy(&legacy, &mut st).unwrap(), "首次应导入");
        assert_eq!(st.cum_items.values().sum::<u32>(), 5);
        assert_eq!(st.last_log, "better-genshin-impact20261024.log", "旧文件是全路径，应只留文件名");
        assert_eq!(st.last_offset, 1234);
        assert!(st.legacy_import);

        // 已导入过 → 不再重复导入
        assert!(!import_legacy(&legacy, &mut st).unwrap());
    }

    #[test]
    fn legacy_state_missing_file_is_ok() {
        let mut st = state::State::default();
        let missing = Path::new(r"Z:\definitely-not-here.json");
        assert!(!import_legacy(missing, &mut st).unwrap(), "文件不存在应静默跳过");
        assert!(!st.legacy_import);
    }

    #[test]
    fn report_contains_core_sections() {
        let mut items = BTreeMap::new();
        items.insert("珊瑚真珠".to_string(), 3);
        items.insert("墩墩桃".to_string(), 1);
        let mut seg = parse::Segment {
            items: items.clone(),
            total_pickups: 4,
            routes: 2,
            script_minutes: 12.5,
            time_span: "10:00:00 ~ 11:00:00".into(),
            ..Default::default()
        };
        seg.groups.insert("日常".into(), 1);
        seg.unresolved.insert("某晶蝶".into(), 1);

        let by_cat = categorize(&items);
        let md = build_report(&seg, &by_cat, &["better-genshin-impact20261024.log".into()], 99, "20261025_120000");

        assert!(md.contains("# BetterGI 每日收获"));
        assert!(md.contains("拾取总次数: **4**"));
        assert!(md.contains("采集路线数: 2"));
        assert!(md.contains("脚本累计耗时: 12.5 分钟"));
        assert!(md.contains("历史累计拾取: 99 次"));
        assert!(md.contains("### 材料 · 地方特产（3 次 / 1 种）"));
        assert!(md.contains("| 珊瑚真珠 | 3 |"));
        assert!(md.contains("## 已忽略的非物品交互"));
        assert!(md.contains("某晶蝶(1)"));
    }

    // ── 测试辅助 ──

    struct TestCtx;
    impl TestCtx {
        fn new() -> Self {
            Self
        }
    }
    impl From<TestCtx> for PluginCtx {
        fn from(_: TestCtx) -> Self {
            PluginCtx {
                data_dir: fixture_dir("ctx-data"),
                config: std::sync::Arc::new(EmptyConfig),
                sink: std::sync::Arc::new(EmptySink),
            }
        }
    }

    struct EmptyConfig;
    impl plugin_api::ConfigAccess for EmptyConfig {
        fn get(&self) -> Value {
            Value::Null
        }
        fn set(&self, _value: Value) -> Result<()> {
            Ok(())
        }
    }

    struct EmptySink;
    impl plugin_api::EventSink for EmptySink {
        fn emit(&self, _event: PluginEvent) {}
    }

    fn fixture_dir(name: &str) -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn file_of(p: &Path) -> &str {
        p.file_name().and_then(|n| n.to_str()).unwrap_or("")
    }
}
