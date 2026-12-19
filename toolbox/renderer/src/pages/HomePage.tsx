import { useCallback, useEffect, useRef, useState } from "react";
import type { CSSProperties } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, formatError, LEVEL_TEXT } from "@/lib/ipc";
import type { DoctorResult, LogRecord, PluginSummary, ScheduleView } from "@/lib/ipc";
import { useAppearance } from "@/lib/appearance-context";
import { Icon } from "@/components/Icon";
import { Collapse } from "@/components/ui/Collapse";
import { Spinner } from "@/components/ui/Spinner";
import heroDawn from "@/assets/themes/leafy-mist/hero-dawn.png";
import heroMoon from "@/assets/themes/leafy-mist/hero-moon.png";
import "./HomePage.css";

/** 最近活动显示多少条。首页只给个观感，多了反而看不清。 */
const RECENT = 8;

interface Props {
  /** 点「查看全部」→ 日志页（清掉来源过滤） */
  onOpenLogs: () => void;
  /** 点某个插件 → 插件页并选中它 */
  onOpenPlugin: (id: string) => void;
  /** 点「插件」概览卡片 → 插件页（不指定插件） */
  onOpenPlugins: () => void;
  /** 点「计划」卡片 → 计划页 */
  onOpenSchedules: () => void;
}

/** 计划卡片的数据快照：读不到时只做占位，不阻塞首页其余部分。 */
interface ScheduleSummary {
  status: "loading" | "ready" | "error";
  total: number;
  enabled: number;
}

/** 自检项的人话名称。未知项回退原名，不吞信息。 */
const CHECK_LABELS: Record<string, string> = {
  windows: "系统版本",
  webview2: "界面组件 WebView2",
  data_dir: "数据目录可写",
  datadir: "数据目录可写",
  ffmpeg: "视频处理 FFmpeg",
  ffprobe: "媒体信息 FFprobe",
  adb: "手机连接 ADB",
};

function checkLabel(name: string): string {
  const key = name.toLowerCase().replace(/-/g, "_");
  if (CHECK_LABELS[key]) return CHECK_LABELS[key];
  if (key.startsWith("permission")) return "权限";
  return name;
}

/** 首屏 stagger 的延迟走 CSS 变量，不动真实数据的展示时机。 */
function lmDelay(ms: number): CSSProperties {
  return { "--lm-delay": ms } as CSSProperties;
}

function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

export function HomePage({ onOpenLogs, onOpenPlugin, onOpenPlugins, onOpenSchedules }: Props) {
  const { isLeafy } = useAppearance();
  const [plugins, setPlugins] = useState<PluginSummary[]>([]);
  const [recent, setRecent] = useState<LogRecord[]>([]);
  const [logCount, setLogCount] = useState(0);
  const [logBytes, setLogBytes] = useState(0);
  const [doctor, setDoctor] = useState<DoctorResult | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [schedules, setSchedules] = useState<ScheduleSummary>({
    status: "loading",
    total: 0,
    enabled: 0,
  });
  const [refreshing, setRefreshing] = useState(false);
  const [healthOpen, setHealthOpen] = useState(false);
  const [checkDone, setCheckDone] = useState(false);

  const aliveRef = useRef(true);
  const userToggledRef = useRef(false);
  const prevAttentionRef = useRef<boolean | null>(null);
  const doneTimerRef = useRef<number | null>(null);

  const load = useCallback(async (manual = false) => {
    if (manual) setRefreshing(true);
    setError("");
    // 计划数据只在晨露工坊首页需要（经典首页不发这个请求）；
    // 单独兜底：它读不到时只在计划卡片里显示占位态，不阻塞其余数据。
    const schedTask = isLeafy
      ? api.scheduleList().then(
          (items: ScheduleView[]) => {
            if (!aliveRef.current) return;
            setSchedules({
              status: "ready",
              total: items.length,
              enabled: items.filter((s) => s.schedule.enabled).length,
            });
          },
          () => {
            if (aliveRef.current) setSchedules({ status: "error", total: 0, enabled: 0 });
          }
        )
      : Promise.resolve();
    try {
      const [list, page] = await Promise.all([
        api.pluginsList(),
        api.logsQuery({ limit: RECENT }),
      ]);
      if (!aliveRef.current) return;
      setPlugins(list);
      setRecent(page.records);
      // seq 是进程内自增序号，正好当"本次运行写了多少条"
      setLogCount(page.lastSeq);
      setLogBytes(page.totalBytes);
      await schedTask;
    } catch (e) {
      if (aliveRef.current) setError(formatError(e));
    } finally {
      if (manual && aliveRef.current) setRefreshing(false);
    }
  }, [isLeafy]);

  const runDoctor = useCallback(async (manual = false) => {
    setBusy(true);
    if (manual) setCheckDone(false);
    try {
      const result = await api.doctor();
      if (!aliveRef.current) return;
      setDoctor(result);
      if (manual) {
        setCheckDone(true);
        if (doneTimerRef.current !== null) window.clearTimeout(doneTimerRef.current);
        doneTimerRef.current = window.setTimeout(() => {
          doneTimerRef.current = null;
          if (aliveRef.current) setCheckDone(false);
        }, 1800);
      }
    } catch (e) {
      if (aliveRef.current) setError(formatError(e));
    } finally {
      if (aliveRef.current) setBusy(false);
    }
  }, []);

  // 首屏：数据 + 一次自检。自检很快（本地探测），不必让用户先点一下
  useEffect(() => {
    aliveRef.current = true;
    void load();
    void runDoctor();
    return () => {
      aliveRef.current = false;
      if (doneTimerRef.current !== null) {
        window.clearTimeout(doneTimerRef.current);
        doneTimerRef.current = null;
      }
    };
  }, [load, runDoctor]);

  // 插件状态可能被托盘菜单或插件页改动
  useEffect(() => {
    let stop: (() => void) | null = null;
    let disposed = false;
    listen("plugins-changed", () => void load())
      .then((unlisten) => {
        if (disposed) {
          unlisten();
          return;
        }
        stop = unlisten;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      stop?.();
    };
  }, [load]);

  const stopPlugin = useCallback(
    async (id: string) => {
      try {
        await api.pluginStop(id);
        await load();
      } catch (e) {
        setError(formatError(e));
      }
    },
    [load]
  );

  const running = plugins.filter((p) => p.state.state === "running");
  const disabled = plugins.filter((p) => p.state.state === "disabled");
  const broken = plugins.filter((p) => p.state.state === "error");
  const failedChecks = doctor ? doctor.failedRequired.length : 0;
  const optionalMissing = doctor ? doctor.optionalMissing.length : 0;
  const attentionCount = failedChecks + optionalMissing;
  const doctorAttention = doctor !== null && (!doctor.healthy || optionalMissing > 0);

  // 健康度自动展开：首次结果按状态决定；之后仅在「异常状态」真的变化时调整，
  // 用户手动收起/展开过的选择会被保留。
  useEffect(() => {
    if (!isLeafy || !doctor) return;
    const prev = prevAttentionRef.current;
    prevAttentionRef.current = doctorAttention;
    if (prev === doctorAttention) return;
    if (prev === null) {
      if (!userToggledRef.current) setHealthOpen(doctorAttention);
    } else {
      userToggledRef.current = false;
      setHealthOpen(doctorAttention);
    }
  }, [doctor, doctorAttention, isLeafy]);

  const toggleHealth = useCallback(() => {
    userToggledRef.current = true;
    setHealthOpen((v) => !v);
  }, []);

  const handleEnvTile = useCallback(() => {
    userToggledRef.current = true;
    setHealthOpen(true);
    if (!busy) void runDoctor(true);
  }, [busy, runDoctor]);

  /* ── 经典外观：原 JSX 与行为保持不变 ── */
  if (!isLeafy) {
    return (
      <div className="hp">
        {error && <p className="hp-error">{error}</p>}

        <div className="hp-cards">
          <button className="hp-card" onClick={onOpenPlugins}>
            <span className="hp-card-label">插件</span>
            <span className="hp-card-value">{plugins.length}</span>
            <span className="hp-card-foot">
              {running.length > 0 ? `${running.length} 个运行中` : "没有在跑的插件"}
              {disabled.length > 0 && ` · ${disabled.length} 个已停用`}
              {broken.length > 0 && ` · ${broken.length} 个出错`}
            </span>
          </button>

          <button className="hp-card" onClick={onOpenLogs}>
            <span className="hp-card-label">日志</span>
            <span className="hp-card-value">{logCount}</span>
            <span className="hp-card-foot">
              本次运行 · 磁盘 {formatBytes(logBytes)}
            </span>
          </button>

          <div className={`hp-card is-static${doctor && !doctor.healthy ? " is-bad" : ""}`}>
            <span className="hp-card-label">环境</span>
            <span className="hp-card-value">
              {doctor ? (doctor.healthy ? "正常" : `${failedChecks} 项异常`) : "检查中…"}
            </span>
            <span className="hp-card-foot">
              {doctor
                ? doctor.optionalMissing.length > 0
                  ? `可选依赖缺 ${doctor.optionalMissing.length} 项`
                  : "必需依赖齐全"
                : "本地探测，不联网"}
            </span>
          </div>
        </div>

        <section className="hp-section">
          <div className="hp-section-head">
            <h2 className="hp-title">运行中插件</h2>
            <button className="hp-btn" onClick={() => void load()}>
              刷新
            </button>
          </div>

          {running.length === 0 ? (
            <p className="hp-hint">
              没有插件在运行。插件都是按需启动的——到「插件」页点开一个常驻插件，按「启动」。
            </p>
          ) : (
            <ul className="hp-running">
              {running.map((p) => (
                <li key={p.manifest.id}>
                  <button className="hp-running-main" onClick={() => onOpenPlugin(p.manifest.id)}>
                    <span className="hp-dot is-running" />
                    <span className="hp-name">{p.manifest.name}</span>
                    <span className="hp-dim">{p.manifest.id}</span>
                  </button>
                  <button className="hp-btn" onClick={() => void stopPlugin(p.manifest.id)}>
                    停止
                  </button>
                </li>
              ))}
            </ul>
          )}
        </section>

        <section className="hp-section">
          <div className="hp-section-head">
            <h2 className="hp-title">最近活动</h2>
            <button className="hp-btn" onClick={onOpenLogs}>
              查看全部
            </button>
          </div>

          {recent.length === 0 ? (
            <p className="hp-hint">本次运行还没有日志。</p>
          ) : (
            <ul className="hp-logs">
              {recent.map((r, i) => (
                <li key={`${r.seq}-${i}`} className={`is-${r.level}`}>
                  <span className="hp-log-time">{r.time}</span>
                  <span className={`hp-log-level is-${r.level}`}>
                    {LEVEL_TEXT[r.level] ?? r.level}
                  </span>
                  <span className="hp-log-source">{r.source}</span>
                  <span className="hp-log-msg">{r.message}</span>
                </li>
              ))}
            </ul>
          )}
        </section>

        <section className="hp-section">
          <div className="hp-section-head">
            <h2 className="hp-title">环境自检</h2>
            <button className="hp-btn" onClick={() => void runDoctor()} disabled={busy}>
              {busy ? "检查中…" : "重新检查"}
            </button>
          </div>

          {doctor ? (
            <ul className="hp-checks">
              {doctor.checks.map((c) => (
                <li key={c.name}>
                  <span
                    className={`hp-dot${c.ok ? " is-ok" : c.required ? " is-err" : " is-warn"}`}
                  />
                  <span className="hp-check-name">{c.name}</span>
                  <span className="hp-check-detail" title={c.detail}>
                    {c.detail}
                  </span>
                </li>
              ))}
            </ul>
          ) : (
            <p className="hp-hint">检查中…</p>
          )}
        </section>
      </div>
    );
  }

  /* ── 晨露工坊：翡翠主状态卡 + Bento 快捷卡 + 可折叠环境健康度 ── */
  const pluginDesc =
    error && plugins.length === 0
      ? "暂时读不到插件，点开看看"
      : plugins.length === 0
        ? "还没有插件入住"
        : [
            running.length > 0 ? `${running.length} 运行中` : "暂无运行中",
            disabled.length > 0 ? `${disabled.length} 已停用` : "",
            broken.length > 0 ? `${broken.length} 出错` : "",
          ]
            .filter(Boolean)
            .join(" · ");

  const scheduleValue =
    schedules.status === "ready" ? String(schedules.total) : schedules.status === "error" ? "计划" : "…";
  const scheduleDesc =
    schedules.status === "loading"
      ? "正在读取安排…"
      : schedules.status === "error"
        ? "暂时读不到计划，点开看看"
        : schedules.total === 0
          ? "还没有安排，去添一个吧"
          : schedules.enabled === schedules.total
            ? `全部 ${schedules.total} 项已启用`
            : `${schedules.enabled} 项已启用 · ${schedules.total - schedules.enabled} 项已停用`;

  const envValue =
    doctor === null
      ? "检查中…"
      : !doctor.healthy
        ? `${failedChecks} 项异常`
        : optionalMissing > 0
          ? "需关注"
          : "正常";
  const envDesc =
    doctor === null
      ? "本地探测，不联网"
      : !doctor.healthy
        ? optionalMissing > 0
          ? `另有 ${optionalMissing} 项可选缺失`
          : "展开看看哪里需要帮忙"
        : optionalMissing > 0
          ? `可选组件缺 ${optionalMissing} 项`
          : "必需与可选组件都齐备";

  const hasCritical = broken.length > 0 || (doctor !== null && !doctor.healthy);
  let heroTone: "live" | "ready" | "care" = "ready";
  let heroStatus = "一切就绪";
  let heroTitle = "一切就绪";
  let heroSub = "此刻没有常驻插件在跑，所有工具都在叶隙间待命。";
  if (hasCritical) {
    heroTone = "care";
    heroStatus = "需要照看";
    if (broken.length > 0 && failedChecks > 0) {
      heroTitle = `${broken.length} 个插件与 ${failedChecks} 项环境在等你`;
    } else if (broken.length > 0) {
      heroTitle = `${broken.length} 个插件在等你照看`;
    } else {
      heroTitle = `${failedChecks} 项环境在等你照看`;
    }
    heroSub =
      broken.length > 0
        ? "别着急，去插件页看一眼状态，重启一下通常就好。"
        : "展开下方环境健康度，里面写了该怎么做。";
  } else if (running.length > 0) {
    heroTone = "live";
    heroStatus = "运行中";
    heroTitle = `${running.length} 个常驻插件守候中`;
    heroSub = "它们正各司其职，你可以安心去做自己的事。";
  }

  const selfCheckText = doctor === null ? "检查中" : attentionCount === 0 ? "正常" : "需关注";
  const healthSummary =
    doctor === null ? "检查中…" : attentionCount === 0 ? "一切安好" : `${attentionCount} 项待处理`;
  const healthDesc =
    doctor === null
      ? "正在做一次本地自检，不联网。"
      : attentionCount === 0
        ? "必需组件齐全，可选组件也都在。"
        : !doctor.healthy && optionalMissing > 0
          ? `${failedChecks} 项必需检查未通过，另有 ${optionalMissing} 项可选组件缺失。`
          : !doctor.healthy
            ? `${failedChecks} 项必需检查未通过，展开看看建议。`
            : `${optionalMissing} 项可选组件未安装，不影响主要功能。`;

  return (
    <div className="lm-home">
      <header className="lm-home-head">
        <div className="lm-home-head-text">
          <h1 className="lm-home-title">主界面</h1>
          <p className="lm-home-subtitle">一切工具，正在叶隙间安静待命。</p>
        </div>
        <button
          type="button"
          className="lm-home-refresh"
          onClick={() => void load(true)}
          disabled={refreshing}
          aria-label="刷新首页数据"
          title="刷新"
        >
          {refreshing ? <Spinner /> : <Icon name="refresh" size={15} strokeWidth={1.8} />}
          <span>{refreshing ? "刷新中" : "刷新"}</span>
        </button>
      </header>

      {error && (
        <div className="lm-home-error" role="alert">
          <span className="lm-home-error-icon" aria-hidden>
            <Icon name="alert" size={16} strokeWidth={1.8} />
          </span>
          <span className="lm-home-error-text">
            <strong>有点小状况</strong>
            <span>{error}</span>
          </span>
          <button
            type="button"
            className="lm-home-error-close"
            aria-label="收起提示"
            onClick={() => setError("")}
          >
            <Icon name="x" size={15} strokeWidth={1.8} />
          </button>
        </div>
      )}

      <section
        className={`lm-home-hero lm-glass is-${heroTone}`}
        style={lmDelay(28)}
        aria-label="运行概览"
      >
        <img className="lm-home-hero-art is-dawn" src={heroDawn} alt="" aria-hidden draggable={false} />
        <img className="lm-home-hero-art is-moon" src={heroMoon} alt="" aria-hidden draggable={false} />
        <span className="lm-home-hero-scrim" aria-hidden />
        <div className="lm-home-hero-copy">
          <span className={`lm-home-hero-status is-${heroTone}`}>
            <span className="lm-home-hero-status-dot" aria-hidden />
            {heroStatus}
          </span>
          <h2 className="lm-home-hero-title">{heroTitle}</h2>
          <p className="lm-home-hero-sub">{heroSub}</p>
          <div className="lm-home-hero-pills">
            <span className="lm-home-hero-pill">
              <Icon name="plugins" size={14} strokeWidth={1.8} />
              <span>
                插件 <b>{plugins.length}</b>
              </span>
            </span>
            <span className="lm-home-hero-pill">
              <Icon name="shield" size={14} strokeWidth={1.8} />
              <span>
                自检 <b>{selfCheckText}</b>
              </span>
            </span>
            <span className="lm-home-hero-pill">
              <Icon name="logs" size={14} strokeWidth={1.8} />
              <span>
                本次日志 <b>{logCount}</b> 条
              </span>
            </span>
          </div>
        </div>
      </section>

      <div className="lm-home-bento-wrap">
        <div className="lm-home-bento">
          <button
            type="button"
            data-testid="bento-plugins"
            className={`lm-home-tile lm-glass is-emerald${broken.length > 0 ? " is-attention" : ""}`}
            style={lmDelay(46)}
            onClick={onOpenPlugins}
            title="打开插件页"
          >
            <span className="lm-home-tile-head">
              <span className="lm-home-tile-icon" aria-hidden>
                <Icon name="plugins" size={19} strokeWidth={1.7} />
              </span>
              <span className="lm-home-tile-title">插件</span>
            </span>
            <span className="lm-home-tile-value">
              {plugins.length}
              <small>个</small>
            </span>
            <span className="lm-home-tile-foot">
              <span className="lm-home-tile-desc">{pluginDesc}</span>
              <span className="lm-home-tile-arrow" aria-hidden>
                <Icon name="arrowRight" size={15} strokeWidth={1.8} />
              </span>
            </span>
            {broken.length > 0 && (
              <span
                key={`broken-${broken.length}`}
                className="lm-home-tile-badge"
                title={`${broken.length} 个插件出错`}
              >
                <span className="lm-home-tile-badge-dot" aria-hidden />
                {broken.length}
              </span>
            )}
          </button>

          <button
            type="button"
            data-testid="bento-schedules"
            className="lm-home-tile lm-glass is-mist"
            style={lmDelay(70)}
            onClick={onOpenSchedules}
            title="打开计划页"
          >
            <span className="lm-home-tile-head">
              <span className="lm-home-tile-icon" aria-hidden>
                <Icon name="calendar" size={19} strokeWidth={1.7} />
              </span>
              <span className="lm-home-tile-title">计划</span>
            </span>
            <span
              className={`lm-home-tile-value${
                schedules.status === "ready" ? "" : " is-word"
              }${schedules.status === "loading" ? " is-loading" : ""}`}
            >
              {schedules.status === "ready" ? (
                <>
                  {scheduleValue}
                  <small>项</small>
                </>
              ) : (
                scheduleValue
              )}
            </span>
            <span className="lm-home-tile-foot">
              <span className="lm-home-tile-desc">{scheduleDesc}</span>
              <span className="lm-home-tile-arrow" aria-hidden>
                <Icon name="arrowRight" size={15} strokeWidth={1.8} />
              </span>
            </span>
          </button>

          <button
            type="button"
            data-testid="bento-logs"
            className="lm-home-tile lm-glass is-peach"
            style={lmDelay(94)}
            onClick={onOpenLogs}
            title="打开日志页"
          >
            <span className="lm-home-tile-head">
              <span className="lm-home-tile-icon" aria-hidden>
                <Icon name="logs" size={19} strokeWidth={1.7} />
              </span>
              <span className="lm-home-tile-title">本次日志</span>
            </span>
            <span className="lm-home-tile-value">
              {logCount}
              <small>条</small>
            </span>
            <span className="lm-home-tile-foot">
              <span className="lm-home-tile-desc">
                {logCount === 0 ? "还没有日志" : "本次运行"} · 磁盘 {formatBytes(logBytes)}
              </span>
              <span className="lm-home-tile-arrow" aria-hidden>
                <Icon name="arrowRight" size={15} strokeWidth={1.8} />
              </span>
            </span>
          </button>

          <button
            type="button"
            data-testid="bento-health"
            className={`lm-home-tile lm-glass is-gold${doctorAttention ? " is-attention" : ""}`}
            style={lmDelay(118)}
            onClick={handleEnvTile}
            aria-expanded={healthOpen}
            aria-controls="lm-home-health-body"
            title="重新自检并查看环境健康度"
          >
            <span className="lm-home-tile-head">
              <span className="lm-home-tile-icon" aria-hidden>
                <Icon name="shield" size={19} strokeWidth={1.7} />
              </span>
              <span className="lm-home-tile-title">环境自检</span>
            </span>
            <span
              className={`lm-home-tile-value${
                doctor === null || !doctor.healthy || optionalMissing > 0 ? " is-word" : ""
              }`}
            >
              {envValue}
            </span>
            <span className="lm-home-tile-foot">
              <span className="lm-home-tile-desc">{envDesc}</span>
              <span className="lm-home-tile-arrow is-refresh" aria-hidden>
                <Icon name="refresh" size={14} strokeWidth={1.8} />
              </span>
            </span>
            {doctorAttention && attentionCount > 0 && (
              <span
                key={`env-${attentionCount}`}
                className="lm-home-tile-badge"
                title={`${attentionCount} 项待处理`}
              >
                <span className="lm-home-tile-badge-dot" aria-hidden />
                {attentionCount}
              </span>
            )}
          </button>
        </div>
      </div>

      <section
        className={`lm-home-health lm-glass${doctorAttention ? " is-attention" : ""}`}
        style={lmDelay(118)}
        aria-labelledby="lm-home-health-title"
      >
        <button
          type="button"
          data-testid="health-toggle"
          className="lm-home-health-head"
          aria-expanded={healthOpen}
          aria-controls="lm-home-health-body"
          onClick={toggleHealth}
        >
          <span className="lm-home-health-icon" aria-hidden>
            <Icon name={doctorAttention ? "alert" : "shield"} size={18} strokeWidth={1.7} />
          </span>
          <span className="lm-home-health-text">
            <span className="lm-home-health-heading">
              <span id="lm-home-health-title" className="lm-home-health-title">
                环境健康度
              </span>
              <span className="lm-home-health-sep" aria-hidden>
                ·
              </span>
              <span className="lm-home-health-summary">{healthSummary}</span>
            </span>
            <span className="lm-home-health-desc" title={healthDesc}>
              {healthDesc}
            </span>
          </span>
          {doctorAttention && attentionCount > 0 && (
            <span key={`health-${attentionCount}`} className="lm-home-health-badge">
              <span className="lm-home-health-badge-dot" aria-hidden />
              {attentionCount} 项待处理
            </span>
          )}
          <span
            className={`lm-home-health-chevron${healthOpen ? " is-open" : ""}`}
            aria-hidden
          >
            <Icon name="chevron" size={17} strokeWidth={1.8} />
          </span>
        </button>

        <Collapse open={healthOpen} id="lm-home-health-body">
          <div className="lm-home-health-body">
            <div className="lm-home-health-inner">
              {doctor ? (
                <ul className="lm-home-checks">
                  {doctor.checks.map((c) => {
                    const tone = c.ok ? "ok" : c.required ? "err" : "warn";
                    return (
                      <li key={c.name} className={`lm-home-check is-${tone}`}>
                        <span className="lm-home-check-mark" aria-hidden>
                          <Icon
                            name={c.ok ? "check" : c.required ? "x" : "alert"}
                            size={15}
                            strokeWidth={1.9}
                          />
                        </span>
                        <div className="lm-home-check-main">
                          <div className="lm-home-check-top">
                            <span className="lm-home-check-name">{checkLabel(c.name)}</span>
                            <span className="lm-home-check-state">
                              {c.ok ? "正常" : c.required ? "需处理" : "未安装"}
                            </span>
                          </div>
                          <span className="lm-home-check-detail" title={c.detail}>
                            {c.detail}
                          </span>
                          {!c.ok && c.hint && (
                            <span className="lm-home-check-hint">{c.hint}</span>
                          )}
                        </div>
                      </li>
                    );
                  })}
                </ul>
              ) : error ? (
                <p className="lm-home-health-note">
                  这次自检没有完成，点「重新检查」再试一次。
                </p>
              ) : (
                <ul className="lm-home-checks lm-home-checks-skeleton" aria-hidden>
                  {[0, 1, 2].map((i) => (
                    <li key={i} className="lm-home-check-skel">
                      <span className="lm-home-skel-dot" />
                      <span className="lm-home-skel-lines">
                        <span className="lm-home-skel-line" />
                        <span className="lm-home-skel-line is-short" />
                      </span>
                    </li>
                  ))}
                </ul>
              )}

              <div className="lm-home-health-foot">
                <span className="lm-home-health-foot-note">本地探测，不联网</span>
                <button
                  type="button"
                  className={`lm-home-recheck${checkDone ? " is-done" : ""}`}
                  onClick={() => void runDoctor(true)}
                  disabled={busy}
                >
                  {busy ? (
                    <>
                      <Spinner />
                      检查中…
                    </>
                  ) : checkDone ? (
                    <>
                      <Icon
                        name="check"
                        size={15}
                        strokeWidth={2}
                        className="lm-home-recheck-icon"
                      />
                      已重新检查
                    </>
                  ) : (
                    <>
                      <Icon
                        name="refresh"
                        size={15}
                        strokeWidth={1.8}
                        className="lm-home-recheck-icon"
                      />
                      重新检查
                    </>
                  )}
                </button>
              </div>
            </div>
          </div>
        </Collapse>
      </section>
    </div>
  );
}
