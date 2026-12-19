import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { bootstrapAppearance } from "./lib/appearance";
import "./styles/tokens.css";
import "./styles/global.css";
import "./styles/motion.css";

/**
 * 外观必须在 React 挂载**之前**套好：主题、强调色、背景图都在 CSS 变量上，
 * 等 useEffect 再套就一定会先画一帧默认浅色（深色主题白闪、背景图迟到）。
 * 这里读的是 localStorage 镜像，不碰 IPC，所以是同步的。
 */
try {
  bootstrapAppearance();
} catch (e) {
  console.warn("[toolbox] 应用外观失败，按默认外观渲染", e);
}

/**
 * 全局错误显示层。
 *
 * 无边框 + 透明窗口下，React 树一旦卸载，用户看到的就是"窗口透明了但还在"，
 * 完全不知道发生了什么。这里用不透明背景覆盖整页，保证错误永远可见。
 */
function showFatal(title: string, detail: string) {
  const el = document.createElement("div");
  el.style.cssText =
    "position:fixed;inset:0;z-index:99999;background:#1b1b1b;color:#eaeaea;" +
    "padding:24px 28px;font:13px/1.7 Consolas,monospace;overflow:auto;white-space:pre-wrap;" +
    "border-radius:12px";
  el.textContent = `${title}\n\n${detail}`;
  document.body.appendChild(el);
}

window.addEventListener("error", (e) => {
  showFatal(
    "运行时错误",
    `${e.message}\n${e.filename}:${e.lineno}:${e.colno}\n\n${e.error?.stack ?? ""}`
  );
});

window.addEventListener("unhandledrejection", (e) => {
  const reason = e.reason as { stack?: string } | undefined;
  showFatal("未处理的 Promise 拒绝", reason?.stack ?? String(e.reason));
});

class ErrorBoundary extends React.Component<
  { children: React.ReactNode },
  { error: Error | null }
> {
  state = { error: null as Error | null };

  static getDerivedStateFromError(error: Error) {
    return { error };
  }

  componentDidCatch(error: Error, info: React.ErrorInfo) {
    console.error("渲染错误", error, info);
  }

  render() {
    if (this.state.error) {
      return (
        <div
          style={{
            position: "fixed",
            inset: 0,
            zIndex: 99999,
            background: "#1b1b1b",
            color: "#eaeaea",
            padding: "24px 28px",
            font: "13px/1.7 Consolas, monospace",
            overflow: "auto",
            whiteSpace: "pre-wrap",
            borderRadius: 12,
          }}
        >
          {`界面渲染失败\n\n${this.state.error.message}\n\n${this.state.error.stack ?? ""}`}
        </div>
      );
    }
    return this.props.children;
  }
}

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <ErrorBoundary>
      <App />
    </ErrorBoundary>
  </React.StrictMode>
);
