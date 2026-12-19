/** IPC 层：唯一允许接触 Tauri 的地方。业务组件不直接 import @tauri-apps。 */
import { invoke } from "@tauri-apps/api/core";
import type { FieldSchema } from "@/components/schema-form/types";

/** 一个可见的顶层窗口（`toolbox_win::WindowInfo`）。 */
export interface WindowInfo {
  /** 窗口句柄。Windows 句柄是 32 位值，用 number 安全。 */
  hwnd: number;
  title: string;
  /** 进程可执行文件名；无权限读取时为空串 */
  process: string;
}

export interface Check {
  name: string;
  ok: boolean;
  required: boolean;
  detail: string;
  hint?: string;
}

export interface DoctorResult {
  healthy: boolean;
  failedRequired: string[];
  optionalMissing: string[];
  checks: Check[];
}

export interface ActionDef {
  name: string;
  label: string;
  danger: boolean;
  requires_host: boolean;
}

export interface Manifest {
  id: string;
  name: string;
  version: string;
  category: string;
  icon: string;
  concurrency: "exclusive" | "parallel";
  daemon: boolean;
  autostart: boolean;
  actions: ActionDef[];
}

/** Rust 的 PluginState 序列化为 `{ state: "running" }` 或 `{ state: "error", detail: "..." }` */
export interface PluginState {
  state:
    | "disabled"
    | "stopped"
    | "starting"
    | "running"
    | "stopping"
    | "error"
    | "finished";
  detail?: string;
}

/** 列表项。**必须是嵌套结构**——见下方 expectManifest 的说明。 */
export interface PluginSummary {
  manifest: Manifest;
  state: PluginState;
  /** 启动时是否自动拉起：manifest.autostart ∪ 用户勾的清单；只对 daemon 插件可能为 true */
  autostart: boolean;
}

export interface PluginDetail {
  manifest: Manifest;
  state: PluginState;
  configSchema: FieldSchema;
  /** 未保存过时为 null */
  config: unknown;
  /** 见 PluginSummary.autostart */
  autostart: boolean;
}

/** 危险动作的预演结果（`plugin_api::Preview`，camelCase）。 */
export interface PreviewItem {
  path: string;
  bytes: number;
  /** `{kind:"overwrite"} | {kind:"delete"} | {kind:"move", target:string}` */
  action: { kind: "overwrite" | "delete" | "move"; target?: string };
}

export interface PreviewResult {
  summary: string;
  items: PreviewItem[];
  totalBytes: number;
}

/** Tauri 把 Rust 的 IpcError 序列化成这个形状 */
export interface IpcError {
  code: string;
  message: string;
  hint?: string;
  /** 出错的字段路径，如 `targets[0].title`；界面据此定位控件 */
  field?: string;
}

/**
 * IPC 形状守卫。
 *
 * 存在的理由是一个真实故障：Rust 端曾对 manifest 用 `#[serde(flatten)]`，
 * 前端按 `detail.manifest.name` 读取，报 `Cannot read properties of undefined`，
 * 而这个错误发生在 JSX 深处，堆栈全是压缩后的 `index-*.js:48:xxxxx`，无法定位。
 *
 * 在 IPC 边界上校验一次，契约一旦漂移就会立刻得到「缺哪个字段」，
 * 而不是在几百层渲染里抛一个指向不到源码的 TypeError。
 */
function expectManifest(payload: unknown, where: string): void {
  const m = (payload as { manifest?: Record<string, unknown> } | null)?.manifest;
  if (!m || typeof m !== "object") {
    throw new Error(
      `契约不匹配（${where}）：返回体缺少 manifest 对象。` +
        `后端可能把 manifest 扁平化了。实际返回：${preview(payload)}`
    );
  }
  if (typeof m.id !== "string" || typeof m.name !== "string") {
    throw new Error(`契约不匹配（${where}）：manifest 缺少 id 或 name。实际：${preview(m)}`);
  }
}

function preview(v: unknown): string {
  try {
    const s = JSON.stringify(v);
    return s.length > 240 ? `${s.slice(0, 240)}…` : s;
  } catch {
    return String(v);
  }
}

export const api = {
  doctor: () => invoke<DoctorResult>("doctor"),

  pluginsList: async () => {
    const list = await invoke<PluginSummary[]>("plugins_list");
    if (!Array.isArray(list)) {
      throw new Error(`契约不匹配（plugins_list）：期望数组，实际 ${preview(list)}`);
    }
    list.forEach((item, i) => expectManifest(item, `plugins_list[${i}]`));
    return list;
  },

  pluginDetail: async (id: string) => {
    const d = await invoke<PluginDetail>("plugin_detail", { id });
    expectManifest(d, "plugin_detail");
    if (!d.configSchema || typeof d.configSchema !== "object") {
      throw new Error(`契约不匹配（plugin_detail）：缺少 configSchema。实际：${preview(d)}`);
    }
    return d;
  },

  pluginConfigSet: (id: string, value: unknown) =>
    invoke<void>("plugin_config_set", { id, value }),

  pluginRunAction: (id: string, action: string, args: unknown) =>
    invoke<unknown>("plugin_run_action", { id, action, args }),

  /**
   * 危险动作预演：让插件说"将要写/删哪些文件"，再决定是否执行。
   * 契约保证 preview 零副作用，所以确认框之前调它是安全的。
   */
  pluginPreview: (id: string, action: string, args: unknown) =>
    invoke<PreviewResult>("plugin_preview", { id, action, args }),

  /** 启动常驻插件（daemon: true）。返回最新 PluginState。 */
  pluginStart: (id: string) => invoke<PluginState>("plugin_start", { id }),

  /** 停止常驻插件。未在运行时后端报参数错误。 */
  pluginStop: (id: string) => invoke<PluginState>("plugin_stop", { id }),

  /**
   * 启用/停用插件。停用只是"不可用"——插件仍编译在程序里、仍在列表中，
   * 但启动与动作都会被后端拒绝（冲突类错误）。
   */
  pluginSetEnabled: (id: string, enabled: boolean) =>
    invoke<void>("plugin_set_enabled", { id, enabled }),

  /**
   * 勾选「随工具箱启动」（仅常驻插件）。
   * 只影响下次启动；正在跑的插件不会被停掉。
   */
  pluginSetAutostart: (id: string, enabled: boolean) =>
    invoke<void>("plugin_set_autostart", { id, enabled }),

  /** 在资源管理器中打开插件数据目录（后端会先创建目录）。 */
  pluginOpenDataDir: (id: string) => invoke<void>("plugin_open_data_dir", { id }),

  /**
   * 路径是文件、目录还是不存在。拖放填充用：拖放事件只给路径字符串，
   * 前端没法自己判断类型，分不清就会把目录填进「视频文件」。
   */
  pathProbe: (path: string) =>
    invoke<"dir" | "file" | "missing">("path_probe", { path }),

  /**
   * 当前可见的顶层窗口。每次调用都重新枚举——窗口列表一直在变，
   * 缓存只会拿到过时的数据。
   */
  listWindows: async () => {
    const list = await invoke<WindowInfo[]>("list_windows");
    if (!Array.isArray(list)) {
      throw new Error(`契约不匹配（list_windows）：期望数组，实际 ${preview(list)}`);
    }
    return list;
  },

  /** 查日志。后端只从内存环形缓冲里读，不碰 IPC 之外的东西。 */
  logsQuery: async (filter: LogFilter = {}) => {
    const page = await invoke<LogPage>("logs_query", { filter });
    if (!page || !Array.isArray(page.records)) {
      throw new Error(`契约不匹配（logs_query）：缺少 records 数组。实际：${preview(page)}`);
    }
    return page;
  },

  /** 清空内存与磁盘上的日志文件，返回删除的文件数。 */
  logsClear: () => invoke<number>("logs_clear"),

  // ── 调度器（B5）──
  /** 全部定时任务（带下次时间与危险标记）。 */
  scheduleList: async () => {
    const list = await invoke<ScheduleView[]>("schedule_list");
    if (!Array.isArray(list)) {
      throw new Error(`契约不匹配（schedule_list）：期望数组，实际 ${preview(list)}`);
    }
    return list;
  },

  /** 新建或覆盖一个任务；id 为空时由后端分配。 */
  scheduleSave: (schedule: Schedule) => invoke<ScheduleView>("schedule_save", { schedule }),

  scheduleDelete: (id: string) => invoke<void>("schedule_delete", { id }),

  /** 启用/停用。停用后调度器不会自己触发，但仍可「立即执行」。 */
  scheduleToggle: (id: string, enabled: boolean) =>
    invoke<ScheduleView>("schedule_toggle", { id, enabled }),

  /**
   * 立即执行一次（忽略触发时间，但仍要危险动作授权）。
   * 可能跑很久（压缩/合并），后端走阻塞池。
   */
  scheduleRunNow: (id: string) => invoke<unknown>("schedule_run_now", { id }),

  /**
   * 从磁盘读历史日志（含轮转文件），按时间先后返回最近 `limit` 条。
   * 实时列表只有本次运行的记录，关掉重开就靠这个读回来。
   */
  logsHistory: async (limit = 500) => {
    const list = await invoke<LogRecord[]>("logs_history", { limit });
    if (!Array.isArray(list)) {
      throw new Error(`契约不匹配（logs_history）：期望数组，实际 ${preview(list)}`);
    }
    return list;
  },

  // ── 设置 ──
  settingsGet: () => invoke<AppSettings>("settings_get"),

  /** 保存设置并返回落盘后的值（后端是唯一真相）。 */
  settingsSet: (settings: AppSettings) => invoke<AppSettings>("settings_set", { settings }),

  /** 恢复默认设置并落盘。 */
  settingsReset: () => invoke<AppSettings>("settings_reset"),

  /**
   * 背景图片文件是否存在。设置页用它提示「找不到这个文件」——
   * 后端只读文件元数据，不读内容、不建目录。
   */
  backgroundCheck: (path: string) => invoke<boolean>("background_check", { path }),

  appInfo: () => invoke<AppInfo>("app_info"),

  /** 打开数据目录内的路径（后端会校验，不在数据目录里的一律拒绝）。 */
  openPath: (path: string) => invoke<void>("open_path", { path }),

  /** 导出备份到指定文件，返回导出的插件配置数。 */
  configExport: (path: string) => invoke<number>("config_export", { path }),

  /** 从备份文件恢复，返回实际写入的插件配置数。 */
  configImport: (path: string) => invoke<number>("config_import", { path }),

  // ── 系统集成（B6）──
  autostartGet: () => invoke<AutostartState>("autostart_get"),

  /** 开关开机自启（写入 HKCU\...\Run\WinToolbox，指向当前 exe）。 */
  autostartSet: (enabled: boolean) => invoke<AutostartState>("autostart_set", { enabled }),

  /** 检测旧脚本留下的启动入口（只读）。 */
  legacyScan: async () => {
    const list = await invoke<LegacyEntry[]>("legacy_scan");
    if (!Array.isArray(list)) {
      throw new Error(`契约不匹配（legacy_scan）：期望数组，实际 ${preview(list)}`);
    }
    return list;
  },

  /** 清理旧启动入口，返回成功删除的名字。 */
  legacyClean: () => invoke<string[]>("legacy_clean"),
};

/** 把 IPC 错误变成人可读的一段文本，优先展示 hint。 */
export function formatError(e: unknown): string {
  if (e && typeof e === "object") {
    const err = e as Partial<IpcError>;
    if (typeof err.message === "string") {
      return err.hint ? `${err.message}\n${err.hint}` : err.message;
    }
  }
  return String(e);
}

export const STATE_TEXT: Record<PluginState["state"], string> = {
  disabled: "已禁用",
  stopped: "未运行",
  starting: "启动中",
  running: "运行中",
  stopping: "停止中",
  error: "出错",
  finished: "已完成",
};

// ─────────────────────── 日志中心 ───────────────────────

export type LogLevelName = "debug" | "info" | "warn" | "error";

/** 一条日志（`toolbox_core::logging::LogRecord`）。 */
export interface LogRecord {
  /** 进程内递增序号，增量轮询用 */
  seq: number;
  /** 本地时间 `YYYY-MM-DD HH:MM:SS.mmm` */
  time: string;
  level: LogLevelName;
  /** `app` / `host` / 插件 id */
  source: string;
  message: string;
}

export interface LogFilter {
  /** 最低级别；不传或 `null` 表示不过滤 */
  minLevel?: LogLevelName | null;
  /** 精确匹配来源（`app` / `host` / 插件 id） */
  source?: string | null;
  /** 消息子串（后端大小写不敏感） */
  text?: string | null;
  /** 只要 seq 比它大的（增量拉取） */
  afterSeq?: number | null;
  /** 最多返回多少条，超出保留最新的 */
  limit?: number | null;
}

export interface LogPage {
  records: LogRecord[];
  lastSeq: number;
  totalBytes: number;
  files: string[];
  dir: string;
}

export const LEVEL_TEXT: Record<LogLevelName, string> = {
  debug: "调试",
  info: "信息",
  warn: "警告",
  error: "错误",
};

// ─────────────────────── 设置（A7） ───────────────────────

export type ThemeMode = "system" | "light" | "dark";
export type AccentName = "blue" | "teal" | "purple" | "rose" | "green";
/** 皮肤轴：classic 保留原始外观；leafy-mist 随明暗轴切换晨露叶雾 / 月夜叶雾。 */
export type SkinName = "classic" | "leafy-mist";
/** 背景图片填充方式（`toolbox_core::settings::BackgroundFill`）。 */
export type BackgroundFill = "cover" | "contain" | "tile";

/** 应用级设置（`toolbox_core::settings::AppSettings`）。 */
export interface AppSettings {
  theme: ThemeMode;
  /** 皮肤：默认 classic（向后兼容旧配置） */
  skin: SkinName;
  accent: AccentName;
  /** 关闭按钮收进托盘（默认 true） */
  closeToTray: boolean;
  /** 启动时直接进托盘（自启场景） */
  startMinimized: boolean;
  /** 背景图片绝对路径；空串 = 不启用背景（A5） */
  backgroundImage: string;
  /** 覆盖 / 适应 / 平铺 */
  backgroundFill: BackgroundFill;
  /** 透明度 0–100（%） */
  backgroundOpacity: number;
  /** 模糊 0–40（px） */
  backgroundBlur: number;
  /** 遮罩 0–60（%），浅色压白、深色压黑 */
  backgroundMask: number;
}

/** 开机自启状态（`toolbox_core::autostart::AutostartState`）。 */
export interface AutostartState {
  enabled: boolean;
  /** 注册表里实际写着的命令行，可能指向旧路径 */
  command: string | null;
}

/** 旧脚本留下的启动入口。 */
export interface LegacyEntry {
  /** `run-value` 或 `scheduled-task` */
  kind: string;
  name: string;
  detail: string;
}

export interface AppComponent {
  name: string;
  version: string;
  role: string;
}

/** 关于页的环境信息（`app_info`）。 */
export interface AppInfo {
  version: string;
  os: string;
  webview2: string | null;
  dataDir: string;
  logDir: string;
  configPath: string;
  dataWritable: boolean;
  components: AppComponent[];
}

// ─────────────────────── 调度器（B5） ───────────────────────

/** 触发方式（`toolbox_core::scheduler::Trigger`，内部 tag = kind）。 */
export type ScheduleTrigger =
  | { kind: "daily"; time: string }
  | { kind: "interval"; minutes: number };

/** 一个定时任务（`toolbox_core::scheduler::Schedule`）。 */
export interface Schedule {
  id: string;
  name: string;
  pluginId: string;
  action: string;
  /** `null` = 用插件已保存的配置 */
  args: unknown;
  trigger: ScheduleTrigger;
  enabled: boolean;
  /** 危险动作的无人值守授权（未勾选时后端拒绝保存） */
  allowDanger: boolean;
  lastRun: string | null;
  lastStatus: string | null;
  lastRunEpoch: number | null;
  lastRunDay: string | null;
}

/** 列表项：任务本体 + 界面要展示的派生字段。 */
export interface ScheduleView {
  schedule: Schedule;
  /** 如「每天 22:00」「每 30 分钟」 */
  triggerText: string;
  /** 下次时间（「今天 22:00」「约 5 分钟后」），停用时为 null */
  nextRun: string | null;
  /** 动作是不是危险动作 */
  danger: boolean;
}
