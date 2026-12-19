/**
 * 外观总入口：主题、强调色、背景（A5）。
 *
 * # 为什么需要「启动先套一遍」
 *
 * 设置真正的来源是后端（`%APPDATA%\WinToolbox\config.json`），但读它要走 IPC，
 * 是异步的。等 IPC 回来再上色，用户会先看到一帧默认浅色（深色主题下就是一次白闪），
 * 背景图也会「先空一下再出现」。
 *
 * 所以：**最后一次已知的设置**在每次变更时镜像进 localStorage，
 * 启动时同步读镜像先套上去（`bootstrapAppearance()`，在 React 挂载之前），
 * IPC 回来后再用后端值校准。镜像是缓存，后端才是真相——镜像丢了只是多闪一次，
 * 不会影响设置本身。
 */

import { convertFileSrc, isTauri } from "@tauri-apps/api/core";
import { applyAccent, resolveTheme } from "@/lib/accent";
import type { ResolvedTheme } from "@/lib/accent";
import type { AppSettings, BackgroundFill, SkinName } from "@/lib/ipc";

/** 与后端 `AppSettings::default()` 一致：IPC 尚未返回时界面就长这样。 */
export const DEFAULT_SETTINGS: AppSettings = {
  theme: "system",
  skin: "classic",
  accent: "blue",
  closeToTray: true,
  startMinimized: false,
  backgroundImage: "",
  backgroundFill: "cover",
  backgroundOpacity: 100,
  backgroundBlur: 0,
  backgroundMask: 20,
};

/** 与 `toolbox-core::settings` 的常量保持一致（那边是真相，这里是滑块的 max）。 */
export const BACKGROUND_MAX = {
  opacity: 100,
  blur: 40,
  mask: 60,
} as const;

const MIRROR_KEY = "wintoolbox.settings.v1";

/** 把任何来源的皮肤值收敛到两个已知枚举，未知值退回 classic。 */
export function normalizeSkin(raw: unknown): SkinName {
  return raw === "leafy-mist" ? "leafy-mist" : "classic";
}

/** 读本地镜像。内容坏了就当没有——外观退回默认，绝不让界面打不开。 */
export function readSettingsMirror(): AppSettings | null {
  try {
    const raw = localStorage.getItem(MIRROR_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as Partial<AppSettings> | null;
    if (!parsed || typeof parsed !== "object") return null;
    const merged = { ...DEFAULT_SETTINGS, ...parsed };
    merged.skin = normalizeSkin(merged.skin);
    return merged;
  } catch {
    return null;
  }
}

/** 写本地镜像。隐私模式/配额满时静默失败：它只是让下次启动少闪一下。 */
export function saveSettingsMirror(settings: AppSettings): void {
  try {
    localStorage.setItem(MIRROR_KEY, JSON.stringify(settings));
  } catch {
    /* 镜像写不进去不影响功能 */
  }
}

const FILL_CSS: Record<BackgroundFill, { size: string; repeat: string }> = {
  cover: { size: "cover", repeat: "no-repeat" },
  contain: { size: "contain", repeat: "no-repeat" },
  tile: { size: "auto", repeat: "repeat" },
};

function clamp(n: number, min: number, max: number): number {
  if (!Number.isFinite(n)) return min;
  return Math.min(max, Math.max(min, Math.round(n)));
}

/**
 * 本地文件路径 → webview 可加载的 URL。
 *
 * Tauri 的 asset 协议只服务**后端放行过的**文件：`main.rs` 在启动与设置保存时
 * 调 `asset_protocol_scope().allow_file()`，所以这里不需要（也不该）拿到文件内容。
 * 浏览器预览里没有 asset 协议，直接当作"没有背景"。
 */
export function backgroundUrl(path: string): string | null {
  const trimmed = path.trim();
  if (!trimmed || !isTauri()) return null;
  try {
    return convertFileSrc(trimmed);
  } catch (e) {
    console.warn("[toolbox] 背景图片路径无法转成 asset URL", e);
    return null;
  }
}

/**
 * 把背景设置落到 CSS 变量（色值与 CSS 全在前端，Rust 只存字段）。
 *
 * - `data-bg="on"` 时表面变半透明，图片才透得出来；关掉则完全恢复原外观。
 * - 遮罩是**主题相关**的：浅色压白、深色压黑。同一个 30%，在两种主题下
 *   都是"压一层纱"，文字对比度都够；只用黑色遮罩会让浅色主题变成灰蒙蒙一片。
 */
export function applyBackground(settings: AppSettings, theme: ResolvedTheme): void {
  const root = document.documentElement;
  const style = root.style;
  const skin = normalizeSkin(settings.skin);

  const fill = FILL_CSS[settings.backgroundFill] ?? FILL_CSS.cover;
  const opacity = clamp(settings.backgroundOpacity, 0, BACKGROUND_MAX.opacity) / 100;
  const blur = clamp(settings.backgroundBlur, 0, BACKGROUND_MAX.blur);
  const mask = clamp(settings.backgroundMask, 0, BACKGROUND_MAX.mask) / 100;

  style.setProperty("--bg-fill-size", fill.size);
  style.setProperty("--bg-fill-repeat", fill.repeat);
  style.setProperty("--bg-opacity", String(opacity));
  style.setProperty("--bg-blur", `${blur}px`);
  // 遮罩跟随皮肤：经典压中性白/黑；晨露工坊压草木雾奶白 / 松林夜色，避免壁纸发灰。
  const scrim =
    skin === "leafy-mist"
      ? theme === "dark"
        ? `rgba(20, 34, 28, ${mask})`
        : `rgba(238, 248, 242, ${mask})`
      : theme === "dark"
        ? `rgba(15, 15, 15, ${mask})`
        : `rgba(246, 246, 246, ${mask})`;
  style.setProperty("--bg-scrim", scrim);

  const url = backgroundUrl(settings.backgroundImage);
  if (!url) {
    root.dataset.bg = "off";
    style.setProperty("--bg-image", "none");
    return;
  }
  root.dataset.bg = "on";
  // asset URL 是转义过的百分号编码，不含引号；仍统一加引号，避免路径里的括号/空格破坏 url()
  style.setProperty("--bg-image", `url("${url}")`);
}

/** 主题 + 强调色 + 背景一起套。主题必须先定，遮罩颜色跟着它走。 */
export function applyAppearance(settings: AppSettings): void {
  const root = document.documentElement;
  const skin = normalizeSkin(settings.skin);
  const resolved = resolveTheme(settings.theme);
  // 三个轴始终一起写。data-skin 先于主题/底色落盘，CSS 令牌才能在同一帧匹配到。
  root.dataset.skin = skin;
  root.dataset.theme = resolved;
  applyAccent(settings.accent, resolved, skin);
  applyBackground({ ...settings, skin }, resolved);
}

/**
 * 启动时（React 挂载之前）同步跑一次，避免白闪/空背景。
 *
 * 没有镜像时也要跑：默认主题是「跟随系统」，提前把 `data-theme` 定下来，
 * 深色系统下首帧就是深色，而不是先亮一下再切。
 */
export function bootstrapAppearance(): void {
  applyAppearance(readSettingsMirror() ?? DEFAULT_SETTINGS);
}
