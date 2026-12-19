import { useCallback, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import "./PathPicker.css";

interface Props {
  id: string;
  value: string;
  disabled?: boolean;
  /** "file" | "directory" | 未指定时根据字段 format 或默认 file */
  mode?: string;
  onChange: (next: string) => void;
}

/**
 * `widget: "path-picker"` 的实现。
 *
 * 设计与 WindowPicker 一致：**输入框保持可编辑**，浏览按钮只是旁路。
 *
 * 模式由 schema 的 `format` 字段控制：
 * - `"file"`（默认）：文件选择器
 * - `"directory"`：目录选择器
 */
export function PathPicker({ id, value, disabled, mode = "file", onChange }: Props) {
  const [error, setError] = useState("");

  const browse = useCallback(async () => {
    setError("");
    try {
      const selected = await open({
        directory: mode === "directory",
        multiple: false,
        title: mode === "directory" ? "选择目录" : "选择文件",
      });
      if (selected !== null) {
        // Tauri 返回的是路径字符串
        onChange(String(selected));
      }
      // 用户取消 → selected === null，静默忽略
    } catch (e) {
      setError(String(e));
    }
  }, [mode, onChange]);

  return (
    <div className="ppx">
      <div className="ppx-row">
        <input
          id={id}
          type="text"
          className="sf-input"
          value={value}
          disabled={disabled}
          placeholder={
            mode === "directory" ? "粘贴或输入目录路径" : "粘贴或输入文件路径"
          }
          onChange={(e) => onChange(e.target.value)}
        />
        <button
          type="button"
          className="ppx-toggle"
          disabled={disabled}
          onClick={() => void browse()}
        >
          浏览…
        </button>
      </div>
      {error && <p className="ppx-err">{error}</p>}
    </div>
  );
}
