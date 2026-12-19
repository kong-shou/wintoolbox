import { useCallback, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { api, formatError, LEVEL_TEXT, STATE_TEXT } from "@/lib/ipc";
import type {
  ActionDef,
  LogRecord,
  PluginDetail,
  PluginSummary,
  PreviewResult,
} from "@/lib/ipc";
import { normalizeFieldPath, SchemaForm } from "@/components/schema-form/SchemaForm";
import type { FieldErrors } from "@/components/schema-form/SchemaForm";
import type { FieldSchema } from "@/components/schema-form/types";
import { defaultsFromSchema, validateForm } from "@/components/schema-form/types";
import type { ObjectValue } from "@/components/schema-form/types";
import { useAppearance } from "@/lib/appearance-context";
import { useFeedback } from "@/components/Feedback";
import { Icon, type IconName } from "@/components/Icon";
import { EmptyState } from "@/components/ui/EmptyState";
import { Segmented } from "@/components/ui/Segmented";
import type { SegmentedItem } from "@/components/ui/Segmented";
import { Spinner } from "@/components/ui/Spinner";
import { Switch } from "@/components/ui/Switch";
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

/** 晨露工坊的确认浮层用正文（标题里已有动作名，不必重复「危险动作：」）。 */
function previewBody(pv: PreviewResult): string {
  const lines: string[] = [];
  if (pv.summary) lines.push(pv.summary);
  if (pv.items.length > 0) {
    if (lines.length > 0) lines.push("");
    lines.push("将写入：");
    for (const item of pv.items.slice(0, 10)) lines.push(`  ${item.path}`);
    if (pv.items.length > 10) lines.push(`  …还有 ${pv.items.length - 10} 项`);
  }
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

type View = "overview" | "config" | "logs";
type NoteTone = "info" | "success" | "error";
type PluginStateName = PluginSummary["state"]["state"];
type CategoryTone = "emerald" | "blue" | "gold" | "peach" | "mint" | "neutral";

/** 晨露工坊：分类 → 图标块配色（全部走 tokens.css 语义色）。 */
function categoryTone(category: string): CategoryTone {
  switch (category) {
    case "guard":
      return "emerald";
    case "report":
      return "blue";
    case "media":
      return "gold";
    case "input":
      return "peach";
    case "system":
      return "mint";
    default:
      return "neutral";
  }
}

function categoryIcon(category: string): IconName {
  switch (category) {
    case "guard":
      return "shield";
    case "report":
      return "logs";
    case "media":
      return "image";
    case "input":
      return "edit";
    case "system":
      return "settings";
    default:
      return "plugins";
  }
}

function stateIcon(state: PluginStateName): IconName {
  switch (state) {
    case "error":
      return "alert";
    case "disabled":
      return "lock";
    case "finished":
      return "check";
    case "starting":
    case "stopping":
      return "clock";
    default:
      return "info";
  }
}

function clampPercent(value: number): number {
  if (!Number.isFinite(value)) return 0;
  return Math.max(0, Math.min(100, value));
}

function stateHint(detail: PluginDetail): string {
  const state = detail.state.state;
  if (state === "error" && detail.state.detail) {
    return `上次运行出错：${detail.state.detail}`;
  }
  switch (state) {
    case "running":
      return "正在后台守候，动作随时可以执行。";
    case "disabled":
      return "插件已停用，不会启动或执行动作。";
    case "starting":
      return "正在启动，请稍等片刻。";
    case "stopping":
      return "正在停止，稍后会安静下来。";
    case "finished":
      return "本次任务已经完成。";
    case "stopped":
      return detail.manifest.daemon
        ? "当前没有运行；需要时点上方「启动」。"
        : "等待按动作触发。";
    default:
      return "";
  }
}

/** 给人看的动作说明：manifest 只有标记，不编造插件内部细节。 */
function describeAction(action: ActionDef): string {
  if (action.name === "cancel") {
    return "请求中止正在执行的长动作，已完成的步骤不会回退。";
  }
  if (action.danger) {
    return action.requires_host
      ? "会改动文件，执行前先预演并请你确认；需要宿主环境配合。"
      : "会改动文件，执行前先预演并请你确认。";
  }
  return action.requires_host
    ? "按当前配置执行，需要宿主环境配合；结果会显示在这里。"
    : "按当前配置执行，结果会显示在这里。";
}

const PLUGIN_TABS: SegmentedItem<View>[] = [
  {
    id: "overview",
    label: "概览",
    icon: <Icon name="home" size={13} strokeWidth={1.8} />,
    testId: "plugin-tab-overview",
  },
  {
    id: "config",
    label: "配置",
    icon: <Icon name="settings" size={13} strokeWidth={1.8} />,
    testId: "plugin-tab-config",
  },
  {
    id: "logs",
    label: "日志",
    icon: <Icon name="logs" size={13} strokeWidth={1.8} />,
    testId: "plugin-tab-logs",
  },
];

interface Props {
  /** 概览页「查看日志」：切到日志页并带上来源过滤 */
  onViewLogs: (id: string) => void;
  /** 从主界面点进来时预选的插件 id */
  focusId?: string | null;
}

export function PluginsPage({ onViewLogs, focusId }: Props) {
  const { isLeafy } = useAppearance();
  const { toast, confirm } = useFeedback();

  const [plugins, setPlugins] = useState<PluginSummary[]>([]);
  const [listLoaded, setListLoaded] = useState(false);
  const [selected, setSelected] = useState<string | null>(null);
  const [view, setView] = useState<View>("overview");
  const [detail, setDetail] = useState<PluginDetail | null>(null);
  const [detailTick, setDetailTick] = useState(0);
  const [form, setForm] = useState<ObjectValue>({});
  const [recentLogs, setRecentLogs] = useState<LogRecord[]>([]);
  /** recentLogs 属于哪个插件；用于在切换插件时显示"读取中"而不是旧日志 */
  const [recentFor, setRecentFor] = useState<string | null>(null);
  const [tabLogs, setTabLogs] = useState<LogRecord[]>([]);
  const [logsBusy, setLogsBusy] = useState(false);
  const [menu, setMenu] = useState<{
    x: number;
    y: number;
    id: string;
    closing?: boolean;
  } | null>(null);
  const [error, setError] = useState("");
  const [fieldErrors, setFieldErrors] = useState<FieldErrors>({});

  const [saving, setSaving] = useState(false);
  const [savedAt, setSavedAt] = useState(0);
  const [savedFlash, setSavedFlash] = useState(false);
  const [running, setRunning] = useState<string | null>(null);
  const [progress, setProgress] = useState<number | null>(null);
  const [toggling, setToggling] = useState(false);
  const [toggleFlash, setToggleFlash] = useState(false);
  const [enabling, setEnabling] = useState(false);
  const [result, setResult] = useState("");
  const [noteTone, setNoteTone] = useState<NoteTone>("info");
  /** 正在拖文件进来：显示覆盖层（Tauri 原生拖放不会给 DOM 事件） */
  const [dragging, setDragging] = useState(false);
  /** 晨露工坊：拖放结束后的淡出尾巴 */
  const [dropClosing, setDropClosing] = useState(false);

  const menuRef = useRef<HTMLDivElement | null>(null);
  const selectedRef = useRef<string | null>(selected);
  selectedRef.current = selected;
  const initialFocusRef = useRef<string | null>(focusId ?? null);
  const aliveRef = useRef(true);
  const menuTimer = useRef<number | null>(null);
  const savedTimer = useRef<number | null>(null);
  const toggleTimer = useRef<number | null>(null);
  const dropTimer = useRef<number | null>(null);
  const logsReq = useRef(0);
  const recentReq = useRef(0);

  const note = useCallback((text: string, tone: NoteTone = "info") => {
    setResult(text);
    setNoteTone(tone);
  }, []);

  useEffect(() => {
    aliveRef.current = true;
    return () => {
      aliveRef.current = false;
      if (menuTimer.current !== null) window.clearTimeout(menuTimer.current);
      if (savedTimer.current !== null) window.clearTimeout(savedTimer.current);
      if (toggleTimer.current !== null) window.clearTimeout(toggleTimer.current);
      if (dropTimer.current !== null) window.clearTimeout(dropTimer.current);
    };
  }, []);

  const flashSaved = useCallback(() => {
    setSavedFlash(true);
    if (savedTimer.current !== null) window.clearTimeout(savedTimer.current);
    savedTimer.current = window.setTimeout(() => {
      savedTimer.current = null;
      if (aliveRef.current) setSavedFlash(false);
    }, 1800);
  }, []);

  const flashToggle = useCallback(() => {
    setToggleFlash(true);
    if (toggleTimer.current !== null) window.clearTimeout(toggleTimer.current);
    toggleTimer.current = window.setTimeout(() => {
      toggleTimer.current = null;
      if (aliveRef.current) setToggleFlash(false);
    }, 1500);
  }, []);

  const refreshList = useCallback(async () => {
    try {
      const list = await api.pluginsList();
      if (!aliveRef.current) return;
      setPlugins(list);
      setListLoaded(true);
      setSelected((cur) => {
        if (cur) return cur;
        const focus = initialFocusRef.current;
        if (focus && list.some((p) => p.manifest.id === focus)) return focus;
        return list.length > 0 ? list[0].manifest.id : null;
      });
    } catch (e) {
      if (aliveRef.current) {
        setError(formatError(e));
        setListLoaded(true);
      }
    }
  }, []);

  useEffect(() => {
    void refreshList();
  }, [refreshList]);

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
    let alive = true;
    setDetail(null);
    note("", "info");
    setError("");
    setFieldErrors({});
    setSavedFlash(false);
    setToggleFlash(false);
    setRecentFor(null);
    setTabLogs([]);
    setLogsBusy(false);
    logsReq.current += 1;
    recentReq.current += 1;
    if (savedTimer.current !== null) {
      window.clearTimeout(savedTimer.current);
      savedTimer.current = null;
    }
    if (toggleTimer.current !== null) {
      window.clearTimeout(toggleTimer.current);
      toggleTimer.current = null;
    }
    api
      .pluginDetail(selected)
      .then((d) => {
        if (!alive) return;
        setDetail(d);
        // 以 schema 默认值打底：老配置里没有的新字段（尤其是数组）不会变成
        // undefined 把表单渲染弄崩，也能直接看到默认值。
        const initial = {
          ...defaultsFromSchema(d.configSchema),
          ...(d.config && typeof d.config === "object" ? (d.config as ObjectValue) : {}),
        };
        setForm(initial);
      })
      .catch((e) => {
        if (alive) setError(formatError(e));
      });
    return () => {
      alive = false;
    };
  }, [selected, detailTick, note]);

  /** 概览页的"最近日志"：只取这个插件的来源，最多 20 条 */
  const loadRecentLogs = useCallback(async (id: string) => {
    const req = ++recentReq.current;
    try {
      const page = await api.logsQuery({ source: id, limit: 20 });
      if (!aliveRef.current || req !== recentReq.current) return;
      setRecentLogs(page.records);
      setRecentFor(id);
    } catch {
      if (aliveRef.current && req === recentReq.current) {
        setRecentLogs([]);
        setRecentFor(id);
      }
    }
  }, []);

  /** 晨露工坊的日志分区：当前插件最近 50 条 */
  const loadTabLogs = useCallback(async (id: string) => {
    const req = ++logsReq.current;
    setLogsBusy(true);
    try {
      const page = await api.logsQuery({ source: id, limit: 50 });
      if (!aliveRef.current || req !== logsReq.current) return;
      setTabLogs(page.records);
    } catch {
      if (aliveRef.current && req === logsReq.current) setTabLogs([]);
    } finally {
      if (aliveRef.current && req === logsReq.current) setLogsBusy(false);
    }
  }, []);

  useEffect(() => {
    if (!selected || view !== "overview") return;
    void loadRecentLogs(selected);
  }, [selected, view, loadRecentLogs]);

  useEffect(() => {
    if (!selected || view !== "logs") return;
    void loadTabLogs(selected);
  }, [selected, view, loadTabLogs]);

  const changeView = useCallback((next: View) => {
    if (next === "logs") setLogsBusy(true);
    setView(next);
  }, []);

  const closeMenu = useCallback(() => {
    if (!isLeafy) {
      setMenu(null);
      return;
    }
    setMenu((prev) => (prev ? (prev.closing ? prev : { ...prev, closing: true }) : prev));
    if (menuTimer.current === null) {
      menuTimer.current = window.setTimeout(() => {
        menuTimer.current = null;
        if (aliveRef.current) setMenu(null);
      }, 140);
    }
  }, [isLeafy]);

  // 点空白处/Esc 关右键菜单
  useEffect(() => {
    if (!menu) return;
    const close = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) closeMenu();
    };
    const esc = (e: KeyboardEvent) => {
      if (e.key === "Escape") closeMenu();
    };
    window.addEventListener("mousedown", close);
    window.addEventListener("keydown", esc);
    return () => {
      window.removeEventListener("mousedown", close);
      window.removeEventListener("keydown", esc);
    };
  }, [menu, closeMenu]);

  const openMenu = useCallback(
    (event: React.MouseEvent, id: string) => {
      event.preventDefault();
      if (menuTimer.current !== null) {
        window.clearTimeout(menuTimer.current);
        menuTimer.current = null;
      }
      setSelected(id);
      if (!isLeafy) {
        setMenu({ x: event.clientX, y: event.clientY, id });
        return;
      }
      const width = 200;
      const height = 210;
      const pad = 8;
      const x = Math.max(pad, Math.min(event.clientX, window.innerWidth - width - pad));
      const y = Math.max(pad, Math.min(event.clientY, window.innerHeight - height - pad));
      setMenu({ x, y, id });
    },
    [isLeafy]
  );

  const handleFormChange = useCallback((next: ObjectValue) => {
    setForm(next);
    // 用户已在主动编辑：清掉字段错误，避免旧红框一直挂着
    setFieldErrors({});
    setResult("");
    setNoteTone("info");
  }, []);

  /** 拖放事件只装一次，用 ref 读最新状态，避免每次渲染重订阅 */
  const dropRef = useRef({ view, detail, form, isLeafy });
  dropRef.current = { view, detail, form, isLeafy };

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
        note(
          cur.isLeafy
            ? "拖放用于配置分区：先切到「配置」，再把文件拖进来"
            : "拖放用于插件配置页：先点「配置…」，再把文件拖进来",
          "info"
        );
        return;
      }
      const slots = pathSlots(cur.detail.configSchema);
      if (slots.length === 0) {
        note("这个插件没有可以接收路径的字段", "info");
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
      note(
        lines.join("\n\n"),
        filled.length > 0 ? (unused.length > 0 ? "info" : "success") : "error"
      );
    },
    [handleFormChange, note]
  );

  useEffect(() => {
    let stop: (() => void) | null = null;
    const begin = () => {
      if (dropTimer.current !== null) {
        window.clearTimeout(dropTimer.current);
        dropTimer.current = null;
      }
      setDropClosing(false);
      setDragging(true);
    };
    const finish = () => {
      setDragging(false);
      if (!dropRef.current.isLeafy || dropTimer.current !== null) return;
      setDropClosing(true);
      dropTimer.current = window.setTimeout(() => {
        dropTimer.current = null;
        if (aliveRef.current) setDropClosing(false);
      }, 160);
    };
    getCurrentWebview()
      .onDragDropEvent((event) => {
        const p = event.payload;
        if (p.type === "enter" || p.type === "over") {
          begin();
        } else if (p.type === "leave") {
          finish();
        } else if (p.type === "drop") {
          finish();
          void applyDrop(p.paths);
        }
      })
      .then((unlisten) => {
        stop = unlisten;
      })
      .catch((e) => console.warn("[toolbox] 拖放监听不可用", e));
    return () => {
      stop?.();
      if (dropTimer.current !== null) {
        window.clearTimeout(dropTimer.current);
        dropTimer.current = null;
      }
    };
  }, [applyDrop]);

  const save = useCallback(async () => {
    if (!detail) return;
    const preErrors = validateForm(detail.configSchema, form);
    if (Object.keys(preErrors).length > 0) {
      setFieldErrors(preErrors);
      note(`保存失败：\n${Object.keys(preErrors).length} 个字段需要修正`, "error");
      if (isLeafy) toast(`还有 ${Object.keys(preErrors).length} 个字段需要修正`, "error");
      return;
    }
    setSaving(true);
    setFieldErrors({});
    try {
      await api.pluginConfigSet(detail.manifest.id, form);
      if (!aliveRef.current) return;
      setSavedAt(Date.now());
      if (isLeafy) {
        flashSaved();
        toast("配置已保存", "success");
      }
      note("", "info");
    } catch (e) {
      if (!aliveRef.current) return;
      note(`保存失败：\n${formatError(e)}`, "error");
      setFieldErrors(fieldErrorsFrom(e));
      if (isLeafy) toast("配置没能保存", "error");
    } finally {
      if (aliveRef.current) setSaving(false);
    }
  }, [detail, flashSaved, form, isLeafy, note, toast]);

  const toggleDaemon = useCallback(async () => {
    if (!detail || !detail.manifest.daemon) return;
    const stopping = detail.state.state === "running";
    const id = detail.manifest.id;
    setToggling(true);
    setToggleFlash(false);
    note("", "info");
    try {
      const st = stopping
        ? await api.pluginStop(id)
        : await api.pluginStart(id);
      if (aliveRef.current) {
        setDetail((prev) =>
          prev && prev.manifest.id === id ? { ...prev, state: st } : prev
        );
        if (isLeafy) {
          flashToggle();
          toast(stopping ? "插件已停止" : "插件已启动", "success");
        } else {
          note(`${stopping ? "已停止" : "已启动"}（状态：${st.state}）`, "success");
        }
      }
      await refreshList();
      if (selectedRef.current === id) {
        void loadRecentLogs(id);
        if (isLeafy) void loadTabLogs(id);
      }
    } catch (e) {
      if (!aliveRef.current) return;
      if (isLeafy) {
        const msg = `${stopping ? "停止" : "启动"}失败：\n${formatError(e)}`;
        note(msg, "error");
        toast(stopping ? "停止没能完成" : "启动没能完成", "error");
      } else {
        note(`${stopping ? "停止" : "启动"}失败：\n${formatError(e)}`, "error");
      }
    } finally {
      if (aliveRef.current) setToggling(false);
    }
  }, [detail, flashToggle, isLeafy, loadRecentLogs, loadTabLogs, note, refreshList, toast]);

  const run = useCallback(
    async (action: string) => {
      if (!detail) return;
      const preErrors = validateForm(detail.configSchema, form);
      if (Object.keys(preErrors).length > 0) {
        setFieldErrors(preErrors);
        note(
          `执行失败：\n${Object.keys(preErrors).length} 个字段需要修正`,
          "error"
        );
        if (isLeafy) toast(`还有 ${Object.keys(preErrors).length} 个字段需要修正`, "error");
        return;
      }

      const def = detail.manifest.actions.find((a) => a.name === action);
      const actionLabel = def?.label ?? action;

      // 危险动作先预演：插件的 preview() 零副作用，把"要写哪些文件"摆出来再让人点确认
      if (def?.danger) {
        try {
          const pv = await api.pluginPreview(detail.manifest.id, action, form);
          // 没有要动的文件就不必打断用户（例如"没有可处理的文件"）
          if (pv.items.length > 0) {
            if (isLeafy) {
              const ok = await confirm({
                title: `确认执行「${actionLabel}」？`,
                message: previewBody(pv),
                confirmLabel: "确认执行",
                cancelLabel: "再想想",
                danger: true,
              });
              if (!ok) return;
            } else if (!window.confirm(describePreview(actionLabel, pv))) {
              return;
            }
          }
        } catch (e) {
          note(`预演失败：\n${formatError(e)}`, "error");
          if (isLeafy) toast("预演失败，动作没有执行", "error");
          return;
        }
      }

      const id = detail.manifest.id;
      setRunning(action);
      setProgress(null);
      note("", "info");
      setFieldErrors({});

      // 长动作期间轮询进度：后端动作在线程池执行（不卡 UI），但结果要等全部
      // 文件处理完才返回，轮询让用户看到当前百分比。
      // 判定依据是**插件自己声明了 progress 动作**，不要按插件 id/动作名硬编码。
      const hasProgress = detail.manifest.actions.some((a) => a.name === "progress");
      let timer: ReturnType<typeof setInterval> | null = null;
      if (hasProgress) {
        timer = setInterval(() => {
          api
            .pluginRunAction(id, "progress", null)
            .then((p) => {
              if (!aliveRef.current) return;
              const pct = (p as { percent?: unknown } | null)?.percent;
              if (typeof pct === "number") setProgress(clampPercent(pct));
            })
            .catch(() => {});
        }, 800);
      }

      try {
        const out = await api.pluginRunAction(id, action, form);
        if (aliveRef.current) {
          // 动作可能没有返回值（void）：不要往结果块里写一个 "undefined"
          const outText =
            out === undefined ? "" : (JSON.stringify(out, null, 2) ?? String(out));
          if (outText) note(outText, "success");
          if (isLeafy) {
            toast(
              action === "cancel" ? "已请求取消" : `「${actionLabel}」已执行`,
              "success"
            );
          }
        }
        await refreshList();
        if (selectedRef.current === id) {
          void loadRecentLogs(id);
          if (isLeafy) void loadTabLogs(id);
        }
      } catch (e) {
        if (aliveRef.current) {
          note(`执行失败：\n${formatError(e)}`, "error");
          setFieldErrors(fieldErrorsFrom(e));
          if (isLeafy) toast("动作执行失败", "error");
        }
      } finally {
        if (timer) clearInterval(timer);
        if (aliveRef.current) {
          setProgress(null);
          setRunning(null);
        }
      }
    },
    [confirm, detail, form, isLeafy, loadRecentLogs, loadTabLogs, note, refreshList, toast]
  );

  const setEnabled = useCallback(
    async (id: string, enabled: boolean) => {
      closeMenu();
      setError("");
      setEnabling(true);
      try {
        await api.pluginSetEnabled(id, enabled);
        await refreshList();
        if (selectedRef.current === id) {
          const d = await api.pluginDetail(id);
          if (aliveRef.current) setDetail(d);
        }
        if (aliveRef.current && isLeafy) {
          toast(enabled ? "已启用这个插件" : "已停用这个插件", "success");
        }
      } catch (e) {
        if (aliveRef.current) setError(formatError(e));
        if (aliveRef.current && isLeafy) {
          toast(enabled ? "启用没能完成" : "停用没能完成", "error");
        }
      } finally {
        if (aliveRef.current) setEnabling(false);
      }
    },
    [closeMenu, isLeafy, refreshList, toast]
  );

  const openDataDir = useCallback(
    async (id: string) => {
      closeMenu();
      try {
        await api.pluginOpenDataDir(id);
      } catch (e) {
        if (!aliveRef.current) return;
        setError(formatError(e));
        if (isLeafy) toast("数据目录没能打开", "error");
      }
    },
    [closeMenu, isLeafy, toast]
  );

  /** 勾选「随工具箱启动」：只改设置，不动正在跑的实例 */
  const setAutostart = useCallback(
    async (id: string, enabled: boolean) => {
      setError("");
      try {
        await api.pluginSetAutostart(id, enabled);
        if (selectedRef.current === id) {
          const d = await api.pluginDetail(id);
          if (aliveRef.current) setDetail(d);
        }
        await refreshList();
        if (aliveRef.current && isLeafy) {
          toast(enabled ? "已设置为随工具箱启动" : "已关闭随工具箱启动", "success");
        }
      } catch (e) {
        if (!aliveRef.current) return;
        setError(formatError(e));
        if (isLeafy) toast("启动行为没能更新", "error");
      }
    },
    [isLeafy, refreshList, toast]
  );

  /** 左键：进概览页（不是直接跳表单——交接文档 §2.1 的交互要求） */
  const select = useCallback(
    (id: string) => {
      closeMenu();
      setSelected(id);
      setView("overview");
    },
    [closeMenu]
  );

  const openConfig = useCallback(
    (id: string) => {
      closeMenu();
      setSelected(id);
      setView("config");
    },
    [closeMenu]
  );

  /** 右键菜单的启动/停止：不依赖详情页是否已加载 */
  const toggleById = useCallback(
    async (id: string) => {
      closeMenu();
      try {
        const summary = plugins.find((p) => p.manifest.id === id);
        const stopping = summary?.state.state === "running";
        if (stopping) {
          await api.pluginStop(id);
        } else {
          await api.pluginStart(id);
        }
        await refreshList();
        if (selectedRef.current === id) {
          const d = await api.pluginDetail(id);
          if (aliveRef.current) setDetail(d);
          if (isLeafy) flashToggle();
        }
        if (aliveRef.current && isLeafy) {
          toast(stopping ? "插件已停止" : "插件已启动", "success");
        }
      } catch (e) {
        if (!aliveRef.current) return;
        setError(formatError(e));
        if (isLeafy) toast("启动或停止没能完成", "error");
      }
    },
    [closeMenu, flashToggle, isLeafy, plugins, refreshList, toast]
  );

  /** 右键菜单的查看日志：切到日志页并带上来源过滤 */
  const viewLogs = useCallback(
    (id: string) => {
      closeMenu();
      onViewLogs(id);
    },
    [closeMenu, onViewLogs]
  );

  // ───────────────────────── 晨露工坊布局 ─────────────────────────
  if (isLeafy) {
    if (plugins.length === 0) {
      if (error) {
        return (
          <div className="lm-pl-empty lm-glass">
            <div className="lm-pl-error" role="alert">
              <span className="lm-pl-error-icon" aria-hidden>
                <Icon name="alert" size={15} />
              </span>
              <span className="lm-pl-error-text">{error}</span>
            </div>
            <EmptyState
              art="plugins"
              title="插件列表没能载入"
              hint="稍后再试一次，或者到日志里看看发生了什么。"
              action={{
                label: "重新读取",
                icon: "refresh",
                onClick: () => {
                  setError("");
                  void refreshList();
                },
              }}
            />
          </div>
        );
      }
      if (!listLoaded) {
        return (
          <div className="lm-pl-empty lm-glass" role="status" aria-live="polite">
            <div className="lm-pl-loading-inline">
              <Spinner />
              <span>正在整理插件…</span>
            </div>
          </div>
        );
      }
      return (
        <div className="lm-pl-empty lm-glass">
          <EmptyState
            art="plugins"
            title="还没有插件入住"
            hint="把插件放进工具箱，这里就会多一片叶子。"
          />
        </div>
      );
    }

    const selectedSummary = plugins.find((p) => p.manifest.id === selected);
    const disabled = selectedSummary?.state.state === "disabled";
    const detailReady = Boolean(detail && detail.manifest.id === selected);
    const m = detailReady && detail ? detail.manifest : null;
    const stateName: PluginStateName = detailReady && detail ? detail.state.state : "stopped";
    const stopping = stateName === "running";
    const toggleLabel = toggling
      ? stopping
        ? "停止中…"
        : "启动中…"
      : toggleFlash
        ? stopping
          ? "已启动"
          : "已停止"
        : stopping
          ? "停止"
          : "启动";
    const toggleBlocked = toggling || enabling || (running !== null && running !== "cancel");

    return (
      <div className="lm-pl">
        {error && (
          <div className="lm-pl-error" role="alert">
            <span className="lm-pl-error-icon" aria-hidden>
              <Icon name="alert" size={15} />
            </span>
            <span className="lm-pl-error-text">{error}</span>
            <button
              type="button"
              className="lm-pl-error-close"
              aria-label="关闭提示"
              onClick={() => setError("")}
            >
              <Icon name="x" size={13} strokeWidth={1.9} />
            </button>
          </div>
        )}

        <div className="lm-pl-layout">
          <aside className="lm-pl-list lm-glass" aria-label="插件列表">
            <div className="lm-pl-list-head">
              <span className="lm-pl-list-title">已入住</span>
              <span className="lm-pl-count" aria-label={`共 ${plugins.length} 个插件`}>
                {plugins.length}
              </span>
            </div>
            <ul className="lm-pl-items">
              {plugins.map((p) => {
                const cat = p.manifest.category;
                const itemState = p.state.state;
                const active = selected === p.manifest.id;
                return (
                  <li key={p.manifest.id}>
                    <button
                      type="button"
                      className={`lm-pl-item${active ? " is-active" : ""}`}
                      data-plugin-id={p.manifest.id}
                      aria-pressed={active}
                      title={`${p.manifest.name} · ${STATE_TEXT[itemState] ?? itemState}`}
                      onClick={() => select(p.manifest.id)}
                      onContextMenu={(e) => openMenu(e, p.manifest.id)}
                    >
                      <span className={`lm-pl-icon is-${categoryTone(cat)}`} aria-hidden>
                        <Icon name={categoryIcon(cat)} size={17} strokeWidth={1.7} />
                      </span>
                      <span className="lm-pl-item-text">
                        <span className="lm-pl-item-name">{p.manifest.name}</span>
                        <span className="lm-pl-item-sub">
                          {CATEGORY_TEXT[cat] ?? cat} · v{p.manifest.version}
                        </span>
                      </span>
                      <span className={`lm-pl-pill is-${itemState}`}>
                        {STATE_TEXT[itemState] ?? itemState}
                      </span>
                    </button>
                  </li>
                );
              })}
            </ul>
          </aside>

          <section className="lm-pl-detail" aria-label="插件详情">
            {!detailReady || !detail || !m ? (
              <div className="lm-pl-loading lm-glass" role="status" aria-live="polite">
                {error ? (
                  <>
                    <Icon name="alert" size={16} />
                    <span>插件详情没能读出来。</span>
                    <button
                      type="button"
                      className="lm-pl-btn is-small"
                      onClick={() => {
                        setError("");
                        setDetailTick((t) => t + 1);
                      }}
                    >
                      <Icon name="refresh" size={13} />
                      <span>重试</span>
                    </button>
                  </>
                ) : (
                  <>
                    <Spinner />
                    <span>正在读取插件详情…</span>
                  </>
                )}
              </div>
            ) : (
              <>
                <header className="lm-pl-head lm-glass">
                  <div className="lm-pl-head-main">
                    <span
                      className={`lm-pl-icon is-lg is-${categoryTone(m.category)}`}
                      aria-hidden
                    >
                      <Icon name={categoryIcon(m.category)} size={22} strokeWidth={1.65} />
                    </span>
                    <div className="lm-pl-head-text">
                      <div className="lm-pl-title-row">
                        <h2 className="lm-pl-title">{m.name}</h2>
                        <span className={`lm-pl-state is-${stateName}`}>
                          {stateName === "running" ? (
                            <span className="lm-pl-state-dot" aria-hidden>
                              <span className="lm-pl-state-halo" />
                            </span>
                          ) : (
                            <Icon name={stateIcon(stateName)} size={12} strokeWidth={1.9} />
                          )}
                          {STATE_TEXT[stateName] ?? stateName}
                        </span>
                      </div>
                      <div className="lm-pl-meta">
                        <span className="lm-pl-chip is-id" title={`插件 id：${m.id}`}>
                          {m.id}
                        </span>
                        <span className="lm-pl-chip">v{m.version}</span>
                        <span className="lm-pl-chip">{m.daemon ? "常驻型" : "一次性"}</span>
                        <span className="lm-pl-chip">
                          {m.concurrency === "exclusive" ? "独占" : "可并行"}
                        </span>
                        <span className="lm-pl-chip is-cat">
                          {CATEGORY_TEXT[m.category] ?? m.category}
                        </span>
                      </div>
                    </div>
                  </div>
                  <div className="lm-pl-head-actions">
                    {!disabled && m.daemon && (
                      <button
                        type="button"
                        className={`lm-pl-btn is-primary${toggleFlash ? " is-flash" : ""}`}
                        disabled={toggleBlocked}
                        onClick={() => void toggleDaemon()}
                        title={stopping ? "停止这个常驻插件" : "启动这个常驻插件"}
                      >
                        {toggling ? (
                          <Spinner />
                        ) : (
                          <Icon
                            name={toggleFlash ? "check" : stopping ? "stop" : "play"}
                            size={14}
                            strokeWidth={1.8}
                          />
                        )}
                        <span>{toggleLabel}</span>
                      </button>
                    )}
                    <button
                      type="button"
                      className="lm-pl-btn is-quiet"
                      onClick={() => void openDataDir(m.id)}
                      title="在文件夹中显示插件数据目录"
                      aria-label="在文件夹中显示插件数据目录"
                    >
                      <Icon name="folder" size={14} strokeWidth={1.75} />
                      <span>在文件夹中显示</span>
                    </button>
                    <button
                      type="button"
                      className={`lm-pl-btn${disabled ? " is-soft" : ""}`}
                      disabled={enabling || toggling}
                      onClick={() => void setEnabled(m.id, disabled)}
                      title={disabled ? "启用这个插件" : "停用这个插件"}
                    >
                      {enabling ? (
                        <Spinner />
                      ) : (
                        <Icon name="power" size={14} strokeWidth={1.8} />
                      )}
                      <span>{disabled ? "启用" : "停用"}</span>
                    </button>
                  </div>
                </header>

                <div className="lm-pl-tabsbar">
                  <Segmented
                    items={PLUGIN_TABS}
                    value={view}
                    onChange={changeView}
                    ariaLabel="插件详情分区"
                    size="sm"
                    className="lm-pl-tabs"
                  />
                  {disabled && <span className="lm-pl-soft-tag">已停用</span>}
                </div>

                <div key={`${m.id}-${view}`} className="lm-pl-pane" data-pane={view}>
                  {view === "overview" && (
                    <LeafyOverview
                      detail={detail}
                      disabled={disabled}
                      logs={recentFor === selected ? recentLogs : []}
                      logsLoading={recentFor !== selected}
                      noteText={result}
                      noteTone={noteTone}
                      hasFieldErrors={Object.keys(fieldErrors).length > 0}
                      running={running}
                      progress={progress}
                      enabling={enabling}
                      onOpenConfig={() => changeView("config")}
                      onOpenLogs={() => changeView("logs")}
                      onOpenDir={() => void openDataDir(m.id)}
                      onSetEnabled={(on) => void setEnabled(m.id, on)}
                      onSetAutostart={(on) => void setAutostart(m.id, on)}
                      onRun={(action) => void run(action)}
                      onFixFields={() => changeView("config")}
                    />
                  )}
                  {view === "config" && (
                    <LeafyConfig
                      detail={detail}
                      form={form}
                      disabled={disabled}
                      fieldErrors={fieldErrors}
                      saving={saving}
                      savedFlash={savedFlash}
                      running={running}
                      progress={progress}
                      noteText={result}
                      noteTone={noteTone}
                      onChange={handleFormChange}
                      onSave={() => void save()}
                      onRun={(action) => void run(action)}
                    />
                  )}
                  {view === "logs" && (
                    <LeafyLogs
                      detail={detail}
                      logs={tabLogs}
                      busy={logsBusy}
                      onRefresh={() => {
                        if (selected) void loadTabLogs(selected);
                      }}
                      onViewAll={() => onViewLogs(m.id)}
                    />
                  )}
                </div>
              </>
            )}
          </section>
        </div>

        {menu &&
          createPortal((() => {
            const summary = plugins.find((p) => p.manifest.id === menu.id);
            const isDisabled = summary?.state.state === "disabled";
            const isRunning = summary?.state.state === "running";
            return (
              <div
                ref={menuRef}
                className={`lm-pl-menu${menu.closing ? " is-leaving" : ""}`}
                style={{ left: menu.x, top: menu.y }}
                role="menu"
                aria-label="插件操作"
              >
                <button
                  type="button"
                  className="lm-pl-menu-item"
                  role="menuitem"
                  onClick={() => {
                    closeMenu();
                    openConfig(menu.id);
                  }}
                >
                  <Icon name="settings" size={14} />
                  <span>配置…</span>
                </button>
                <button
                  type="button"
                  className="lm-pl-menu-item"
                  role="menuitem"
                  onClick={() => {
                    closeMenu();
                    void setEnabled(menu.id, isDisabled);
                  }}
                >
                  <Icon name="power" size={14} />
                  <span>{isDisabled ? "启用" : "停用"}</span>
                </button>
                {summary?.manifest.daemon && (
                  <button
                    type="button"
                    className="lm-pl-menu-item"
                    role="menuitem"
                    onClick={() => {
                      closeMenu();
                      void toggleById(menu.id);
                    }}
                  >
                    <Icon name={isRunning ? "stop" : "play"} size={14} />
                    <span>{isRunning ? "停止" : "启动"}</span>
                  </button>
                )}
                <button
                  type="button"
                  className="lm-pl-menu-item"
                  role="menuitem"
                  onClick={() => {
                    closeMenu();
                    viewLogs(menu.id);
                  }}
                >
                  <Icon name="logs" size={14} />
                  <span>查看日志</span>
                </button>
                <button
                  type="button"
                  className="lm-pl-menu-item"
                  role="menuitem"
                  onClick={() => {
                    closeMenu();
                    void openDataDir(menu.id);
                  }}
                >
                  <Icon name="folder" size={14} />
                  <span>在文件夹中显示</span>
                </button>
              </div>
            );
          })(), document.body)}

        {(dragging || dropClosing) &&
          createPortal(
            <div
              className={`lm-pl-drop${dropClosing && !dragging ? " is-leaving" : ""}`}
              aria-hidden
            >
              <div className="lm-pl-drop-box">
                <span className="lm-pl-drop-icon">
                  <Icon name="upload" size={26} strokeWidth={1.6} />
                </span>
                <strong>松开以填入路径</strong>
                <span>
                  {view === "config"
                    ? "文件进「文件」字段、目录进「目录」字段；只填还空着的那个"
                    : "切到「配置」分区，拖进来的路径才有地方放"}
                </span>
              </div>
            </div>,
            document.body
          )}
      </div>
    );
  }

  // ───────────────────────── 经典布局（原样保留） ─────────────────────────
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
              data-plugin-id={p.manifest.id}
              onClick={() => select(p.manifest.id)}
              onContextMenu={(e) => openMenu(e, p.manifest.id)}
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
              <MenuItem
                label="配置…"
                onClick={() => {
                  closeMenu();
                  openConfig(menu.id);
                }}
              />
              <MenuItem
                label={isDisabled ? "启用" : "停用"}
                onClick={() => {
                  closeMenu();
                  void setEnabled(menu.id, isDisabled);
                }}
              />
              {summary?.manifest.daemon && (
                <MenuItem
                  label={isRunning ? "停止" : "启动"}
                  onClick={() => {
                    closeMenu();
                    void toggleById(menu.id);
                  }}
                />
              )}
              <MenuItem
                label="查看日志"
                onClick={() => {
                  closeMenu();
                  viewLogs(menu.id);
                }}
              />
              <MenuItem
                label="在文件夹中显示"
                onClick={() => {
                  closeMenu();
                  void openDataDir(menu.id);
                }}
              />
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

// ───────────────────────── 晨露工坊子组件 ─────────────────────────

function LeafyNote({
  text,
  tone,
  hasFieldErrors,
  onFixFields,
}: {
  text: string;
  tone: NoteTone;
  hasFieldErrors: boolean;
  onFixFields?: () => void;
}) {
  const isError = tone === "error";
  const title = isError ? "需要留意" : tone === "success" ? "操作结果" : "提示";
  return (
    <div
      className={`lm-pl-result lm-glass is-${tone}`}
      role={isError ? "alert" : "status"}
    >
      <div className="lm-pl-result-head">
        <span className="lm-pl-result-icon" aria-hidden>
          <Icon
            name={isError ? "alert" : tone === "success" ? "check" : "terminal"}
            size={14}
            strokeWidth={1.8}
          />
        </span>
        <span className="lm-pl-result-title">{title}</span>
        {hasFieldErrors && onFixFields && (
          <button type="button" className="lm-pl-link" onClick={onFixFields}>
            去配置里修正
          </button>
        )}
      </div>
      <pre className="lm-pl-pre">{text}</pre>
    </div>
  );
}

function LeafyActionButton({
  action,
  running,
  progress,
  disabled,
  onRun,
  verb = false,
}: {
  action: ActionDef;
  running: string | null;
  progress: number | null;
  disabled: boolean;
  onRun: (action: string) => void;
  /** 概览行里按钮写「执行」；配置操作条里写动作名 */
  verb?: boolean;
}) {
  const isRunning = running === action.name;
  const isCancel = action.name === "cancel";
  const blocked = disabled || (running !== null && !isCancel);
  const label = isRunning
    ? progress !== null
      ? `${Math.round(clampPercent(progress))}%`
      : "执行中…"
    : verb
      ? isCancel
        ? "取消"
        : action.danger
          ? "仍然执行"
          : "执行"
      : action.label;
  return (
    <button
      type="button"
      className={`lm-pl-btn is-small${action.danger ? " is-danger" : ""}${
        isCancel && !isRunning ? " is-quiet" : ""
      }`}
      disabled={blocked}
      onClick={() => onRun(action.name)}
      title={
        action.danger
          ? "危险动作：执行前会先预演并请你确认"
          : `执行「${action.label}」`
      }
    >
      {isRunning && <Spinner />}
      <span>{label}</span>
    </button>
  );
}

function LeafyProgress({ progress }: { progress: number }) {
  const pct = Math.round(clampPercent(progress));
  return (
    <div
      className="lm-pl-progress"
      role="progressbar"
      aria-label="动作进度"
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={pct}
    >
      <span
        className="lm-pl-progress-bar"
        style={{ transform: `scaleX(${pct / 100})` }}
      />
    </div>
  );
}

function LeafyOverview({
  detail,
  disabled,
  logs,
  logsLoading,
  noteText,
  noteTone,
  hasFieldErrors,
  running,
  progress,
  enabling,
  onOpenConfig,
  onOpenLogs,
  onOpenDir,
  onSetEnabled,
  onSetAutostart,
  onRun,
  onFixFields,
}: {
  detail: PluginDetail;
  disabled: boolean;
  logs: LogRecord[];
  logsLoading: boolean;
  noteText: string;
  noteTone: NoteTone;
  hasFieldErrors: boolean;
  running: string | null;
  progress: number | null;
  enabling: boolean;
  onOpenConfig: () => void;
  onOpenLogs: () => void;
  onOpenDir: () => void;
  onSetEnabled: (enabled: boolean) => void;
  onSetAutostart: (enabled: boolean) => void;
  onRun: (action: string) => void;
  onFixFields: () => void;
}) {
  const m = detail.manifest;
  const stateName = detail.state.state;
  const actionDefs = m.actions.filter((a) => a.name !== "progress");
  const recent = logs.slice(-5).reverse();

  return (
    <div className="lm-pl-stack">
      {disabled && (
        <div className="lm-pl-notice is-warning">
          <Icon name="info" size={15} strokeWidth={1.8} />
          <span>
            这个插件已停用：启动与执行动作都会被拒绝，配置仍然保留。启用后即可恢复。
          </span>
        </div>
      )}

      {noteText && (
        <LeafyNote
          text={noteText}
          tone={noteTone}
          hasFieldErrors={hasFieldErrors}
          onFixFields={onFixFields}
        />
      )}

      <section className="lm-pl-card lm-glass">
        <div className="lm-pl-card-head">
          <h3 className="lm-pl-card-title">状态与启动</h3>
          {m.daemon && (
            <span className="lm-pl-card-hint">启动行为只影响下次打开工具箱</span>
          )}
          <span className="lm-pl-spacer" />
          <button
            type="button"
            className="lm-pl-btn is-soft is-small"
            onClick={onOpenConfig}
          >
            <Icon name="settings" size={14} />
            <span>打开配置</span>
            <Icon name="arrowRight" size={13} />
          </button>
        </div>

        <div className="lm-pl-rows">
          <div className="lm-pl-row">
            <div className="lm-pl-row-text">
              <span className="lm-pl-row-label">当前状态</span>
              <span className="lm-pl-row-hint">{stateHint(detail)}</span>
            </div>
            <span className={`lm-pl-state is-${stateName}`}>
              {stateName === "running" ? (
                <span className="lm-pl-state-dot" aria-hidden>
                  <span className="lm-pl-state-halo" />
                </span>
              ) : (
                <Icon name={stateIcon(stateName)} size={12} strokeWidth={1.9} />
              )}
              {STATE_TEXT[stateName] ?? stateName}
            </span>
          </div>

          {m.daemon ? (
            <div className="lm-pl-row">
              <div className="lm-pl-row-text">
                <span className="lm-pl-row-label">随工具箱启动</span>
                <span className="lm-pl-row-hint">
                  {disabled
                    ? "插件已停用，自启暂不生效；启用后会按这个开关执行"
                    : "打开工具箱后自动启动，不用每次手动点「启动」"}
                </span>
              </div>
              <Switch
                checked={detail.autostart}
                disabled={enabling}
                onChange={onSetAutostart}
                label="随工具箱启动"
              />
            </div>
          ) : (
            <div className="lm-pl-row">
              <div className="lm-pl-row-text">
                <span className="lm-pl-row-label">运行方式</span>
                <span className="lm-pl-row-hint">
                  一次性插件按动作触发执行，不常驻后台。
                </span>
              </div>
            </div>
          )}

          <div className="lm-pl-row">
            <div className="lm-pl-row-text">
              <span className="lm-pl-row-label">启用状态</span>
              <span className="lm-pl-row-hint">
                {disabled
                  ? "停用中：插件保留在列表里，但不能启动或执行动作"
                  : "已启用：可以启动并执行动作"}
              </span>
            </div>
            <Switch
              checked={!disabled}
              disabled={enabling}
              onChange={onSetEnabled}
              label="启用插件"
            />
          </div>

          <div className="lm-pl-row">
            <div className="lm-pl-row-text">
              <span className="lm-pl-row-label">数据目录</span>
              <span className="lm-pl-row-hint">
                配置与运行数据保存在工具箱的数据目录里。
              </span>
            </div>
            <button
              type="button"
              className="lm-pl-btn is-quiet is-small"
              onClick={onOpenDir}
            >
              <Icon name="folder" size={14} />
              <span>在文件夹中显示</span>
            </button>
          </div>

        </div>
      </section>

      <section className="lm-pl-card lm-glass">
        <div className="lm-pl-card-head">
          <h3 className="lm-pl-card-title">动作</h3>
          <span className="lm-pl-card-hint">共 {actionDefs.length} 个</span>
        </div>
        {actionDefs.length === 0 ? (
          <p className="lm-pl-muted">这个插件还没有可执行的动作。</p>
        ) : (
          <ul className="lm-pl-actions">
            {actionDefs.map((a) => {
              const isRunning = running === a.name;
              return (
                <li
                  key={a.name}
                  className={`lm-pl-action${a.danger ? " is-danger" : ""}${
                    isRunning ? " is-running" : ""
                  }`}
                >
                  <span className="lm-pl-action-icon" aria-hidden>
                    <Icon
                      name={a.danger ? "alert" : a.name === "cancel" ? "x" : "play"}
                      size={15}
                      strokeWidth={1.8}
                    />
                  </span>
                  <div className="lm-pl-action-text">
                    <div className="lm-pl-action-head">
                      <span className="lm-pl-action-name">{a.label}</span>
                      <code className="lm-pl-action-id">{a.name}</code>
                      {a.danger && <span className="lm-pl-tag is-danger">危险</span>}
                      {a.requires_host && <span className="lm-pl-tag">需宿主</span>}
                    </div>
                    <span className="lm-pl-action-desc">{describeAction(a)}</span>
                  </div>
                  <LeafyActionButton
                    action={a}
                    running={running}
                    progress={progress}
                    disabled={disabled}
                    onRun={onRun}
                    verb
                  />
                </li>
              );
            })}
          </ul>
        )}
        {running !== null && progress !== null && <LeafyProgress progress={progress} />}
      </section>

      <section className="lm-pl-card lm-glass">
        <div className="lm-pl-card-head">
          <h3 className="lm-pl-card-title">最近日志</h3>
          <span className="lm-pl-card-hint">
            {logsLoading && logs.length === 0
              ? "读取中…"
              : logs.length > 0
                ? "最新在前"
                : "暂无记录"}
          </span>
          <span className="lm-pl-spacer" />
          <button type="button" className="lm-pl-btn is-quiet is-small" onClick={onOpenLogs}>
            <Icon name="logs" size={14} />
            <span>查看日志</span>
          </button>
        </div>
        {logsLoading && logs.length === 0 ? (
          <div className="lm-pl-loading-inline" role="status" aria-live="polite">
            <Spinner />
            <span>正在读取最近日志…</span>
          </div>
        ) : logs.length === 0 ? (
          <EmptyState
            art="logs"
            compact
            title="还没有日志"
            hint="跑一次动作，这里就会有记录。"
          />
        ) : (
          <ul className="lm-pl-logs">
            {recent.map((r, i) => (
              <li key={`${r.seq}-${i}`} className={`lm-pl-log is-${r.level}`}>
                <span className={`lm-pl-level is-${r.level}`}>
                  {LEVEL_TEXT[r.level] ?? r.level}
                </span>
                <span className="lm-pl-log-msg">{r.message}</span>
                <time className="lm-pl-log-time" title={r.time}>
                  {r.time.slice(11, 19)}
                </time>
              </li>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}

function LeafyConfig({
  detail,
  form,
  disabled,
  fieldErrors,
  saving,
  savedFlash,
  running,
  progress,
  noteText,
  noteTone,
  onChange,
  onSave,
  onRun,
}: {
  detail: PluginDetail;
  form: ObjectValue;
  disabled: boolean;
  fieldErrors: FieldErrors;
  saving: boolean;
  savedFlash: boolean;
  running: string | null;
  progress: number | null;
  noteText: string;
  noteTone: NoteTone;
  onChange: (next: ObjectValue) => void;
  onSave: () => void;
  onRun: (action: string) => void;
}) {
  const actionDefs = detail.manifest.actions.filter((a) => a.name !== "progress");

  return (
    <div className="lm-pl-stack">
      <div className="lm-pl-actionbar lm-glass">
        <div className="lm-pl-actionbar-main">
          <button
            type="button"
            className={`lm-pl-btn is-primary lm-pl-save${savedFlash ? " is-flash" : ""}`}
            disabled={saving}
            onClick={onSave}
            title="保存当前配置"
          >
            {saving ? (
              <Spinner />
            ) : (
              <Icon name={savedFlash ? "check" : "save"} size={14} strokeWidth={1.8} />
            )}
            <span>{saving ? "保存中…" : savedFlash ? "已保存" : "保存配置"}</span>
          </button>
          <span className="lm-pl-actionbar-hint">
            {savedFlash ? "已写入插件配置" : "改动保存后写入插件配置"}
          </span>
        </div>

        {actionDefs.length > 0 && (
          <div className="lm-pl-actionbar-actions">
            {actionDefs.map((a) => (
              <LeafyActionButton
                key={a.name}
                action={a}
                running={running}
                progress={progress}
                disabled={disabled}
                onRun={onRun}
              />
            ))}
          </div>
        )}
        {running !== null && progress !== null && <LeafyProgress progress={progress} />}
      </div>

      <section className="lm-pl-card lm-pl-formcard lm-glass">
        <SchemaForm
          schema={detail.configSchema}
          value={form}
          onChange={onChange}
          disabled={saving || running !== null}
          errors={fieldErrors}
        />
      </section>

      {noteText && (
        <LeafyNote
          text={noteText}
          tone={noteTone}
          hasFieldErrors={Object.keys(fieldErrors).length > 0}
        />
      )}
    </div>
  );
}

function LeafyLogs({
  detail,
  logs,
  busy,
  onRefresh,
  onViewAll,
}: {
  detail: PluginDetail;
  logs: LogRecord[];
  busy: boolean;
  onRefresh: () => void;
  onViewAll: () => void;
}) {
  const rows = [...logs].reverse();
  return (
    <section className="lm-pl-card lm-pl-logcard lm-glass">
      <div className="lm-pl-card-head">
        <h3 className="lm-pl-card-title">插件日志</h3>
        <span className="lm-pl-card-hint">
          来源 {detail.manifest.id} · 最近 {logs.length} 条
        </span>
        <span className="lm-pl-spacer" />
        <button
          type="button"
          className="lm-pl-btn is-quiet is-small"
          onClick={onRefresh}
          disabled={busy}
          title="刷新日志"
        >
          {busy ? <Spinner /> : <Icon name="refresh" size={14} strokeWidth={1.8} />}
          <span>刷新</span>
        </button>
        <button type="button" className="lm-pl-btn is-soft is-small" onClick={onViewAll}>
          <Icon name="arrowRight" size={14} />
          <span>查看全部日志</span>
        </button>
      </div>

      {busy && logs.length === 0 ? (
        <div className="lm-pl-loading-inline" role="status" aria-live="polite">
          <Spinner />
          <span>正在读取日志…</span>
        </div>
      ) : logs.length === 0 ? (
        <EmptyState
          art="logs"
          compact
          title="这个插件还没有日志"
          hint="执行一次动作后，记录会出现在这里。"
        />
      ) : (
        <ul className="lm-pl-logs is-full">
          {rows.map((r, i) => (
            <li key={`${r.seq}-${i}`} className={`lm-pl-log is-${r.level}`}>
              <span className={`lm-pl-level is-${r.level}`}>
                {LEVEL_TEXT[r.level] ?? r.level}
              </span>
              <span className="lm-pl-log-msg">{r.message}</span>
              <time className="lm-pl-log-time" title={r.time}>
                {r.time.slice(11)}
              </time>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

// ───────────────────────── 经典概览（原样保留） ─────────────────────────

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
