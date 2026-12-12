//! 日志中心：采集 → 内存环形缓冲 + 文件（按大小轮转）。
//!
//! # 为什么不用 tracing / log + appender
//!
//! 需求只有两条：最近若干条能在界面上查，旧记录有文件可翻。
//! 自己写 300 行就够；引入 `tracing-subscriber` 会把插件作者一起拖进宏生态，
//! 与"插件只依赖 plugin-api"的约束冲突。
//!
//! # 两条不可违反的约定
//!
//! 1. **写日志失败绝不能影响业务**。磁盘满、目录被占用、权限被拒，都只打一行
//!    stderr，然后继续。日志是旁路，不是前置条件。
//! 2. **本模块不得依赖 tauri**。CLI 也要初始化它（`toolbox doctor` 的输出就靠它留档）。

use plugin_api::LogLevel;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// 内存里保留的条数。文件才是长期记录，内存只服务于界面。
pub const DEFAULT_CAPACITY: usize = 2000;
/// 单个日志文件的轮转阈值。
pub const DEFAULT_MAX_BYTES: u64 = 2 * 1024 * 1024;
/// 日志文件总数（含当前写入的那个）。
pub const DEFAULT_KEEP_FILES: usize = 3;

/// 当前文件名。轮转后依次变成 `toolbox.1.log`、`toolbox.2.log`……
pub const LOG_FILE: &str = "toolbox.log";

/// 一条日志。序列化成 JSON 写进文件，也是 IPC 返回给前端的形状。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogRecord {
    /// 进程内单调递增。前端做增量轮询时传 `afterSeq`。
    pub seq: u64,
    /// 本地时间，`YYYY-MM-DD HH:MM:SS.mmm`。
    pub time: String,
    pub level: LogLevel,
    /// 来源：`app`（宿主自身）、`host`（插件生命周期）或插件 id。
    pub source: String,
    pub message: String,
}

/// 查询条件。全部字段为空即"最近所有记录"。
#[derive(Debug, Clone, Default)]
pub struct LogQuery {
    /// 最低级别：`Info` 表示 info/warn/error 都要。
    pub min_level: Option<LogLevel>,
    /// 精确匹配来源。
    pub source: Option<String>,
    /// 消息子串（大小写不敏感）。
    pub text: Option<String>,
    /// 只要 seq 大于它的记录（增量拉取）。
    pub after_seq: Option<u64>,
    /// 最多返回多少条；超出时保留**最新的**那些。
    pub limit: Option<usize>,
}

/// 日志级别排序：过滤时按 `rank >= rank(min)`。
pub fn level_rank(level: LogLevel) -> u8 {
    match level {
        LogLevel::Debug => 0,
        LogLevel::Info => 1,
        LogLevel::Warn => 2,
        LogLevel::Error => 3,
    }
}

pub struct LogStore {
    dir: PathBuf,
    capacity: usize,
    max_bytes: u64,
    keep_files: usize,
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    records: VecDeque<LogRecord>,
    seq: u64,
}

impl LogStore {
    pub fn new(dir: PathBuf) -> Self {
        Self::with_limits(dir, DEFAULT_CAPACITY, DEFAULT_MAX_BYTES, DEFAULT_KEEP_FILES)
    }

    pub fn with_limits(dir: PathBuf, capacity: usize, max_bytes: u64, keep_files: usize) -> Self {
        Self {
            dir,
            capacity: capacity.max(1),
            max_bytes: max_bytes.max(1),
            // 至少留当前文件 + 一个轮转文件，否则「轮转」等于直接删掉历史
            keep_files: keep_files.max(2),
            inner: Mutex::new(Inner::default()),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// 写一条日志：内存 + 文件。返回写下的记录。
    ///
    /// 文件写入失败只会 `eprintln!`，不会返回错误——调用方（插件动作、IPC）不该
    /// 因为日志写不进去而失败。
    pub fn record(
        &self,
        level: LogLevel,
        source: impl Into<String>,
        message: impl Into<String>,
    ) -> LogRecord {
        let mut inner = self.lock();
        inner.seq += 1;
        let rec = LogRecord {
            seq: inner.seq,
            time: now_local(),
            level,
            source: source.into(),
            message: message.into(),
        };
        drop(inner);

        self.append_to_file(&rec);

        let mut inner = self.lock();
        inner.records.push_back(rec.clone());
        while inner.records.len() > self.capacity {
            inner.records.pop_front();
        }
        rec
    }

    pub fn query(&self, q: &LogQuery) -> Vec<LogRecord> {
        let inner = self.lock();
        let text = q.text.as_deref().unwrap_or("").to_lowercase();
        let source = q.source.as_deref().filter(|s| !s.is_empty());

        let mut out: Vec<LogRecord> = inner
            .records
            .iter()
            .filter(|r| q.after_seq.is_none_or(|s| r.seq > s))
            .filter(|r| q.min_level.is_none_or(|lv| level_rank(r.level) >= level_rank(lv)))
            .filter(|r| source.is_none_or(|s| r.source == s))
            .filter(|r| text.is_empty() || r.message.to_lowercase().contains(&text))
            .cloned()
            .collect();

        if let Some(limit) = q.limit {
            if out.len() > limit {
                // 保留最新的 limit 条：界面要的是"刚刚发生了什么"
                out.drain(..out.len() - limit);
            }
        }
        out
    }

    /// 最近的 seq，供前端判断有没有新日志。空仓库返回 0。
    pub fn last_seq(&self) -> u64 {
        self.lock().records.back().map_or(0, |r| r.seq)
    }

    /// 清空内存与文件。返回被删掉的路径，便于界面回显"清了几个文件"。
    pub fn clear(&self) -> Vec<PathBuf> {
        {
            let mut inner = self.lock();
            inner.records.clear();
        }

        let mut removed = Vec::new();
        for path in self.file_paths() {
            if std::fs::remove_file(&path).is_ok() {
                removed.push(path);
            }
        }
        removed
    }

    /// 现有的日志文件，最新在前。
    pub fn file_paths(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        let current = self.dir.join(LOG_FILE);
        if current.exists() {
            paths.push(current);
        }
        for i in 1..self.keep_files {
            let p = self.dir.join(format!("toolbox.{i}.log"));
            if p.exists() {
                paths.push(p);
            }
        }
        paths
    }

    /// 磁盘占用（字节）。界面显示"日志占了多少"。
    pub fn total_bytes(&self) -> u64 {
        self.file_paths()
            .iter()
            .filter_map(|p| std::fs::metadata(p).ok())
            .map(|m| m.len())
            .sum()
    }

    /// 从磁盘读历史（含轮转文件），按时间先后返回最近 `limit` 条。
    ///
    /// 界面上的实时列表只有**本次运行**的内存记录；关闭再打开就没了。
    /// 历史靠这个函数从 JSONL 文件里读回来——这也是 `seq` 不能当唯一键的原因：
    /// 它只在单个进程内单调，跨进程会重复，前端拿索引当 key。
    pub fn read_history(&self, limit: usize) -> Vec<LogRecord> {
        let mut out: Vec<LogRecord> = Vec::new();
        // file_paths() 最新在前；倒过来读，保证拼出来的顺序是从旧到新
        let mut files = self.file_paths();
        files.reverse();

        for path in files {
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            for line in text.lines() {
                if line.trim().is_empty() {
                    continue;
                }
                // 半行（进程被杀时可能留下）直接跳过，不为一行损坏放弃整个文件
                if let Ok(rec) = serde_json::from_str::<LogRecord>(line) {
                    out.push(rec);
                }
            }
        }

        if out.len() > limit {
            out.drain(..out.len() - limit);
        }
        out
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        // 日志模块自己绝不能被锁中毒拖死；中毒就继续用里面的数据。
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn append_to_file(&self, rec: &LogRecord) {
        if let Err(e) = self.try_append(rec) {
            eprintln!("[toolbox] 写日志文件失败（已忽略）: {e}");
        }
    }

    fn try_append(&self, rec: &LogRecord) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;

        let mut line = serde_json::to_string(rec).map_err(std::io::Error::other)?;
        line.push('\n');

        let current = self.dir.join(LOG_FILE);
        self.rotate_if_needed(&current, line.len() as u64)?;

        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&current)?;
        f.write_all(line.as_bytes())
    }

    /// 超过阈值就把 `toolbox.log` 挪成 `toolbox.1.log`，其余依次后移，最旧的删掉。
    fn rotate_if_needed(&self, current: &Path, incoming: u64) -> std::io::Result<()> {
        let len = std::fs::metadata(current).map(|m| m.len()).unwrap_or(0);
        if len == 0 || len + incoming <= self.max_bytes {
            return Ok(());
        }

        // 先删最旧的，再从后往前挪，避免覆盖还没搬走的文件
        let _ = std::fs::remove_file(self.dir.join(format!("toolbox.{}.log", self.keep_files - 1)));
        for i in (1..self.keep_files - 1).rev() {
            let from = self.dir.join(format!("toolbox.{i}.log"));
            if from.exists() {
                let _ = std::fs::rename(&from, self.dir.join(format!("toolbox.{}.log", i + 1)));
            }
        }
        let _ = std::fs::rename(current, self.dir.join("toolbox.1.log"));
        Ok(())
    }
}

// ─────────────────────── 全局实例 ───────────────────────

static GLOBAL: OnceLock<LogStore> = OnceLock::new();

/// 初始化全局日志。重复调用只会保留第一次的实例（GUI 与 CLI 各调一次也无妨）。
pub fn init(dir: PathBuf) -> &'static LogStore {
    GLOBAL.get_or_init(|| LogStore::new(dir))
}

/// 按 `%APPDATA%\WinToolbox\logs` 初始化。目录不可解析时退化为仅内存。
pub fn init_default() -> Option<&'static LogStore> {
    match crate::paths::log_dir() {
        Ok(dir) => Some(init(dir)),
        Err(e) => {
            eprintln!("[toolbox] 日志目录不可用，日志只保留在内存以外无处可写: {e}");
            None
        }
    }
}

pub fn global() -> Option<&'static LogStore> {
    GLOBAL.get()
}

/// 没初始化时静默丢弃——CLI 的某些子命令不需要日志文件。
pub fn log(level: LogLevel, source: &str, message: impl Into<String>) {
    if let Some(store) = global() {
        store.record(level, source, message);
    }
}

pub fn debug(source: &str, message: impl Into<String>) {
    log(LogLevel::Debug, source, message);
}

pub fn info(source: &str, message: impl Into<String>) {
    log(LogLevel::Info, source, message);
}

pub fn warn(source: &str, message: impl Into<String>) {
    log(LogLevel::Warn, source, message);
}

pub fn error(source: &str, message: impl Into<String>) {
    log(LogLevel::Error, source, message);
}

/// 本地时间戳，`YYYY-MM-DD HH:MM:SS.mmm`。日志与导出配置共用同一个格式。
pub fn now_local() -> String {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;

    let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut st) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond, st.wMilliseconds
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> LogStore {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(name);
        let _ = std::fs::remove_dir_all(&dir);
        LogStore::new(dir)
    }

    #[test]
    fn records_get_increasing_seq_and_local_time() {
        let s = store("log-basic");
        let a = s.record(LogLevel::Info, "app", "第一条");
        let b = s.record(LogLevel::Error, "window-closer", "第二条");
        assert!(b.seq > a.seq);
        assert_eq!(a.level, LogLevel::Info);
        assert_eq!(b.source, "window-closer");
        // YYYY-MM-DD HH:MM:SS.mmm
        assert_eq!(a.time.len(), 23, "时间格式不对: {}", a.time);
        assert_eq!(&a.time[10..11], " ");
        assert_eq!(&a.time[4..5], "-");
        assert_eq!(s.last_seq(), b.seq);
    }

    #[test]
    fn query_filters_by_level_source_text_and_seq() {
        let s = store("log-query");
        s.record(LogLevel::Debug, "app", "启动");
        s.record(LogLevel::Info, "video-compressor", "扫描到 3 个文件");
        s.record(LogLevel::Warn, "host", "跳过一个文件");
        let last = s.record(LogLevel::Error, "video-compressor", "ffmpeg 退出码 -22");

        // 最低级别：info 及以上
        let out = s.query(&LogQuery {
            min_level: Some(LogLevel::Info),
            ..Default::default()
        });
        assert_eq!(out.len(), 3, "debug 应被过滤掉: {out:?}");

        // 来源
        let out = s.query(&LogQuery {
            source: Some("video-compressor".into()),
            ..Default::default()
        });
        assert_eq!(out.len(), 2);

        // 文本大小写不敏感
        let out = s.query(&LogQuery {
            text: Some("FFMPEG".into()),
            ..Default::default()
        });
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].seq, last.seq);

        // 增量
        let out = s.query(&LogQuery {
            after_seq: Some(last.seq - 1),
            ..Default::default()
        });
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn limit_keeps_newest_and_capacity_drops_oldest() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp/log-limit");
        let _ = std::fs::remove_dir_all(&dir);
        let s = LogStore::with_limits(dir, 3, DEFAULT_MAX_BYTES, DEFAULT_KEEP_FILES);

        for i in 0..5 {
            s.record(LogLevel::Info, "app", format!("第 {i} 条"));
        }
        let all = s.query(&LogQuery::default());
        assert_eq!(all.len(), 3, "环形缓冲应只留 3 条");
        assert!(all[2].message.contains("第 4 条"), "{:?}", all);

        let recent = s.query(&LogQuery {
            limit: Some(2),
            ..Default::default()
        });
        assert_eq!(recent.len(), 2);
        assert!(recent[1].message.contains("第 4 条"), "{:?}", recent);
    }

    #[test]
    fn writes_jsonl_file_and_rotates() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp/log-rotate");
        let _ = std::fs::remove_dir_all(&dir);
        // 阈值很小：写几条就会触发轮转
        let s = LogStore::with_limits(dir.clone(), 100, 200, 3);

        for i in 0..20 {
            s.record(LogLevel::Info, "app", format!("消息 {i} 填充填充填充填充填充填充"));
        }

        let current = dir.join(LOG_FILE);
        assert!(current.exists(), "当前日志文件应存在");
        let rotated = dir.join("toolbox.1.log");
        assert!(rotated.exists(), "应发生过轮转");

        // 文件总数不超过 keep_files
        let count = s.file_paths().len();
        assert!((1..=3).contains(&count), "文件数应为 1..=3，实际 {count}");

        // 每行都是合法 JSON，且是 LogRecord 形状
        let text = std::fs::read_to_string(&current).unwrap();
        let first = text.lines().next().expect("当前文件不应为空");
        let parsed: serde_json::Value = serde_json::from_str(first).unwrap();
        assert!(parsed["seq"].is_number());
        assert_eq!(parsed["source"], "app");
        assert!(parsed["level"].is_string());
    }

    /// 历史要从磁盘读回来，而且要跨过轮转文件、保持时间顺序。
    #[test]
    fn read_history_spans_rotated_files_in_time_order() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp/log-history");
        let _ = std::fs::remove_dir_all(&dir);
        let s = LogStore::with_limits(dir, 100, 260, 3);

        for i in 0..12 {
            s.record(
                LogLevel::Info,
                "app",
                format!("历史 {i} 填充填充填充填充填充填充填充"),
            );
        }
        assert!(s.file_paths().len() > 1, "应先发生轮转，再验证跨文件读取");

        let all = s.read_history(1000);
        assert!(all.len() >= 3, "应读回多条: {}", all.len());
        assert!(
            all.last().unwrap().message.contains("历史 11"),
            "最后一条应是最后写入的: {:?}",
            all.last()
        );
        // 时间顺序：前一条不应晚于后一条（同一秒内按写入顺序）
        for w in all.windows(2) {
            assert!(w[0].time <= w[1].time, "历史顺序错乱: {w:?}");
        }

        let limited = s.read_history(3);
        assert_eq!(limited.len(), 3);
        assert!(limited[2].message.contains("历史 11"));
    }

    #[test]
    fn clear_removes_memory_and_files() {        let s = store("log-clear");
        s.record(LogLevel::Info, "app", "会被清掉");
        assert!(!s.file_paths().is_empty());

        let removed = s.clear();
        assert!(!removed.is_empty(), "应删掉至少一个文件");
        assert!(s.query(&LogQuery::default()).is_empty());
        assert!(s.file_paths().is_empty());
    }

    /// 日志写盘失败不能影响调用方——这里用一个"文件占住目录名"的构造模拟失败。
    #[test]
    fn unwritable_dir_does_not_panic() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp/log-unwritable");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
        // 在应该是目录的位置放一个文件，create_dir_all 必然失败
        std::fs::write(&dir, b"not a directory").unwrap();

        let s = LogStore::new(dir);
        let rec = s.record(LogLevel::Info, "app", "仍然能记进内存");
        assert_eq!(rec.message, "仍然能记进内存");
        assert_eq!(s.query(&LogQuery::default()).len(), 1);
    }
}
