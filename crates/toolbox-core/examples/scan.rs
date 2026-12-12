//! 用真实插件与真实配置跑一次 `scan`，把结果 JSON 打出来。
//!
//! 排查"扫描结果不对"用（例如重复压缩、文件被漏掉）：界面上的结果要滚动才能看到，
//! 而在终端里一条命令就能看全。
//!
//! 用法：
//!     cargo run -p toolbox-core --example scan -- video-compressor
//!     cargo run -p toolbox-core --example scan -- window-closer
//!
//! 注意：只调用 `scan`（只读动作），不会压缩、不会关窗口。

fn main() {
    let id = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "video-compressor".to_string());

    let host = match toolbox_core::host::PluginHost::with_default_store() {
        Ok(h) => h,
        Err(e) => {
            println!("初始化失败: {e}");
            return;
        }
    };

    // 用已保存的配置当参数：与界面点「扫描文件」时传的值同源
    let args = match host.config(&id) {
        Ok(v) if !v.is_null() => v,
        Ok(_) => {
            println!("插件 `{id}` 还没有保存过配置，先到界面里配一次");
            return;
        }
        Err(e) => {
            println!("读取配置失败: {e}");
            return;
        }
    };

    match host.run_action(&id, "scan", args) {
        Ok(out) => println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default()),
        Err(e) => println!("扫描失败: {e}"),
    }
}
