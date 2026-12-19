import type { ReactNode } from "react";
import "./Collapse.css";

/**
 * 网格行折叠：grid-template-rows 由 0fr 过渡到 1fr，配合透明度，
 * 不直接动画 height，避免展开/收起时的布局抖动。
 */
export function Collapse({
  open,
  children,
  id,
  className = "",
}: {
  open: boolean;
  children: ReactNode;
  id?: string;
  className?: string;
}) {
  return (
    <div
      id={id}
      className={`ui-collapse${open ? " is-open" : ""}${className ? ` ${className}` : ""}`}
      data-open={open ? "true" : "false"}
      aria-hidden={!open}
    >
      <div className="ui-collapse-inner">{children}</div>
    </div>
  );
}
