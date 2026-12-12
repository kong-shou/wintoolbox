import { useCallback, useEffect, useMemo, useState } from "react";
import { api, formatError } from "@/lib/ipc";
import type { PluginSummary, Schedule, ScheduleTrigger, ScheduleView } from "@/lib/ipc";
import "./SchedulesPage.css";

/** 新建任务的初始值。字段与后端 `Schedule::default()` 对齐。 */
const NEW_SCHEDULE: Schedule = {
  id: "",
  name: "",
  pluginId: "",
  action: "",
  args: null,
  trigger: { kind: "daily", time: "22:00" },
  enabled: true,
  allowDanger: false,
  lastRun: null,
  lastStatus: null,
  lastRunEpoch: null,
  lastRunDay: null,
};

/**
 * 「计划」页：给插件动作定时。
 *
 * 调度器在 Rust 侧（15 秒一轮、串行执行），这里只做增删改查与「立即执行」。
 * 危险动作必须在这里显式勾选授权——后端会拒，避免"建个任务"变成绕过确认闸的后门。
 */
export function SchedulesPage() {
  const [views, setViews] = useState<ScheduleView[]>([]);
  const [plugins, setPlugins] = useState<PluginSummary[]>([]);
  const [draft, setDraft] = useState<Schedule | null>(null);
  const [argsText, setArgsText] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [note, setNote] = useState("");

  const load = useCallback(async () => {
    const [v, p] = await Promise.all([api.scheduleList(), api.pluginsList()]);
    setViews(v);
    setPlugins(p);
  }, []);

  useEffect(() => {
    load().catch((e) => setError(formatError(e)));
  }, [load]);

  /** 可选动作：progress/cancel 是运行期动作，不值得排期（后端也会拒） */
  const actions = useMemo(() => {
    const p = plugins.find((x) => x.manifest.id === draft?.pluginId);
    return (p?.manifest.actions ?? []).filter(
      (a) => a.name !== "progress" && a.name !== "cancel"
    );
  }, [plugins, draft?.pluginId]);

  const action = actions.find((a) => a.name === draft?.action);
  const danger = Boolean(action?.danger);

  const openNew = useCallback(() => {
    const first = plugins.find((p) => p.manifest.actions.some((a) => a.name !== "progress"));
    const pluginId = first?.manifest.id ?? "";
    const firstAction =
      first?.manifest.actions.find((a) => !["progress", "cancel"].includes(a.name))?.name ?? "";
    setDraft({ ...NEW_SCHEDULE, pluginId, action: firstAction });
    setArgsText("");
    setError("");
    setNote("");
  }, [plugins]);

  const openEdit = useCallback((s: Schedule) => {
    setDraft({ ...s, args: s.args ?? null });
    setArgsText(s.args == null ? "" : JSON.stringify(s.args, null, 2));
    setError("");
    setNote("");
  }, []);

  const patch = useCallback((next: Partial<Schedule>) => {
    setDraft((cur) => (cur ? { ...cur, ...next } : cur));
  }, []);

  const setTrigger = useCallback((trigger: ScheduleTrigger) => {
    setDraft((cur) => (cur ? { ...cur, trigger } : cur));
  }, []);

  const save = useCallback(async () => {
    if (!draft) return;
    setBusy(true);
    setError("");
    try {
      let args: unknown = null;
      const text = argsText.trim();
      if (text) {
        try {
          args = JSON.parse(text);
        } catch (e) {
          throw new Error(`参数不是合法 JSON：${(e as Error).message}`);
        }
      }
      await api.scheduleSave({ ...draft, args });
      await load();
      setDraft(null);
      setNote("任务已保存");
    } catch (e) {
      setError(formatError(e));
    } finally {
      setBusy(false);
    }
  }, [draft, argsText, load]);

  const remove = useCallback(
    async (s: Schedule) => {
      if (!window.confirm(`删除定时任务「${s.name}」？插件配置不受影响。`)) return;
      try {
        await api.scheduleDelete(s.id);
        await load();
        setNote("任务已删除");
      } catch (e) {
        setError(formatError(e));
      }
    },
    [load]
  );

  const toggle = useCallback(
    async (s: Schedule, enabled: boolean) => {
      try {
        await api.scheduleToggle(s.id, enabled);
        await load();
      } catch (e) {
        setError(formatError(e));
      }
    },
    [load]
  );

  const runNow = useCallback(
    async (s: ScheduleView) => {
      if (
        s.danger &&
        !window.confirm(
          `「${s.schedule.name}」是危险动作（${s.schedule.action}），立即执行一次？`
        )
      ) {
        return;
      }
      setBusy(true);
      setError("");
      setNote("");
      try {
        const out = await api.scheduleRunNow(s.schedule.id);
        setNote(`已执行：${summarize(out)}`);
        await load();
      } catch (e) {
        setError(formatError(e));
      } finally {
        setBusy(false);
      }
    },
    [load]
  );

  return (
    <div className="sc">
      {error && <p className="sc-error">{error}</p>}
      {note && <p className="sc-note">{note}</p>}

      <div className="sc-toolbar">
        <p className="sc-hint">
          到点由后台自动执行（应用需在运行）。每天的任务当天只跑一次；错过时刻后当晚补一次。
        </p>
        <button className="sc-btn is-primary" onClick={openNew} disabled={busy || !plugins.length}>
          + 新建任务
        </button>
      </div>

      {views.length === 0 && !draft && (
        <div className="sc-empty">
          还没有定时任务。点右上角「新建任务」，把插件的某个动作挂到每天 22:00 或每隔 N 分钟。
        </div>
      )}

      {views.map((v) => (
        <div className="sc-card" key={v.schedule.id}>
          <div className="sc-card-head">
            <div className="sc-card-title">
              <span className="sc-name">{v.schedule.name}</span>
              {v.danger && <span className="sc-badge is-danger">危险动作</span>}
              {!v.schedule.enabled && <span className="sc-badge">已停用</span>}
            </div>
            <Switch
              checked={v.schedule.enabled}
              onChange={(next) => void toggle(v.schedule, next)}
            />
          </div>

          <p className="sc-meta">
            <code>{v.schedule.pluginId}</code> · <code>{v.schedule.action}</code> ·{" "}
            {v.triggerText}
            {v.nextRun ? ` · 下次：${v.nextRun}` : ""}
          </p>
          <p className="sc-meta is-dim">
            {v.schedule.lastRun
              ? `上次：${v.schedule.lastRun} · ${statusText(v.schedule.lastStatus)}`
              : "还没执行过"}
            {v.schedule.args != null ? " · 使用任务自带的参数" : " · 使用插件已保存的配置"}
          </p>

          <div className="sc-actions">
            <button className="sc-btn" onClick={() => void runNow(v)} disabled={busy}>
              立即执行
            </button>
            <button className="sc-btn" onClick={() => openEdit(v.schedule)} disabled={busy}>
              编辑
            </button>
            <button
              className="sc-btn is-danger"
              onClick={() => void remove(v.schedule)}
              disabled={busy}
            >
              删除
            </button>
          </div>
        </div>
      ))}

      {draft && (
        <div className="sc-card is-editing">
          <div className="sc-card-head">
            <div className="sc-card-title">
              <span className="sc-name">{draft.id ? "编辑任务" : "新建任务"}</span>
            </div>
          </div>

          <div className="sc-row">
            <label className="sc-label">名称</label>
            <input
              className="sc-input"
              value={draft.name}
              placeholder="例如：每天 22:00 收获汇报"
              onChange={(e) => patch({ name: e.target.value })}
            />
          </div>

          <div className="sc-row">
            <label className="sc-label">插件</label>
            <select
              className="sc-input"
              value={draft.pluginId}
              onChange={(e) => {
                const next = plugins.find((p) => p.manifest.id === e.target.value);
                const first =
                  next?.manifest.actions.find(
                    (a) => !["progress", "cancel"].includes(a.name)
                  )?.name ?? "";
                patch({ pluginId: e.target.value, action: first, allowDanger: false });
              }}
            >
              {plugins.map((p) => (
                <option key={p.manifest.id} value={p.manifest.id}>
                  {p.manifest.name}（{p.manifest.id}）
                </option>
              ))}
            </select>
            <select
              className="sc-input is-narrow"
              value={draft.action}
              onChange={(e) => patch({ action: e.target.value, allowDanger: false })}
            >
              {actions.map((a) => (
                <option key={a.name} value={a.name}>
                  {a.label}（{a.name}）
                </option>
              ))}
            </select>
          </div>

          <div className="sc-row">
            <label className="sc-label">触发</label>
            <div className="sc-seg">
              <button
                className={`sc-seg-item${draft.trigger.kind === "daily" ? " is-active" : ""}`}
                onClick={() => setTrigger({ kind: "daily", time: "22:00" })}
              >
                每天
              </button>
              <button
                className={`sc-seg-item${draft.trigger.kind === "interval" ? " is-active" : ""}`}
                onClick={() => setTrigger({ kind: "interval", minutes: 60 })}
              >
                间隔
              </button>
            </div>
            {draft.trigger.kind === "daily" ? (
              <input
                className="sc-input is-narrow"
                type="time"
                value={draft.trigger.time}
                onChange={(e) => setTrigger({ kind: "daily", time: e.target.value })}
              />
            ) : (
              <span className="sc-inline">
                <input
                  className="sc-input is-narrow"
                  type="number"
                  min={1}
                  max={10080}
                  value={draft.trigger.minutes}
                  onChange={(e) =>
                    setTrigger({ kind: "interval", minutes: Number(e.target.value) || 1 })
                  }
                />
                <span className="sc-dim">分钟（1–10080）</span>
              </span>
            )}
          </div>

          <div className="sc-row is-column">
            <label className="sc-label">
              参数覆盖
              <span className="sc-hint">留空 = 用插件已保存的配置（推荐）</span>
            </label>
            <textarea
              className="sc-textarea"
              rows={4}
              placeholder={'{"mode":"folder", ...}'}
              value={argsText}
              onChange={(e) => setArgsText(e.target.value)}
            />
          </div>

          {danger && (
            <div className="sc-row is-danger-row">
              <label className="sc-inline">
                <input
                  type="checkbox"
                  checked={draft.allowDanger}
                  onChange={(e) => patch({ allowDanger: e.target.checked })}
                />
                <span>
                  我确认这是危险动作，允许无人值守执行（每次执行都会写一条 warn 日志）
                </span>
              </label>
            </div>
          )}

          <div className="sc-actions">
            <button className="sc-btn is-primary" onClick={() => void save()} disabled={busy}>
              {busy ? "保存中…" : "保存"}
            </button>
            <button className="sc-btn" onClick={() => setDraft(null)} disabled={busy}>
              取消
            </button>
          </div>
        </div>
      )}
    </div>
  );
}

function statusText(status: string | null): string {
  if (!status) return "—";
  if (status === "ok") return "成功";
  if (status.startsWith("failed")) return `失败（${status.replace(/^failed:\s*/, "")}）`;
  return status;
}

function summarize(out: unknown): string {
  if (out && typeof out === "object") {
    const msg = (out as { message?: unknown }).message;
    if (typeof msg === "string" && msg) return msg;
  }
  const text = JSON.stringify(out);
  return text.length > 120 ? `${text.slice(0, 120)}…` : text;
}

/** 开关，与设置页同款外观（独立页面，不跨页 import 组件）。 */
function Switch({ checked, onChange }: { checked: boolean; onChange: (next: boolean) => void }) {
  return (
    <button
      className={`sc-switch${checked ? " is-on" : ""}`}
      role="switch"
      aria-checked={checked}
      onClick={() => onChange(!checked)}
    >
      <span className="sc-switch-knob" />
    </button>
  );
}
