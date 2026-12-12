//! 临时自测入口：不经过工具箱，直接起一次接收端。
//!
//! 默认跑 600 秒；`LISTEN_SECS=70` 可以缩短。每秒打一行 status 采样，
//! 方便离线核对缓冲深度区间和欠载次数（插件自己的日志是每 10 秒一行）。
use plugin_api::{ConfigAccess, EventSink, PluginCtx, PluginEvent, Result};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Cfg;
impl ConfigAccess for Cfg {
    fn get(&self) -> Value {
        let port: u16 = std::env::var("LISTEN_PORT")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(47810);
        json!({ "port": port, "buffer_ms": 150, "device_name": "电脑(WinToolbox)" })
    }
    fn set(&self, _v: Value) -> Result<()> {
        Ok(())
    }
}

struct Sink;
impl EventSink for Sink {
    fn emit(&self, e: PluginEvent) {
        match e {
            PluginEvent::Log { level, message } => println!("[{level:?}] {message}"),
            other => println!("{other:?}"),
        }
    }
}

fn main() {
    let p = audio_lan::plugin();
    let ctx = PluginCtx {
        data_dir: std::env::temp_dir(),
        config: Arc::new(Cfg),
        sink: Arc::new(Sink),
    };
    p.start(ctx).expect("start");
    let secs: u64 = std::env::var("LISTEN_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(600);
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(secs) {
        std::thread::sleep(Duration::from_secs(1));
        let st = p.action("status", json!({})).unwrap_or(Value::Null);
        println!(
            "[sample] t={}s depth={}ms min={}ms max={}ms underruns={} dev={}s playing={}",
            t0.elapsed().as_secs(),
            st["depth_ms"],
            st["depth_min_ms"],
            st["depth_max_ms"],
            st["underruns"],
            st["device_seconds"],
            st["playing"],
        );
    }
    p.stop().ok();
}
