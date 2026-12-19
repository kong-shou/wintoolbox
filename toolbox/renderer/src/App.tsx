import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { listen } from "@tauri-apps/api/event";
import { api } from "@/lib/ipc";
import type { AppSettings } from "@/lib/ipc";
import {
  DEFAULT_SETTINGS,
  applyBackground,
  normalizeSkin,
  readSettingsMirror,
  saveSettingsMirror,
} from "@/lib/appearance";
import { applyAccent, resolveTheme } from "@/lib/accent";
import type { ResolvedTheme } from "@/lib/accent";
import { AppearanceProvider } from "@/lib/appearance-context";
import { FeedbackProvider } from "@/components/Feedback";
import { Clover } from "@/components/Clover";
import { Icon, type IconName } from "@/components/Icon";
import { HomePage } from "@/pages/HomePage";
import { PluginsPage } from "@/pages/PluginsPage";
import { LogsPage } from "@/pages/LogsPage";
import { SchedulesPage } from "@/pages/SchedulesPage";
import { SettingsPage } from "@/pages/SettingsPage";
import "./App.css";

interface NavItem {
  id: string;
  label: string;
  icon: IconName;
}

const PRIMARY_NAV: NavItem[] = [
  { id: "home", label: "主界面", icon: "home" },
  { id: "plugins", label: "插件", icon: "plugins" },
  { id: "schedules", label: "计划", icon: "calendar" },
  { id: "logs", label: "日志", icon: "logs" },
];

const SETTINGS_NAV: NavItem = { id: "settings", label: "设置", icon: "settings" };
const NAV_ORDER = ["home", "plugins", "schedules", "logs", "settings"];

const PAGE_TITLE: Record<string, string> = {
  home: "主界面",
  plugins: "插件",
  schedules: "计划",
  logs: "日志",
  settings: "设置",
};

const PAGE_SUBTITLE: Record<string, string> = {
  home: "一切工具，正在叶隙间安静待命。",
  plugins: "像照看每一片叶子一样，照看你的工具。",
  schedules: "把琐碎留给时间，让它在安静的时刻完成。",
  logs: "每一次运行，都沿着叶脉留下清晰印记。",
  settings: "换一种雾色，也换一种心情。",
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
  const activeRef = useRef(active);
  const [direction, setDirection] = useState<"forward" | "back">("forward");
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

  const contentRef = useRef<HTMLElement | null>(null);
  const navRef = useRef<HTMLElement | null>(null);
  const [pill, setPill] = useState({ top: 0, height: 44 });
  const [washKey, setWashKey] = useState(0);
  const washTimer = useRef<number | null>(null);
  const washSignature = useRef<string>("");

  /** 侧栏插件角标：只显示运行数与异常数，不显示插件详情。 */
  const [pluginStats, setPluginStats] = useState({ running: 0, error: 0 });

  useEffect(() => {
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const onChange = (e: MediaQueryListEvent) => setSystemDark(e.matches);
    mq.addEventListener("change", onChange);
    return () => mq.removeEventListener("change", onChange);
  }, []);

  useEffect(() => {
    api
      .settingsGet()
      .then((raw) => {
        // 老后端不认识 skin 时，归一成 classic，避免 undefined 进入数据集
        const incoming = { ...DEFAULT_SETTINGS, ...raw, skin: normalizeSkin(raw.skin) };
        setSettings(incoming);
      })
      // 设置读不出来不该挡住主界面：用默认外观继续，日志页里能看到后端的警告
      .catch((e) => console.warn("[toolbox] 读取设置失败，使用默认外观", e));
  }, []);

  /**
   * 环境微动效的「静息门」。
   *
   * 主卡插画呼吸、运行光点脉冲等无限循环动画只在该窗口处于前台且用户近
   * 3 秒内有交互时播放。窗口失焦、被隐藏或静置 3 秒后给 <html> 打上
   * data-ambient="quiet"，由 motion.css 统一暂停所有 CSS 动画——
   * 在 240Hz 高刷 / 软件合成的机器上空闲仍能回到 ~0% CPU，鼠标一动立刻恢复。
   */
  useEffect(() => {
    const root = document.documentElement;
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)");
    let timer: number | null = null;
    let quiet = false;
    const goQuiet = () => {
      if (quiet) return;
      quiet = true;
      root.dataset.ambient = "quiet";
    };
    const wake = () => {
      if (document.hidden || reduced.matches || !document.hasFocus()) {
        goQuiet();
        return;
      }
      if (quiet) {
        quiet = false;
        root.dataset.ambient = "active";
      }
      if (timer !== null) window.clearTimeout(timer);
      timer = window.setTimeout(goQuiet, 3000);
    };
    const onVisibility = () => {
      if (document.hidden) goQuiet();
      else wake();
    };
    const onBlur = () => goQuiet();
    wake();
    window.addEventListener("pointermove", wake, { passive: true });
    window.addEventListener("pointerdown", wake, { passive: true });
    window.addEventListener("keydown", wake);
    window.addEventListener("wheel", wake, { passive: true });
    window.addEventListener("focus", wake);
    window.addEventListener("blur", onBlur);
    document.addEventListener("visibilitychange", onVisibility);
    reduced.addEventListener("change", wake);
    return () => {
      if (timer !== null) window.clearTimeout(timer);
      window.removeEventListener("pointermove", wake);
      window.removeEventListener("pointerdown", wake);
      window.removeEventListener("keydown", wake);
      window.removeEventListener("wheel", wake);
      window.removeEventListener("focus", wake);
      window.removeEventListener("blur", onBlur);
      document.removeEventListener("visibilitychange", onVisibility);
      reduced.removeEventListener("change", wake);
      delete root.dataset.ambient;
    };
  }, []);

  // 刷新侧栏角标（运行数 / 异常数）。监听事件 + 低频兜底轮询，卸载清理。
  useEffect(() => {
    let stop: (() => void) | null = null;
    let alive = true;
    const refresh = async () => {
      try {
        const list = await api.pluginsList();
        if (!alive) return;
        setPluginStats({
          running: list.filter((p) => p.state.state === "running").length,
          error: list.filter((p) => p.state.state === "error").length,
        });
      } catch {
        /* 预览模式或后端暂不可用：角标保持上一次值 */
      }
    };
    void refresh();
    const timer = window.setInterval(refresh, 8000);
    listen("plugins-changed", () => void refresh())
      .then((unlisten) => {
        stop = unlisten;
      })
      .catch(() => {});
    return () => {
      alive = false;
      window.clearInterval(timer);
      stop?.();
    };
  }, []);

  // 托盘菜单「打开设置」通过事件切页：后端只发意图，路由仍归前端管
  useEffect(() => {
    let stop: (() => void) | null = null;
    listen<string>("navigate", (e) => {
      if (e.payload) navigate(e.payload);
    })
      .then((unlisten) => {
        stop = unlisten;
      })
      .catch((e) => console.warn("[toolbox] 监听 navigate 失败", e));
    return () => stop?.();
    // navigate 由 useCallback([]) 保持稳定，不随渲染变化
    // eslint-disable-next-line react-hooks/exhaustive-deps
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

  const skin = normalizeSkin(settings.skin);
  const isLeafy = skin === "leafy-mist";

  // 主题、皮肤、强调色与背景一起落到 <html>；用 layout effect 在绘制前完成，切换不闪。
  useLayoutEffect(() => {
    const root = document.documentElement;
    root.dataset.skin = skin;
    root.dataset.theme = resolved;
    applyAccent(settings.accent, resolved, skin);
    applyBackground({ ...settings, skin }, resolved);
  }, [resolved, skin, settings]);

  // 主题/皮肤/壁纸变化时触发一次轻量级光晕扩散，不阻断操作、不改布局。
  useEffect(() => {
    const hasWallpaper = Boolean(settings.backgroundImage.trim());
    const signature = `${skin}|${resolved}|${hasWallpaper}`;
    if (washSignature.current && washSignature.current !== signature) {
      setWashKey((k) => k + 1);
    }
    washSignature.current = signature;
  }, [skin, resolved, settings.backgroundImage]);

  useEffect(() => {
    if (washKey === 0) return;
    const root = document.documentElement;
    root.classList.add("is-theme-wash");
    if (washTimer.current !== null) window.clearTimeout(washTimer.current);
    washTimer.current = window.setTimeout(() => {
      root.classList.remove("is-theme-wash");
      washTimer.current = null;
    }, 420);
    return () => {
      if (washTimer.current !== null) {
        window.clearTimeout(washTimer.current);
        washTimer.current = null;
      }
      root.classList.remove("is-theme-wash");
    };
  }, [washKey]);

  // 镜像最后一次已知设置：下次启动由 bootstrapAppearance() 同步套用，避免白闪
  useEffect(() => {
    saveSettingsMirror(settings);
  }, [settings]);

  const navigate = useCallback((id: string) => {
    const prev = activeRef.current;
    if (!id || id === prev) return;
    const pi = NAV_ORDER.indexOf(prev);
    const ni = NAV_ORDER.indexOf(id);
    if (pi >= 0 && ni >= 0) setDirection(ni < pi ? "back" : "forward");
    else setDirection("forward");
    activeRef.current = id;
    setActive(id);
  }, []);

  // 切页后回到顶部，避免上一页的滚动位置带到新页面
  useEffect(() => {
    contentRef.current?.scrollTo({ top: 0 });
  }, [active]);

  // 量当前 nav 项的位置，驱动悬浮胶囊的弹性滑块（窗口缩放/皮肤切换时重算）
  const measurePill = useCallback(() => {
    const nav = navRef.current;
    if (!nav) return;
    const el = nav.querySelector<HTMLElement>(`[data-nav-id="${active}"]`);
    if (!el) return;
    setPill((prev) =>
      prev.top === el.offsetTop && prev.height === el.offsetHeight
        ? prev
        : { top: el.offsetTop, height: el.offsetHeight }
    );
  }, [active]);

  useLayoutEffect(() => {
    measurePill();
    const nav = navRef.current;
    if (!nav) return;
    const ro = new ResizeObserver(measurePill);
    ro.observe(nav);
    window.addEventListener("resize", measurePill);
    return () => {
      ro.disconnect();
      window.removeEventListener("resize", measurePill);
    };
  }, [measurePill, skin]);

  const goPlugins = useCallback(
    (id: string | null) => {
      setFocusPlugin(id);
      navigate("plugins");
    },
    [navigate]
  );

  const navItems = isLeafy ? [...PRIMARY_NAV, SETTINGS_NAV] : PRIMARY_NAV;
  const badgeCount = pluginStats.error > 0 ? pluginStats.error : pluginStats.running;
  const badgeTitle =
    pluginStats.error > 0
      ? `${pluginStats.error} 个插件需要照看`
      : `${pluginStats.running} 个常驻插件运行中`;

  const renderNavButton = (item: NavItem) => {
    const isActive = active === item.id;
    return (
      <button
        key={item.id}
        type="button"
        data-nav-id={item.id}
        className={`nav-item${isActive ? " is-active" : ""}`}
        aria-current={isActive ? "page" : undefined}
        onClick={() => {
          // 直接点「插件」= 不指定选中项，避免上次的 focus 残留
          if (item.id === "plugins") setFocusPlugin(null);
          navigate(item.id);
        }}
      >
        <span className="nav-icon" aria-hidden>
          <Icon name={item.icon} size={18} strokeWidth={1.7} />
        </span>
        <span className="nav-label">{item.label}</span>
        {item.id === "plugins" && badgeCount > 0 && (
          <span
            key={`${pluginStats.error > 0 ? "warn" : "run"}-${badgeCount}`}
            className={`nav-badge${pluginStats.error > 0 ? " is-warn" : ""}`}
            title={badgeTitle}
            aria-label={badgeTitle}
          >
            {badgeCount > 99 ? "99+" : badgeCount}
          </span>
        )}
      </button>
    );
  };

  const page =
    active === "home" ? (
      <HomePage
        onOpenLogs={() => {
          setLogSource(null);
          navigate("logs");
        }}
        onOpenPlugin={goPlugins}
        onOpenPlugins={() => goPlugins(null)}
        onOpenSchedules={() => navigate("schedules")}
      />
    ) : active === "plugins" ? (
      <PluginsPage
        focusId={focusPlugin}
        onViewLogs={(id) => {
          setLogSource(id);
          navigate("logs");
        }}
      />
    ) : active === "logs" ? (
      <LogsPage sourceFilter={logSource} onClearSource={() => setLogSource(null)} />
    ) : active === "schedules" ? (
      <SchedulesPage />
    ) : (
      <SettingsPage settings={settings} onSettings={setSettings} />
    );

  const appearance = useMemo(
    () => ({ settings, resolved, skin, isLeafy }),
    [settings, resolved, skin, isLeafy]
  );

  return (
    <FeedbackProvider>
      <AppearanceProvider value={appearance}>
        <div className={`app-shell ${isLeafy ? "is-leafy" : "is-classic"}`}>
          {/* 背景层在 shell 内部，才能被圆角裁掉；表面（标题栏/侧栏/卡片）在它上面 */}
          <div className="bg-layer" aria-hidden />
          <div className="bg-scrim" aria-hidden />
          {washKey > 0 && <div key={washKey} className="theme-wash" aria-hidden />}

          <header className="titlebar" data-tauri-drag-region>
            <div className="brand" data-tauri-drag-region>
              {isLeafy ? (
                <Clover size={28} className="brand-clover" />
              ) : (
                <span className="brand-mark" aria-hidden />
              )}
              <span className="brand-name" data-tauri-drag-region>
                工具箱
              </span>
              {isLeafy && (
                <span className="brand-kicker" data-tauri-drag-region>
                  · 晨露工坊
                </span>
              )}
            </div>
            <div className="win-controls">
              <button
                type="button"
                className="win-btn"
                title="最小化"
                aria-label="最小化"
                onClick={() => tauriCall(() => getCurrentWindow().minimize())}
              >
                <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden>
                  <path d="M1 5h8" stroke="currentColor" strokeWidth="1" />
                </svg>
              </button>
              <button
                type="button"
                className="win-btn"
                title="最大化 / 还原"
                aria-label="最大化或还原"
                onClick={() => tauriCall(() => getCurrentWindow().toggleMaximize())}
              >
                <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden>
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
                type="button"
                className="win-btn close"
                title="关闭"
                aria-label="关闭"
                onClick={() => tauriCall(() => getCurrentWindow().close())}
              >
                <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden>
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
            <aside className={`sidebar${isLeafy ? " is-floating" : ""}`} aria-label="主导航">
              <nav className="nav" ref={navRef}>
                {isLeafy && (
                  <span
                    className="nav-pill"
                    aria-hidden
                    style={{
                      height: `${pill.height}px`,
                      transform: `translate3d(0, ${pill.top}px, 0)`,
                    }}
                  />
                )}
                {navItems.map(renderNavButton)}
              </nav>
              {isLeafy ? (
                <div className="sidebar-breeze">
                  <Clover size={32} />
                  <div className="sidebar-breeze-text">
                    <strong>叶隙时光</strong>
                    <span>工具在，安心在。</span>
                  </div>
                </div>
              ) : (
                /* 设置固定在左下角，不随插件列表滚动 */
                <div className="sidebar-footer">{renderNavButton(SETTINGS_NAV)}</div>
              )}
            </aside>

            <main className="content" ref={contentRef}>
              <div
                key={active}
                className={`page-transition is-${direction}${isLeafy ? " is-leafy" : ""}`}
              >
                {!isLeafy && <h1 className="page-title">{PAGE_TITLE[active]}</h1>}
                {isLeafy && active !== "home" && (
                  <header className="page-head">
                    <h1 className="page-title">{PAGE_TITLE[active]}</h1>
                    <p className="page-subtitle">{PAGE_SUBTITLE[active]}</p>
                  </header>
                )}
                {page}
              </div>
            </main>
          </div>
        </div>
      </AppearanceProvider>
    </FeedbackProvider>
  );
}
