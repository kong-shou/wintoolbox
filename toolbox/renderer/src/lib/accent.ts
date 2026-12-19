import type { AccentName, ThemeMode } from "@/lib/ipc";

/**
 * 强调色预设。Rust 只存名字（见 `toolbox-core::settings::Accent`），
 * 色值留在前端——改配色不该要求重编译 Rust。
 *
 * `blue` 的两组色与 `styles/tokens.css` 的默认值一致，所以「蓝」等于原始外观。
 */
export const ACCENTS: Record<
  AccentName,
  { label: string; light: [string, string]; dark: [string, string] }
> = {
  blue: { label: "蓝", light: ["#0c447c", "#185fa5"], dark: ["#4a9eff", "#6cb0ff"] },
  teal: { label: "青", light: ["#0b5c55", "#0e7a70"], dark: ["#2dd4bf", "#5eead4"] },
  purple: { label: "紫", light: ["#5b2a86", "#7436ab"], dark: ["#b18cff", "#c9adff"] },
  rose: { label: "玫红", light: ["#8f1d4e", "#b32663"], dark: ["#ff7ab2", "#ffa0c8"] },
  green: { label: "绿", light: ["#1b5e20", "#2e7d32"], dark: ["#6bd88a", "#8ce8a6"] },
};

export type ResolvedTheme = "light" | "dark";

/** 跟随系统时读 `prefers-color-scheme` 得出实际主题。 */
export function resolveTheme(mode: ThemeMode): ResolvedTheme {
  if (mode !== "system") return mode;
  return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

/** 把强调色写进 CSS 变量；主题切换后要重新调用（浅/深两套色值不同）。 */
export function applyAccent(accent: AccentName, resolved: ResolvedTheme): void {
  const preset = ACCENTS[accent] ?? ACCENTS.blue;
  const [base, hover] = resolved === "dark" ? preset.dark : preset.light;
  const style = document.documentElement.style;
  style.setProperty("--accent", base);
  style.setProperty("--accent-hover", hover);
  // 选中态底色跟着强调色走；color-mix 在 WebView2 155 上可用
  style.setProperty("--bg-active", `color-mix(in srgb, ${base} 14%, transparent)`);
}
