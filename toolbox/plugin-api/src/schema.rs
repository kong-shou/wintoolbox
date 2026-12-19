//! JSON Schema 子集校验。
//!
//! 只覆盖配置表单需要的部分：`type` / `properties` / `required` / `enum` /
//! `items` / `minimum` / `maximum` / `minLength` / `maxLength`。
//!
//! `widget` / `title` / `enumLabels` / `default` / `itemTitleField` 这类给 UI 用的
//! 字段在运行时校验中一律忽略。
//!
//! 不追求完整实现 RFC，也不引入 `jsonschema` crate——那会带来 30+ 传递依赖，
//! 而我们需要支持的语法只有 9 个关键字。

use crate::{PluginError, Result};
use serde_json::Value;

/// 一条校验失败。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    /// 字段路径，如 `targets[0].title`；顶层参数为空时显示为 `参数`。
    pub field: String,
    pub reason: String,
}

impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.field, self.reason)
    }
}

/// 校验全部字段，返回所有违规项（不短路）。
pub fn check(schema: &Value, value: &Value) -> Vec<Violation> {
    let mut out = Vec::new();
    walk(schema, value, "", &mut out);
    out
}

/// 校验并只取第一条违规转成 [`PluginError::InvalidParams`]。
pub fn check_one(schema: &Value, value: &Value) -> Result<()> {
    match check(schema, value).into_iter().next() {
        Some(v) => Err(PluginError::invalid(v.field, v.reason)),
        None => Ok(()),
    }
}

/// 便捷入口：schema 是插件 manifest 里的 JSON 字符串。
pub fn check_str(schema_json: &str, value: &Value) -> Result<()> {
    let schema: Value = serde_json::from_str(schema_json)
        .map_err(|e| PluginError::internal(format!("schema 不是合法 JSON: {e}")))?;
    check_one(&schema, value)
}

fn walk(schema: &Value, value: &Value, path: &str, out: &mut Vec<Violation>) {
    let Some(obj) = schema.as_object() else {
        return;
    };

    if let Some(ty) = obj.get("type").and_then(Value::as_str) {
        if !type_matches(ty, value) {
            out.push(Violation {
                field: label(path),
                reason: format!("应为 {ty}，实际为 {}", kind_of(value)),
            });
            // 类型都不对，继续检查下钻没有意义
            return;
        }
    }

    if let Some(options) = obj.get("enum").and_then(Value::as_array) {
        if !options.iter().any(|o| o == value) {
            let list: Vec<String> = options
                .iter()
                .map(|o| match o.as_str() {
                    Some(s) => s.to_string(),
                    None => o.to_string(),
                })
                .collect();
            out.push(Violation {
                field: label(path),
                reason: format!("取值必须是 {} 之一", list.join(" / ")),
            });
        }
    }

    if let Some(n) = value.as_f64() {
        if let Some(min) = obj.get("minimum").and_then(Value::as_f64) {
            if n < min {
                out.push(Violation {
                    field: label(path),
                    reason: format!("不得小于 {min}"),
                });
            }
        }
        if let Some(max) = obj.get("maximum").and_then(Value::as_f64) {
            if n > max {
                out.push(Violation {
                    field: label(path),
                    reason: format!("不得大于 {max}"),
                });
            }
        }
    }

    if let Some(s) = value.as_str() {
        let len = s.chars().count() as f64;
        if let Some(min) = obj.get("minLength").and_then(Value::as_f64) {
            // 注意：空字符串也必须走校验。`minLength: 1` 的语义就是"不能为空"，
            // 若在这里短路跳过，必填文本字段会漏掉空串这种最常见的无效输入。
            if len < min {
                out.push(Violation {
                    field: label(path),
                    reason: format!("长度不得少于 {}", min as u64),
                });
            }
        }
        if let Some(max) = obj.get("maxLength").and_then(Value::as_f64) {
            if len > max {
                out.push(Violation {
                    field: label(path),
                    reason: format!("长度不得超过 {}", max as u64),
                });
            }
        }
    }

    if let Some(map) = value.as_object() {
        if let Some(required) = obj.get("required").and_then(Value::as_array) {
            for key in required.iter().filter_map(Value::as_str) {
                let present = map.get(key).is_some_and(|v| !v.is_null());
                if !present {
                    out.push(Violation {
                        field: join(path, key),
                        reason: "必填".into(),
                    });
                }
            }
        }
        if let Some(props) = obj.get("properties").and_then(Value::as_object) {
            for (key, sub) in props {
                if let Some(v) = map.get(key) {
                    if v.is_null() {
                        continue;
                    }
                    walk(sub, v, &join(path, key), out);
                }
            }
        }
    }

    if let Some(arr) = value.as_array() {
        if let Some(item_schema) = obj.get("items") {
            for (i, v) in arr.iter().enumerate() {
                walk(item_schema, v, &format!("{path}[{i}]"), out);
            }
        }
    }
}

fn type_matches(ty: &str, v: &Value) -> bool {
    match ty {
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "number" => v.is_number(),
        "integer" => match v {
            Value::Number(n) => n.is_i64() || n.is_u64() || n.as_f64().is_some_and(|f| f.fract() == 0.0),
            _ => false,
        },
        "boolean" => v.is_boolean(),
        "null" => v.is_null(),
        _ => true,
    }
}

fn kind_of(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn join(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_string()
    } else {
        format!("{path}.{key}")
    }
}

fn label(path: &str) -> String {
    if path.is_empty() {
        "参数".to_string()
    } else {
        path.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn schema() -> Value {
        json!({
            "type": "object",
            "properties": {
                "targets": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "required": ["title"],
                        "properties": {
                            "title": { "type": "string", "minLength": 1, "widget": "window-picker" },
                            "action": { "type": "string", "enum": ["close", "minimize"] },
                            "enabled": { "type": "boolean", "default": true }
                        }
                    }
                },
                "concurrency": { "type": "integer", "minimum": 1, "maximum": 8 }
            }
        })
    }

    #[test]
    fn accepts_valid_payload() {
        let v = json!({
            "targets": [{ "title": "记事本", "action": "close", "enabled": true }],
            "concurrency": 2
        });
        assert!(check(&schema(), &v).is_empty());
    }

    #[test]
    fn reports_missing_required_with_path() {
        let v = json!({ "targets": [{ "action": "close" }] });
        let errs = check(&schema(), &v);
        assert_eq!(errs.len(), 1);
        assert_eq!(errs[0].field, "targets[0].title");
        assert_eq!(errs[0].reason, "必填");
    }

    #[test]
    fn reports_bad_enum() {
        let v = json!({ "targets": [{ "title": "x", "action": "explode" }] });
        let errs = check(&schema(), &v);
        assert_eq!(errs.len(), 1);
        assert!(errs[0].reason.contains("close / minimize"));
    }

    #[test]
    fn reports_range() {
        let v = json!({ "targets": [], "concurrency": 99 });
        let errs = check(&schema(), &v);
        assert_eq!(errs.len(), 1);
        assert!(errs[0].reason.contains("不得大于"));
    }

    #[test]
    fn reports_type_mismatch_and_stops_descent() {
        let v = json!({ "targets": "not-an-array" });
        let errs = check(&schema(), &v);
        assert_eq!(errs.len(), 1);
        assert!(errs[0].reason.contains("应为 array"));
    }

    #[test]
    fn empty_string_fails_min_length() {
        let v = json!({ "targets": [{ "title": "" }] });
        let errs = check(&schema(), &v);
        assert_eq!(errs.len(), 1);
        assert_eq!(errs[0].field, "targets[0].title");
    }

    #[test]
    fn check_str_surfaces_first_violation_as_invalid_params() {
        let e = check_str(&schema().to_string(), &json!({ "targets": [{}] })).unwrap_err();
        assert_eq!(e.exit_code(), 2);
    }
}
