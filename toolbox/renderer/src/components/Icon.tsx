import type { ReactNode } from "react";

/** 统一细线图标集：24 网格、1.65 描边、圆角端点，1x/1.5x/2x DPI 下都锐利。 */
export type IconName =
  | "home"
  | "plugins"
  | "calendar"
  | "logs"
  | "settings"
  | "leaf"
  | "refresh"
  | "play"
  | "stop"
  | "folder"
  | "copy"
  | "trash"
  | "check"
  | "alert"
  | "info"
  | "chevron"
  | "search"
  | "sun"
  | "moon"
  | "monitor"
  | "image"
  | "sparkles"
  | "plus"
  | "clock"
  | "shield"
  | "x"
  | "arrowRight"
  | "arrowLeft"
  | "upload"
  | "download"
  | "eye"
  | "power"
  | "edit"
  | "lock"
  | "palette"
  | "wind"
  | "terminal"
  | "save"
  | "more"
  | "cookie"
  | "brush"
  | "dots";

const ICONS: Record<IconName, ReactNode> = {
  home: (
    <>
      <path d="M3.5 10.8 12 3.8l8.5 7" />
      <path d="M5.5 9.4v10.1h13V9.4" />
      <path d="M9.8 19.5v-5.2h4.4v5.2" />
    </>
  ),
  plugins: (
    <>
      <rect x="3.5" y="3.5" width="7" height="7" rx="2" />
      <rect x="13.5" y="3.5" width="7" height="7" rx="2" />
      <rect x="3.5" y="13.5" width="7" height="7" rx="2" />
      <rect x="13.5" y="13.5" width="7" height="7" rx="2" />
    </>
  ),
  calendar: (
    <>
      <rect x="3.5" y="5.5" width="17" height="15" rx="3.5" />
      <path d="M8 3.5v4M16 3.5v4M3.5 10h17" />
      <circle cx="8.4" cy="14.3" r="0.9" fill="currentColor" stroke="none" />
      <circle cx="12" cy="14.3" r="0.9" fill="currentColor" stroke="none" />
      <path d="M7.2 17.3h3.2" />
    </>
  ),
  logs: (
    <>
      <path d="M5 4.5h10l4 4v11H5z" />
      <path d="M15 4.5v4h4" />
      <path d="M8.5 12.4h7M8.5 16h5" />
    </>
  ),
  settings: (
    <>
      <path d="M4 7h9M17 7h3M4 17h3M11 17h9" />
      <circle cx="15" cy="7" r="2.2" />
      <circle cx="9" cy="17" r="2.2" />
    </>
  ),
  leaf: (
    <>
      <path d="M19.5 4.5C10 4.8 5 8.4 5 14.2c0 2.4 1.8 4.3 4.2 4.3 5.8 0 9.5-5 10.3-14z" />
      <path d="M4.5 19.5c2.4-4 5.4-6.8 9.5-9" />
    </>
  ),
  refresh: (
    <>
      <path d="M19.7 11a8 8 0 1 0-1.6 5.8" />
      <path d="M19.8 5.2v6h-6" />
    </>
  ),
  play: <path d="M8.2 5.1v13.8L19 12z" fill="currentColor" stroke="none" />,
  stop: <rect x="6.2" y="6.2" width="11.6" height="11.6" rx="2.6" fill="currentColor" stroke="none" />,
  folder: (
    <path d="M3.5 7.2A2.2 2.2 0 0 1 5.7 5h3.5l2 2.2h7.1a2.2 2.2 0 0 1 2.2 2.2v7.4a2.2 2.2 0 0 1-2.2 2.2H5.7a2.2 2.2 0 0 1-2.2-2.2z" />
  ),
  copy: (
    <>
      <rect x="8.5" y="8.5" width="11" height="11" rx="2.5" />
      <path d="M15.5 8.5V7A2.5 2.5 0 0 0 13 4.5H7A2.5 2.5 0 0 0 4.5 7v6A2.5 2.5 0 0 0 7 15.5h1.5" />
    </>
  ),
  trash: (
    <>
      <path d="M4 7h16M9.5 7V4.8h5V7M6.5 7l.9 12.2h9.2L17.5 7" />
      <path d="M10 11v4.5M14 11v4.5" />
    </>
  ),
  check: <path d="m5 12.5 4.6 4.5L19.2 6.8" />,
  alert: (
    <>
      <path d="M12 3.8 21 19.2H3z" />
      <path d="M12 9.2v4.4" />
      <circle cx="12" cy="16.2" r="0.95" fill="currentColor" stroke="none" />
    </>
  ),
  info: (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 10.6v5.4" />
      <circle cx="12" cy="7.8" r="0.95" fill="currentColor" stroke="none" />
    </>
  ),
  chevron: <path d="m6.5 9 5.5 5.5L17.5 9" />,
  search: (
    <>
      <circle cx="10.8" cy="10.8" r="6.3" />
      <path d="m15.5 15.5 4.5 4.5" />
    </>
  ),
  sun: (
    <>
      <circle cx="12" cy="12" r="4" />
      <path d="M12 2.8v2.4M12 18.8v2.4M2.8 12h2.4M18.8 12h2.4M5.5 5.5l1.7 1.7M16.8 16.8l1.7 1.7M18.5 5.5l-1.7 1.7M7.2 16.8l-1.7 1.7" />
    </>
  ),
  moon: <path d="M20 14.1A8.5 8.5 0 0 1 9.9 4a8.5 8.5 0 1 0 10.1 10.1z" />,
  monitor: (
    <>
      <rect x="3" y="4.5" width="18" height="12.5" rx="2.5" />
      <path d="M8.5 20h7M12 17v3" />
    </>
  ),
  image: (
    <>
      <rect x="3.5" y="4.5" width="17" height="15" rx="3" />
      <circle cx="8.7" cy="9.4" r="1.4" />
      <path d="m5 17 4.5-4.3 3 2.8 2.5-2.3 4 4.1" />
    </>
  ),
  sparkles: (
    <>
      <path d="m12 3 1.3 4.1L17.5 8.5l-4.2 1.4L12 14l-1.3-4.1L6.5 8.5l4.2-1.4z" />
      <path d="m18.5 14.5.7 2.2 2.3.8-2.3.7-.7 2.3-.7-2.3-2.3-.7 2.3-.8zM5.5 14l.6 1.8 1.9.7-1.9.6-.6 1.9-.6-1.9-1.9-.6 1.9-.7z" />
    </>
  ),
  plus: <path d="M12 5v14M5 12h14" />,
  clock: (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 7.5V12l3 2" />
    </>
  ),
  shield: (
    <>
      <path d="M12 3.3 19 6v5.4c0 4.5-2.8 7.7-7 9.3-4.2-1.6-7-4.8-7-9.3V6z" />
      <path d="m8.8 12 2.2 2.2 4.2-4.4" />
    </>
  ),
  x: <path d="m6 6 12 12M18 6 6 18" />,
  arrowRight: <path d="M4.5 12h15M13.5 6l6 6-6 6" />,
  arrowLeft: <path d="M19.5 12h-15M10.5 6l-6 6 6 6" />,
  upload: (
    <>
      <path d="M12 16V4.5M7.5 9 12 4.5 16.5 9" />
      <path d="M4.5 15.5v3.2a1.3 1.3 0 0 0 1.3 1.3h12.4a1.3 1.3 0 0 0 1.3-1.3v-3.2" />
    </>
  ),
  download: (
    <>
      <path d="M12 4.5V16M7.5 11.5 12 16l4.5-4.5" />
      <path d="M4.5 15.5v3.2a1.3 1.3 0 0 0 1.3 1.3h12.4a1.3 1.3 0 0 0 1.3-1.3v-3.2" />
    </>
  ),
  eye: (
    <>
      <path d="M2.8 12S6.2 6.2 12 6.2 21.2 12 21.2 12 17.8 17.8 12 17.8 2.8 12 2.8 12z" />
      <circle cx="12" cy="12" r="2.8" />
    </>
  ),
  power: <path d="M12 3.5v8M7.2 6.5a7.5 7.5 0 1 0 9.6 0" />,
  edit: (
    <>
      <path d="M4.5 19.5 14 10M13 5.5l5.5 5.5M9.5 15l-1.5-1.5" />
      <path d="M16 4l4 4-2.5 2.5-4-4z" />
    </>
  ),
  lock: (
    <>
      <rect x="5" y="10.5" width="14" height="9.5" rx="2.5" />
      <path d="M8.2 10.5V8a3.8 3.8 0 0 1 7.6 0v2.5" />
    </>
  ),
  palette: (
    <>
      <path d="M12 3.5a8.5 8.5 0 1 0 0 17c1.4 0 2.1-.9 2.1-2 0-1.3-1-1.6-1-2.7 0-.9.8-1.5 2-1.5h1.6a4 4 0 0 0 4-4c0-3.9-3.9-6.8-8.7-6.8z" />
      <circle cx="7.8" cy="11.2" r="1" fill="currentColor" stroke="none" />
      <circle cx="10.4" cy="7.6" r="1" fill="currentColor" stroke="none" />
      <circle cx="14.8" cy="8.1" r="1" fill="currentColor" stroke="none" />
    </>
  ),
  wind: <path d="M3.5 9h10a2.7 2.7 0 1 0-2.4-3.9M3.5 13h15a2.6 2.6 0 1 1-2.4 3.4M3.5 17h6.8" />,
  terminal: (
    <>
      <rect x="3.5" y="4.5" width="17" height="15" rx="3" />
      <path d="m7.5 9 3.2 3-3.2 3M12.5 15h4" />
    </>
  ),
  save: (
    <>
      <path d="M5 4.5h11l3.5 3.5V19.5H5z" />
      <path d="M8 4.5v5h7v-5M8.5 19.5v-5.5h7v5.5" />
    </>
  ),
  more: (
    <>
      <circle cx="5.5" cy="12" r="1.2" fill="currentColor" stroke="none" />
      <circle cx="12" cy="12" r="1.2" fill="currentColor" stroke="none" />
      <circle cx="18.5" cy="12" r="1.2" fill="currentColor" stroke="none" />
    </>
  ),
  cookie: (
    <>
      <path d="M20 12.6A8.5 8.5 0 1 1 11.4 4a3.2 3.2 0 0 0 4.4 4.3A3.3 3.3 0 0 0 20 12.6z" />
      <circle cx="8.6" cy="10" r="0.9" fill="currentColor" stroke="none" />
      <circle cx="11.6" cy="15.2" r="0.9" fill="currentColor" stroke="none" />
      <circle cx="7.6" cy="15" r="0.9" fill="currentColor" stroke="none" />
    </>
  ),
  brush: (
    <>
      <path d="M14.5 4.8 19.2 9.5 10 18.7l-4.7-4.7z" />
      <path d="m5.3 14 4.7 4.7c-.5 1.6-1.7 2.5-3.6 2.8-1.5.1-2.7-.6-3.4-1.8 1.2-.5 1.7-1.4 2.3-5.7z" />
    </>
  ),
  dots: (
    <>
      <circle cx="6" cy="6" r="1.1" fill="currentColor" stroke="none" />
      <circle cx="12" cy="6" r="1.1" fill="currentColor" stroke="none" />
      <circle cx="18" cy="6" r="1.1" fill="currentColor" stroke="none" />
      <circle cx="6" cy="12" r="1.1" fill="currentColor" stroke="none" />
      <circle cx="12" cy="12" r="1.1" fill="currentColor" stroke="none" />
      <circle cx="18" cy="12" r="1.1" fill="currentColor" stroke="none" />
      <circle cx="6" cy="18" r="1.1" fill="currentColor" stroke="none" />
      <circle cx="12" cy="18" r="1.1" fill="currentColor" stroke="none" />
      <circle cx="18" cy="18" r="1.1" fill="currentColor" stroke="none" />
    </>
  ),
};

export function Icon({
  name,
  size = 18,
  strokeWidth = 1.65,
  className,
  title,
}: {
  name: IconName;
  size?: number;
  strokeWidth?: number;
  className?: string;
  title?: string;
}) {
  return (
    <svg
      className={`ui-icon${className ? ` ${className}` : ""}`}
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={strokeWidth}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden={title ? undefined : true}
      role={title ? "img" : undefined}
      focusable="false"
    >
      {title && <title>{title}</title>}
      {ICONS[name]}
    </svg>
  );
}
