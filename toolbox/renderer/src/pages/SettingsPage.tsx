import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
} from "react";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { api, formatError } from "@/lib/ipc";
import type {
  AccentName,
  AppInfo,
  AppSettings,
  AutostartState,
  BackgroundFill,
  LegacyEntry,
  SkinName,
  ThemeMode,
} from "@/lib/ipc";
import { ACCENTS } from "@/lib/accent";
import type { ResolvedTheme } from "@/lib/accent";
import { BACKGROUND_MAX } from "@/lib/appearance";
import { useAppearance } from "@/lib/appearance-context";
import { useFeedback } from "@/components/Feedback";
import type { ToastTone } from "@/components/Feedback";
import { Icon } from "@/components/Icon";
import type { IconName } from "@/components/Icon";
import { Segmented } from "@/components/ui/Segmented";
import type { SegmentedItem } from "@/components/ui/Segmented";
import { Switch as UiSwitch } from "@/components/ui/Switch";
import { Spinner } from "@/components/ui/Spinner";
import "./SettingsPage.css";

const THEMES: { id: ThemeMode; label: string; hint: string }[] = [
  { id: "system", label: "跟随系统", hint: "随 Windows 的浅色/深色自动切换" },
  { id: "light", label: "浅色", hint: "始终使用浅色" },
  { id: "dark", label: "深色", hint: "始终使用深色" },
];

const LEAFY_THEME_ITEMS: SegmentedItem<ThemeMode>[] = [
  {
    id: "light",
    label: "浅色",
    icon: <Icon name="sun" size={14} strokeWidth={1.75} />,
    testId: "theme-light",
  },
  {
    id: "dark",
    label: "深色",
    icon: <Icon name="moon" size={14} strokeWidth={1.75} />,
    testId: "theme-dark",
  },
  {
    id: "system",
    label: "跟随系统",
    icon: <Icon name="monitor" size={14} strokeWidth={1.75} />,
    testId: "theme-system",
  },
];

const FILLS: { id: BackgroundFill; label: string }[] = [
  { id: "cover", label: "覆盖" },
  { id: "contain", label: "适应" },
  { id: "tile", label: "平铺" },
];

const LEAFY_FILL_ITEMS: SegmentedItem<BackgroundFill>[] = FILLS.map((f) => ({
  id: f.id,
  label: f.label,
}));

const SKINS: { id: SkinName; name: string; desc: string }[] = [
  {
    id: "classic",
    name: "经典",
    desc: "利落蓝灰与自选强调色，熟悉的样子，一切照旧。",
  },
  {
    id: "leafy-mist",
    name: "晨露工坊",
    desc: "雾面奶白与翡翠暖金，随明暗化作晨露叶雾或月夜叶雾。",
  },
];

interface Props {
  settings: AppSettings;
  /** 本地立即生效；后端落盘成功后会用返回值再校准一次 */
  onSettings: (next: AppSettings) => void;
}

export function SettingsPage({ settings, onSettings }: Props) {
  const { isLeafy, resolved } = useAppearance();
  const { toast, confirm } = useFeedback();

  const [info, setInfo] = useState<AppInfo | null>(null);
  const [autostart, setAutostart] = useState<AutostartState | null>(null);
  const [legacy, setLegacy] = useState<LegacyEntry[]>([]);
  const [busy, setBusy] = useState(false);
  /** 当前正在执行的动作 key：让对应按钮显示 Spinner，而不是所有按钮一起转 */
  const [busyKey, setBusyKey] = useState<string | null>(null);
  /** 刚刚成功的动作 key：短暂显示微勾（1.6s 后恢复） */
  const [doneKey, setDoneKey] = useState<string | null>(null);
  const [error, setError] = useState("");
  const [note, setNote] = useState("");
  /** 背景图片是否存在；null = 没选图或还没查回来 */
  const [imageExists, setImageExists] = useState<boolean | null>(null);

  /**
   * 设置的最新值（乐观值的**唯一**副本）。
   *
   * 写盘时不能拿"点下去那一刻的快照"：拖滑块期间用户可能又改了主题/强调色，
   * 旧快照异步落盘会把新改动回滚（实测踩到过）。所以写盘一律在队列里
   * **执行时**才取最新值。
   */
  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  /** 本地改动的代次。落盘返回时只有代次没变，才用返回值校准界面。 */
  const localRev = useRef(0);
  /** 串行写队列：保证"最后改的"最后落盘，而不是看谁先回来。 */
  const writeChain = useRef<Promise<void>>(Promise.resolve());
  const saveTimer = useRef<number | null>(null);
  /** 组件是否仍挂载：卸载后异步回调不再 setState / onSettings。 */
  const aliveRef = useRef(true);
  /** 成功微勾的恢复定时器（复制、导出等）。 */
  const doneTimer = useRef<number | null>(null);
  const isLeafyRef = useRef(isLeafy);
  isLeafyRef.current = isLeafy;

  useEffect(() => {
    aliveRef.current = true;
    let alive = true;
    api
      .appInfo()
      .then((v) => {
        if (alive) setInfo(v);
      })
      .catch((e) => {
        if (alive) setError(formatError(e));
      });
    api
      .autostartGet()
      .then((v) => {
        if (alive) setAutostart(v);
      })
      .catch((e) => {
        if (alive) setError(formatError(e));
      });
    api
      .legacyScan()
      .then((v) => {
        if (alive) setLegacy(v);
      })
      .catch((e) => {
        if (alive) setError(formatError(e));
      });
    return () => {
      alive = false;
    };
  }, []);

  // 卸载清理：标记失活 + 清掉成功微勾定时器
  useEffect(() => {
    aliveRef.current = true;
    return () => {
      aliveRef.current = false;
      if (doneTimer.current !== null) {
        window.clearTimeout(doneTimer.current);
        doneTimer.current = null;
      }
    };
  }, []);

  // 背景图片被移动/删除时，界面上要看得出来，否则用户只会觉得"设置没生效"
  useEffect(() => {
    const path = settings.backgroundImage.trim();
    if (!path) {
      setImageExists(null);
      return;
    }
    let alive = true;
    api
      .backgroundCheck(path)
      .then((ok) => {
        if (alive) setImageExists(ok);
      })
      .catch(() => {
        if (alive) setImageExists(null);
      });
    return () => {
      alive = false;
    };
  }, [settings.backgroundImage]);

  /**
   * 把当前值排进写队列。队列里执行时才取快照，所以：
   * - 旧改动不会覆盖新改动（每次都写"此刻的最新值"）；
   * - 落盘顺序 = 用户操作顺序。
   */
  const flush = useCallback((): Promise<void> => {
    writeChain.current = writeChain.current.then(async () => {
      const snapshot = { ...settingsRef.current };
      const rev = localRev.current;
      try {
        // 后端返回落盘后的值（越界值已被夹回区间），拿它校准界面与镜像
        const saved = await api.settingsSet(snapshot);
        if (!aliveRef.current) return;
        if (rev === localRev.current) {
          settingsRef.current = saved;
          onSettings(saved);
        }
        setError("");
      } catch (e) {
        if (aliveRef.current) {
          const msg = formatError(e);
          setError(msg);
          if (isLeafyRef.current) toast(msg, "error");
        }
      }
    });
    return writeChain.current;
  }, [onSettings, toast]);

  /** 本地先生效 + 立刻排一次写盘。 */
  const apply = useCallback(
    (patch: Partial<AppSettings>): AppSettings => {
      const next = { ...settingsRef.current, ...patch };
      // 同步更新 ref：紧随其后的 flush 不等 React 重渲染就能读到新值
      settingsRef.current = next;
      localRev.current += 1;
      onSettings(next);
      return next;
    },
    [onSettings]
  );

  const update = useCallback(
    async (patch: Partial<AppSettings>) => {
      apply(patch);
      await flush();
    },
    [apply, flush]
  );

  /**
   * 拖滑块用：本地立刻生效（背景是实时的），写盘防抖 200 ms——
   * 不能每动一像素写一次设置文件。
   */
  const live = useCallback(
    (patch: Partial<AppSettings>) => {
      apply(patch);
      if (saveTimer.current !== null) window.clearTimeout(saveTimer.current);
      saveTimer.current = window.setTimeout(() => {
        saveTimer.current = null;
        void flush();
      }, 200);
    },
    [apply, flush]
  );

  // 切走设置页时把还没落盘的拖动值补上，不然最后 200 ms 的调整会丢
  useEffect(
    () => () => {
      if (saveTimer.current === null) return;
      window.clearTimeout(saveTimer.current);
      saveTimer.current = null;
      void flush();
    },
    [flush]
  );

  /** 后端返回新设置（导入/重置）后接管：作废未落盘的旧快照，避免被回滚。 */
  const adopt = useCallback(
    (next: AppSettings) => {
      if (saveTimer.current !== null) {
        window.clearTimeout(saveTimer.current);
        saveTimer.current = null;
      }
      settingsRef.current = next;
      localRev.current += 1;
      onSettings(next);
    },
    [onSettings]
  );

  /** 等写队列排空并取消防抖中的滑块写入，再执行会整体覆盖设置的操作。 */
  const quiesce = useCallback(async () => {
    if (saveTimer.current !== null) {
      window.clearTimeout(saveTimer.current);
      saveTimer.current = null;
    }
    await writeChain.current;
  }, []);

  const flashDone = useCallback((key: string) => {
    if (!aliveRef.current) return;
    setDoneKey(key);
    if (doneTimer.current !== null) window.clearTimeout(doneTimer.current);
    doneTimer.current = window.setTimeout(() => {
      doneTimer.current = null;
      if (aliveRef.current) setDoneKey(null);
    }, 1600);
  }, []);

  /** 晨露工坊用 Toast，经典模式保持原有的行内 note，不改变经典静态外观。 */
  const announceFor = useCallback(
    (leafy: boolean, message: string, tone: ToastTone = "info") => {
      if (!aliveRef.current) return;
      if (leafy) toast(message, tone);
      else setNote(message);
    },
    [toast]
  );

  const announce = useCallback(
    (message: string, tone: ToastTone = "info") =>
      announceFor(isLeafyRef.current, message, tone),
    [announceFor]
  );

  const guard = useCallback(
    async (key: string, fn: () => Promise<void>) => {
      if (!aliveRef.current) return;
      setBusy(true);
      setBusyKey(key);
      setError("");
      setNote("");
      try {
        await fn();
      } catch (e) {
        if (aliveRef.current) {
          const msg = formatError(e);
          setError(msg);
          toast(msg, "error");
        }
      } finally {
        if (aliveRef.current) {
          setBusy(false);
          setBusyKey(null);
        }
      }
    },
    [toast]
  );

  const copy = useCallback(
    async (key: string, text: string, label: string) => {
      try {
        await navigator.clipboard.writeText(text);
        if (!aliveRef.current) return;
        flashDone(key);
        announce(`${label}已复制`, "success");
      } catch {
        if (!aliveRef.current) return;
        if (isLeafyRef.current) toast("复制失败，请手动选中路径复制", "error");
        else setNote(`复制失败：${text}`);
      }
    },
    [announce, flashDone, toast]
  );

  const openDir = useCallback(
    (key: string, path: string) =>
      guard(key, async () => {
        await api.openPath(path);
      }),
    [guard]
  );

  /** 选背景图：只挑路径，**不复制文件**——用户删了图就该看到"找不到这个文件"。 */
  const pickBackground = useCallback(
    () =>
      guard("pick-bg", async () => {
        const picked = await openDialog({
          title: "选择背景图片",
          multiple: false,
          directory: false,
          filters: [
            {
              name: "图片",
              extensions: ["png", "jpg", "jpeg", "webp", "gif", "bmp", "avif"],
            },
          ],
        });
        if (typeof picked !== "string") return;
        await update({ backgroundImage: picked });
        flashDone("pick-bg");
        announce("背景已更新", "success");
      }),
    [guard, update, flashDone, announce]
  );

  const clearBackground = useCallback(() => {
    if (!settingsRef.current.backgroundImage) return;
    void update({ backgroundImage: "" });
    flashDone("clear-bg");
    announce("已清除背景图片", "success");
  }, [update, flashDone, announce]);

  const exportBackup = useCallback(
    () =>
      guard("export", async () => {
        const path = await saveDialog({
          title: "导出备份",
          defaultPath: `wintoolbox-backup-${new Date().toISOString().slice(0, 10)}.json`,
          filters: [{ name: "JSON", extensions: ["json"] }],
        });
        if (typeof path !== "string") return;
        const count = await api.configExport(path);
        flashDone("export");
        if (isLeafyRef.current) announce(`已导出 ${count} 个插件配置`, "success");
        else setNote(`已导出 ${count} 个插件配置到 ${path}`);
      }),
    [guard, flashDone, announce]
  );

  const importBackup = useCallback(async () => {
    const ok = await confirm({
      title: "从备份恢复？",
      message: "恢复会覆盖当前的插件配置与外观设置（同名插件逐个按 schema 重新校验）。",
      confirmLabel: "恢复",
      cancelLabel: "取消",
      danger: true,
    });
    if (!ok) return;
    await guard("import", async () => {
      const picked = await openDialog({
        title: "选择备份文件",
        multiple: false,
        directory: false,
        filters: [{ name: "JSON", extensions: ["json"] }],
      });
      if (typeof picked !== "string") return;
      await quiesce();
      const count = await api.configImport(picked);
      // 恢复后重新拉一次，界面上立即反映新设置
      const s = await api.settingsGet();
      if (!aliveRef.current) return;
      adopt(s);
      flashDone("import");
      announceFor(
        s.skin === "leafy-mist",
        `已恢复 ${count} 个插件配置，外观设置也一并恢复`,
        "success"
      );
    });
  }, [confirm, guard, quiesce, adopt, flashDone, announceFor]);

  const clearLogs = useCallback(async () => {
    const ok = await confirm({
      title: "清空全部日志？",
      message: "内存记录与磁盘文件都会删除，无法恢复。",
      confirmLabel: "清空日志",
      cancelLabel: "取消",
      danger: true,
    });
    if (!ok) return;
    await guard("clear-logs", async () => {
      const removed = await api.logsClear();
      flashDone("clear-logs");
      announce(`已清空（删除 ${removed} 个文件）`, "success");
    });
  }, [confirm, guard, flashDone, announce]);

  const resetAll = useCallback(async () => {
    const ok = await confirm({
      title: "恢复默认外观与设置？",
      message: "皮肤、主题、强调色、背景与行为设置都会回到默认值；插件配置不受影响。",
      confirmLabel: "恢复默认",
      cancelLabel: "取消",
      danger: true,
    });
    if (!ok) return;
    await guard("reset", async () => {
      await quiesce();
      const s = await api.settingsReset();
      if (!aliveRef.current) return;
      adopt(s);
      flashDone("reset");
      announceFor(s.skin === "leafy-mist", "已恢复默认设置", "success");
    });
  }, [confirm, guard, quiesce, adopt, flashDone, announceFor]);

  const cleanLegacy = useCallback(async () => {
    const ok = await confirm({
      title: "清理旧启动项？",
      message: "只删除工具箱已知的那几个名字，其它启动项与计划任务不动。",
      confirmLabel: "清理",
      cancelLabel: "取消",
      danger: true,
    });
    if (!ok) return;
    await guard("clean-legacy", async () => {
      const removed = await api.legacyClean();
      const list = await api.legacyScan();
      if (!aliveRef.current) return;
      setLegacy(list);
      flashDone("clean-legacy");
      announce(
        removed.length > 0 ? `已清理：${removed.join("、")}` : "没有可清理的旧启动项",
        "success"
      );
    });
  }, [confirm, guard, flashDone, announce]);

  const toggleAutostart = useCallback(
    (next: boolean) =>
      guard("autostart", async () => {
        const s = await api.autostartSet(next);
        if (!aliveRef.current) return;
        setAutostart(s);
        flashDone("autostart");
        announce(next ? "已开启开机自启" : "已关闭开机自启", "success");
      }),
    [guard, flashDone, announce]
  );

  /** 皮肤切换：本地先套 data-skin（App 同步落 html 属性并持久化），立即热切换。 */
  const chooseSkin = useCallback(
    (skin: SkinName) => {
      if (settingsRef.current.skin === skin) return;
      void update({ skin });
      toast(skin === "leafy-mist" ? "已换上晨露工坊" : "已切回经典外观", "success");
    },
    [update, toast]
  );

  const changeTheme = useCallback(
    (mode: ThemeMode) => {
      void update({ theme: mode });
    },
    [update]
  );

  const accentPreset = ACCENTS[settings.accent] ?? ACCENTS.blue;
  const accentColor = resolved === "dark" ? accentPreset.dark[0] : accentPreset.light[0];
  const leafyThemeName = resolved === "dark" ? "月夜叶雾" : "晨露叶雾";
  const leafyThemeHint =
    settings.theme === "light"
      ? "晨露叶雾 · 始终使用浅色"
      : settings.theme === "dark"
        ? "月夜叶雾 · 始终使用深色"
        : "跟随 Windows 的浅色 / 深色自动切换";
  const hasBg = settings.backgroundImage.trim().length > 0;

  // ══════════════════════════════════════════════════════════════
  // 经典分支：保留原有结构与样式，仅在最顶部增加「外观风格」入口
  // ══════════════════════════════════════════════════════════════
  if (!isLeafy) {
    return (
      <div className="st">
        {error && <p className="st-error">{error}</p>}
        {note && <p className="st-note">{note}</p>}

        <section className="st-card st-skin-card">
          <h2 className="st-card-title">外观风格</h2>
          <div className="st-skin-grid" role="group" aria-label="外观风格">
            {SKINS.map((s) => {
              const active = settings.skin === s.id;
              return (
                <button
                  key={s.id}
                  type="button"
                  data-testid={`skin-${s.id}`}
                  className={`st-skin-choice${active ? " is-active" : ""}`}
                  aria-pressed={active}
                  onClick={() => chooseSkin(s.id)}
                >
                  <SkinPreview variant={s.id} resolved={resolved} accent={accentColor} />
                  <span className="st-skin-meta">
                    <span className="st-skin-top">
                      <span className="st-skin-name">{s.name}</span>
                      <span className="st-skin-check" aria-hidden>
                        <Icon name="check" size={11} strokeWidth={2.6} />
                      </span>
                    </span>
                    <span className="st-skin-desc">{s.desc}</span>
                  </span>
                </button>
              );
            })}
          </div>
        </section>

        <section className="st-card">
          <h2 className="st-card-title">外观</h2>

          <div className="st-row">
            <div className="st-row-label">
              <span>主题</span>
              <span className="st-row-hint">
                {THEMES.find((t) => t.id === settings.theme)?.hint ?? ""}
              </span>
            </div>
            <div className="st-seg">
              {THEMES.map((t) => (
                <button
                  key={t.id}
                  data-testid={`theme-${t.id}`}
                  className={`st-seg-item${settings.theme === t.id ? " is-active" : ""}`}
                  onClick={() => void update({ theme: t.id })}
                >
                  {t.label}
                </button>
              ))}
            </div>
          </div>

          <div className="st-row">
            <div className="st-row-label">
              <span>强调色</span>
              <span className="st-row-hint">按钮、选中态与状态点的主色</span>
            </div>
            <div className="st-swatches">
              {(Object.keys(ACCENTS) as AccentName[]).map((name) => {
                const preset = ACCENTS[name];
                const color = resolved === "dark" ? preset.dark[0] : preset.light[0];
                return (
                  <button
                    key={name}
                    className={`st-swatch${settings.accent === name ? " is-active" : ""}`}
                    title={preset.label}
                    onClick={() => void update({ accent: name })}
                  >
                    <span className="st-swatch-dot" style={{ background: color }} />
                    {preset.label}
                  </button>
                );
              })}
            </div>
          </div>
        </section>

        <section className="st-card">
          <h2 className="st-card-title">背景</h2>

          <div className="st-row">
            <div className="st-row-label">
              <span>背景图片</span>
              <span className="st-row-hint">
                留空 = 原来的纯色外观。图片只从本机读取（走 asset 协议，只放行这一张），
                不会复制、不会上传
              </span>
              <span className="st-path" title={settings.backgroundImage}>
                {settings.backgroundImage || "未选择"}
              </span>
              {imageExists === false && (
                <span className="st-row-hint is-warn">
                  找不到这个文件（可能被移动或删除），背景不会显示
                </span>
              )}
            </div>
            <div className="st-actions">
              <button className="st-btn" onClick={() => void pickBackground()} disabled={busy}>
                选择图片…
              </button>
              <button
                className="st-btn"
                onClick={clearBackground}
                disabled={busy || !settings.backgroundImage}
              >
                清除
              </button>
            </div>
          </div>

          <div className="st-row">
            <div className="st-row-label">
              <span>填充</span>
              <span className="st-row-hint">
                {settings.backgroundImage
                  ? "覆盖会裁掉边缘；适应会留边；平铺按原尺寸重复"
                  : "先选一张图片"}
              </span>
            </div>
            <div className="st-seg">
              {FILLS.map((f) => (
                <button
                  key={f.id}
                  className={`st-seg-item${
                    settings.backgroundFill === f.id ? " is-active" : ""
                  }`}
                  disabled={!settings.backgroundImage}
                  onClick={() => void update({ backgroundFill: f.id })}
                >
                  {f.label}
                </button>
              ))}
            </div>
          </div>

          <Slider
            label="透明度"
            hint="0 = 完全看不见，100 = 原图"
            value={settings.backgroundOpacity}
            max={BACKGROUND_MAX.opacity}
            unit="%"
            disabled={!settings.backgroundImage}
            onChange={(v) => live({ backgroundOpacity: v })}
          />
          <Slider
            label="模糊"
            hint="高斯模糊半径；图太花、字看不清时调大"
            value={settings.backgroundBlur}
            max={BACKGROUND_MAX.blur}
            unit="px"
            disabled={!settings.backgroundImage}
            onChange={(v) => live({ backgroundBlur: v })}
          />
          <Slider
            label="遮罩"
            hint="压一层纱保证文字可读：浅色主题压白、深色主题压黑"
            value={settings.backgroundMask}
            max={BACKGROUND_MAX.mask}
            unit="%"
            disabled={!settings.backgroundImage}
            onChange={(v) => live({ backgroundMask: v })}
          />
        </section>

        <section className="st-card">
          <h2 className="st-card-title">行为</h2>

          <div className="st-row">
            <div className="st-row-label">
              <span>开机自启</span>
              <span className="st-row-hint">
                {autostart?.enabled
                  ? `已注册：${autostart.command ?? ""}`
                  : "写入 HKCU\\...\\Run\\WinToolbox，指向当前程序"}
              </span>
              {autostart?.enabled &&
                autostart.command?.toLowerCase().includes("target\\debug") && (
                  <span className="st-row-hint is-warn">
                    当前注册的是调试版路径（target\debug）。发布版请关掉再开一次，让它指向正式
                    exe。
                  </span>
                )}
            </div>
            <Switch
              checked={autostart?.enabled ?? false}
              disabled={busy}
              onChange={toggleAutostart}
            />
          </div>

          <div className="st-row">
            <div className="st-row-label">
              <span>启动时最小化到托盘</span>
              <span className="st-row-hint">
                开机自启时不想闪窗口就打开它；手动双击启动也会直接进托盘
              </span>
            </div>
            <Switch
              checked={settings.startMinimized}
              onChange={(next) => void update({ startMinimized: next })}
            />
          </div>

          <div className="st-row">
            <div className="st-row-label">
              <span>关闭按钮最小化到托盘</span>
              <span className="st-row-hint">
                关闭后插件继续在后台跑；要真正退出请用托盘菜单的「退出」
              </span>
            </div>
            <Switch
              checked={settings.closeToTray}
              onChange={(next) => void update({ closeToTray: next })}
            />
          </div>

          {legacy.length > 0 && (
            <div className="st-row">
              <div className="st-row-label">
                <span>
                  旧启动项
                  <span className="st-badge is-warn">{legacy.length} 个</span>
                </span>
                <ul className="st-legacy">
                  {legacy.map((e) => (
                    <li key={`${e.kind}-${e.name}`}>
                      <code>{e.name}</code>
                      <span className="st-dim">
                        {e.kind === "run-value" ? "启动项" : "计划任务"} · {e.detail}
                      </span>
                    </li>
                  ))}
                </ul>
              </div>
              <div className="st-actions">
                <button
                  className="st-btn is-danger"
                  onClick={() => void cleanLegacy()}
                  disabled={busy}
                >
                  清理旧启动项
                </button>
              </div>
            </div>
          )}
        </section>

        <section className="st-card">
          <h2 className="st-card-title">位置</h2>

          {info ? (
            <>
              <PathRow
                label="数据目录"
                value={info.dataDir}
                ok={info.dataWritable}
                onOpen={() => void openDir("open-data", info.dataDir)}
                onCopy={() => void copy("copy-data", info.dataDir, "数据目录")}
              />
              <PathRow
                label="日志目录"
                value={info.logDir}
                onOpen={() => void openDir("open-logs", info.logDir)}
                onCopy={() => void copy("copy-logs", info.logDir, "日志目录")}
              />
              <PathRow
                label="设置文件"
                value={info.configPath}
                onCopy={() => void copy("copy-config", info.configPath, "设置文件路径")}
              />
              {!info.dataWritable && (
                <p className="st-warn">
                  数据目录不可写：配置保存与日志落盘都会失败。检查目录权限或磁盘空间。
                </p>
              )}
            </>
          ) : (
            <p className="st-hint">读取中…</p>
          )}
        </section>

        <section className="st-card">
          <h2 className="st-card-title">数据</h2>

          <div className="st-row">
            <div className="st-row-label">
              <span>备份与恢复</span>
              <span className="st-row-hint">
                导出外观设置与全部插件配置到一个 JSON；恢复时逐个按当前 schema 重新校验
              </span>
            </div>
            <div className="st-actions">
              <button className="st-btn" onClick={() => void exportBackup()} disabled={busy}>
                导出备份…
              </button>
              <button className="st-btn" onClick={() => void importBackup()} disabled={busy}>
                从备份恢复…
              </button>
            </div>
          </div>

          <div className="st-row">
            <div className="st-row-label">
              <span>日志</span>
              <span className="st-row-hint">清空内存记录与全部日志文件</span>
            </div>
            <div className="st-actions">
              <button className="st-btn is-danger" onClick={() => void clearLogs()} disabled={busy}>
                清理日志
              </button>
            </div>
          </div>

          <div className="st-row">
            <div className="st-row-label">
              <span>恢复默认</span>
              <span className="st-row-hint">只重置外观设置，插件配置保留</span>
            </div>
            <div className="st-actions">
              <button className="st-btn" onClick={() => void resetAll()} disabled={busy}>
                恢复默认外观
              </button>
            </div>
          </div>
        </section>

        <section className="st-card">
          <h2 className="st-card-title">关于</h2>

          {info ? (
            <>
              <div className="st-kv">
                <span className="st-kv-key">版本</span>
                <span className="st-kv-val">WinToolbox {info.version}</span>
              </div>
              <div className="st-kv">
                <span className="st-kv-key">系统</span>
                <span className="st-kv-val">{info.os}</span>
              </div>
              <div className="st-kv">
                <span className="st-kv-key">WebView2</span>
                <span className="st-kv-val">{info.webview2 ?? "未检测到"}</span>
              </div>
              <div className="st-kv">
                <span className="st-kv-key">许可</span>
                <span className="st-kv-val">MIT</span>
              </div>

              <table className="st-table">
                <thead>
                  <tr>
                    <th>组件</th>
                    <th>版本</th>
                    <th>作用</th>
                  </tr>
                </thead>
                <tbody>
                  {info.components.map((c) => (
                    <tr key={c.name}>
                      <td>{c.name}</td>
                      <td className="st-mono">{c.version}</td>
                      <td className="st-dim">{c.role}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </>
          ) : (
            <p className="st-hint">读取中…</p>
          )}
        </section>
      </div>
    );
  }

  // ══════════════════════════════════════════════════════════════
  // 晨露工坊 · 设置页
  // ══════════════════════════════════════════════════════════════
  return (
    <div className="lm-set">
      {error && (
        <div className="lm-set-banner is-error" role="alert">
          <span className="lm-set-banner-ico" aria-hidden>
            <Icon name="alert" size={15} strokeWidth={1.8} />
          </span>
          <span className="lm-set-banner-text">{error}</span>
          <button
            type="button"
            className="lm-set-banner-x"
            aria-label="关闭错误提示"
            onClick={() => setError("")}
          >
            <Icon name="x" size={13} strokeWidth={1.9} />
          </button>
        </div>
      )}

      {/* ── 外观 ── */}
      <LmCard
        icon="palette"
        tone="emerald"
        title="外观"
        sub="皮肤、明暗与强调色，都随此刻的心情。"
        index={0}
        className="lm-set-appearance"
      >
        <div className="lm-set-block">
          <div className="lm-set-block-head">
            <h3 className="lm-set-block-title">外观风格</h3>
            <span className="lm-set-block-hint">
              点一下即可即时切换，预览会跟随当前明暗实时变化。
            </span>
          </div>
          <div className="lm-set-skins" role="group" aria-label="外观风格">
            {SKINS.map((s) => {
              const active = settings.skin === s.id;
              return (
                <button
                  key={s.id}
                  type="button"
                  data-testid={`skin-${s.id}`}
                  className={`lm-set-skin${active ? " is-active" : ""}`}
                  aria-pressed={active}
                  onClick={() => chooseSkin(s.id)}
                >
                  <SkinPreview variant={s.id} resolved={resolved} accent={accentColor} />
                  <span className="lm-set-skin-meta">
                    <span className="lm-set-skin-top">
                      <span className="lm-set-skin-name">{s.name}</span>
                      <span className="lm-set-skin-state">
                        {active ? "正在使用" : "点击切换"}
                      </span>
                      <span className="lm-set-skin-check" aria-hidden>
                        <Icon name="check" size={12} strokeWidth={2.6} />
                      </span>
                    </span>
                    <span className="lm-set-skin-desc">{s.desc}</span>
                    <span className="lm-set-skin-tags" aria-hidden>
                      {s.id === "classic" ? (
                        <>
                          <i>自选强调色 · {accentPreset.label}</i>
                          <i>{resolved === "dark" ? "深色" : "浅色"}</i>
                        </>
                      ) : (
                        <>
                          <i>翡翠 × 暖金</i>
                          <i>{leafyThemeName}</i>
                        </>
                      )}
                    </span>
                  </span>
                </button>
              );
            })}
          </div>
        </div>

        <div className="lm-set-divider" aria-hidden />

        <div className="lm-set-block">
          <div className="lm-set-row lm-set-row-theme">
            <div className="lm-set-row-label">
              <span className="lm-set-row-title">明暗模式</span>
              <span className="lm-set-row-hint">{leafyThemeHint}</span>
              <span className="lm-set-theme-now">
                <span className={`lm-set-theme-dot is-${resolved}`} aria-hidden />
                <span>当前主题：{leafyThemeName}</span>
                <span className="lm-set-theme-sep" aria-hidden>
                  ·
                </span>
                <span>实际明暗：{resolved === "dark" ? "深色" : "浅色"}</span>
              </span>
            </div>
            <Segmented
              items={LEAFY_THEME_ITEMS}
              value={settings.theme}
              onChange={changeTheme}
              ariaLabel="明暗模式"
              className="is-emerald lm-set-seg"
            />
          </div>
        </div>

        <div className="lm-set-divider" aria-hidden />

        <div className="lm-set-block">
          <div className="lm-set-block-head">
            <h3 className="lm-set-block-title">强调色</h3>
            <span className="lm-set-block-hint">按钮、选中态与状态点的主色。</span>
          </div>
          <div className="lm-set-lock" role="note" aria-label="晨露工坊专属配色">
            <span className="lm-set-lock-dots" aria-hidden>
              <i className="is-emerald" />
              <i className="is-gold" />
            </span>
            <span className="lm-set-lock-copy">
              <strong>当前主题使用专属配色 · 翡翠 × 暖金</strong>
              <span>
                翡翠负责主操作与选中态，暖金点亮角标与点缀；自选强调色只在经典外观下生效。
              </span>
            </span>
            <span className="lm-set-lock-badge">
              <Icon name="lock" size={11} strokeWidth={1.9} />
              专属
            </span>
          </div>
        </div>
      </LmCard>

      {/* ── 背景 ── */}
      <LmCard
        icon="image"
        tone="gold"
        title="背景"
        sub="让喜欢的画面，安静地待在文字后面。"
        index={1}
      >
        <div className="lm-set-bg-top">
          <div className="lm-set-row-label">
            <span className="lm-set-row-title">背景图片</span>
            <span className="lm-set-row-hint">
              留空 = 原来的纯色外观。图片只从本机读取（走 asset 协议，只放行这一张），不会复制、不会上传。
            </span>
          </div>
          <div className="lm-set-actions">
            <button
              type="button"
              className="lm-set-btn is-primary"
              onClick={() => void pickBackground()}
              disabled={busy}
            >
              <span
                className="lm-set-btn-ico"
                key={busyKey === "pick-bg" ? "busy" : doneKey === "pick-bg" ? "done" : "idle"}
                aria-hidden
              >
                {busyKey === "pick-bg" ? (
                  <Spinner />
                ) : doneKey === "pick-bg" ? (
                  <Icon name="check" size={14} strokeWidth={2.2} />
                ) : (
                  <Icon name="image" size={14} strokeWidth={1.8} />
                )}
              </span>
              <span>{doneKey === "pick-bg" ? "已更新" : "选择图片…"}</span>
            </button>
            <button
              type="button"
              className={`lm-set-btn${doneKey === "clear-bg" ? " is-done" : ""}`}
              onClick={clearBackground}
              disabled={busy || !hasBg}
            >
              <span
                className="lm-set-btn-ico"
                key={doneKey === "clear-bg" ? "done" : "idle"}
                aria-hidden
              >
                {doneKey === "clear-bg" ? (
                  <Icon name="check" size={14} strokeWidth={2.2} />
                ) : (
                  <Icon name="x" size={13} strokeWidth={1.9} />
                )}
              </span>
              <span>清除</span>
            </button>
          </div>
        </div>

        <div
          className={`lm-set-pathbox${settings.backgroundImage ? "" : " is-empty"}${
            imageExists === false ? " is-missing" : ""
          }`}
          title={settings.backgroundImage || undefined}
        >
          <Icon name="image" size={14} strokeWidth={1.7} />
          <span className="lm-set-pathbox-text">
            {settings.backgroundImage || "未选择图片"}
          </span>
          {imageExists === true && hasBg && (
            <span className="lm-set-pathbox-ok">
              <Icon name="check" size={12} strokeWidth={2.2} />
              已找到
            </span>
          )}
        </div>

        {imageExists === false && (
          <div className="lm-set-banner is-warning" role="status">
            <span className="lm-set-banner-ico" aria-hidden>
              <Icon name="alert" size={15} strokeWidth={1.8} />
            </span>
            <span className="lm-set-banner-text">
              找不到这个文件（可能被移动或删除），背景不会显示。
            </span>
          </div>
        )}

        <div className="lm-set-divider" aria-hidden />

        <div className="lm-set-row lm-set-row-fill">
          <div className="lm-set-row-label">
            <span className="lm-set-row-title">填充</span>
            <span className="lm-set-row-hint">
              {hasBg
                ? "覆盖会裁掉边缘；适应会留边；平铺按原尺寸重复。"
                : "先选一张图片，再决定它如何铺开。"}
            </span>
          </div>
          <Segmented
            items={LEAFY_FILL_ITEMS}
            value={settings.backgroundFill}
            onChange={(id) => void update({ backgroundFill: id })}
            ariaLabel="背景填充方式"
            size="sm"
            className="lm-set-seg"
            disabled={!hasBg}
          />
        </div>

        <div className="lm-set-divider" aria-hidden />

        <div className={`lm-set-sliders${hasBg ? "" : " is-muted"}`}>
          <LmSlider
            label="透明度"
            hint="0 = 完全看不见，100 = 原图"
            value={settings.backgroundOpacity}
            max={BACKGROUND_MAX.opacity}
            unit="%"
            disabled={!hasBg}
            onChange={(v) => live({ backgroundOpacity: v })}
          />
          <LmSlider
            label="模糊"
            hint="高斯模糊半径；图太花、字看不清时调大"
            value={settings.backgroundBlur}
            max={BACKGROUND_MAX.blur}
            unit="px"
            disabled={!hasBg}
            onChange={(v) => live({ backgroundBlur: v })}
          />
          <LmSlider
            label="遮罩"
            hint="压一层纱保证文字可读：浅色压白、深色压黑"
            value={settings.backgroundMask}
            max={BACKGROUND_MAX.mask}
            unit="%"
            disabled={!hasBg}
            onChange={(v) => live({ backgroundMask: v })}
          />
        </div>
      </LmCard>

      {/* ── 行为 + 位置 ── */}
      <div className="lm-set-grid">
        <LmCard
          icon="power"
          tone="blue"
          title="行为"
          sub="决定工具箱如何启动，以及关闭时去哪里。"
          index={2}
        >
          <div className="lm-set-switchrow">
            <div className="lm-set-row-label">
              <span className="lm-set-row-title">开机自启</span>
              <span className="lm-set-row-hint">
                {autostart?.enabled
                  ? `已注册：${autostart.command ?? ""}`
                  : "写入 HKCU\\...\\Run\\WinToolbox，指向当前程序"}
              </span>
            </div>
            <UiSwitch
              checked={autostart?.enabled ?? false}
              disabled={busy}
              label="开机自启"
              onChange={toggleAutostart}
            />
          </div>
          {autostart?.enabled &&
            autostart.command?.toLowerCase().includes("target\\debug") && (
              <div className="lm-set-banner is-warning" role="status">
                <span className="lm-set-banner-ico" aria-hidden>
                  <Icon name="alert" size={15} strokeWidth={1.8} />
                </span>
                <span className="lm-set-banner-text">
                  当前注册的是调试版路径（target\debug）。发布版请关掉再开一次，让它指向正式
                  exe。
                </span>
              </div>
            )}

          <div className="lm-set-divider" aria-hidden />

          <div className="lm-set-switchrow">
            <div className="lm-set-row-label">
              <span className="lm-set-row-title">启动时最小化到托盘</span>
              <span className="lm-set-row-hint">
                开机自启时不想闪窗口就打开它；手动双击启动也会直接进托盘。
              </span>
            </div>
            <UiSwitch
              checked={settings.startMinimized}
              label="启动时最小化到托盘"
              onChange={(next) => void update({ startMinimized: next })}
            />
          </div>

          <div className="lm-set-divider" aria-hidden />

          <div className="lm-set-switchrow">
            <div className="lm-set-row-label">
              <span className="lm-set-row-title">关闭按钮最小化到托盘</span>
              <span className="lm-set-row-hint">
                关闭后插件继续在后台跑；要真正退出请用托盘菜单的「退出」。
              </span>
            </div>
            <UiSwitch
              checked={settings.closeToTray}
              label="关闭按钮最小化到托盘"
              onChange={(next) => void update({ closeToTray: next })}
            />
          </div>

          {legacy.length > 0 && (
            <>
              <div className="lm-set-divider" aria-hidden />
              <div className="lm-set-legacy">
                <div className="lm-set-legacy-head">
                  <span className="lm-set-row-title">
                    旧启动项
                    <span className="lm-set-badge is-warn">{legacy.length} 个</span>
                  </span>
                  <button
                    type="button"
                    className={`lm-set-btn is-danger${
                      doneKey === "clean-legacy" ? " is-done" : ""
                    }`}
                    onClick={() => void cleanLegacy()}
                    disabled={busy}
                  >
                    <span
                      className="lm-set-btn-ico"
                      key={
                        busyKey === "clean-legacy"
                          ? "busy"
                          : doneKey === "clean-legacy"
                            ? "done"
                            : "idle"
                      }
                      aria-hidden
                    >
                      {busyKey === "clean-legacy" ? (
                        <Spinner />
                      ) : doneKey === "clean-legacy" ? (
                        <Icon name="check" size={14} strokeWidth={2.2} />
                      ) : (
                        <Icon name="trash" size={13} strokeWidth={1.8} />
                      )}
                    </span>
                    <span>{doneKey === "clean-legacy" ? "已清理" : "清理旧启动项"}</span>
                  </button>
                </div>
                <ul className="lm-set-legacy-list">
                  {legacy.map((e) => (
                    <li key={`${e.kind}-${e.name}`}>
                      <code>{e.name}</code>
                      <span>
                        {e.kind === "run-value" ? "启动项" : "计划任务"} · {e.detail}
                      </span>
                    </li>
                  ))}
                </ul>
              </div>
            </>
          )}
        </LmCard>

        <LmCard
          icon="folder"
          tone="gold"
          title="位置"
          sub="数据、日志与设置文件，各自安放的地方。"
          index={3}
        >
          {info ? (
            <>
              <LmPathRow
                icon="folder"
                label="数据目录"
                value={info.dataDir}
                badge={info.dataWritable ? undefined : "不可写"}
                busy={busyKey === "open-data"}
                done={doneKey === "copy-data"}
                onOpen={() => void openDir("open-data", info.dataDir)}
                onCopy={() => void copy("copy-data", info.dataDir, "数据目录")}
              />
              <div className="lm-set-divider" aria-hidden />
              <LmPathRow
                icon="logs"
                label="日志目录"
                value={info.logDir}
                busy={busyKey === "open-logs"}
                done={doneKey === "copy-logs"}
                onOpen={() => void openDir("open-logs", info.logDir)}
                onCopy={() => void copy("copy-logs", info.logDir, "日志目录")}
              />
              <div className="lm-set-divider" aria-hidden />
              <LmPathRow
                icon="settings"
                label="设置文件"
                value={info.configPath}
                done={doneKey === "copy-config"}
                onCopy={() => void copy("copy-config", info.configPath, "设置文件路径")}
              />
              {!info.dataWritable && (
                <div className="lm-set-banner is-error" role="status">
                  <span className="lm-set-banner-ico" aria-hidden>
                    <Icon name="alert" size={15} strokeWidth={1.8} />
                  </span>
                  <span className="lm-set-banner-text">
                    数据目录不可写：配置保存与日志落盘都会失败。检查目录权限或磁盘空间。
                  </span>
                </div>
              )}
            </>
          ) : (
            <div className="lm-set-loading">
              <Spinner />
              <span>正在读取位置…</span>
            </div>
          )}
        </LmCard>
      </div>

      {/* ── 数据 ── */}
      <LmCard
        icon="save"
        tone="emerald"
        title="数据"
        sub="备份、清理，或回到最初的样子。"
        index={4}
      >
        <div className="lm-set-actions-grid">
          <button
            type="button"
            className={`lm-set-action is-emerald${doneKey === "export" ? " is-done" : ""}`}
            onClick={() => void exportBackup()}
            disabled={busy}
          >
            <span className="lm-set-action-ico" aria-hidden>
              {busyKey === "export" ? (
                <Spinner />
              ) : doneKey === "export" ? (
                <Icon name="check" size={17} strokeWidth={2.1} />
              ) : (
                <Icon name="download" size={17} strokeWidth={1.7} />
              )}
            </span>
            <span className="lm-set-action-copy">
              <strong>{doneKey === "export" ? "已导出备份" : "导出备份…"}</strong>
              <span>
                导出外观设置与全部插件配置到一个 JSON；恢复时逐个按当前 schema 重新校验。
              </span>
            </span>
          </button>

          <button
            type="button"
            className={`lm-set-action is-gold${doneKey === "import" ? " is-done" : ""}`}
            onClick={() => void importBackup()}
            disabled={busy}
          >
            <span className="lm-set-action-ico" aria-hidden>
              {busyKey === "import" ? (
                <Spinner />
              ) : doneKey === "import" ? (
                <Icon name="check" size={17} strokeWidth={2.1} />
              ) : (
                <Icon name="upload" size={17} strokeWidth={1.7} />
              )}
            </span>
            <span className="lm-set-action-copy">
              <strong>{doneKey === "import" ? "已从备份恢复" : "从备份恢复…"}</strong>
              <span>
                从备份文件恢复外观与插件配置；同名插件会按当前 schema 重新校验。
              </span>
            </span>
          </button>

          <button
            type="button"
            className={`lm-set-action is-danger${doneKey === "clear-logs" ? " is-done" : ""}`}
            onClick={() => void clearLogs()}
            disabled={busy}
          >
            <span className="lm-set-action-ico" aria-hidden>
              {busyKey === "clear-logs" ? (
                <Spinner />
              ) : doneKey === "clear-logs" ? (
                <Icon name="check" size={17} strokeWidth={2.1} />
              ) : (
                <Icon name="trash" size={17} strokeWidth={1.7} />
              )}
            </span>
            <span className="lm-set-action-copy">
              <strong>{doneKey === "clear-logs" ? "日志已清理" : "清理日志"}</strong>
              <span>清空内存记录与全部日志文件，无法恢复。</span>
            </span>
          </button>

          <button
            type="button"
            className={`lm-set-action is-blue${doneKey === "reset" ? " is-done" : ""}`}
            onClick={() => void resetAll()}
            disabled={busy}
          >
            <span className="lm-set-action-ico" aria-hidden>
              {busyKey === "reset" ? (
                <Spinner />
              ) : doneKey === "reset" ? (
                <Icon name="check" size={17} strokeWidth={2.1} />
              ) : (
                <Icon name="refresh" size={17} strokeWidth={1.7} />
              )}
            </span>
            <span className="lm-set-action-copy">
              <strong>{doneKey === "reset" ? "已恢复默认" : "恢复默认外观"}</strong>
              <span>只重置外观与行为设置，插件配置保留。</span>
            </span>
          </button>
        </div>
      </LmCard>

      {/* ── 关于 ── */}
      <LmCard
        icon="info"
        tone="blue"
        title="关于"
        sub="版本、运行环境与一路同行的组件。"
        index={5}
      >
        {info ? (
          <>
            <div className="lm-set-kv-grid">
              <div className="lm-set-kv">
                <span className="lm-set-kv-key">版本</span>
                <span className="lm-set-kv-val">WinToolbox {info.version}</span>
              </div>
              <div className="lm-set-kv">
                <span className="lm-set-kv-key">系统</span>
                <span className="lm-set-kv-val">{info.os}</span>
              </div>
              <div className="lm-set-kv">
                <span className="lm-set-kv-key">WebView2</span>
                <span className="lm-set-kv-val">{info.webview2 ?? "未检测到"}</span>
              </div>
              <div className="lm-set-kv">
                <span className="lm-set-kv-key">许可</span>
                <span className="lm-set-kv-val">MIT</span>
              </div>
            </div>

            <details className="lm-set-details" open>
              <summary className="lm-set-summary">
                <span className="lm-set-summary-title">组件一览</span>
                <span className="lm-set-badge">{info.components.length} 项</span>
                <span className="lm-set-summary-chevron" aria-hidden>
                  <Icon name="chevron" size={15} strokeWidth={1.8} />
                </span>
              </summary>
              <div className="lm-set-table-wrap">
                <table className="lm-set-table">
                  <thead>
                    <tr>
                      <th>组件</th>
                      <th>版本</th>
                      <th>作用</th>
                    </tr>
                  </thead>
                  <tbody>
                    {info.components.map((c) => (
                      <tr key={c.name}>
                        <td>{c.name}</td>
                        <td className="lm-set-mono">{c.version}</td>
                        <td className="lm-set-dim">{c.role}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </details>
          </>
        ) : (
          <div className="lm-set-loading">
            <Spinner />
            <span>正在读取环境信息…</span>
          </div>
        )}
      </LmCard>
    </div>
  );
}

/* ══════════════════════════════════════════════════════════════
 * 晨露工坊内部小组件
 * ══════════════════════════════════════════════════════════════ */

function LmCard({
  icon,
  tone,
  title,
  sub,
  index,
  className = "",
  children,
}: {
  icon: IconName;
  tone: "emerald" | "gold" | "blue" | "rose";
  title: string;
  sub: string;
  index: number;
  className?: string;
  children: ReactNode;
}) {
  return (
    <section
      className={`lm-set-card lm-glass lm-set-rise${className ? ` ${className}` : ""}`}
      style={{ "--i": index } as CSSProperties}
    >
      <header className="lm-set-head">
        <span className={`lm-set-head-ico is-${tone}`} aria-hidden>
          <Icon name={icon} size={17} strokeWidth={1.7} />
        </span>
        <div className="lm-set-head-text">
          <h2 className="lm-set-title">{title}</h2>
          <p className="lm-set-sub">{sub}</p>
        </div>
      </header>
      <div className="lm-set-body">{children}</div>
    </section>
  );
}

/** 背景滑块（晨露工坊版）：轨道填充随值变化，右侧数字用 tabular-nums，拖动时不抖。 */
function LmSlider({
  label,
  hint,
  value,
  max,
  unit,
  disabled,
  onChange,
}: {
  label: string;
  hint: string;
  value: number;
  max: number;
  unit: string;
  disabled?: boolean;
  onChange: (next: number) => void;
}) {
  const pct = max > 0 ? Math.max(0, Math.min(100, (value / max) * 100)) : 0;
  return (
    <div className={`lm-set-slider${disabled ? " is-disabled" : ""}`}>
      <div className="lm-set-slider-head">
        <span className="lm-set-slider-label">{label}</span>
        <span className="lm-set-slider-val">
          {value}
          {unit}
        </span>
      </div>
      <input
        className="lm-set-range"
        type="range"
        min={0}
        max={max}
        step={1}
        value={value}
        disabled={disabled}
        aria-label={label}
        aria-valuetext={`${value}${unit}`}
        style={{ "--fill": `${pct}%` } as CSSProperties}
        onChange={(e) => onChange(Number(e.target.value))}
      />
      <span className="lm-set-slider-hint">{hint}</span>
    </div>
  );
}

/** 位置路径行（晨露工坊版）：标签 + 打开/复制，下方等宽路径条。 */
function LmPathRow({
  icon,
  label,
  value,
  badge,
  busy,
  done,
  onOpen,
  onCopy,
}: {
  icon: IconName;
  label: string;
  value: string;
  badge?: string;
  busy?: boolean;
  done?: boolean;
  onOpen?: () => void;
  onCopy: () => void;
}) {
  return (
    <div className="lm-set-pathrow">
      <div className="lm-set-pathrow-head">
        <span className="lm-set-pathrow-label">
          <Icon name={icon} size={14} strokeWidth={1.7} />
          {label}
          {badge && <span className="lm-set-badge is-danger">{badge}</span>}
        </span>
        <div className="lm-set-pathrow-actions">
          {onOpen && (
            <button
              type="button"
              className="lm-set-btn is-ghost"
              onClick={onOpen}
              disabled={busy}
              title={`打开${label}`}
            >
              <span className="lm-set-btn-ico" aria-hidden>
                {busy ? <Spinner /> : <Icon name="folder" size={14} strokeWidth={1.7} />}
              </span>
              <span>打开</span>
            </button>
          )}
          <button
            type="button"
            className={`lm-set-btn is-ghost${done ? " is-done" : ""}`}
            onClick={onCopy}
            title={`复制${label}路径`}
          >
            <span
              className="lm-set-btn-ico"
              key={done ? "done" : "idle"}
              aria-hidden
            >
              {done ? (
                <Icon name="check" size={14} strokeWidth={2.1} />
              ) : (
                <Icon name="copy" size={14} strokeWidth={1.7} />
              )}
            </span>
            <span>{done ? "已复制" : "复制"}</span>
          </button>
        </div>
      </div>
      <div className="lm-set-pathrow-val" title={value}>
        {value || "—"}
      </div>
    </div>
  );
}

/**
 * 皮肤微缩预览：纯 CSS/React 的迷你窗口（标题栏、侧栏、主卡、色块），不用图片。
 * - classic：中性蓝灰 + 当前强调色（--pv-accent），跟随当前 resolved 显示浅/深。
 * - leafy-mist：翡翠 × 暖金，跟随 resolved 在「晨露叶雾 / 月夜叶雾」间切换。
 * 预览自带局部 --pv-* 色卡（取自 tokens.css 的官方色值），不随当前皮肤改变。
 */
function SkinPreview({
  variant,
  resolved,
  accent,
}: {
  variant: SkinName;
  resolved: ResolvedTheme;
  accent: string;
}) {
  const leafy = variant === "leafy-mist";
  return (
    <span
      className={`lm-pv is-${variant}`}
      data-pv-theme={resolved}
      style={{ "--pv-accent": accent } as CSSProperties}
      aria-hidden="true"
    >
      <span className="lm-pv-win">
        <span className="lm-pv-top">
          <span className="lm-pv-mark" />
          <span className="lm-pv-brand" />
          <span className="lm-pv-dots">
            <i />
            <i />
            <i />
          </span>
        </span>
        <span className="lm-pv-body">
          <span className="lm-pv-side">
            <span className="lm-pv-nav is-active" />
            <span className="lm-pv-nav" />
            <span className="lm-pv-nav" />
            <span className="lm-pv-nav is-short" />
            <span className="lm-pv-side-card" />
          </span>
          <span className="lm-pv-main">
            {leafy ? (
              <>
                <span className="lm-pv-hero">
                  <span className="lm-pv-hero-glow" />
                  <span className="lm-pv-hero-pill" />
                  <span className="lm-pv-hero-title" />
                  <span className="lm-pv-hero-sub" />
                  <span className="lm-pv-hero-gold" />
                </span>
                <span className="lm-pv-tiles">
                  <span className="lm-pv-tile">
                    <i className="lm-pv-tile-ic is-emerald" />
                    <b />
                    <em />
                  </span>
                  <span className="lm-pv-tile">
                    <i className="lm-pv-tile-ic is-gold" />
                    <b />
                    <em />
                  </span>
                </span>
              </>
            ) : (
              <>
                <span className="lm-pv-panel">
                  <span className="lm-pv-line is-strong" />
                  <span className="lm-pv-line" />
                  <span className="lm-pv-line is-short" />
                  <span className="lm-pv-btn" />
                </span>
                <span className="lm-pv-row">
                  <span className="lm-pv-chip" />
                  <span className="lm-pv-chip" />
                  <span className="lm-pv-chip" />
                </span>
              </>
            )}
            <span className="lm-pv-swatches">
              <i className="is-a" />
              <i className="is-b" />
              <i className="is-c" />
            </span>
          </span>
        </span>
      </span>
    </span>
  );
}

/* ══════════════════════════════════════════════════════════════
 * 经典分支内部小组件（保持原样）
 * ══════════════════════════════════════════════════════════════ */

/** 开关。用 button + 自绘滑块，避免原生 checkbox 在深色下的样式差异。 */
function Switch({
  checked,
  disabled,
  onChange,
}: {
  checked: boolean;
  disabled?: boolean;
  onChange: (next: boolean) => void;
}) {
  return (
    <button
      className={`st-switch${checked ? " is-on" : ""}`}
      role="switch"
      aria-checked={checked}
      disabled={disabled}
      onClick={() => onChange(!checked)}
    >
      <span className="st-switch-knob" />
    </button>
  );
}

/** 背景滑块（透明度/模糊/遮罩）。右侧数字用 tabular-nums，拖动时不会左右跳。 */
function Slider({
  label,
  hint,
  value,
  max,
  unit,
  disabled,
  onChange,
}: {
  label: string;
  hint: string;
  value: number;
  max: number;
  unit: string;
  disabled?: boolean;
  onChange: (next: number) => void;
}) {
  return (
    <div className={`st-row${disabled ? " is-muted" : ""}`}>
      <div className="st-row-label">
        <span>{label}</span>
        <span className="st-row-hint">{hint}</span>
      </div>
      <div className="st-slider-wrap">
        <input
          className="st-slider"
          type="range"
          min={0}
          max={max}
          step={1}
          value={value}
          disabled={disabled}
          aria-label={label}
          onChange={(e) => onChange(Number(e.target.value))}
        />
        <span className="st-slider-val">
          {value}
          {unit}
        </span>
      </div>
    </div>
  );
}

function PathRow({
  label,
  value,
  ok,
  onOpen,
  onCopy,
}: {
  label: string;
  value: string;
  ok?: boolean;
  onOpen?: () => void;
  onCopy: () => void;
}) {
  return (
    <div className="st-row">
      <div className="st-row-label">
        <span>
          {label}
          {ok === false && <span className="st-badge is-bad">不可写</span>}
        </span>
        <span className="st-path" title={value}>
          {value || "—"}
        </span>
      </div>
      <div className="st-actions">
        {onOpen && (
          <button className="st-btn" onClick={onOpen}>
            打开
          </button>
        )}
        <button className="st-btn" onClick={onCopy}>
          复制
        </button>
      </div>
    </div>
  );
}
