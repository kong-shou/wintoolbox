import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, formatError } from "@/lib/ipc";
import type { WindowInfo } from "@/lib/ipc";
import "./WindowPicker.css";

interface Props {
  id: string;
  value: string;
  disabled?: boolean;
  onChange: (next: string) => void;
}

/**
 * `widget: "window-picker"` 的实现。
 *
 * 设计取舍：**输入框保持可编辑**，选择器只是旁路。
 * 因为这类字段通常配合 `matchMode` 使用（包含 / 开头匹配），用户往往想填
 * 「记事本」而不是完整标题「无标题 - 记事本」。如果做成纯下拉，就必须
 * 先有那个窗口才能配置，而自动清理的典型场景恰恰是"启动时还没有"。
 */
export function WindowPicker({ id, value, disabled, onChange }: Props) {
  const [open, setOpen] = useState(false);
  const [windows, setWindows] = useState<WindowInfo[]>([]);
  const [query, setQuery] = useState("");
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const wrapRef = useRef<HTMLDivElement>(null);

  const load = useCallback(async () => {
    setLoading(true);
    setError("");
    try {
      setWindows(await api.listWindows());
    } catch (e) {
      setError(formatError(e));
    } finally {
      setLoading(false);
    }
  }, []);

  // 每次打开都重新枚举：窗口列表一直在变，缓存没有意义
  useEffect(() => {
    if (open) void load();
  }, [open, load]);

  // Esc 关闭；点面板外部关闭
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    const onDown = (e: MouseEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    document.addEventListener("keydown", onKey);
    document.addEventListener("mousedown", onDown);
    return () => {
      document.removeEventListener("keydown", onKey);
      document.removeEventListener("mousedown", onDown);
    };
  }, [open]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return windows;
    return windows.filter(
      (w) => w.title.toLowerCase().includes(q) || w.process.toLowerCase().includes(q)
    );
  }, [windows, query]);

  return (
    <div className="wpx" ref={wrapRef}>
      <div className="wpx-row">
        <input
          id={id}
          type="text"
          className="sf-input"
          value={value}
          disabled={disabled}
          placeholder="输入标题或片段，或点右侧选择"
          onChange={(e) => onChange(e.target.value)}
        />
        <button
          type="button"
          className="wpx-toggle"
          disabled={disabled}
          aria-expanded={open}
          onClick={() => setOpen((o) => !o)}
        >
          选择…
        </button>
      </div>

      {open && (
        <div className="wpx-panel">
          <div className="wpx-head">
            <input
              autoFocus
              className="wpx-search"
              placeholder="搜索标题或进程名"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
            <button type="button" className="wpx-refresh" onClick={() => void load()}>
              刷新
            </button>
          </div>

          {error && <p className="wpx-err">{error}</p>}

          <ul className="wpx-list">
            {loading && <li className="wpx-empty">正在枚举窗口…</li>}
            {!loading && filtered.length === 0 && (
              <li className="wpx-empty">
                {windows.length === 0 ? "没有找到可见窗口" : "没有匹配的窗口"}
              </li>
            )}
            {filtered.map((w) => (
              <li key={w.hwnd}>
                <button
                  type="button"
                  className="wpx-item"
                  onClick={() => {
                    onChange(w.title);
                    setOpen(false);
                  }}
                >
                  <span className="wpx-title">{w.title}</span>
                  {w.process && <span className="wpx-proc">{w.process}</span>}
                </button>
              </li>
            ))}
          </ul>

          <p className="wpx-foot">
            共 {windows.length} 个窗口
            {query.trim() ? `，匹配 ${filtered.length} 个` : ""}
          </p>
        </div>
      )}
    </div>
  );
}
