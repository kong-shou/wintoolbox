import { Icon, type IconName } from "@/components/Icon";
import emptyPluginsArt from "@/assets/themes/leafy-mist/empty-plugins.png";
import emptyLogsArt from "@/assets/themes/leafy-mist/empty-logs.png";
import emptySchedulesArt from "@/assets/themes/leafy-mist/empty-schedules.png";
import "./EmptyState.css";

type ArtKind = "plugins" | "logs" | "schedules";

/**
 * 三张空状态插画来自原创 SVG 矢量源（同目录 .svg）并经本地光栅化：
 * 透明背景、翡翠/暖金/雾蓝配色，浅色与深色卡片上都能直接使用。
 */
const ART_SRC: Record<ArtKind, string> = {
  plugins: emptyPluginsArt,
  logs: emptyLogsArt,
  schedules: emptySchedulesArt,
};

export function EmptyState({
  art,
  title,
  hint,
  action,
  compact = false,
  className = "",
}: {
  art: ArtKind;
  title: string;
  hint?: string;
  action?: { label: string; icon?: IconName; onClick: () => void };
  compact?: boolean;
  className?: string;
}) {
  return (
    <div className={`ui-empty${compact ? " is-compact" : ""}${className ? ` ${className}` : ""}`}>
      <img
        className="ui-empty-art"
        src={ART_SRC[art]}
        alt=""
        aria-hidden
        draggable={false}
      />
      <div className="ui-empty-title">{title}</div>
      {hint && <p className="ui-empty-hint">{hint}</p>}
      {action && (
        <button type="button" className="ui-empty-action" onClick={action.onClick}>
          {action.icon && <Icon name={action.icon} size={15} />}
          {action.label}
        </button>
      )}
    </div>
  );
}
