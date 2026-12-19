import type { FieldSchema, ObjectValue } from "./types";
import { defaultsFromSchema } from "./types";
import { WindowPicker } from "./WindowPicker";
import { PathPicker } from "./PathPicker";
import { useEffect, useState } from "react";
import "./SchemaForm.css";

/**
 * 字段级错误。key 是**点路径**（`targets.0.title`），由
 * `normalizeFieldPath` 从后端的 `targets[0].title` 归一化而来。
 */
export type FieldErrors = Record<string, string>;

export function normalizeFieldPath(raw: string): string {
  return raw.replace(/\[(\d+)\]/g, ".$1");
}

interface FormProps {
  schema: FieldSchema;
  value: ObjectValue;
  onChange: (next: ObjectValue) => void;
  disabled?: boolean;
  errors?: FieldErrors;
  /** 当前层级前缀，顶层为空；数组行和嵌套对象据此拼出完整路径 */
  path?: string;
}

/**
 * 递归渲染器。它不认识任何具体插件——只认 schema。
 *
 * 新增一种字段类型 = 在这里加一个分支；新增插件则完全不需要改这个文件。
 */
export function SchemaForm({
  schema,
  value,
  onChange,
  disabled,
  errors,
  path = "",
}: FormProps) {
  const props = schema.properties;
  if (!props || Object.keys(props).length === 0) {
    return <p className="sf-empty">该插件没有可配置项</p>;
  }

  const required = new Set(schema.required ?? []);

  // 错误汇总（仅在顶层显示，避免数组每行重复）
  const errorCount = errors && path === "" ? Object.keys(errors).length : 0;

  return (
    <div className="sf-root">
      {errorCount > 0 && (
        <div className="sf-error-summary" role="alert">
          <span className="sf-error-summary-icon">!</span>
          {errorCount} 个字段需要修正，请检查下方标红的项目
        </div>
      )}
      {Object.entries(props).map(([key, field]) => {
        const full = joinPath(path, key);
        return (
          <Field
            key={key}
            name={key}
            path={full}
            schema={field}
            value={value[key]}
            required={required.has(key)}
            disabled={disabled}
            error={errors?.[full]}
            errors={errors}
            onChange={(next) => onChange({ ...value, [key]: next })}
          />
        );
      })}
    </div>
  );
}

function joinPath(prefix: string, key: string | number): string {
  return prefix ? `${prefix}.${key}` : String(key);
}

interface FieldProps {
  name: string;
  path: string;
  schema: FieldSchema;
  value: unknown;
  required: boolean;
  disabled?: boolean;
  /** 本字段的错误文案 */
  error?: string;
  /** 透传下去，供嵌套结构与数组使用 */
  errors?: FieldErrors;
  onChange: (next: unknown) => void;
}

function Field({
  name,
  path,
  schema,
  value,
  required,
  disabled,
  error,
  errors,
  onChange,
}: FieldProps) {
  const label = schema.title ?? name;
  // 数组行里字段名会重复，DOM id 必须带上完整路径
  const domId = `sf-${path.replace(/\./g, "-")}`;

  return (
    <div className={`sf-field${error ? " has-error" : ""}`}>
      <label className="sf-label" htmlFor={domId}>
        {label}
        {required && (
          <span className="sf-required" title="必填">
            *
          </span>
        )}
      </label>
      <div className="sf-control">
        <Control
          id={domId}
          schema={schema}
          value={value}
          path={path}
          disabled={disabled}
          errors={errors}
          onChange={onChange}
        />
        {error && <p className="sf-error">{error}</p>}
        {schema.description && <p className="sf-hint">{schema.description}</p>}
      </div>
    </div>
  );
}

function Control({
  id,
  schema,
  value,
  path,
  disabled,
  errors,
  onChange,
}: {
  id: string;
  schema: FieldSchema;
  value: unknown;
  path: string;
  disabled?: boolean;
  errors?: FieldErrors;
  onChange: (next: unknown) => void;
}) {
  // 枚举优先：无论底层是 string 还是 number
  if (schema.enum?.length) {
    const labels = schema.enumLabels ?? schema.enum.map(String);
    // `value` 必须与 <option value> 同一坐标系。option 用的是下标 i，
    // 所以这里也要把当前值换算成下标——否则 select 的 value 是 "contains"
    // 而选项值是 "0"，浏览器会显示空白且不改值（看起来像"配置没生效"）。
    const idx = schema.enum.findIndex((opt) => String(opt) === String(value));
    const selected = idx >= 0 ? idx : 0;
    return (
      <select
        id={id}
        className="sf-input"
        disabled={disabled}
        value={String(selected)}
        onChange={(e) => {
          const raw = schema.enum![Number(e.target.value)];
          onChange(raw);
        }}
      >
        {schema.enum.map((opt, i) => (
          <option key={String(opt)} value={i}>
            {labels[i] ?? String(opt)}
          </option>
        ))}
      </select>
    );
  }

  if (schema.widget === "key-capture") {
    return (
      <KeyCapture
        id={id}
        value={typeof value === "string" ? value : ""}
        disabled={disabled}
        onChange={onChange}
      />
    );
  }

  switch (schema.type) {
    case "boolean":
      return (
        <button
          id={id}
          type="button"
          role="switch"
          aria-checked={Boolean(value)}
          className={`sf-switch${value ? " is-on" : ""}`}
          disabled={disabled}
          onClick={() => onChange(!value)}
        >
          <span className="sf-knob" />
        </button>
      );

    case "number":
    case "integer": {
      const num = typeof value === "number" ? value : schema.minimum ?? 0;
      return (
        <div className="sf-number">
          <input
            id={id}
            type="number"
            className="sf-input"
            disabled={disabled}
            value={num}
            min={schema.minimum}
            max={schema.maximum}
            step={schema.step ?? (schema.type === "integer" ? 1 : "any")}
            onChange={(e) => {
              const raw = e.target.value;
              if (raw === "") return;
              const parsed = Number(raw);
              if (Number.isFinite(parsed)) onChange(parsed);
            }}
          />
          {(schema.minimum !== undefined || schema.maximum !== undefined) && (
            <span className="sf-range">
              {schema.minimum ?? "-∞"} ~ {schema.maximum ?? "+∞"}
            </span>
          )}
        </div>
      );
    }

    case "array":
      return (
        <ArrayField
          schema={schema}
          value={Array.isArray(value) ? value : []}
          path={path}
          disabled={disabled}
          errors={errors}
          onChange={onChange}
        />
      );

    case "object":
      return (
        <div className="sf-nested">
          <SchemaForm
            schema={schema}
            value={
              value && typeof value === "object"
                ? (value as ObjectValue)
                : defaultsFromSchema(schema)
            }
            path={path}
            disabled={disabled}
            errors={errors}
            onChange={onChange}
          />
        </div>
      );

    default:
      return (
        <StringControl
          id={id}
          schema={schema}
          value={value}
          disabled={disabled}
          onChange={onChange}
        />
      );
  }
}

/**
 * 所有"文本类" widget 的落点。
 *
 * 单独抽出来是因为 widget 与 type 是两个维度：`type: "string"` 可以有
 * `textbox` / `textarea` / `path` / `window-picker` 四种形态。新增一个
 * 文本类控件只改这里，不动上面的 type 分发。
 */
function StringControl({
  id,
  schema,
  value,
  disabled,
  onChange,
}: {
  id: string;
  schema: FieldSchema;
  value: unknown;
  disabled?: boolean;
  onChange: (next: unknown) => void;
}) {
  const text = value == null ? "" : String(value);

  switch (schema.widget) {
    case "textarea":
      return (
        <textarea
          id={id}
          className="sf-input sf-textarea"
          disabled={disabled}
          value={text}
          onChange={(e) => onChange(e.target.value)}
        />
      );

    case "window-picker":
      return (
        <WindowPicker
          id={id}
          value={text}
          disabled={disabled}
          onChange={(t) => onChange(t)}
        />
      );

    case "path-picker":
      return (
        <PathPicker
          id={id}
          value={text}
          disabled={disabled}
          mode={schema.format}
          onChange={(t) => onChange(t)}
        />
      );

    case "path":
      return (
        <input
          id={id}
          type="text"
          className="sf-input"
          disabled={disabled}
          placeholder="粘贴或输入完整路径"
          value={text}
          onChange={(e) => onChange(e.target.value)}
        />
      );

    default:
      return (
        <input
          id={id}
          type="text"
          className="sf-input"
          disabled={disabled}
          value={text}
          onChange={(e) => onChange(e.target.value)}
        />
      );
  }
}

/** 可增删行的对象列表（例如 WindowCloser 的目标窗口列表）。 */
function ArrayField({
  schema,
  value,
  path,
  disabled,
  errors,
  onChange,
}: {
  schema: FieldSchema;
  value: unknown[];
  path: string;
  disabled?: boolean;
  errors?: FieldErrors;
  onChange: (next: unknown) => void;
}) {
  const itemSchema = schema.items ?? { type: "object" };
  // 老配置里可能没有这个数组字段（`undefined`）：当成空表处理，别让整页白屏。
  const rows = Array.isArray(value) ? (value as ObjectValue[]) : [];

  const update = (index: number, next: ObjectValue) => {
    const copy = rows.slice();
    copy[index] = next;
    onChange(copy);
  };

  return (
    <div className="sf-array">
      {rows.length === 0 && <p className="sf-empty">尚未添加</p>}

      {rows.map((row, index) => {
        const titleField = schema.itemTitleField;
        const heading =
          (titleField && String(row[titleField] ?? "")) || `第 ${index + 1} 项`;
        return (
          <div className="sf-array-row" key={index}>
            <div className="sf-array-head">
              <span className="sf-array-title">{heading}</span>
              <button
                type="button"
                className="sf-array-del"
                disabled={disabled}
                onClick={() => onChange(rows.filter((_, i) => i !== index))}
              >
                删除
              </button>
            </div>
            <SchemaForm
              schema={itemSchema}
              value={row}
              path={joinPath(path, index)}
              disabled={disabled}
              errors={errors}
              onChange={(next) => update(index, next)}
            />
          </div>
        );
      })}

      <button
        type="button"
        className="sf-array-add"
        disabled={disabled}
        onClick={() => onChange([...rows, defaultsFromSchema(itemSchema)])}
      >
        + 添加一项
      </button>
    </div>
  );
}

// ─────────────────────── 按键捕获 ───────────────────────

const MODIFIER_KEYS = new Set(["Control", "Shift", "Alt", "Meta"]);

function modifierNames(event: {
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  metaKey: boolean;
}): string[] {
  const out: string[] = [];
  if (event.ctrlKey) out.push("Ctrl");
  if (event.altKey) out.push("Alt");
  if (event.shiftKey) out.push("Shift");
  if (event.metaKey) out.push("Win");
  return out;
}

/** 把 DOM 键盘事件翻成后端 `parse_vk` 认识的键名。 */
function keyName(event: KeyboardEvent): string | null {
  const code = event.code;
  if (/^Key[A-Z]$/.test(code)) return code.slice(3);
  if (/^Digit[0-9]$/.test(code)) return code.slice(5);
  if (/^F([1-9]|1[0-9]|2[0-4])$/.test(code)) return code;
  if (/^Numpad[0-9]$/.test(code)) return code;

  const named: Record<string, string> = {
    ArrowUp: "Up",
    ArrowDown: "Down",
    ArrowLeft: "Left",
    ArrowRight: "Right",
    Space: "Space",
    Enter: "Enter",
    Tab: "Tab",
    Backspace: "Backspace",
    Delete: "Delete",
    Insert: "Insert",
    Home: "Home",
    End: "End",
    PageUp: "PageUp",
    PageDown: "PageDown",
    CapsLock: "CapsLock",
    NumLock: "NumLock",
    ScrollLock: "ScrollLock",
    PrintScreen: "PrintScreen",
    Pause: "Pause",
    ContextMenu: "Apps",
    NumpadAdd: "NumpadAdd",
    NumpadSubtract: "NumpadSubtract",
    NumpadMultiply: "NumpadMultiply",
    NumpadDivide: "NumpadDivide",
    NumpadDecimal: "NumpadDecimal",
    Semicolon: ";",
    Equal: "=",
    Comma: ",",
    Minus: "-",
    Period: ".",
    Slash: "/",
    Backquote: "`",
    BracketLeft: "[",
    Backslash: "\\",
    BracketRight: "]",
    Quote: "'",
  };
  if (named[code]) return named[code];

  const media: Record<string, string> = {
    MediaPlayPause: "MediaPlayPause",
    MediaTrackNext: "MediaNext",
    MediaTrackPrevious: "MediaPrev",
    MediaStop: "MediaStop",
    AudioVolumeUp: "VolumeUp",
    AudioVolumeDown: "VolumeDown",
    AudioVolumeMute: "VolumeMute",
    BrowserBack: "BrowserBack",
    BrowserForward: "BrowserForward",
  };
  if (media[event.key]) return media[event.key];

  if (event.key.length === 1 && /[A-Za-z0-9]/.test(event.key)) {
    return event.key.toUpperCase();
  }
  return null;
}

function mouseButtonName(button: number): string | null {
  switch (button) {
    case 0:
      return "MouseLeft";
    case 1:
      return "MouseMiddle";
    case 2:
      return "MouseRight";
    case 3:
      return "Mouse4";
    case 4:
      return "Mouse5";
    default:
      return null;
  }
}

/**
 * 按键捕获输入框：点「捕获」后监听下一次键盘/鼠标按键，自动写成
 * `Ctrl+Alt+P` / `F9` / `Mouse4`。也可以在输入框里手改。
 *
 * 只能捕获 WebView 能收到的键；媒体键、Win 组合键可能被系统先吃掉，
 * 那种情况仍然可以手填。
 */
function KeyCapture({
  id,
  value,
  disabled,
  onChange,
}: {
  id: string;
  value: string;
  disabled?: boolean;
  onChange: (next: unknown) => void;
}) {
  const [capturing, setCapturing] = useState(false);

  useEffect(() => {
    if (!capturing) return;

    const onKey = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();
      if (
        event.key === "Escape" &&
        !event.ctrlKey &&
        !event.altKey &&
        !event.shiftKey &&
        !event.metaKey
      ) {
        setCapturing(false);
        return;
      }
      if (MODIFIER_KEYS.has(event.key)) return; // 等真正的按键
      const name = keyName(event);
      if (!name) return;
      onChange([...modifierNames(event), name].join("+"));
      setCapturing(false);
    };

    const onMouse = (event: MouseEvent) => {
      const target = event.target as HTMLElement | null;
      // 点「捕获」按钮本身不算按键
      if (target?.closest(".sf-keycapture")) return;
      const name = mouseButtonName(event.button);
      if (!name) return;
      event.preventDefault();
      event.stopPropagation();
      onChange([...modifierNames(event), name].join("+"));
      setCapturing(false);
    };

    window.addEventListener("keydown", onKey, true);
    window.addEventListener("mousedown", onMouse, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("mousedown", onMouse, true);
    };
  }, [capturing, onChange]);

  return (
    <div className={`sf-keycapture${capturing ? " is-capturing" : ""}`}>
      <input
        id={id}
        className="sf-input"
        value={value}
        disabled={disabled}
        placeholder="如 F9 或 Ctrl+Alt+1"
        onChange={(event) => onChange(event.target.value)}
      />
      <button
        type="button"
        className="sf-keycapture-btn"
        disabled={disabled}
        onClick={() => setCapturing((current) => !current)}
        title="点一下，然后按键盘/鼠标键；Esc 取消"
      >
        {capturing ? "按一个键…" : "捕获"}
      </button>
    </div>
  );
}
