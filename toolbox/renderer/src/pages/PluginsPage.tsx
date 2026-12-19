import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { api, formatError, LEVEL_TEXT, STATE_TEXT } from "@/lib/ipc";
import type { LogRecord, PluginDetail, PluginSummary, PreviewResult } from "@/lib/ipc";
import { normalizeFieldPath, SchemaForm } from "@/components/schema-form/SchemaForm";
import type { FieldErrors } from "@/components/schema-form/SchemaForm";
import type { FieldSchema } from "@/components/schema-form/types";
import { defaultsFromSchema, validateForm } from "@/components/schema-form/types";
import type { ObjectValue } from "@/components/schema-form/types";
import "./PluginsPage.css";

/** 配置里一个可接收拖放的路径字段（目前只看顶层的 path-picker）。 */
interface PathSlot {
  key: string;
  title: string;
  /** `directory` 表示目录字段，其余按文件处理 */
  format: string;
}

function pathSlots(schema: FieldSchema): PathSlot[] {
  return Object.entries(schema.properties ?? {})
    .filter(([, f]) => f.widget === "path-picker" && (f.type === "string" || !f.type))
    .map(([key, f]) => ({ key, title: f.title ?? key, format: f.format ?? "file" }));
}

/**
 * 危险动作的确认文案：插件给的 summary + 将要写入的路径。
 *
 * 只列前 10 项：批量任务可能有几百个文件，全列进 confirm 反而看不清重点；
 * 后面的用一行"还有 N 项"收尾，完整清单看动作返回的 JSON。
 */
function describePreview(label: string, pv: PreviewResult): string {
  const lines: string[] = [`危险动作：${label}`, "", pv.summary];
  if (pv.items.length > 0) {
    lines.push("", "将写入：");
    for (const item of pv.items.slice(0, 10)) lines.push(`  ${item.path}`);
    if (pv.items.length > 10) lines.push(`  …还有 ${pv.items.length - 10} 项`);
  }
  lines.push("", "确认执行？");
  return lines.join("\n");
}

/**
 * 从 IPC 错误里取出字段路径。
 *
 * 后端 `ErrorPayload.field` 形如 `targets[0].title`（Rust 侧拼的），
 * 这里归一化成 `targets.0.title` 与 SchemaForm 的 path 对齐，
 * 于是错误能标到具体控件上，而不是只在结果区丢一段文字。
 */
function fieldErrorsFrom(e: unknown): FieldErrors {
  if (!e || typeof e !== "object") return {};
  const { field, message } = e as { field?: string; message?: string };
  if (typeof field !== "string" || !field) return {};
  return { [normalizeFieldPath(field)]: message ?? "取值不合法" };
}

const CATEGORY_TEXT: Record<string, string> = {
  guard: "守卫",
  report: "报告",
  media: "媒体",
  input: "输入",
  system: "系统",
  other: "其他",
};

type View = "overview" | "config";

interface Props {
  /** 概览页「查看日志」：切到日志页并带上来源过滤 */
  onViewLogs: (id: string) => void;
  /** 从主界面点进来时预选的插件 id */
  focusId?: string | null;
}

export function PluginsPage({ onViewLogs, focusId }: Props) {
  const [plugins, setPlugins] = useState<PluginSummary[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [view, setView] = useState<View>("overview");
  const [detail, setDetail] = useState<PluginDetail | null>(null);
  const [form, setForm] = useState<ObjectValue>({});
  const [recentLogs, setRecentLogs] = useState<LogRecord[]>([]);
  const [menu, setMenu] = useState<{ x: number; y: number; id: string } | null>(null);
  const [error, setError] = useState("");
  const [fieldErrors, setFieldErrors] = useState<FieldErrors>({});

  const [saving, setSaving] = useState(false);
  const [savedAt, setSavedAt] = useState(0);
  const [running, setRunning] = useState<string | null>(null);
  const [progress, setProgress] = useState<number | null>(null);
  const [toggling, setToggling] = useState(false);
  const [result, setResult] = useState("");
  /** 正在拖文件进来：显示覆盖层（Tauri 原生拖放不会给 DOM 事件） */
  const [dragging, setDragging] = useState(false);

  const menuRef = useRef<HTMLDivElement | null>(null);

  const refreshList = useCallback(async () => {
    try {
      setPlugins(await api.pluginsList());
    } catch (e) {
      setError(formatError(e));
    }
  }, []);

  useEffect(() => {
    api
      .pluginsList()
      .then((list) => {
        setPlugins(list);
        if (list.length > 0) setSelected(list[0].manifest.id);
      })
      .catch((e) => setError(formatError(e)));
  }, []);

  // 从主界面点某个插件进来：选中它并停在概览页
  useEffect(() => {
    if (!focusId) return;
    setSelected(focusId);
    setView("overview");
  }, [focusId]);

  // 托盘「暂停所有插件」会改宿主里的状态，界面得跟着刷新，否则状态点骗人
  useEffect(() => {
    let stop: (() => void) | null = null;
    listen("plugins-changed", () => {
      void refreshList();
    })
      .then((unlisten) => {
        stop = unlisten;
      })
      .catch((e) => console.warn("[toolbox] 监听 plugins-changed 失败", e));
    return () => stop?.();
  }, [refreshList]);

  // 选中变化：拉详情 + 填表单
  useEffect(() => {
    if (!selected) return;
    setDetail(null);
    setResult("");
    setError("");
    setFieldErrors({});
    api
      .pluginDetail(selected)
      .then((d) => {
        setDetail(d);
        // 以 schema 默认值打底：老配置里没有的新字段（尤其是数组）不会变成
        // undefined 把表单渲染弄崩，也能直接看到默认值。
        const initial = {
          ...defaultsFromSchema(d.configSchema),
          ...(d.config && typeof d.config === "object" ? (d.config as ObjectValue) : {}),
        };
        setForm(initial);
      })
      .catch((e) => setError(formatError(e)));
  }, [selected]);

  /** 概览页的"最近日志"：只取这个插件的来源，最多 20 条 */
  const loadRecentLogs = useCallback(async (id: string) => {
    try {
      const page = await api.logsQuery({ source: id, limit: 20 });
      setRecentLogs(page.records);
    } catch {
      setRecentLogs([]);
    }
  }, []);

  useEffect(() => {
    if (!selected || view !== "overview") return;
    void loadRecentLogs(selected);
  }, [selected, view, loadRecentLogs]);

  // 点空白处/Esc 关右键菜单
  useEffect(() => {
    if (!menu) return;
    const close = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) setMenu(null);
    };
    const esc = (e: KeyboardEvent) => {
      if (e.key === "Escape") setMenu(null);
    };
    window.addEventListener("mousedown", close);
    window.addEventListener("keydown", esc);
    return () => {
      window.removeEventListener("mousedown", close);
      window.removeEventListener("keydown", esc);
    };
  }, [menu]);

  const handleFormChange = useCallback((next: ObjectValue) => {
    setForm(next);
    // 用户已在主动编辑：清掉字段错误，避免旧红框一直挂着
    setFieldErrors({});
    setResult("");
  }, []);

  /** 拖放事件只装一次，用 ref 读最新状态，避免每次渲染重订阅 */
  const dropRef = useRef({ view, detail, form });
  dropRef.current = { view, detail, form };

  /**
   * 把拖进来的路径填到"第一个空着的同类型 path-picker 字段"。
   *
   * 为什么按类型挑：拖放事件只给路径字符串，把目录填进「视频文件」不会立即报错，
   * 但运行时才炸，更难查。类型由后端 `path_probe` 判定。
   */
  const applyDrop = useCallback(
    async (paths: string[]) => {
      const cur = dropRef.current;
      if (!cur.detail || cur.view !== "config") {
        setResult("拖放用于插件配置页：先点「配置…」，再把文件拖进来");
        return;
      }
      const slots = pathSlots(cur.detail.configSchema);
      if (slots.length === 0) {
        setResult("这个插件没有可以接收路径的字段");
        return;
      }

      const next: ObjectValue = { ...cur.form };
      const filled: string[] = [];
      const unused: string[] = [];
      for (const path of paths) {
        const kind = await api.pathProbe(path);
        if (kind === "missing") {
          unused.push(`${path}（路径不存在）`);
          continue;
        }
        const wantDir = kind === "dir";
        const slot = slots.find(
          (s) =>
            (s.format === "directory") === wantDir &&
            !String(next[s.key] ?? "").trim()
        );
        if (!slot) {
          unused.push(`${path}（没有空着的${wantDir ? "目录" : "文件"}字段）`);
          continue;
        }
        next[slot.key] = path;
        filled.push(`${slot.title}：${path}`);
      }

      if (filled.length > 0) handleFormChange(next);
      const lines = [
        filled.length > 0 ? `已填入\n${filled.join("\n")}` : "",
        unused.length > 0 ? `未使用\n${unused.join("\n")}` : "",
      ].filter(Boolean);
      setResult(lines.join("\n\n"));
    },
    [handleFormChange]
  );

  useEffect(() => {
    let stop: (() => void) | null = null;
    getCurrentWebview()
      .onDragDropEvent((event) => {
        const p = event.payload;
        if (p.type === "enter" || p.type === "over") {
          setDragging(true);
        } else if (p.type === "leave") {
          setDragging(false);
        } else if (p.type === "drop") {
          setDragging(false);
          void applyDrop(p.paths);
        }
      })
      .then((unlisten) => {
        stop = unlisten;
      })
      .catch((e) => console.warn("[toolbox] 拖放监听不可用", e));
    return () => stop?.();
  }, [applyDrop]);

  const save = useCallback(async () => {
    if (!detail) return;
    const preErrors = validateForm(detail.configSchema, form);
    if (Object.keys(preErrors).length > 0) {
      setFieldErrors(preErrors);
      setResult(`保存失败：\n${Object.keys(preErrors).length} 个字段需要修正`);
      return;
    }
    setSaving(true);
    setFieldErrors({});
    try {
      await api.pluginConfigSet(detail.manifest.id, form);
      setSavedAt(Date.now());
      setResult("");
    } catch (e) {
      setResult(`保存失败：\n${formatError(e)}`);
      setFieldErrors(fieldErrorsFrom(e));
    } finally {
      setSaving(false);
    }
  }, [detail, form]);

  const toggleDaemon = useCallback(async () => {
    if (!detail || !detail.manifest.daemon) return;
    const stopping = detail.state.state === "running";
    setToggling(true);
    setResult("");
    try {
      const st = stopping
        ? await api.pluginStop(detail.manifest.id)
        : await api.pluginStart(detail.manifest.id);
      setDetail({ ...detail, state: st });
      setResult(`${stopping ? "已停止" : "已启动"}（状态：${st.state}）`);
      await refreshList();
      void loadRecentLogs(detail.manifest.id);
    } catch (e) {
      setResult(`${stopping ? "停止" : "启动"}失败：\n${formatError(e)}`);
    } finally {
      setToggling(false);
    }
  }, [detail, loadRecentLogs, refreshList]);

  const run = useCallback(
    async (action: string) => {
      if (!detail) return;
      const preErrors = validateForm(detail.configSchema, form);
      if (Object.keys(preErrors).length > 0) {
        setFieldErrors(preErrors);
        setResult(`执行失败：\n${Object.keys(preErrors).length} 个字段需要修正`);
        return;
      }

      const def = detail.manifest.actions.find((a) => a.name === action);

      // 危险动作先预演：插件的 preview() 零副作用，把"要写哪些文件"摆出来再让人点确认
      if (def?.danger) {
        try {
          const pv = await api.pluginPreview(detail.manifest.id, action, form);
          // 没有要动的文件就不必打断用户（例如"没有可处理的文件"）
          if (pv.items.length > 0 && !window.confirm(describePreview(def.label, pv))) {
            return;
          }
        } catch (e) {
          setResult(`预演失败：\n${formatError(e)}`);
          return;
        }
      }

      setRunning(action);
      setProgress(null);
      setResult("");
      setFieldErrors({});

      // 长动作期间轮询进度：后端动作在线程池执行（不卡 UI），但结果要等全部
      // 文件处理完才返回，轮询让用户看到当前百分比。
      // 判定依据是**插件自己声明了 progress 动作**，不要按插件 id/动作名硬编码。
      const hasProgress = detail.manifest.actions.some((a) => a.name === "progress");
      let timer: ReturnType<typeof setInterval> | null = null;
      if (hasProgress) {
        timer = setInterval(() => {
          api
            .pluginRunAction(detail.manifest.id, "progress", null)
            .then((p) => {
              const pct = (p as { percent?: unknown } | null)?.percent;
              if (typeof pct === "number") setProgress(pct);
            })
            .catch(() => {});
        }, 800);
      }

      try {
        const out = await api.pluginRunAction(detail.manifest.id, action, form);
        setResult(JSON.stringify(out, null, 2));
        await refreshList();
        void loadRecentLogs(detail.manifest.id);
      } catch (e) {
        setResult(`执行失败：\n${formatError(e)}`);
        setFieldErrors(fieldErrorsFrom(e));
      } finally {
        if (timer) clearInterval(timer);
        setProgress(null);
        setRunning(null);
      }
    },
    [detail, form, loadRecentLogs, refreshList]
  );

  const setEnabled = useCallback(
    async (id: string, enabled: boolean) => {
      setMenu(null);
      setError("");
      try {
        await api.pluginSetEnabled(id, enabled);
        await refreshList();
        if (selected === id) {
          setDetail(await api.pluginDetail(id));
        }
      } catch (e) {
        setError(formatError(e));
      }
    },
    [refreshList, selected]
  );

  const openDataDir = useCallback(async (id: string) => {
    setMenu(null);
    try {
      await api.pluginOpenDataDir(id);
    } catch (e) {
      setError(formatError(e));
    }
  }, []);

  /** 勾选「随工具箱启动」：只改设置，不动正在跑的实例 */
  const setAutostart = useCallback(
    async (id: string, enabled: boolean) => {
      setError("");
      try {
        await api.pluginSetAutostart(id, enabled);
        if (selected === id) setDetail(await api.pluginDetail(id));
        await refreshList();
      } catch (e) {
        setError(formatError(e));
      }
    },
    [refreshList, selected]
  );

  /** 左键：进概览页（不是直接跳表单——交接文档 §2.1 的交互要求） */
  const select = useCallback((id: string) => {
    setMenu(null);
    setSelected(id);
    setView("overview");
  }, []);

  const openConfig = useCallback((id: string) => {
    setMenu(null);
    setSelected(id);
    setView("config");
  }, []);

  /** 右键菜单的启动/停止：不依赖详情页是否已加载 */
  const toggleById = useCallback(
    async (id: string) => {
      setMenu(null);
      try {
        const summary = plugins.find((p) => p.manifest.id === id);
        if (summary?.state.state === "running") {
          await api.pluginStop(id);
        } else {
          await api.pluginStart(id);
        }
        await refreshList();
        if (selected === id) setDetail(await api.pluginDetail(id));
      } catch (e) {
        setError(formatError(e));
      }
    },
    [plugins, refreshList, selected]
  );

  /** 右键菜单的查看日志：切到日志页并带上来源过滤 */
  const viewLogs = useCallback(
    (id: string) => {
      setMenu(null);
      onViewLogs(id);
    },
    [onViewLogs]
  );

  if (error && plugins.length === 0) {
    return <p className="pp-error">{error}</p>;
  }

  if (plugins.length === 0) {
    return <p className="pp-hint">还没有注册任何插件。</p>;
  }

  const selectedSummary = plugins.find((p) => p.manifest.id === selected);
  const disabled = selectedSummary?.state.state === "disabled";

  return (
    <div className="pp-layout">
      <ul className="pp-list">
        {plugins.map((p) => (
          <li key={p.manifest.id}>
            <button
              className={`pp-item${selected === p.manifest.id ? " is-active" : ""}`}
              onClick={() => select(p.manifest.id)}
              onContextMenu={(e) => {
                e.preventDefault();
                setSelected(p.manifest.id);
                setMenu({ x: e.clientX, y: e.clientY, id: p.manifest.id });
              }}
            >
              <span className={`pp-dot is-${p.state.state}`} aria-hidden />
              <span className="pp-name">{p.manifest.name}</span>
              <span className={`pp-state is-${p.state.state}`}>
                {STATE_TEXT[p.state.state] ?? p.state.state}
              </span>
            </button>
          </li>
        ))}
      </ul>

      <section className="pp-detail">
        {error && <p className="pp-error">{error}</p>}

        {!detail ? (
          <p className="pp-hint">加载中…</p>
        ) : view === "overview" ? (
          <PluginOverview
            detail={detail}
            disabled={disabled}
            logs={recentLogs}
            toggling={toggling}
            onToggleDaemon={toggleDaemon}
            onOpenConfig={() => setView("config")}
            onOpenDir={() => openDataDir(detail.manifest.id)}
            onViewLogs={() => onViewLogs(detail.manifest.id)}
            onSetEnabled={(on) => setEnabled(detail.manifest.id, on)}
            onSetAutostart={(on) => void setAutostart(detail.manifest.id, on)}
            note={result}
          />
        ) : (
          <>
            <header className="pp-head">
              <div>
                <button className="pp-back" onClick={() => setView("overview")}>
                  ← 概览
                </button>
                <h2 className="pp-title">{detail.manifest.name}</h2>
                <p className="pp-meta">
                  {detail.manifest.id} · v{detail.manifest.version} ·{" "}
                  {detail.manifest.daemon ? "常驻型" : "一次性"}
                  {disabled && " · 已停用"}
                </p>
              </div>
              <div className="pp-actions">
                {!disabled && detail.manifest.daemon && (
                  <button
                    className="pp-btn is-primary"
                    disabled={toggling || (running !== null && running !== "cancel")}
                    onClick={toggleDaemon}
                  >
                    {toggling
                      ? detail.state.state === "running"
                        ? "停止中…"
                        : "启动中…"
                      : detail.state.state === "running"
                        ? "停止"
                        : "启动"}
                  </button>
                )}
                {!disabled &&
                  detail.manifest.actions
                    // progress 是压缩期间前端内部轮询用的，不渲染成按钮
                    .filter((a) => a.name !== "progress")
                    .map((a) => (
                      <button
                        key={a.name}
                        className={`pp-btn${a.danger ? " is-danger" : ""}`}
                        // 执行期间禁用其他按钮，但保留取消入口（否则长动作无法中断）
                        disabled={running !== null && a.name !== "cancel"}
                        onClick={() => run(a.name)}
                      >
                        {running === a.name
                          ? progress !== null
                            ? `执行中… ${progress}%`
                            : "执行中…"
                          : a.label}
                      </button>
                    ))}
                <button className="pp-btn" onClick={save} disabled={saving}>
                  {saving ? "保存中…" : Date.now() - savedAt < 2000 ? "已保存" : "保存"}
                </button>
              </div>
            </header>

            <div className="pp-card">
              <SchemaForm
                schema={detail.configSchema}
                value={form}
                onChange={handleFormChange}
                disabled={saving || running !== null}
                errors={fieldErrors}
              />

              {result && <pre className="pp-result">{result}</pre>}
            </div>
          </>
        )}
      </section>

      {menu &&
        (() => {
          const summary = plugins.find((p) => p.manifest.id === menu.id);
          const isDisabled = summary?.state.state === "disabled";
          const isRunning = summary?.state.state === "running";
          return (
            <div
              ref={menuRef}
              className="pp-menu"
              style={{ left: menu.x, top: menu.y }}
              role="menu"
            >
              <MenuItem label="配置…" onClick={() => openConfig(menu.id)} />
              <MenuItem
                label={isDisabled ? "启用" : "停用"}
                onClick={() => void setEnabled(menu.id, isDisabled)}
              />
              {summary?.manifest.daemon && (
                <MenuItem
                  label={isRunning ? "停止" : "启动"}
                  onClick={() => void toggleById(menu.id)}
                />
              )}
              <MenuItem label="查看日志" onClick={() => viewLogs(menu.id)} />
              <MenuItem label="在文件夹中显示" onClick={() => void openDataDir(menu.id)} />
            </div>
          );
        })()}

      {dragging && (
        <div className="pp-drop" aria-hidden>
          <div className="pp-drop-box">
            <strong>松开以填入路径</strong>
            <span>
              {view === "config"
                ? "文件进「文件」字段、目录进「目录」字段；只填还空着的那个"
                : "先打开某个插件的「配置…」，拖进来的路径才有地方放"}
            </span>
          </div>
        </div>
      )}
    </div>
  );
}

function MenuItem({ label, onClick }: { label: string; onClick: () => void }) {
  return (
    <button className="pp-menu-item" role="menuitem" onClick={onClick}>
      {label}
    </button>
  );
}

function PluginOverview({
  detail,
  disabled,
  logs,
  toggling,
  note,
  onToggleDaemon,
  onOpenConfig,
  onOpenDir,
  onViewLogs,
  onSetEnabled,
  onSetAutostart,
}: {
  detail: PluginDetail;
  disabled: boolean;
  logs: LogRecord[];
  toggling: boolean;
  note: string;
  onToggleDaemon: () => void;
  onOpenConfig: () => void;
  onOpenDir: () => void;
  onViewLogs: () => void;
  onSetEnabled: (enabled: boolean) => void;
  onSetAutostart: (enabled: boolean) => void;
}) {
  const m = detail.manifest;
  const running = detail.state.state === "running";

  return (
    <>
      <header className="pp-head">
        <div>
          <h2 className="pp-title">{m.name}</h2>
          <p className="pp-meta">
            {m.id} · v{m.version} · {CATEGORY_TEXT[m.category] ?? m.category} ·{" "}
            {m.daemon ? "常驻型" : "一次性"} · {m.concurrency === "exclusive" ? "独占" : "可并行"}
          </p>
        </div>
        <div className="pp-actions">
          {!disabled && m.daemon && (
            <button className="pp-btn is-primary" disabled={toggling} onClick={onToggleDaemon}>
              {toggling ? (running ? "停止中…" : "启动中…") : running ? "停止" : "启动"}
            </button>
          )}
          <button className="pp-btn" onClick={onOpenConfig}>
            配置…
          </button>
          <button className="pp-btn" onClick={onOpenDir}>
            在文件夹中显示
          </button>
          <button className="pp-btn" onClick={() => onSetEnabled(disabled)}>
            {disabled ? "启用" : "停用"}
          </button>
        </div>
      </header>

      {disabled && (
        <p className="pp-banner">
          这个插件已停用：仍保留在列表中，但启动与执行动作都会被拒绝。点右上角「启用」恢复。
        </p>
      )}
      {note && <pre className="pp-result">{note}</pre>}

      {m.daemon && (
        <div className="pp-card">
          <div className="pp-card-head">
            <span className="pp-card-title">启动行为</span>
            <span className="pp-card-note">只影响下次打开工具箱；已在跑的实例不会因此停下</span>
          </div>
          <div className="pp-switch-row">
            <div className="pp-switch-text">
              <span className="pp-switch-label">随工具箱启动</span>
              <span className="pp-switch-hint">
                {disabled
                  ? "插件当前已停用，自启暂不生效；启用后下次启动会按这个开关执行"
                  : "打开工具箱后自动启动这个常驻插件，不用每次手点「启动」"}
              </span>
            </div>
            <button
              className={`pp-switch${detail.autostart ? " is-on" : ""}`}
              role="switch"
              aria-checked={detail.autostart}
              onClick={() => onSetAutostart(!detail.autostart)}
            >
              <span className="pp-switch-knob" />
            </button>
          </div>
        </div>
      )}

      <div className="pp-card">
        <div className="pp-card-head">
          <span className="pp-card-title">动作</span>
          <span className="pp-card-note">配置界面由 config_schema 生成，前端无插件专属代码</span>
        </div>
        <ul className="pp-actions-list">
          {m.actions.map((a) => (
            <li key={a.name}>
              <span className="pp-action-name">{a.label}</span>
              <code className="pp-action-id">{a.name}</code>
              {a.danger && <span className="pp-tag is-danger">危险</span>}
              {a.requires_host && <span className="pp-tag">需宿主</span>}
            </li>
          ))}
        </ul>
      </div>

      <div className="pp-card">
        <div className="pp-card-head">
          <span className="pp-card-title">最近日志</span>
          <span className="pp-card-note">来源 = 插件 id，最多 20 条（本次运行）</span>
          <span className="pp-spacer" />
          <button className="pp-btn" onClick={onViewLogs}>
            查看全部
          </button>
        </div>
        {logs.length === 0 ? (
          <p className="pp-hint" style={{ margin: 0 }}>
            这个插件还没有产生日志。跑一次动作就有了。
          </p>
        ) : (
          <ul className="pp-logs">
            {logs.map((r, i) => (
              <li key={`${r.seq}-${i}`} className={`is-${r.level}`}>
                <span className="pp-log-time">{r.time.slice(11)}</span>
                <span className={`pp-log-level is-${r.level}`}>{LEVEL_TEXT[r.level] ?? r.level}</span>
                <span className="pp-log-msg">{r.message}</span>
              </li>
            ))}
          </ul>
        )}
      </div>
    </>
  );
}
