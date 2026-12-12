//! 输出契约。
//!
//! # 三条规则
//!
//! 1. **stdout 只放结果 JSON，stderr 只放日志与进度。** `toolbox ... | jq .data` 必须永远可用。
//! 2. **默认就是 JSON，不设 `--json` 开关。** 两种格式意味着两套代码路径，最终一定出现
//!    "人读模式对、机器模式错"的不一致 bug。`--pretty` 只是缩进渲染。
//! 3. **退出码语义化**，见 [`crate::output::fail`] 与 `PluginError::exit_code`。

use plugin_api::PluginError;
use serde::Serialize;
use std::io::Write;
use windows_sys::Win32::System::Console::{
    GetConsoleMode, GetStdHandle, SetConsoleOutputCP, STD_OUTPUT_HANDLE,
};

/// 控制台状态。`is_tty == false` 说明 stdout 被重定向到管道或文件。
pub struct Console {
    /// M1 起用于决定是否刷 `\r` 进度条；重定向时只输出结构化事件。
    #[allow(dead_code)]
    pub is_tty: bool,
}

/// 探测 stdout 并修正控制台编码。
///
/// Windows 控制台默认 GBK，Rust 写的是 UTF-8 字节 → 中文乱码。
/// 只在直连控制台时把代码页切到 65001；重定向/管道时**不做**任何处理，
/// 让 UTF-8 字节原样出去。
pub fn init() -> Console {
    let handle = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
    let mut mode: u32 = 0;
    let is_tty = unsafe { GetConsoleMode(handle, &mut mode) } != 0;

    if is_tty {
        unsafe {
            SetConsoleOutputCP(65001);
        }
    }

    Console { is_tty }
}

/// 成功结果。
pub fn ok<T: Serialize>(data: &T, pretty: bool) {
    write_json(&serde_json::json!({ "ok": true, "data": data }), pretty);
}

/// 失败结果，返回应使用的退出码。
pub fn fail(err: &PluginError, pretty: bool) -> i32 {
    write_json(
        &serde_json::json!({ "ok": false, "error": err.to_payload() }),
        pretty,
    );
    err.exit_code()
}

/// 给 stderr 打一行结构化事件（进度、警告）。stdout 不受污染。
#[allow(dead_code)] // M1 插件运行时会用到
pub fn note(message: &str) {
    eprintln!("{message}");
}

fn write_json(value: &serde_json::Value, pretty: bool) {
    let stdout = std::io::stdout();
    let mut lock = stdout.lock();
    let result = if pretty {
        serde_json::to_writer_pretty(&mut lock, value)
    } else {
        serde_json::to_writer(&mut lock, value)
    };
    if result.is_ok() {
        let _ = lock.write_all(b"\n");
    }
    let _ = lock.flush();
}
