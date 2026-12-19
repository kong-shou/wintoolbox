import { createContext, useContext } from "react";
import { DEFAULT_SETTINGS } from "@/lib/appearance";
import type { AppSettings, SkinName } from "@/lib/ipc";
import type { ResolvedTheme } from "@/lib/accent";

/**
 * 当前外观快照。App 在每次设置变化时更新它，页面据此决定走经典结构还是
 * 晨露工坊结构；纯视觉差异尽量交给 CSS 的 [data-skin] 作用域。
 */
export interface AppearanceSnapshot {
  settings: AppSettings;
  resolved: ResolvedTheme;
  skin: SkinName;
  isLeafy: boolean;
}

const fallback: AppearanceSnapshot = {
  settings: DEFAULT_SETTINGS,
  resolved: "light",
  skin: "classic",
  isLeafy: false,
};

const AppearanceContext = createContext<AppearanceSnapshot>(fallback);
export const AppearanceProvider = AppearanceContext.Provider;

export function useAppearance(): AppearanceSnapshot {
  return useContext(AppearanceContext);
}
