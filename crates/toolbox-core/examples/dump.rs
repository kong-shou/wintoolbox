//! 打印插件宿主返回的真实 JSON，用来核对前端拿到的数据形状。
//!
//! 用法：cargo run -p toolbox-core --example dump

fn main() {
    let host = match toolbox_core::host::PluginHost::with_default_store() {
        Ok(h) => h,
        Err(e) => {
            println!("初始化失败: {e}");
            return;
        }
    };

    println!("=== plugins_list() ===");
    match serde_json::to_string_pretty(&host.list()) {
        Ok(s) => println!("{s}"),
        Err(e) => println!("序列化失败: {e}"),
    }

    println!("\n=== plugin_detail(\"window-closer\") ===");
    match host.detail("window-closer") {
        Ok(d) => match serde_json::to_string_pretty(&d) {
            Ok(s) => println!("{s}"),
            Err(e) => println!("序列化失败: {e}"),
        },
        Err(e) => println!("读取失败: {e}"),
    }
}
