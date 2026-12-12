import { useCallback, useEffect, useRef, useState } from "react";
import { api, formatError, LEVEL_TEXT } from "@/lib/ipc";
import type { LogLevelName, LogPage, LogRecord } from "@/lib/ipc";
import "./LogsPage.css";

/** 视图里最多保留的行数。后端环形缓冲 2000 条，界面只展示最近这些。 */
const MAX_ROWS = 500;
/** 轮询间隔。日志不是实时监控，1.5 s 足够，也不会把 IPC 打满。 */
const POLL_MS = 1500;

const FILTERS: { id: "all" | LogLevelName; label: string }[] = [
  { id: "all", label: "全部" },
  { id: "debug", label: "调试" },
  { id: "info", label: "信息" },
  { id: "warn", label: "警告" },
  { id: "error", label: "错误" },
];

const RANK: Record<LogLevelName, number> = { debug: 0, info: 1, warn: 2, error: 3 };

type FilterId = (typeof FILTERS)[number]["id"];
type Mode = "live" | "history";

function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

/**
 * 历史记录在后端是按「全量」返回的，过滤在前端做。
 * 实时列表的过滤交给后端（内存里过滤更省事），两边行为保持一致。
 */
function filterRows(rows: LogRecord[], level: FilterId, text: string): LogRecord[] {
  const needle = text.trim().toLowerCase();
  return rows.filter((r) => {
    if (level !== "all" && RANK[r.level] < RANK[level]) return false;
    if (needle && !r.message.toLowerCase().includes(needle)) return false;
    return true;
  });
}

export function LogsPage({
  sourceFilter,
  onClearSource,
}: {
  /** 从插件概览带过来的来源过滤；null/undefined = 不过滤 */
  sourceFilter?: string | null;
  onClearSource?: () => void;
} = {}) {
  const [mode, setMode] = useState<Mode>("live");
  /** 本次运行的内存记录（增量追加） */
  const [live, setLive] = useState<LogRecord[]>([]);
  /** 从磁盘读回的历史 */
  const [history, setHistory] = useState<LogRecord[]>([]);
  const [level, setLevel] = useState<FilterId>("all");
  const [text, setText] = useState("");
  const [auto, setAuto] = useState(true);
  const [page, setPage] = useState<LogPage | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState("");

  /** 已拿到的最大 seq。增量轮询只从它往后取。 */
  const lastSeq = useRef(0);
  const listRef = useRef<HTMLDivElement | null>(null);
  /** 用户是否停在底部：在底部才自动跟随新日志，翻历史时不要抢滚动条。 */
  const pinned = useRef(true);

  const buildFilter = useCallback(
    (afterSeq?: number) => ({
      minLevel: level === "all" ? null : (level as LogLevelName),
      source: sourceFilter ?? null,
      text: text.trim() || null,
      afterSeq: afterSeq && afterSeq > 0 ? afterSeq : null,
      limit: MAX_ROWS,
    }),
    [level, sourceFilter, text]
  );

  const scrollToBottom = useCallback(() => {
    const el = listRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, []);

  /** 全量重取本次运行的日志：过滤条件变化、点刷新、清空之后用。 */
  const reloadLive = useCallback(async () => {
    setBusy(true);
    setError("");
    try {
      const p = await api.logsQuery(buildFilter());
      setLive(p.records);
      setPage(p);
      lastSeq.current = p.lastSeq;
      requestAnimationFrame(scrollToBottom);
    } catch (e) {
      setError(formatError(e));
    } finally {
      setBusy(false);
    }
  }, [buildFilter, scrollToBottom]);

  const reloadHistory = useCallback(async () => {
    setBusy(true);
    setError("");
    try {
      const rows = await api.logsHistory(MAX_ROWS);
      setHistory(rows);
      requestAnimationFrame(scrollToBottom);
    } catch (e) {
      setError(formatError(e));
    } finally {
      setBusy(false);
    }
  }, [scrollToBottom]);

  const reload = useCallback(async () => {
    if (mode === "history") await reloadHistory();
    else await reloadLive();
  }, [mode, reloadHistory, reloadLive]);

  // 切模式 / 改过滤条件 → 重取。历史模式不增量，直接整份读。
  useEffect(() => {
    void reload();
  }, [reload]);

  // 自动刷新：只在实时模式、只取新增记录，避免整表重建导致滚动位置乱跳
  useEffect(() => {
    if (!auto || mode !== "live") return;
    let stop = false;
    const timer = setInterval(async () => {
      try {
        const p = await api.logsQuery(buildFilter(lastSeq.current));
        if (stop) return;
        setPage(p);
        if (p.records.length === 0) return;
        lastSeq.current = p.lastSeq;
        setLive((prev) => [...prev, ...p.records].slice(-MAX_ROWS));
        if (pinned.current) requestAnimationFrame(scrollToBottom);
      } catch {
        // 轮询失败静默丢弃：下一轮再试，不值得为一次查询失败弹错
      }
    }, POLL_MS);
    return () => {
      stop = true;
      clearInterval(timer);
    };
  }, [auto, mode, buildFilter, scrollToBottom]);

  const clear = useCallback(async () => {
    if (!window.confirm("清空全部日志？内存记录与磁盘文件都会删除，无法恢复。")) return;
    setError("");
    setNote("");
    try {
      const removed = await api.logsClear();
      setNote(`已清空（删除 ${removed} 个文件）`);
      setHistory([]);
      await reloadLive();
    } catch (e) {
      setError(formatError(e));
    }
  }, [reloadLive]);

  const copyPath = useCallback(async () => {
    if (!page?.dir) return;
    try {
      await navigator.clipboard.writeText(page.dir);
      setNote("日志目录已复制");
    } catch {
      setNote(`复制失败，路径：${page.dir}`);
    }
  }, [page]);

  const onScroll = useCallback(() => {
    const el = listRef.current;
    if (!el) return;
    pinned.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
  }, []);

  const rows = mode === "live" ? live : filterRows(history, level, text);

  return (
    <div className="lp">
      <div className="lp-toolbar">
        <div className="lp-filters">
          {(
            [
              { id: "live" as Mode, label: "本次运行" },
              { id: "history" as Mode, label: "历史文件" },
            ]
          ).map((m) => (
            <button
              key={m.id}
              className={`lp-chip${mode === m.id ? " is-active" : ""}`}
              onClick={() => setMode(m.id)}
            >
              {m.label}
            </button>
          ))}
        </div>

        <div className="lp-filters">
          {FILTERS.map((f) => (
            <button
              key={f.id}
              className={`lp-chip${level === f.id ? " is-active" : ""}`}
              onClick={() => setLevel(f.id)}
            >
              {f.label}
            </button>
          ))}
        </div>

        <input
          className="lp-search"
          placeholder="搜索消息…"
          value={text}
          onChange={(e) => setText(e.target.value)}
          spellCheck={false}
        />

        <label className={`lp-toggle${mode === "history" ? " is-off" : ""}`}>
          <input
            type="checkbox"
            checked={auto && mode === "live"}
            disabled={mode === "history"}
            onChange={(e) => setAuto(e.target.checked)}
          />
          自动刷新
        </label>

        <button className="lp-btn" onClick={reload} disabled={busy}>
          {busy ? "读取中…" : "刷新"}
        </button>
        <button className="lp-btn is-danger" onClick={clear}>
          清空
        </button>
      </div>

      {sourceFilter && (
        <div className="lp-source-chip">
          <span>
            来源：<code>{sourceFilter}</code>
          </span>
          <button className="lp-link" onClick={onClearSource}>
            清除过滤 ✕
          </button>
        </div>
      )}

      <div className="lp-meta">
        <span className="lp-path" title={page?.dir ?? ""}>
          {page?.dir ? page.dir : "日志目录不可用（仅内存）"}
        </span>
        <span className="lp-meta-dim">
          {page ? `${page.files.length} 个文件 · ${formatBytes(page.totalBytes)}` : "—"}
        </span>
        <span className="lp-spacer" />
        <span className="lp-meta-dim">
          {rows.length} 条{mode === "history" ? "（磁盘）" : "（本次运行）"}
        </span>
        <button className="lp-link" onClick={copyPath} disabled={!page?.dir}>
          复制路径
        </button>
      </div>

      {error && <p className="lp-error">{error}</p>}
      {note && <p className="lp-note">{note}</p>}

      <div className="lp-list" ref={listRef} onScroll={onScroll}>
        {rows.length === 0 ? (
          <p className="lp-empty">
            {busy
              ? "读取中…"
              : mode === "history"
                ? "磁盘上还没有日志文件。"
                : "本次运行还没有日志。跑一次插件动作或刷新试试。"}
          </p>
        ) : (
          rows.map((r, i) => (
            <div key={`${mode}-${i}-${r.seq}`} className={`lp-row is-${r.level}`}>
              <span className="lp-time">{r.time}</span>
              <span className={`lp-level is-${r.level}`}>{LEVEL_TEXT[r.level] ?? r.level}</span>
              <span className="lp-source" title={r.source}>
                {r.source}
              </span>
              <span className="lp-msg">{r.message}</span>
            </div>
          ))
        )}
      </div>
    </div>
  );
}
