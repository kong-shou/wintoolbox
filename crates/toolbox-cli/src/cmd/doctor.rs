//! `toolbox doctor`：检查系统与外部依赖。
//!
//! 必需项失败 → 退出码 4（环境缺失）。可选项失败只记警告，不影响退出码。

use crate::output;
use serde_json::json;

pub fn run(pretty: bool) -> i32 {
    let checks = toolbox_core::env::doctor();

    let failed_required: Vec<&str> = checks
        .iter()
        .filter(|c| c.required && !c.ok)
        .map(|c| c.name)
        .collect();

    let optional_missing: Vec<&str> = checks
        .iter()
        .filter(|c| !c.required && !c.ok)
        .map(|c| c.name)
        .collect();

    let healthy = failed_required.is_empty();

    output::ok(
        &json!({
            "healthy": healthy,
            "failedRequired": failed_required,
            "optionalMissing": optional_missing,
            "checks": checks,
        }),
        pretty,
    );

    if healthy {
        0
    } else {
        4
    }
}
