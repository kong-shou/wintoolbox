//! 独立宿主：不编工具箱，只编插件，也能验证接收链路。
//!
//! ```text
//! cargo run -p speech-lan --example serve -- [端口] [运行秒数]
//! ```
//!
//! 日志直接打到控制台；转写文件写到 `%TEMP%\speech-lan-serve\transcripts\`。

use plugin_api::{
    ConfigAccess, EventSink, LogLevel, PluginCtx, PluginEvent, PluginState, Result,
};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct MemConfig(Mutex<Value>);

impl ConfigAccess for MemConfig {
    fn get(&self) -> Value {
        self.0.lock().unwrap().clone()
    }

    fn set(&self, value: Value) -> Result<()> {
        *self.0.lock().unwrap() = value;
        Ok(())
    }
}

struct Console;

impl EventSink for Console {
    fn emit(&self, event: PluginEvent) {
        match event {
            PluginEvent::Log { level, message } => {
                let tag = match level {
                    LogLevel::Debug => "DBG",
                    LogLevel::Info => "INF",
                    LogLevel::Warn => "WRN",
                    LogLevel::Error => "ERR",
                };
                println!("[{tag}] {message}");
            }
            PluginEvent::StateChanged { state } => println!("[STA] {state:?}"),
            PluginEvent::Progress { percent, message } => {
                println!("[PRG] {percent:>5.1}% {message}")
            }
        }
    }
}

fn main() {
    let mut argv = std::env::args().skip(1);
    let port: u16 = argv
        .next()
        .and_then(|s| s.parse().ok())
        .unwrap_or(47820);
    let seconds: u64 = argv.next().and_then(|s| s.parse().ok()).unwrap_or(600);

    let data_dir = std::env::temp_dir().join("speech-lan-serve");
    let config = Arc::new(MemConfig(Mutex::new(json!({
        "port": port,
        "discovery": true,
        "discoveryPort": 47821,
        "deviceName": "测试机",
        "saveTranscript": true,
        "showPartial": true,
    }))));

    let ctx = || PluginCtx {
        data_dir: data_dir.clone(),
        config: config.clone(),
        sink: Arc::new(Console),
    };

    let p = speech_lan::plugin();
    p.init(ctx()).expect("init 失败");
    p.start(ctx()).expect("start 失败");
    println!(
        "started on TCP {port}; data dir {}; Ctrl-C 或等 {seconds}s 后停止",
        data_dir.display()
    );

    for _ in 0..seconds {
        if p.state() != PluginState::Running {
            break;
        }
        std::thread::sleep(Duration::from_secs(1));
    }

    if let Ok(status) = p.action("status", json!({})) {
        println!("status = {status}");
    }
    if let Ok(recent) = p.action("recent", json!({ "limit": 5 })) {
        println!("recent = {recent}");
    }
    p.stop().expect("stop 失败");
    println!("stopped");
}
