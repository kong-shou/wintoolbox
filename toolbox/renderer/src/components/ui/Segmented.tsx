import type { CSSProperties, ReactNode } from "react";
import "./Segmented.css";

export interface SegmentedItem<T extends string> {
  id: T;
  label: string;
  icon?: ReactNode;
  /** 可选：供自动化/性能脚本稳定定位（不会影响视觉） */
  testId?: string;
}

/**
 * 胶囊分段控制器。底部滑块用 transform 平滑跟随，内容切换由调用方负责。
 * 列宽等分，滑块位移动画 380ms 弹性曲线；减少动态偏好下自动变瞬时。
 */
export function Segmented<T extends string>({
  items,
  value,
  onChange,
  ariaLabel,
  className = "",
  size = "md",
  disabled = false,
}: {
  items: SegmentedItem<T>[];
  value: T;
  onChange: (next: T) => void;
  ariaLabel: string;
  className?: string;
  size?: "sm" | "md";
  disabled?: boolean;
}) {
  const index = Math.max(0, items.findIndex((item) => item.id === value));
  const style = {
    "--seg-count": items.length,
    "--seg-index": index,
  } as CSSProperties;
  return (
    <div
      className={`ui-seg is-${size}${disabled ? " is-disabled" : ""}${className ? ` ${className}` : ""}`}
      role="tablist"
      aria-label={ariaLabel}
      style={style}
    >
      <span className="ui-seg-thumb" aria-hidden />
      {items.map((item) => {
        const active = item.id === value;
        return (
          <button
            key={item.id}
            type="button"
            role="tab"
            data-testid={item.testId}
            aria-selected={active}
            tabIndex={active ? 0 : -1}
            className={`ui-seg-item${active ? " is-active" : ""}`}
            disabled={disabled}
            onClick={() => {
              if (!active) onChange(item.id);
            }}
            onKeyDown={(e) => {
              if (e.key !== "ArrowRight" && e.key !== "ArrowLeft") return;
              e.preventDefault();
              const dir = e.key === "ArrowRight" ? 1 : -1;
              const next = items[(index + dir + items.length) % items.length];
              onChange(next.id);
            }}
          >
            {item.icon && <span className="ui-seg-icon">{item.icon}</span>}
            <span>{item.label}</span>
          </button>
        );
      })}
    </div>
  );
}
