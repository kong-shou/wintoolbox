import { useCallback, useEffect, useRef, useState } from "react";
import { api, formatError, LEVEL_TEXT } from "@/lib/ipc";
import type { LogLevelName, LogPage, LogRecord } from "@/lib/ipc";
import { Icon, type IconName } from "@/components/Icon";
import { Segmented } from "@/components/ui/Segmented";
import { Switch } from "@/components/ui/Switch";
import { EmptyState } from "@/components/ui/EmptyState";
import { Spinner } from "@/components/ui/Spinner";
import { useFeedback } from "@/components/Feedback";
import { useAppearance } from "@/lib/appearance-context";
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

/** 级别筛选实际是「最低级别」：提示文案说清楚，避免误解成只看某一级。 */
const LEVEL_TIP: Record<"all" | LogLevelName, string> = {
  all: "显示全部级别",
  debug: "显示调试及以上（全部）",
  info: "显示信息及以上",
  warn: "显示警告及以上",
  error: "只显示错误",
};

const RANK: Record<LogLevelName, number> = { debug: 0, info: 1, warn: 2, error: 3 };

type FilterId = (typeof FILTERS)[number]["id"];
type Mode = "live" | "history";

const MODE_ITEMS: { id: Mode; label: string }[] = [
  { id: "live", label: "本次运行" },
  { id: "history", label: "历史文件" },
];

/** 晨露工坊空状态文案：加载中 / 历史为空 / 本次运行为空 / 筛选无结果。 */
interface EmptySpec {
  title: string;
  hint: string;
  action?: { label: string; icon: IconName; onClick: () => void };
}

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

/** 历史记录跨进程 seq 会重复（见后端 read_history 注释），所以索引要进 key。 */
function rowKey(mode: Mode, row: LogRecord, index: number): string {
  return mode === "live" ? `live:${row.seq}` : `history:${index}:${row.seq}`;
}

export function LogsPage({
  sourceFilter,
  onClearSource,
}: {
  /** 从插件概览带过来的来源过滤；null/undefined = 不过滤 */
  sourceFilter?: string | null;
  onClearSource?: () => void;
} = {}) {
  const { isLeafy } = useAppearance();
  const { toast, confirm } = useFeedback();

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
  /** 哪个视图已经完成过读取：避免首帧 / 刚切视图时先闪一下「还没有日志」。 */
  const [loadedMode, setLoadedMode] = useState<Mode | null>(null);
  /** 仅本轮增量拉取回来的 seq：只有它们挂载时播放 lm-log-in。 */
  const [freshSeqs, setFreshSeqs] = useState<Set<number>>(() => new Set());
  /** 晨露工坊的微反馈状态：复制 1.6s 微勾、刷新/清空成功微勾。 */
  const [copied, setCopied] = useState(false);
  const [refreshed, setRefreshed] = useState(false);
  const [clearing, setClearing] = useState(false);
  const [cleared, setCleared] = useState(false);

  /** 组件是否仍挂载：异步回调回来先看它，卸载后不再 setState。 */
  const alive = useRef(true);
  /** 已拿到的最大 seq。增量轮询只从它往后取。 */
  const lastSeq = useRef(0);
  const listRef = useRef<HTMLDivElement | null>(null);
  /** 用户是否停在底部：在底部才自动跟随新日志，翻历史时不要抢滚动条。 */
  const pinned = useRef(true);
  const rafRef = useRef<number | null>(null);
  const copyTimer = useRef<number | null>(null);
  const refreshTimer = useRef<number | null>(null);
  const clearTimer = useRef<number | null>(null);

  // 卸载清理：定时器、rAF 一个都不留。
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      if (rafRef.current !== null) {
        cancelAnimationFrame(rafRef.current);
        rafRef.current = null;
      }
      if (copyTimer.current !== null) {
        window.clearTimeout(copyTimer.current);
        copyTimer.current = null;
      }
      if (refreshTimer.current !== null) {
        window.clearTimeout(refreshTimer.current);
        refreshTimer.current = null;
      }
      if (clearTimer.current !== null) {
        window.clearTimeout(clearTimer.current);
        clearTimer.current = null;
      }
    };
  }, []);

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

  /** 合并同一帧里的多次贴底请求，并在卸载时能取消。 */
  const queueScrollToBottom = useCallback(() => {
    if (rafRef.current !== null) cancelAnimationFrame(rafRef.current);
    rafRef.current = requestAnimationFrame(() => {
      rafRef.current = null;
      if (alive.current) scrollToBottom();
    });
  }, [scrollToBottom]);

  /** 全量重取本次运行的日志：过滤条件变化、点刷新、清空之后用。 */
  const reloadLive = useCallback(async (): Promise<boolean> => {
    setBusy(true);
    setError("");
    try {
      const p = await api.logsQuery(buildFilter());
      if (!alive.current) return false;
      setFreshSeqs(new Set());
      pinned.current = true;
      setLive(p.records);
      setPage(p);
      lastSeq.current = p.lastSeq;
      queueScrollToBottom();
      return true;
    } catch (e) {
      if (alive.current) setError(formatError(e));
      return false;
    } finally {
      if (alive.current) {
        setBusy(false);
        setLoadedMode("live");
      }
    }
  }, [buildFilter, queueScrollToBottom]);

  const reloadHistory = useCallback(async (): Promise<boolean> => {
    setBusy(true);
    setError("");
    try {
      const rows = await api.logsHistory(MAX_ROWS);
      if (!alive.current) return false;
      setFreshSeqs(new Set());
      pinned.current = true;
      setHistory(rows);
      queueScrollToBottom();
      return true;
    } catch (e) {
      if (alive.current) setError(formatError(e));
      return false;
    } finally {
      if (alive.current) {
        setBusy(false);
        setLoadedMode("history");
      }
    }
  }, [queueScrollToBottom]);

  const reload = useCallback(async (): Promise<boolean> => {
    if (mode === "history") return reloadHistory();
    return reloadLive();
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
        if (stop || !alive.current) return;
        setPage(p);
        if (p.records.length === 0) return;
        lastSeq.current = p.lastSeq;
        setFreshSeqs(new Set(p.records.map((r) => r.seq)));
        setLive((prev) => [...prev, ...p.records].slice(-MAX_ROWS));
        if (pinned.current) queueScrollToBottom();
      } catch {
        // 轮询失败静默丢弃：下一轮再试，不值得为一次查询失败弹错
      }
    }, POLL_MS);
    return () => {
      stop = true;
      clearInterval(timer);
    };
  }, [auto, mode, buildFilter, queueScrollToBottom]);

  const clear = useCallback(async () => {
    if (isLeafy) {
      const ok = await confirm({
        title: "清空全部日志？",
        message: "本次运行的记录与磁盘上的日志文件都会被删除，无法恢复。",
        confirmLabel: "清空日志",
        cancelLabel: "先留着",
        danger: true,
      });
      if (!ok || !alive.current) return;
      if (clearTimer.current !== null) {
        window.clearTimeout(clearTimer.current);
        clearTimer.current = null;
      }
      setCleared(false);
      setClearing(true);
      setError("");
      setNote("");
      try {
        const removed = await api.logsClear();
        if (!alive.current) return;
        const msg = `已清空（删除 ${removed} 个文件）`;
        setNote(msg);
        setHistory([]);
        await reloadLive();
        if (!alive.current) return;
        setCleared(true);
        toast(msg, "success");
        clearTimer.current = window.setTimeout(() => {
          clearTimer.current = null;
          if (alive.current) setCleared(false);
        }, 1600);
      } catch (e) {
        if (!alive.current) return;
        setError(formatError(e));
        toast("清空日志失败，请稍后再试", "error");
      } finally {
        if (alive.current) setClearing(false);
      }
      return;
    }

    // 经典模式：保持原有行为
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
  }, [isLeafy, confirm, toast, reloadLive]);

  const copyPath = useCallback(async () => {
    if (!page?.dir) return;
    try {
      await navigator.clipboard.writeText(page.dir);
      if (!alive.current) return;
      if (!isLeafy) {
        setNote("日志目录已复制");
        return;
      }
      setNote("");
      toast("日志目录已复制", "success");
      if (copyTimer.current !== null) window.clearTimeout(copyTimer.current);
      setCopied(true);
      copyTimer.current = window.setTimeout(() => {
        copyTimer.current = null;
        if (alive.current) setCopied(false);
      }, 1600);
    } catch {
      if (!alive.current) return;
      setNote(`复制失败，路径：${page.dir}`);
      if (isLeafy) toast("复制失败，请手动选中路径复制", "error");
    }
  }, [page, isLeafy, toast]);

  const handleRefresh = useCallback(async () => {
    if (!isLeafy) {
      await reload();
      return;
    }
    if (refreshTimer.current !== null) {
      window.clearTimeout(refreshTimer.current);
      refreshTimer.current = null;
    }
    setRefreshed(false);
    setNote("");
    const ok = await reload();
    if (!ok || !alive.current) return;
    setRefreshed(true);
    refreshTimer.current = window.setTimeout(() => {
      refreshTimer.current = null;
      if (alive.current) setRefreshed(false);
    }, 1500);
  }, [isLeafy, reload]);

  const onScroll = useCallback(() => {
    const el = listRef.current;
    if (!el) return;
    pinned.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
  }, []);

  const changeMode = useCallback((next: Mode) => {
    // 切视图时第一屏是整批数据，不应让上一轮的「新行」再滑入一次
    setFreshSeqs(new Set());
    setMode(next);
  }, []);

  const rows = mode === "live" ? live : filterRows(history, level, text);
  const hasActiveFilter = level !== "all" || text.trim().length > 0 || Boolean(sourceFilter);

  const clearFilters = useCallback(() => {
    setLevel("all");
    setText("");
    if (sourceFilter) onClearSource?.();
  }, [sourceFilter, onClearSource]);

  let emptyState: EmptySpec;
  if (busy || loadedMode !== mode) {
    emptyState = {
      title: "正在读取日志…",
      hint: "稍等片刻，正在把记录整理出来。",
    };
  } else if (mode === "history") {
    if (history.length > 0 && hasActiveFilter) {
      emptyState = {
        title: "没有符合筛选的日志",
        hint: "换个级别或关键词，或者清除筛选后再看看。",
        action: { label: "清除筛选", icon: "refresh", onClick: clearFilters },
      };
    } else {
      emptyState = {
        title: "磁盘上还没有日志文件",
        hint: "等插件跑起来，历史会在这里慢慢累积。",
      };
    }
  } else if (hasActiveFilter) {
    emptyState = {
      title: "没有符合筛选的日志",
      hint: "换个级别或关键词，或者清除筛选后再看看。",
      action: { label: "清除筛选", icon: "refresh", onClick: clearFilters },
    };
  } else {
    emptyState = {
      title: "本次运行还没有日志",
      hint: "跑一次插件动作或刷新试试。",
    };
  }

  if (!isLeafy) {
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

  const refreshSpinner = busy && !clearing;
  const refreshDone = refreshed && !busy && !clearing;
  const autoOn = auto && mode === "live";

  return (
    <div className="lp lm-log-page">
      <section className="lm-log-toolbar lm-glass" aria-label="日志筛选与操作">
        <div className="lm-log-row is-main">
          <Segmented<Mode>
            items={MODE_ITEMS}
            value={mode}
            onChange={changeMode}
            ariaLabel="日志来源"
            size="sm"
            className="lm-log-seg"
          />

          <div className="lm-log-levels" role="group" aria-label="日志级别筛选">
            {FILTERS.map((f) => {
              const active = level === f.id;
              return (
                <button
                  key={f.id}
                  type="button"
                  className={`lm-log-chip is-${f.id}${active ? " is-active" : ""}`}
                  aria-pressed={active}
                  title={LEVEL_TIP[f.id]}
                  onClick={() => setLevel(f.id)}
                >
                  <span className="lm-log-chip-dot" aria-hidden />
                  {f.label}
                </button>
              );
            })}
          </div>

          <div
            className={`lm-log-auto${mode === "history" ? " is-off" : ""}${autoOn ? " is-on" : ""}`}
            title={
              mode === "history"
                ? "历史文件不会自动刷新"
                : autoOn
                  ? "正在自动获取新日志"
                  : "自动刷新已暂停"
            }
          >
            <span className="lm-log-live-dot" aria-hidden />
            <span className="lm-log-auto-label">自动刷新</span>
            <Switch
              checked={autoOn}
              onChange={setAuto}
              disabled={mode === "history"}
              label="自动刷新日志"
            />
          </div>
        </div>

        <div className="lm-log-row is-tools">
          <div className="lm-log-search">
            <span className="lm-log-search-icon" aria-hidden>
              <Icon name="search" size={15} />
            </span>
            <input
              type="search"
              className="lm-log-search-input"
              placeholder="搜索日志消息…"
              aria-label="搜索日志消息"
              value={text}
              onChange={(e) => setText(e.target.value)}
              spellCheck={false}
              autoComplete="off"
            />
            {text && (
              <button
                type="button"
                className="lm-log-search-clear"
                aria-label="清除搜索关键词"
                title="清除搜索"
                onClick={() => setText("")}
              >
                <Icon name="x" size={12} strokeWidth={2} />
              </button>
            )}
          </div>

          {sourceFilter && (
            <div className="lm-log-source" title={`只看来源：${sourceFilter}`}>
              <Icon name="plugins" size={13} />
              <span className="lm-log-source-label">来源</span>
              <code className="lm-log-source-code">{sourceFilter}</code>
              <button
                type="button"
                className="lm-log-source-clear"
                aria-label={`清除来源过滤 ${sourceFilter}`}
                title="清除来源过滤"
                onClick={() => onClearSource?.()}
              >
                <Icon name="x" size={11} strokeWidth={2} />
              </button>
            </div>
          )}

          <div className="lm-log-actions">
            <button
              type="button"
              className={`lm-log-btn is-refresh${refreshSpinner ? " is-busy" : ""}${
                refreshDone ? " is-done" : ""
              }`}
              onClick={() => void handleRefresh()}
              disabled={busy || clearing}
              title="重新读取日志"
            >
              {refreshSpinner ? (
                <Spinner />
              ) : refreshDone ? (
                <Icon
                  key="done"
                  name="check"
                  size={14}
                  strokeWidth={2}
                  className="lm-log-btn-check"
                />
              ) : (
                <Icon key="refresh" name="refresh" size={14} className="lm-log-btn-glyph" />
              )}
              <span>{refreshSpinner ? "读取中" : refreshDone ? "已刷新" : "刷新"}</span>
            </button>

            <button
              type="button"
              className={`lm-log-btn is-danger${clearing ? " is-busy" : ""}${
                cleared ? " is-done" : ""
              }`}
              onClick={() => void clear()}
              disabled={clearing}
              title="清空本次记录与磁盘日志"
            >
              {clearing ? (
                <Spinner />
              ) : cleared ? (
                <Icon
                  key="done"
                  name="check"
                  size={14}
                  strokeWidth={2}
                  className="lm-log-btn-check"
                />
              ) : (
                <Icon key="trash" name="trash" size={14} className="lm-log-btn-glyph" />
              )}
              <span>{clearing ? "清空中" : cleared ? "已清空" : "清空"}</span>
            </button>
          </div>
        </div>
      </section>

      <div className="lm-log-meta">
        <div className="lm-log-meta-path">
          <Icon name="folder" size={14} />
          <span className="lm-log-path" title={page?.dir ?? ""}>
            {page?.dir ? page.dir : "日志目录不可用（仅内存）"}
          </span>
        </div>
        <span className="lm-log-meta-files">
          {page ? `${page.files.length} 个文件 · ${formatBytes(page.totalBytes)}` : "—"}
        </span>
        <span
          className="lm-log-meta-count"
          title={mode === "history" ? "磁盘上的记录条数" : "本次运行的记录条数"}
        >
          <strong key={rows.length} className="lm-log-count-num">
            {rows.length}
          </strong>
          <span>条</span>
          <span className="lm-log-meta-kind">
            {mode === "history" ? "· 来自磁盘" : "· 本次运行"}
          </span>
        </span>
        <button
          type="button"
          className={`lm-log-copy${copied ? " is-copied" : ""}`}
          onClick={() => void copyPath()}
          disabled={!page?.dir}
          title={page?.dir ? "复制日志目录路径" : "暂无日志目录可复制"}
        >
          {copied ? (
            <Icon
              key="copied"
              name="check"
              size={13}
              strokeWidth={2}
              className="lm-log-copy-check"
            />
          ) : (
            <Icon key="copy" name="copy" size={13} />
          )}
          <span>{copied ? "已复制" : "复制路径"}</span>
        </button>
      </div>

      {error && (
        <div key={`err-${error}`} className="lm-log-banner is-error" role="alert">
          <Icon name="alert" size={15} />
          <span>{error}</span>
        </div>
      )}
      {note && (
        <div key={`note-${note}`} className="lm-log-banner is-note" role="status">
          <Icon name="check" size={15} strokeWidth={1.9} />
          <span>{note}</span>
        </div>
      )}

      <div className={`lm-log-list lm-glass${rows.length === 0 ? " is-empty" : ""}`}>
        {rows.length > 0 && (
          <div className="lm-log-head" aria-hidden>
            <span>时间</span>
            <span>级别</span>
            <span>来源</span>
            <span>消息</span>
          </div>
        )}
        <div
          className="lm-log-scroll"
          ref={listRef}
          onScroll={onScroll}
          tabIndex={0}
          role="region"
          aria-label="日志列表"
        >
          {rows.length === 0 ? (
            <div className="lm-log-empty-wrap">
              <EmptyState
                art="logs"
                compact
                title={emptyState.title}
                hint={emptyState.hint}
                action={emptyState.action}
                className="lm-log-empty"
              />
            </div>
          ) : (
            rows.map((r, i) => {
              const isNew = mode === "live" && freshSeqs.has(r.seq);
              return (
                <div
                  key={rowKey(mode, r, i)}
                  className={`lm-log-item is-${r.level}${isNew ? " is-new" : ""}`}
                >
                  <span className="lm-log-time">{r.time}</span>
                  <span className={`lm-log-badge is-${r.level}`}>
                    {LEVEL_TEXT[r.level] ?? r.level}
                  </span>
                  <span className="lm-log-src" title={r.source}>
                    {r.source}
                  </span>
                  <span className="lm-log-msg">{r.message}</span>
                </div>
              );
            })
          )}
        </div>
      </div>
    </div>
  );
}
