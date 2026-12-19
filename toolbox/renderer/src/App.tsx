import { useEffect, useMemo, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { listen } from "@tauri-apps/api/event";
import { api } from "@/lib/ipc";
import type { AppSettings } from "@/lib/ipc";
import {
  DEFAULT_SETTINGS,
  applyBackground,
  readSettingsMirror,
  saveSettingsMirror,
} from "@/lib/appearance";
import { applyAccent, resolveTheme } from "@/lib/accent";
import type { ResolvedTheme } from "@/lib/accent";
import { HomePage } from "@/pages/HomePage";
import { PluginsPage } from "@/pages/PluginsPage";
import { LogsPage } from "@/pages/LogsPage";
import { SchedulesPage } from "@/pages/SchedulesPage";
import { SettingsPage } from "@/pages/SettingsPage";
import "./App.css";

const NAV = [
  { id: "home", label: "主界面" },
  { id: "plugins", label: "插件" },
  { id: "schedules", label: "计划" },
  { id: "logs", label: "日志" },
];

const PAGE_TITLE: Record<string, string> = {
  home: "主界面",
  plugins: "插件",
  schedules: "计划",
  logs: "日志",
  settings: "设置",
};

/** 浏览器预览时 Tauri 全局不存在，统一吞掉错误，避免整个界面白屏。 */
async function tauriCall(fn: () => Promise<unknown>) {
  try {
    await fn();
  } catch (e) {
    console.warn("[toolbox] Tauri API 不可用（浏览器预览模式？）", e);
  }
}

export default function App() {
  const [active, setActive] = useState("home");
  /** 从主界面点插件带过来的选中目标；null = 不指定 */
  const [focusPlugin, setFocusPlugin] = useState<string | null>(null);
  /** 从插件概览「查看日志」带过来的来源过滤；null = 不过滤 */
  const [logSource, setLogSource] = useState<string | null>(null);

  /**
   * 设置由后端持有，界面只是镜像。
   *
   * 初始值先取 localStorage 里最后一次已知的设置（启动器已在 React 挂载前把
   * 外观套上去了），IPC 回来后再用后端值校准——这样深色主题与背景图不会白闪。
   */
  const [settings, setSettings] = useState<AppSettings>(
    () => readSettingsMirror() ?? DEFAULT_SETTINGS
  );

  /** 跟随系统时要响应 Windows 的浅/深切换，不能只在启动时读一次 */
  const [systemDark, setSystemDark] = useState(() =>
    window.matchMedia("(prefers-color-scheme: dark)").matches
  );

  useEffect(() => {
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const onChange = (e: MediaQueryListEvent) => setSystemDark(e.matches);
    mq.addEventListener("change", onChange);
    return () => mq.removeEventListener("change", onChange);
  }, []);

  useEffect(() => {
    api
      .settingsGet()
      .then(setSettings)
      // 设置读不出来不该挡住主界面：用默认外观继续，日志页里能看到后端的警告
      .catch((e) => console.warn("[toolbox] 读取设置失败，使用默认外观", e));
  }, []);

  // 托盘菜单「打开设置」通过事件切页：后端只发意图，路由仍归前端管
  useEffect(() => {
    let stop: (() => void) | null = null;
    listen<string>("navigate", (e) => {
      if (e.payload) setActive(e.payload);
    })
      .then((unlisten) => {
        stop = unlisten;
      })
      .catch((e) => console.warn("[toolbox] 监听 navigate 失败", e));
    return () => stop?.();
  }, []);

  const resolved: ResolvedTheme = useMemo(
    () =>
      settings.theme === "system"
        ? systemDark
          ? "dark"
          : "light"
        : resolveTheme(settings.theme),
    [settings.theme, systemDark]
  );

  // 主题与强调色都落到 :root 上；两套色值不同，主题变化必须重算强调色
  useEffect(() => {
    document.documentElement.dataset.theme = resolved;
    applyAccent(settings.accent, resolved);
  }, [resolved, settings.accent]);

  // 背景（A5）：色值/CSS 全在前端，后端只存字段
  useEffect(() => {
    applyBackground(settings, resolved);
  }, [settings, resolved]);

  // 镜像最后一次已知设置：下次启动由 bootstrapAppearance() 同步套用，避免白闪
  useEffect(() => {
    saveSettingsMirror(settings);
  }, [settings]);

  const goPlugins = (id: string | null) => {
    setFocusPlugin(id);
    setActive("plugins");
  };

  return (
    <div className="app-shell">
      {/* 背景层在 shell 内部，才能被圆角裁掉；表面（标题栏/侧栏/卡片）在它上面 */}
      <div className="bg-layer" aria-hidden />
      <div className="bg-scrim" aria-hidden />

      <header className="titlebar" data-tauri-drag-region>
        <div className="brand" data-tauri-drag-region>
          <span className="brand-mark" aria-hidden />
          <span className="brand-name" data-tauri-drag-region>
            工具箱
          </span>
        </div>
        <div className="win-controls">
          <button
            className="win-btn"
            title="最小化"
            onClick={() => tauriCall(() => getCurrentWindow().minimize())}
          >
            <svg width="10" height="10" viewBox="0 0 10 10">
              <path d="M1 5h8" stroke="currentColor" strokeWidth="1" />
            </svg>
          </button>
          <button
            className="win-btn"
            title="最大化 / 还原"
            onClick={() => tauriCall(() => getCurrentWindow().toggleMaximize())}
          >
            <svg width="10" height="10" viewBox="0 0 10 10">
              <rect
                x="1.5"
                y="1.5"
                width="7"
                height="7"
                fill="none"
                stroke="currentColor"
                strokeWidth="1"
              />
            </svg>
          </button>
          <button
            className="win-btn close"
            title="关闭"
            onClick={() => tauriCall(() => getCurrentWindow().close())}
          >
            <svg width="10" height="10" viewBox="0 0 10 10">
              <path
                d="M1.5 1.5l7 7M8.5 1.5l-7 7"
                stroke="currentColor"
                strokeWidth="1"
              />
            </svg>
          </button>
        </div>
      </header>

      <div className="app-body">
        <aside className="sidebar">
          <nav className="nav">
            {NAV.map((item) => (
              <button
                key={item.id}
                className={`nav-item${active === item.id ? " is-active" : ""}`}
                onClick={() => {
                  // 直接点「插件」= 不指定选中项，避免上次的 focus 残留
                  if (item.id === "plugins") setFocusPlugin(null);
                  setActive(item.id);
                }}
              >
                {item.label}
              </button>
            ))}
          </nav>
          {/* 设置固定在左下角，不随插件列表滚动 */}
          <div className="sidebar-footer">
            <button
              className={`nav-item${active === "settings" ? " is-active" : ""}`}
              onClick={() => setActive("settings")}
            >
              设置
            </button>
          </div>
        </aside>

        <main className="content">
          <h1 className="page-title">{PAGE_TITLE[active]}</h1>

          {active === "home" && (
            <HomePage
              onOpenLogs={() => {
                setLogSource(null);
                setActive("logs");
              }}
              onOpenPlugin={goPlugins}
              onOpenPlugins={() => goPlugins(null)}
            />
          )}

          {active === "plugins" && (
            <PluginsPage
              focusId={focusPlugin}
              onViewLogs={(id) => {
                setLogSource(id);
                setActive("logs");
              }}
            />
          )}

          {active === "logs" && (
            <LogsPage sourceFilter={logSource} onClearSource={() => setLogSource(null)} />
          )}

          {active === "schedules" && <SchedulesPage />}

          {active === "settings" && (
            <SettingsPage settings={settings} onSettings={setSettings} />
          )}
        </main>
      </div>
    </div>
  );
}
