/**
 * 配置字段描述（JSON Schema 子集）。
 *
 * 这是「插件作者只声明字段、宿主统一渲染」的载体——
 * 字段集合故意保持很小，插件不能要求自定义控件（见技术方案 5.0）。
 */

export type FieldType =
  | "object"
  | "array"
  | "string"
  | "number"
  | "integer"
  | "boolean";

export type Widget =
  | "textbox"
  | "textarea"
  | "path"
  | "path-picker"
  | "window-picker"
  | "key-capture";

export interface FieldSchema {
  type?: FieldType;
  title?: string;
  description?: string;
  widget?: Widget;
  /** 控制控件细节模式，如 path-picker 的 "file" | "directory" */
  format?: string;
  enum?: (string | number)[];
  enumLabels?: string[];
  default?: unknown;
  minimum?: number;
  maximum?: number;
  step?: number;
  minLength?: number;
  maxLength?: number;
  properties?: Record<string, FieldSchema>;
  items?: FieldSchema;
  required?: string[];
  /** 数组行标题取哪个字段，便于列表可读 */
  itemTitleField?: string;
}

export type ObjectValue = Record<string, unknown>;

/** 按 schema 生成初始值：字段有 default 用 default，否则按类型给零值。 */
export function defaultsFromSchema(schema: FieldSchema): ObjectValue {
  const out: ObjectValue = {};
  for (const [key, field] of Object.entries(schema.properties ?? {})) {
    out[key] = field.default ?? zeroValue(field);
  }
  return out;
}

function zeroValue(field: FieldSchema): unknown {
  if (field.enum?.length) return field.enum[0];
  switch (field.type) {
    case "boolean":
      return false;
    case "number":
    case "integer":
      return field.minimum ?? 0;
    case "array":
      return [];
    case "object":
      return defaultsFromSchema(field);
    default:
      return "";
  }
}

// ─────────────────────── 前端校验 ───────────────────────

/**
 * 按 schema 规则校验表单值，返回字段级错误。
 *
 * 在提交（save / run）**之前**调用，避免空标题这类明显问题
 * 还要跑一趟后端才被告知。校验规则与后端 `schema::check` 对齐：
 *
 * - `required`：string 不能为空（null/undefined/""），其他类型不能为 null/undefined
 * - `minLength`：字符串长度 ≥ 该值
 * - `minimum` / `maximum`：数字范围
 * - 递归进入 object 和 array 的每一项
 *
 * 返回的 key 是点路径（`targets.0.title`），可直接传给 SchemaForm 的
 * `errors` prop。
 */
export function validateForm(
  schema: FieldSchema,
  value: ObjectValue,
  prefix = ""
): Record<string, string> {
  const errors: Record<string, string> = {};
  const required = new Set(schema.required ?? []);
  const props = schema.properties ?? {};

  for (const [key, field] of Object.entries(props)) {
    const path = prefix ? `${prefix}.${key}` : key;
    const val = value[key];

    // required 检查
    if (required.has(key)) {
      if (val == null || (typeof val === "string" && val.trim() === "")) {
        const label = field.title ?? key;
        errors[path] = `${label}不能为空`;
        continue; // 空值不再做后续类型校验
      }
    }

    // 跳过 null/undefined（非 required 时允许）
    if (val == null) continue;

    // string 校验
    if (
      (field.type === "string" || !field.type) &&
      typeof val === "string"
    ) {
      if (field.minLength != null && val.length < field.minLength) {
        const label = field.title ?? key;
        errors[path] =
          `${label}长度不得少于 ${field.minLength}（当前 ${val.length}）`;
      }
      if (field.maxLength != null && val.length > field.maxLength) {
        const label = field.title ?? key;
        errors[path] =
          `${label}长度不得超过 ${field.maxLength}（当前 ${val.length}）`;
      }
    }

    // number / integer 校验
    if ((field.type === "number" || field.type === "integer") && typeof val === "number") {
      if (field.minimum != null && val < field.minimum) {
        const label = field.title ?? key;
        errors[path] = `${label}不得小于 ${field.minimum}`;
      }
      if (field.maximum != null && val > field.maximum) {
        const label = field.title ?? key;
        errors[path] = `${label}不得大于 ${field.maximum}`;
      }
    }

    // 递归 object
    if (field.type === "object" && typeof val === "object" && !Array.isArray(val)) {
      Object.assign(errors, validateForm(field, val as ObjectValue, path));
    }

    // 递归 array
    if (field.type === "array" && Array.isArray(val)) {
      const itemSchema = field.items;
      if (itemSchema?.type === "object" && itemSchema.properties) {
        val.forEach((item, i) => {
          if (typeof item === "object" && item !== null) {
            Object.assign(
              errors,
              validateForm(itemSchema, item as ObjectValue, `${path}.${i}`)
            );
          }
        });
      }
    }
  }

  return errors;
}
