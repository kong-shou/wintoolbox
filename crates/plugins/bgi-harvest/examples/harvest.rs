//! 在终端里跑一次 BGI 每日收获统计（只读），用于和旧 Python 脚本对账。
//!
//! ```text
//! cargo run -p bgi-harvest --example harvest -- 20261024
//! cargo run -p bgi-harvest --example harvest -- 20261024 "D:\Program Files\BetterGI\log"
//! ```
//!
//! 只调用 `scan`（预览）：不写报告、不推进状态，可以反复跑。

use bgi_harvest::plugin;
use plugin_api::{ConfigAccess, EventSink, PluginCtx, PluginEvent};
use serde_json::{json, Value};
use std::sync::Arc;

struct NoConfig;
impl ConfigAccess for NoConfig {
    fn get(&self) -> Value {
        Value::Null
    }
    fn set(&self, _value: Value) -> plugin_api::Result<()> {
        Ok(())
    }
}

struct NoSink;
impl EventSink for NoSink {
    fn emit(&self, _event: PluginEvent) {}
}

fn main() {
    let mut args = std::env::args().skip(1);
    let date = args.next().unwrap_or_default();
    let log_dir = args
        .next()
        .unwrap_or_else(|| r"D:\Program Files\BetterGI\log".to_string());

    let p = plugin();
    // 预览只需要数据目录来读历史累计；用临时目录即可，不会写任何东西
    let data_dir = std::env::temp_dir().join("bgi-harvest-example");
    let ctx = PluginCtx {
        data_dir,
        config: Arc::new(NoConfig),
        sink: Arc::new(NoSink),
    };
    if let Err(e) = p.init(ctx) {
        println!("初始化失败: {e}");
        return;
    }

    let args = json!({
        "logDir": log_dir,
        "date": date,
        "rebuild": false,
        "writeReport": false,
    });

    match p.action("scan", args) {
        Ok(out) => println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default()),
        Err(e) => println!("统计失败: {e}"),
    }
}
