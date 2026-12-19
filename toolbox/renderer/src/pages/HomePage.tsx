import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, formatError, LEVEL_TEXT } from "@/lib/ipc";
import type { DoctorResult, LogRecord, PluginSummary } from "@/lib/ipc";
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
}

function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

export function HomePage({ onOpenLogs, onOpenPlugin, onOpenPlugins }: Props) {
  const [plugins, setPlugins] = useState<PluginSummary[]>([]);
  const [recent, setRecent] = useState<LogRecord[]>([]);
  const [logCount, setLogCount] = useState(0);
  const [logBytes, setLogBytes] = useState(0);
  const [doctor, setDoctor] = useState<DoctorResult | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    setError("");
    try {
      const [list, page] = await Promise.all([
        api.pluginsList(),
        api.logsQuery({ limit: RECENT }),
      ]);
      setPlugins(list);
      setRecent(page.records);
      // seq 是进程内自增序号，正好当"本次运行写了多少条"
      setLogCount(page.lastSeq);
      setLogBytes(page.totalBytes);
    } catch (e) {
      setError(formatError(e));
    }
  }, []);

  const runDoctor = useCallback(async () => {
    setBusy(true);
    try {
      setDoctor(await api.doctor());
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }, []);

  // 首屏：数据 + 一次自检。自检很快（本地探测），不必让用户先点一下
  useEffect(() => {
    void load();
    void runDoctor();
  }, [load, runDoctor]);

  // 插件状态可能被托盘菜单或插件页改动
  useEffect(() => {
    let stop: (() => void) | null = null;
    listen("plugins-changed", () => void load())
      .then((unlisten) => {
        stop = unlisten;
      })
      .catch(() => {});
    return () => stop?.();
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
