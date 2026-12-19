import {
  Fragment,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
} from "react";
import { api, formatError } from "@/lib/ipc";
import type {
  PluginSummary,
  Schedule,
  ScheduleTrigger,
  ScheduleView,
} from "@/lib/ipc";
import { useAppearance } from "@/lib/appearance-context";
import { useFeedback } from "@/components/Feedback";
import { Icon } from "@/components/Icon";
import { EmptyState } from "@/components/ui/EmptyState";
import { Segmented, type SegmentedItem } from "@/components/ui/Segmented";
import { Spinner } from "@/components/ui/Spinner";
import { Switch as SharedSwitch } from "@/components/ui/Switch";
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

/** 晨露工坊编辑器里的触发类型分段（与经典分支的两个按钮含义一致）。 */
const TRIGGER_ITEMS: SegmentedItem<"daily" | "interval">[] = [
  { id: "daily", label: "每天", icon: <Icon name="calendar" size={13} strokeWidth={1.8} /> },
  { id: "interval", label: "间隔", icon: <Icon name="clock" size={13} strokeWidth={1.8} /> },
];

/**
 * 「计划」页：给插件动作定时。
 *
 * 调度器在 Rust 侧（15 秒一轮、串行执行），这里只做增删改查与「立即执行」。
 * 危险动作必须在这里显式勾选授权——后端会拒，避免"建个任务"变成绕过确认闸的后门。
 */
export function SchedulesPage() {
  const { isLeafy } = useAppearance();
  const { toast, confirm } = useFeedback();

  const [views, setViews] = useState<ScheduleView[]>([]);
  const [plugins, setPlugins] = useState<PluginSummary[]>([]);
  const [draft, setDraft] = useState<Schedule | null>(null);
  const [argsText, setArgsText] = useState("");
  const [saving, setSaving] = useState(false);
  const [runningId, setRunningId] = useState<string | null>(null);
  const [deletingId, setDeletingId] = useState<string | null>(null);
  const [togglingId, setTogglingId] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [loaded, setLoaded] = useState(false);
  const [error, setError] = useState("");
  const [note, setNote] = useState("");

  /** 保存与「立即执行」共用同一把锁，沿用旧版 busy 的禁用范围。 */
  const busy = saving || runningId !== null;

  const aliveRef = useRef(true);
  const editorRef = useRef<HTMLDivElement | null>(null);

  const load = useCallback(async () => {
    try {
      const [v, p] = await Promise.all([api.scheduleList(), api.pluginsList()]);
      if (!aliveRef.current) return;
      setViews(v);
      setPlugins(p);
      setLoaded(true);
    } finally {
      if (aliveRef.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    aliveRef.current = true;
    load().catch((e) => {
      if (!aliveRef.current) return;
      setLoading(false);
      setError(formatError(e));
    });
    return () => {
      aliveRef.current = false;
    };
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

  /** 顶部摘要胶囊：只统计真实列表数据，不合成任何假数字。 */
  const stats = useMemo(
    () => ({
      total: views.length,
      enabled: views.filter((v) => v.schedule.enabled).length,
      danger: views.filter((v) => v.danger).length,
    }),
    [views]
  );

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

  /** 编辑区打开/切换目标时，把它带进视口（block: nearest，不抢滚动位置）。 */
  const editorOpen = draft !== null;
  const editorKey = draft?.id ?? "";
  useEffect(() => {
    if (!isLeafy || !editorOpen) return;
    editorRef.current?.scrollIntoView({ block: "nearest" });
  }, [isLeafy, editorOpen, editorKey]);

  const save = useCallback(async () => {
    if (!draft) return;
    setSaving(true);
    setError("");
    setNote("");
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
      if (!aliveRef.current) return;
      setDraft(null);
      setNote("任务已保存");
      if (isLeafy) toast("任务已保存", "success");
    } catch (e) {
      if (!aliveRef.current) return;
      const msg = formatError(e);
      setError(msg);
      if (isLeafy) toast(msg, "error");
    } finally {
      if (aliveRef.current) setSaving(false);
    }
  }, [draft, argsText, load, isLeafy, toast]);

  const remove = useCallback(
    async (s: Schedule) => {
      if (isLeafy) {
        const ok = await confirm({
          title: "删除这个定时任务？",
          message: `「${s.name}」会被移除，插件已保存的配置不受影响。`,
          confirmLabel: "删除任务",
          cancelLabel: "先留着",
          danger: true,
        });
        if (!ok || !aliveRef.current) return;
      } else if (!window.confirm(`删除定时任务「${s.name}」？插件配置不受影响。`)) {
        return;
      }
      setDeletingId(s.id);
      setError("");
      setNote("");
      try {
        await api.scheduleDelete(s.id);
        await load();
        if (!aliveRef.current) return;
        if (isLeafy) setDraft((cur) => (cur && cur.id === s.id ? null : cur));
        setNote("任务已删除");
        if (isLeafy) toast("任务已删除", "success");
      } catch (e) {
        if (!aliveRef.current) return;
        const msg = formatError(e);
        setError(msg);
        if (isLeafy) toast(msg, "error");
      } finally {
        if (aliveRef.current) setDeletingId(null);
      }
    },
    [load, isLeafy, confirm, toast]
  );

  const toggle = useCallback(
    async (s: Schedule, enabled: boolean) => {
      setTogglingId(s.id);
      setError("");
      setNote("");
      try {
        await api.scheduleToggle(s.id, enabled);
        await load();
        if (!aliveRef.current) return;
        if (isLeafy) {
          toast(enabled ? `已启用「${s.name}」` : `已停用「${s.name}」`, "success");
        }
      } catch (e) {
        if (!aliveRef.current) return;
        const msg = formatError(e);
        setError(msg);
        if (isLeafy) toast(msg, "error");
      } finally {
        if (aliveRef.current) setTogglingId(null);
      }
    },
    [load, isLeafy, toast]
  );

  const runNow = useCallback(
    async (s: ScheduleView) => {
      if (isLeafy) {
        if (s.danger) {
          const ok = await confirm({
            title: "立即执行危险动作？",
            message: `「${s.schedule.name}」是危险动作（${s.schedule.action}），将立即执行一次，可能影响文件或系统状态。`,
            confirmLabel: "立即执行",
            cancelLabel: "取消",
            danger: true,
          });
          if (!ok || !aliveRef.current) return;
        }
      } else if (
        s.danger &&
        !window.confirm(
          `「${s.schedule.name}」是危险动作（${s.schedule.action}），立即执行一次？`
        )
      ) {
        return;
      }
      setRunningId(s.schedule.id);
      setError("");
      setNote("");
      try {
        const out = await api.scheduleRunNow(s.schedule.id);
        if (!aliveRef.current) return;
        const msg = `已执行：${summarize(out)}`;
        setNote(msg);
        if (isLeafy) toast(msg, "success");
        await load();
      } catch (e) {
        if (!aliveRef.current) return;
        const msg = formatError(e);
        setError(msg);
        if (isLeafy) toast(msg, "error");
      } finally {
        if (aliveRef.current) setRunningId(null);
      }
    },
    [load, isLeafy, confirm, toast]
  );

  /** 晨露工坊编辑区：新建时出现在工具条下方，编辑时原地展开在对应任务卡后面。 */
  const renderLeafyEditor = (d: Schedule) => {
    const isExisting = Boolean(d.id);
    const mustAuthorize = danger && !d.allowDanger;
    return (
      <div
        key={d.id || "new"}
        id="lm-sc-editor"
        ref={editorRef}
        className="lm-sc-editor lm-glass"
        role="region"
        aria-label={isExisting ? "编辑任务" : "新建任务"}
      >
        <header className="lm-sc-editor-head">
          <div className="lm-sc-editor-heading">
            <span className="lm-sc-editor-icon" aria-hidden>
              <Icon name={isExisting ? "edit" : "plus"} size={17} strokeWidth={1.8} />
            </span>
            <div className="lm-sc-editor-text">
              <h3 className="lm-sc-editor-title">{isExisting ? "编辑任务" : "新建任务"}</h3>
              <p className="lm-sc-editor-sub">
                {isExisting
                  ? "调整后保存，新的安排会立即生效。"
                  : "把一个小动作交给时间，到点它会安静地完成。"}
              </p>
            </div>
          </div>
          <button
            type="button"
            className="lm-sc-iconbtn"
            aria-label="收起编辑"
            title="收起编辑"
            onClick={() => setDraft(null)}
            disabled={saving}
          >
            <Icon name="x" size={15} strokeWidth={1.8} />
          </button>
        </header>

        <div className="lm-sc-form">
          <div className="lm-sc-field">
            <label className="lm-sc-label" htmlFor="lm-sc-name">
              名称
            </label>
            <input
              id="lm-sc-name"
              className="lm-sc-input"
              value={d.name}
              placeholder="例如：每天 22:00 收获汇报"
              autoComplete="off"
              onChange={(e) => patch({ name: e.target.value })}
            />
          </div>

          <div className="lm-sc-field-grid">
            <div className="lm-sc-field">
              <label className="lm-sc-label" htmlFor="lm-sc-plugin">
                插件
              </label>
              <span className="lm-sc-select-wrap">
                <select
                  id="lm-sc-plugin"
                  className="lm-sc-input lm-sc-select"
                  value={d.pluginId}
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
                <Icon name="chevron" size={14} className="lm-sc-select-arrow" />
              </span>
            </div>

            <div className="lm-sc-field">
              <label className="lm-sc-label" htmlFor="lm-sc-action">
                动作
              </label>
              <span className="lm-sc-select-wrap">
                <select
                  id="lm-sc-action"
                  className="lm-sc-input lm-sc-select"
                  value={d.action}
                  onChange={(e) => patch({ action: e.target.value, allowDanger: false })}
                >
                  {actions.map((a) => (
                    <option key={a.name} value={a.name}>
                      {a.label}（{a.name}）
                    </option>
                  ))}
                </select>
                <Icon name="chevron" size={14} className="lm-sc-select-arrow" />
              </span>
            </div>
          </div>

          <div className="lm-sc-field">
            <span className="lm-sc-label" id="lm-sc-trigger-label">
              触发
            </span>
            <div className="lm-sc-trigger-row" role="group" aria-labelledby="lm-sc-trigger-label">
              <Segmented
                items={TRIGGER_ITEMS}
                value={d.trigger.kind}
                onChange={(next) => {
                  if (next === d.trigger.kind) return;
                  setTrigger(
                    next === "daily"
                      ? { kind: "daily", time: "22:00" }
                      : { kind: "interval", minutes: 60 }
                  );
                }}
                ariaLabel="触发类型"
              />
              {d.trigger.kind === "daily" ? (
                <span className="lm-sc-timewrap">
                  <input
                    className="lm-sc-input is-time"
                    type="time"
                    aria-label="每天触发时间"
                    value={d.trigger.time}
                    onChange={(e) => setTrigger({ kind: "daily", time: e.target.value })}
                  />
                  <span className="lm-sc-dim">每天到这个时刻执行一次</span>
                </span>
              ) : (
                <span className="lm-sc-inline">
                  <input
                    className="lm-sc-input is-num"
                    type="number"
                    min={1}
                    max={10080}
                    aria-label="间隔分钟数"
                    value={d.trigger.minutes}
                    onChange={(e) =>
                      setTrigger({ kind: "interval", minutes: Number(e.target.value) || 1 })
                    }
                  />
                  <span className="lm-sc-dim">分钟一次（1–10080）</span>
                </span>
              )}
            </div>
          </div>

          <div className="lm-sc-field">
            <label className="lm-sc-label" htmlFor="lm-sc-args">
              <span>参数覆盖</span>
              <span className="lm-sc-label-hint">留空 = 沿用插件已保存的配置（推荐）</span>
            </label>
            <textarea
              id="lm-sc-args"
              className="lm-sc-textarea"
              rows={4}
              spellCheck={false}
              placeholder={'{"mode":"folder", ...}'}
              value={argsText}
              onChange={(e) => setArgsText(e.target.value)}
            />
            <p className="lm-sc-field-hint">
              需要为这次计划单独指定参数时，填一段 JSON；不确定就留空。
            </p>
          </div>

          {danger && (
            <div className={`lm-sc-danger${d.allowDanger ? " is-allowed" : ""}`}>
              <label className="lm-sc-check">
                <input
                  className="lm-sc-check-input"
                  type="checkbox"
                  checked={d.allowDanger}
                  onChange={(e) => patch({ allowDanger: e.target.checked })}
                />
                <span className="lm-sc-check-box" aria-hidden>
                  <Icon name="check" size={12} strokeWidth={2.4} />
                </span>
                <span className="lm-sc-danger-text">
                  <strong className="lm-sc-danger-title">我确认这是危险动作</strong>
                  <span className="lm-sc-danger-desc">
                    允许它在无人值守时按计划执行；每次执行都会记一条警告日志。
                  </span>
                </span>
              </label>
              {!d.allowDanger && (
                <p className="lm-sc-danger-note" id="lm-sc-danger-note">
                  <Icon name="alert" size={13} strokeWidth={1.8} />
                  <span>勾选授权后才能保存这个危险任务。</span>
                </p>
              )}
            </div>
          )}

          <footer className="lm-sc-editor-foot">
            <p className="lm-sc-editor-tip">
              <Icon name="info" size={13} strokeWidth={1.7} />
              <span>应用需要在运行；每天的任务当天只跑一次，错过时刻会在当晚补一次。</span>
            </p>
            <div className="lm-sc-editor-actions">
              <button
                type="button"
                className="lm-sc-btn"
                onClick={() => setDraft(null)}
                disabled={saving}
              >
                取消
              </button>
              <button
                type="button"
                className={`lm-sc-btn is-primary${saving ? " is-busy" : ""}`}
                onClick={() => void save()}
                disabled={busy || mustAuthorize}
                title={mustAuthorize ? "请先勾选危险动作授权" : undefined}
                aria-describedby={mustAuthorize ? "lm-sc-danger-note" : undefined}
              >
                {saving ? <Spinner /> : <Icon name="save" size={14} strokeWidth={1.8} />}
                {saving ? "保存中…" : "保存任务"}
              </button>
            </div>
          </footer>
        </div>
      </div>
    );
  };

  /* ══════════════════════════════════════════════════════════════
   * 晨露工坊 · 计划页
   * ══════════════════════════════════════════════════════════════ */
  if (isLeafy) {
    const editingId = draft?.id ?? "";
    const newDraft = draft && !draft.id ? draft : null;
    const rowLocked = busy || deletingId !== null || togglingId !== null;
    return (
      <div className="lm-sc">
        {error && (
          <div className="lm-sc-alert is-error" role="alert">
            <span className="lm-sc-alert-icon" aria-hidden>
              <Icon name="alert" size={15} strokeWidth={1.8} />
            </span>
            <p className="lm-sc-alert-text">{error}</p>
            <button
              type="button"
              className="lm-sc-alert-close"
              aria-label="关闭错误提示"
              onClick={() => setError("")}
            >
              <Icon name="x" size={13} strokeWidth={1.9} />
            </button>
          </div>
        )}
        {note && (
          <div className="lm-sc-alert is-note" role="status">
            <span className="lm-sc-alert-icon" aria-hidden>
              <Icon name="check" size={15} strokeWidth={1.9} />
            </span>
            <p className="lm-sc-alert-text">{note}</p>
            <button
              type="button"
              className="lm-sc-alert-close"
              aria-label="关闭提示"
              onClick={() => setNote("")}
            >
              <Icon name="x" size={13} strokeWidth={1.9} />
            </button>
          </div>
        )}

        <div className="lm-sc-topbar lm-glass">
          <div className="lm-sc-summary" role="group" aria-label="任务摘要">
            <span className="lm-sc-pill is-total">
              <Icon name="calendar" size={14} strokeWidth={1.7} />
              <span>任务总数</span>
              <strong key={`total-${loaded ? "y" : "n"}-${stats.total}`} className="lm-sc-num">
                {loaded ? stats.total : "…"}
              </strong>
            </span>
            <span className="lm-sc-pill is-on">
              <span className="lm-sc-dot" aria-hidden />
              <span>已启用</span>
              <strong key={`on-${loaded ? "y" : "n"}-${stats.enabled}`} className="lm-sc-num">
                {loaded ? stats.enabled : "…"}
              </strong>
            </span>
            <span className={`lm-sc-pill is-danger${stats.danger > 0 ? "" : " is-clear"}`}>
              <Icon name="shield" size={14} strokeWidth={1.7} />
              <span>危险任务</span>
              <strong
                key={`danger-${loaded ? "y" : "n"}-${stats.danger}`}
                className="lm-sc-num"
              >
                {loaded ? stats.danger : "…"}
              </strong>
            </span>
          </div>
          <button
            type="button"
            className="lm-sc-primary"
            onClick={openNew}
            disabled={busy || !plugins.length}
            title={!plugins.length ? "还没有可用的插件动作" : undefined}
          >
            <Icon name="plus" size={15} strokeWidth={2} />
            <span>新建任务</span>
          </button>
        </div>

        {plugins.length === 0 ? (
          <p className="lm-sc-hint is-warn" role="note">
            <Icon name="info" size={13} strokeWidth={1.7} />
            <span>还没有可用的插件动作，暂时不能新建任务。到点执行由后台负责，应用需保持运行。</span>
          </p>
        ) : (
          <p className="lm-sc-hint">
            <Icon name="info" size={13} strokeWidth={1.7} />
            <span>到点由后台自动执行（应用需在运行）。每天的任务当天只跑一次，错过时刻后当晚补一次。</span>
          </p>
        )}

        {newDraft && renderLeafyEditor(newDraft)}

        {loading && views.length === 0 && !draft && (
          <div className="lm-sc-loading lm-glass" role="status">
            <Spinner />
            <span>正在读取计划…</span>
          </div>
        )}

        {!loading && loaded && views.length === 0 && !draft && (
          <div className="lm-sc-empty lm-glass">
            <EmptyState
              art="schedules"
              title="还没有安排"
              hint={
                plugins.length > 0
                  ? "把插件的某个动作交给时间：每天 22:00，或每隔几分钟，到点它会自己完成。"
                  : "先安装或启用插件，再回来安排也不迟。"
              }
            />
            <button
              type="button"
              className="lm-sc-primary"
              onClick={openNew}
              disabled={busy || !plugins.length}
              title={!plugins.length ? "还没有可用的插件动作" : undefined}
            >
              <Icon name="plus" size={15} strokeWidth={2} />
              <span>新建第一个任务</span>
            </button>
            {!plugins.length && (
              <p className="lm-sc-empty-note">
                <Icon name="info" size={13} strokeWidth={1.7} />
                <span>暂无可用的插件动作，新建任务已停用。</span>
              </p>
            )}
          </div>
        )}

        {views.length > 0 && (
          <div className="lm-sc-list">
            {views.map((v, index) => {
              const s = v.schedule;
              const editing = Boolean(editingId) && editingId === s.id;
              const tone = statusTone(s.lastStatus);
              const nextLabel = v.nextRun
                ? `下次：${v.nextRun}`
                : s.enabled
                  ? "下次：—"
                  : "下次：已停用";
              const argsLabel =
                s.args != null ? "使用任务自带的参数" : "使用插件已保存的配置";
              const runningThis = runningId === s.id;
              const deletingThis = deletingId === s.id;
              const togglingThis = togglingId === s.id;
              return (
                <Fragment key={s.id}>
                  <article
                    className={`lm-sc-card lm-glass${v.danger ? " is-danger" : ""}${
                      !s.enabled ? " is-off" : ""
                    }${editing ? " is-editing" : ""}`}
                    style={{ "--lm-i": Math.min(index, 6) } as CSSProperties}
                  >
                    <span className="lm-sc-icon" aria-hidden>
                      <Icon
                        name={v.danger ? "shield" : "clock"}
                        size={20}
                        strokeWidth={1.7}
                      />
                    </span>

                    <div className="lm-sc-main">
                      <div className="lm-sc-title-row">
                        <h3 className="lm-sc-name">{s.name}</h3>
                        {v.danger && (
                          <span className="lm-sc-badge is-danger">
                            <Icon name="shield" size={11} strokeWidth={1.9} />
                            <span>危险动作</span>
                          </span>
                        )}
                        {!s.enabled && <span className="lm-sc-badge is-off">已停用</span>}
                      </div>

                      <div className="lm-sc-facts">
                        <span className="lm-sc-fact is-trigger">
                          <Icon name="calendar" size={13} strokeWidth={1.7} />
                          <span>{v.triggerText}</span>
                        </span>
                        <span className={`lm-sc-fact is-next${!v.nextRun ? " is-off" : ""}`}>
                          <Icon name="clock" size={13} strokeWidth={1.7} />
                          <span>{nextLabel}</span>
                        </span>
                      </div>

                      <p className="lm-sc-meta">
                        <code className="lm-sc-code">{s.pluginId}</code>
                        <span className="lm-sc-meta-unit">
                          <span className="lm-sc-sep" aria-hidden>
                            ·
                          </span>
                          <code className="lm-sc-code">{s.action}</code>
                        </span>
                        <span className="lm-sc-meta-unit">
                          <span className="lm-sc-sep" aria-hidden>
                            ·
                          </span>
                          <span className="lm-sc-source">{argsLabel}</span>
                        </span>
                      </p>

                      <p className="lm-sc-history">
                        {s.lastRun ? (
                          <>
                            <span>上次：{s.lastRun}</span>
                            <span className={`lm-sc-status is-${tone}`}>
                              <Icon
                                name={tone === "ok" ? "check" : tone === "fail" ? "alert" : "clock"}
                                size={12}
                                strokeWidth={2}
                              />
                              <span>{statusText(s.lastStatus)}</span>
                            </span>
                          </>
                        ) : (
                          <span>还没执行过</span>
                        )}
                      </p>
                    </div>

                    <div className="lm-sc-side">
                      <div className="lm-sc-switch-row">
                        <span className="lm-sc-switch-spin" aria-hidden>
                          {togglingThis ? <Spinner /> : null}
                        </span>
                        <span className="lm-sc-switch-label">自动执行</span>
                        <SharedSwitch
                          checked={s.enabled}
                          onChange={(next) => void toggle(s, next)}
                          disabled={rowLocked}
                          label={s.name || "定时任务"}
                        />
                      </div>
                      <div className="lm-sc-actions">
                        <button
                          type="button"
                          className={`lm-sc-btn is-run${runningThis ? " is-busy" : ""}`}
                          onClick={() => void runNow(v)}
                          disabled={rowLocked}
                          title={v.danger ? "危险动作，执行前会再次确认" : `立即执行「${s.name}」`}
                        >
                          {runningThis ? (
                            <Spinner />
                          ) : (
                            <Icon name="play" size={12} strokeWidth={1.8} />
                          )}
                          <span>{runningThis ? "执行中…" : "立即执行"}</span>
                        </button>
                        <button
                          type="button"
                          className={`lm-sc-btn is-edit${editing ? " is-current" : ""}`}
                          onClick={() => openEdit(s)}
                          disabled={rowLocked}
                          aria-expanded={editing}
                          aria-controls={editing ? "lm-sc-editor" : undefined}
                        >
                          <Icon name="edit" size={13} strokeWidth={1.8} />
                          <span>编辑</span>
                        </button>
                        <button
                          type="button"
                          className={`lm-sc-btn is-danger${deletingThis ? " is-busy" : ""}`}
                          onClick={() => void remove(s)}
                          disabled={rowLocked}
                          title={`删除「${s.name}」`}
                        >
                          {deletingThis ? (
                            <Spinner />
                          ) : (
                            <Icon name="trash" size={13} strokeWidth={1.8} />
                          )}
                          <span>{deletingThis ? "删除中…" : "删除"}</span>
                        </button>
                      </div>
                    </div>
                  </article>
                  {editing && draft && renderLeafyEditor(draft)}
                </Fragment>
              );
            })}
          </div>
        )}
      </div>
    );
  }

  /* ══════════════════════════════════════════════════════════════
   * 经典分支：结构与类名保持原样
   * ══════════════════════════════════════════════════════════════ */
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

/** 把后端上次执行状态收敛成三种视觉语气：ok / fail / plain。 */
function statusTone(status: string | null): "ok" | "fail" | "plain" {
  if (status === "ok") return "ok";
  if (status && status.startsWith("failed")) return "fail";
  return "plain";
}

function summarize(out: unknown): string {
  if (out && typeof out === "object") {
    const msg = (out as { message?: unknown }).message;
    if (typeof msg === "string" && msg) return msg;
  }
  const text = JSON.stringify(out);
  return text.length > 120 ? `${text.slice(0, 120)}…` : text;
}

/** 开关，与设置页同款外观（独立页面，不跨页 import 组件）。仅经典分支使用。 */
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
