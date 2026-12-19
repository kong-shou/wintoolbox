import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { Icon } from "@/components/Icon";
import "./Feedback.css";

export type ToastTone = "success" | "info" | "warning" | "error";

export interface ConfirmOptions {
  title: string;
  message?: ReactNode;
  confirmLabel?: string;
  cancelLabel?: string;
  danger?: boolean;
}

interface ToastItem {
  id: number;
  message: string;
  tone: ToastTone;
  leaving: boolean;
}

interface FeedbackApi {
  toast: (message: string, tone?: ToastTone) => void;
  confirm: (options: ConfirmOptions) => Promise<boolean>;
}

interface DialogState {
  options: ConfirmOptions;
  leaving: boolean;
}

const FeedbackContext = createContext<FeedbackApi | null>(null);

export function useFeedback(): FeedbackApi {
  const value = useContext(FeedbackContext);
  if (!value) {
    throw new Error("useFeedback 必须在 FeedbackProvider 内使用");
  }
  return value;
}

const TOAST_ICON: Record<ToastTone, "check" | "info" | "alert" | "x"> = {
  success: "check",
  info: "info",
  warning: "alert",
  error: "x",
};

const TOAST_MS = 3000;
const TOAST_EXIT_MS = 180;
const DIALOG_EXIT_MS = 170;

/**
 * 全局 Toast + 确认浮层。
 * 入场使用弹性缩放淡入，退场保留卸载过渡（等动画执行完再移除节点）；
 * 所有定时器都在卸载时清掉，避免组件销毁后 setState。
 */
export function FeedbackProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const [dialog, setDialog] = useState<DialogState | null>(null);

  const idRef = useRef(0);
  const toastTimers = useRef(new Map<number, { hide: number; remove: number }>());
  const dialogTimer = useRef<number | null>(null);
  const dialogResolver = useRef<((value: boolean) => void) | null>(null);
  const previousFocus = useRef<HTMLElement | null>(null);
  const dialogRef = useRef<HTMLDivElement | null>(null);
  const cancelBtnRef = useRef<HTMLButtonElement | null>(null);
  const confirmBtnRef = useRef<HTMLButtonElement | null>(null);

  useEffect(() => {
    const timers = toastTimers.current;
    return () => {
      for (const pair of timers.values()) {
        window.clearTimeout(pair.hide);
        window.clearTimeout(pair.remove);
      }
      timers.clear();
      if (dialogTimer.current !== null) window.clearTimeout(dialogTimer.current);
      dialogResolver.current?.(false);
      dialogResolver.current = null;
    };
  }, []);

  const removeToast = useCallback((id: number) => {
    setToasts((prev) => prev.filter((item) => item.id !== id));
    const pair = toastTimers.current.get(id);
    if (pair) {
      window.clearTimeout(pair.hide);
      window.clearTimeout(pair.remove);
      toastTimers.current.delete(id);
    }
  }, []);

  const toast = useCallback(
    (message: string, tone: ToastTone = "info") => {
      const id = ++idRef.current;
      // 最多同时保留三条，太旧的让位；不阻塞用户操作。
      setToasts((prev) => [...prev.slice(-2), { id, message, tone, leaving: false }]);
      const hide = window.setTimeout(() => {
        setToasts((prev) =>
          prev.map((item) => (item.id === id ? { ...item, leaving: true } : item))
        );
      }, TOAST_MS);
      const remove = window.setTimeout(() => removeToast(id), TOAST_MS + TOAST_EXIT_MS + 20);
      toastTimers.current.set(id, { hide, remove });
    },
    [removeToast]
  );

  const finishDialog = useCallback((result: boolean) => {
    if (dialogTimer.current !== null) return;
    setDialog((prev) => (prev ? { ...prev, leaving: true } : prev));
    dialogTimer.current = window.setTimeout(() => {
      dialogTimer.current = null;
      const resolve = dialogResolver.current;
      dialogResolver.current = null;
      setDialog(null);
      resolve?.(result);
      const prev = previousFocus.current;
      previousFocus.current = null;
      if (prev && prev.isConnected) prev.focus({ preventScroll: true });
    }, DIALOG_EXIT_MS);
  }, []);

  const confirm = useCallback(
    (options: ConfirmOptions) =>
      new Promise<boolean>((resolve) => {
        // 极少数情况下上一张确认框还没退场完：先按取消结清，保证调用方永不悬挂。
        dialogResolver.current?.(false);
        if (dialogTimer.current !== null) {
          window.clearTimeout(dialogTimer.current);
          dialogTimer.current = null;
        }
        dialogResolver.current = resolve;
        previousFocus.current =
          document.activeElement instanceof HTMLElement ? document.activeElement : null;
        setDialog({ options, leaving: false });
      }),
    []
  );

  // 打开时把焦点放到「取消」（危险操作更安全），Esc 关闭，Tab 锁在弹窗内。
  useEffect(() => {
    if (!dialog || dialog.leaving) return;
    const focusTimer = window.setTimeout(() => {
      const target = dialog.options.danger
        ? cancelBtnRef.current
        : confirmBtnRef.current ?? cancelBtnRef.current;
      target?.focus({ preventScroll: true });
    }, 30);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        finishDialog(false);
        return;
      }
      if (e.key !== "Tab") return;
      const root = dialogRef.current;
      if (!root) return;
      const nodes = Array.from(
        root.querySelectorAll<HTMLElement>(
          'button:not(:disabled), [href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])'
        )
      ).filter((el) => el.offsetParent !== null);
      if (nodes.length === 0) return;
      const first = nodes[0];
      const last = nodes[nodes.length - 1];
      const active = document.activeElement;
      if (e.shiftKey && (active === first || !root.contains(active))) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && (active === last || !root.contains(active))) {
        e.preventDefault();
        first.focus();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.clearTimeout(focusTimer);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [dialog, finishDialog]);

  const api = useMemo<FeedbackApi>(() => ({ toast, confirm }), [toast, confirm]);

  return (
    <FeedbackContext.Provider value={api}>
      {children}

      <div className="ui-toasts" aria-live="polite" aria-atomic="false">
        {toasts.map((item) => (
          <div
            key={item.id}
            className={`ui-toast is-${item.tone}${item.leaving ? " is-leaving" : ""}`}
            role={item.tone === "error" ? "alert" : "status"}
          >
            <span className="ui-toast-icon" aria-hidden>
              <Icon name={TOAST_ICON[item.tone]} size={14} strokeWidth={2} />
            </span>
            <span className="ui-toast-msg">{item.message}</span>
            <button
              type="button"
              className="ui-toast-close"
              aria-label="关闭提示"
              onClick={() => removeToast(item.id)}
            >
              <Icon name="x" size={12} strokeWidth={1.9} />
            </button>
          </div>
        ))}
      </div>

      {dialog && (
        <div
          className={`ui-dialog-backdrop${dialog.leaving ? " is-leaving" : ""}`}
          onMouseDown={(e) => {
            if (e.target === e.currentTarget) finishDialog(false);
          }}
        >
          <div
            ref={dialogRef}
            className={`ui-dialog${dialog.options.danger ? " is-danger" : ""}${
              dialog.leaving ? " is-leaving" : ""
            }`}
            role="dialog"
            aria-modal="true"
            aria-labelledby="ui-dialog-title"
            aria-describedby={dialog.options.message ? "ui-dialog-message" : undefined}
          >
            <div className="ui-dialog-icon" aria-hidden>
              <Icon
                name={dialog.options.danger ? "alert" : "info"}
                size={22}
                strokeWidth={1.7}
              />
            </div>
            <div className="ui-dialog-body">
              <h2 id="ui-dialog-title" className="ui-dialog-title">
                {dialog.options.title}
              </h2>
              {dialog.options.message && (
                <div id="ui-dialog-message" className="ui-dialog-message">
                  {dialog.options.message}
                </div>
              )}
            </div>
            <div className="ui-dialog-actions">
              <button
                ref={cancelBtnRef}
                type="button"
                className="ui-dialog-btn"
                onClick={() => finishDialog(false)}
              >
                {dialog.options.cancelLabel ?? "取消"}
              </button>
              <button
                ref={confirmBtnRef}
                type="button"
                className={`ui-dialog-btn is-primary${dialog.options.danger ? " is-danger" : ""}`}
                onClick={() => finishDialog(true)}
              >
                {dialog.options.confirmLabel ?? "确认"}
              </button>
            </div>
          </div>
        </div>
      )}
    </FeedbackContext.Provider>
  );
}
