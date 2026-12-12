import { useCallback, useEffect, useRef, useState } from "react";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { api, formatError } from "@/lib/ipc";
import type {
  AccentName,
  AppInfo,
  AppSettings,
  AutostartState,
  BackgroundFill,
  LegacyEntry,
  ThemeMode,
} from "@/lib/ipc";
import { ACCENTS } from "@/lib/accent";
import { BACKGROUND_MAX } from "@/lib/appearance";
import "./SettingsPage.css";

const THEMES: { id: ThemeMode; label: string; hint: string }[] = [
  { id: "system", label: "跟随系统", hint: "随 Windows 的浅色/深色自动切换" },
  { id: "light", label: "浅色", hint: "始终使用浅色" },
  { id: "dark", label: "深色", hint: "始终使用深色" },
];

const FILLS: { id: BackgroundFill; label: string }[] = [
  { id: "cover", label: "覆盖" },
  { id: "contain", label: "适应" },
  { id: "tile", label: "平铺" },
];

interface Props {
  settings: AppSettings;
  /** 本地立即生效；后端落盘成功后会用返回值再校准一次 */
  onSettings: (next: AppSettings) => void;
}

export function SettingsPage({ settings, onSettings }: Props) {
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [autostart, setAutostart] = useState<AutostartState | null>(null);
  const [legacy, setLegacy] = useState<LegacyEntry[]>([]);
  const [busy, setBusy] = useState(false);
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

  useEffect(() => {
    api
      .appInfo()
      .then(setInfo)
      .catch((e) => setError(formatError(e)));
    api
      .autostartGet()
      .then(setAutostart)
      .catch((e) => setError(formatError(e)));
    api
      .legacyScan()
      .then(setLegacy)
      .catch((e) => setError(formatError(e)));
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
        if (rev === localRev.current) onSettings(saved);
        setError("");
      } catch (e) {
        setError(formatError(e));
      }
    });
    return writeChain.current;
  }, [onSettings]);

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

  const guard = useCallback(async (fn: () => Promise<void>) => {
    setBusy(true);
    setError("");
    setNote("");
    try {
      await fn();
    } catch (e) {
      setError(formatError(e));
    } finally {
      setBusy(false);
    }
  }, []);

  const copy = useCallback(async (text: string, label: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setNote(`${label}已复制`);
    } catch {
      setNote(`复制失败：${text}`);
    }
  }, []);

  const openDir = useCallback(
    (path: string) => guard(async () => {
      await api.openPath(path);
    }),
    [guard]
  );

  /** 选背景图：只挑路径，**不复制文件**——用户删了图就该看到"找不到这个文件"。 */
  const pickBackground = useCallback(
    () =>
      guard(async () => {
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
        setNote("背景已更新");
      }),
    [guard, update]
  );

  const clearBackground = useCallback(() => {
    void update({ backgroundImage: "" });
  }, [update]);

  const exportBackup = useCallback(
    () =>
      guard(async () => {
        const path = await saveDialog({
          title: "导出备份",
          defaultPath: `wintoolbox-backup-${new Date().toISOString().slice(0, 10)}.json`,
          filters: [{ name: "JSON", extensions: ["json"] }],
        });
        if (typeof path !== "string") return;
        const count = await api.configExport(path);
        setNote(`已导出 ${count} 个插件配置到 ${path}`);
      }),
    [guard]
  );

  const importBackup = useCallback(
    () =>
      guard(async () => {
        const picked = await openDialog({
          title: "选择备份文件",
          multiple: false,
          directory: false,
          filters: [{ name: "JSON", extensions: ["json"] }],
        });
        if (typeof picked !== "string") return;
        if (
          !window.confirm(
            "恢复会覆盖当前的插件配置与外观设置（同名插件逐个按 schema 重新校验）。继续？"
          )
        ) {
          return;
        }
        const count = await api.configImport(picked);
        setNote(`已恢复 ${count} 个插件配置；外观设置也一并恢复了`);
        // 恢复后重新拉一次，界面上立即反映新设置
        const s = await api.settingsGet();
        onSettings(s);
      }),
    [guard, onSettings]
  );

  const clearLogs = useCallback(
    () =>
      guard(async () => {
        if (!window.confirm("清空全部日志？内存记录与磁盘文件都会删除，无法恢复。")) return;
        const removed = await api.logsClear();
        setNote(`已清空（删除 ${removed} 个文件）`);
      }),
    [guard]
  );

  const resetAll = useCallback(
    () =>
      guard(async () => {
        if (!window.confirm("恢复默认外观与设置？插件配置不受影响。")) return;
        const s = await api.settingsReset();
        onSettings(s);
        setNote("已恢复默认设置");
      }),
    [guard, onSettings]
  );

  const cleanLegacy = useCallback(
    () =>
      guard(async () => {
        if (
          !window.confirm(
            "删除旧脚本留下的开机启动项？只删工具箱已知的那几个名字，其它项不动。"
          )
        ) {
          return;
        }
        const removed = await api.legacyClean();
        setLegacy(await api.legacyScan());
        setNote(
          removed.length > 0 ? `已清理：${removed.join("、")}` : "没有可清理的旧启动项"
        );
      }),
    [guard]
  );

  return (
    <div className="st">
      {error && <p className="st-error">{error}</p>}
      {note && <p className="st-note">{note}</p>}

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
                className={`st-seg-item${settings.theme === t.id ? " is-active" : ""}`}
                onClick={() => update({ theme: t.id })}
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
              const color =
                settings.theme === "dark" ? preset.dark[0] : preset.light[0];
              return (
                <button
                  key={name}
                  className={`st-swatch${settings.accent === name ? " is-active" : ""}`}
                  title={preset.label}
                  onClick={() => update({ accent: name })}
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
            <button className="st-btn" onClick={pickBackground} disabled={busy}>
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
                onClick={() => update({ backgroundFill: f.id })}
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
            {autostart?.enabled && autostart.command?.toLowerCase().includes("target\\debug") && (
              <span className="st-row-hint is-warn">
                当前注册的是调试版路径（target\debug）。发布版请关掉再开一次，让它指向正式 exe。
              </span>
            )}
          </div>
          <Switch
            checked={autostart?.enabled ?? false}
            disabled={busy}
            onChange={(next) =>
              guard(async () => {
                const s = await api.autostartSet(next);
                setAutostart(s);
                setNote(next ? "已开启开机自启" : "已关闭开机自启");
              })
            }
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
            onChange={(next) => update({ startMinimized: next })}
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
            onChange={(next) => update({ closeToTray: next })}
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
              <button className="st-btn is-danger" onClick={cleanLegacy} disabled={busy}>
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
              onOpen={() => openDir(info.dataDir)}
              onCopy={() => copy(info.dataDir, "数据目录")}
            />
            <PathRow
              label="日志目录"
              value={info.logDir}
              onOpen={() => openDir(info.logDir)}
              onCopy={() => copy(info.logDir, "日志目录")}
            />
            <PathRow
              label="设置文件"
              value={info.configPath}
              onCopy={() => copy(info.configPath, "设置文件路径")}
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
            <button className="st-btn" onClick={exportBackup} disabled={busy}>
              导出备份…
            </button>
            <button className="st-btn" onClick={importBackup} disabled={busy}>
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
            <button className="st-btn is-danger" onClick={clearLogs} disabled={busy}>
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
            <button className="st-btn" onClick={resetAll} disabled={busy}>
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
