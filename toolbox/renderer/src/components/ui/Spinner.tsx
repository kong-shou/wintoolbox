import "./Spinner.css";

/** 细线旋转加载指示器。尺寸由 className / CSS 变量控制；减速偏好下自动静止。 */
export function Spinner({ className = "" }: { className?: string }) {
  return <span className={`ui-spinner${className ? ` ${className}` : ""}`} aria-hidden />;
}
