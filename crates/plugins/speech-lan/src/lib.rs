//! 局域网转写 插件：接收安卓端「局域网转写」在手机上离线识别出来的文字。
//!
//! 手机侧负责采集（系统音频 / 麦克风）+ 离线识别（Vosk 中文小模型），
//! 本插件只做接收、落盘、报日志，协议见同目录 `PROTOCOL.md`。
//!
//! 传输：TCP 47820，一行一个 JSON；发现：UDP 47821，纯文本一问一答。
//! 线程模型：1 个 accept 线程 + 每条连接 1 个读线程 + 1 个发现线程，
//! `stop()` 先关 socket 再 join，避免阻塞在 `accept` / `read_line` 上。

use plugin_api::{
    Action, Category, Concurrency, EventSink, LogLevel, Manifest, Plugin, PluginCtx, PluginError,
    PluginEvent, PluginState, Preview, Result,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const PROTOCOL_VERSION: u32 = 1;
const DEFAULT_PORT: u16 = 47820;
const DEFAULT_DISCOVERY_PORT: u16 = 47821;

/// 发现请求（UDP 广播）：`SPEECHLAN?`
const DISCOVERY_PROBE: &str = "SPEECHLAN?";
/// 发现应答：`SPEECHLAN!<端口>\t<电脑名>`
const DISCOVERY_REPLY: &str = "SPEECHLAN!";

static MANIFEST: Manifest = Manifest {
    id: "speech-lan",
    name: "局域网转写",
    version: env!("CARGO_PKG_VERSION"),
    category: Category::Media,
    icon: "speech-lan.svg",
    concurrency: Concurrency::Exclusive,
    autostart: false,
    daemon: true,
    actions: &[
        Action {
            name: "status",
            label: "连接状态",
            danger: false,
            requires_host: false,
        },
        Action {
            name: "recent",
            label: "最近转写",
            danger: false,
            requires_host: false,
        },
        Action {
            name: "files",
            label: "转写文件",
            danger: false,
            requires_host: false,
        },
    ],
    config_schema: include_str!("../schema.json"),
};

// ─────────────────────────── 配置 ───────────────────────────

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Config {
    port: u16,
    discovery: bool,
    discovery_port: u16,
    device_name: String,
    save_transcript: bool,
    show_partial: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            discovery: true,
            discovery_port: DEFAULT_DISCOVERY_PORT,
            device_name: "电脑(WinToolbox)".into(),
            save_transcript: true,
            show_partial: false,
        }
    }
}

// ─────────────────────────── 运行时状态 ───────────────────────────

#[derive(Clone)]
struct Peer {
    device: String,
    addr: String,
    source: String,
    lang: String,
    app: String,
    since: Instant,
}

struct Shared {
    cfg: Config,
    data_dir: PathBuf,
    sink: Option<Arc<dyn EventSink>>,
    running: bool,
    started_at: Option<Instant>,
    error: Option<String>,
    peer: Option<Peer>,
    segments: u64,
    partials: u64,
    chars: u64,
    last_text: Option<String>,
    last_at: Option<String>,
    today_file: Option<PathBuf>,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            cfg: Config::default(),
            data_dir: PathBuf::new(),
            sink: None,
            running: false,
            started_at: None,
            error: None,
            peer: None,
            segments: 0,
            partials: 0,
            chars: 0,
            last_text: None,
            last_at: None,
            today_file: None,
        }
    }
}

static STATE: OnceLock<Mutex<Shared>> = OnceLock::new();
static STOP: AtomicBool = AtomicBool::new(false);
static THREADS: OnceLock<Mutex<Vec<JoinHandle<()>>>> = OnceLock::new();
static CONNS: OnceLock<Mutex<Vec<TcpStream>>> = OnceLock::new();

fn state() -> MutexGuard<'static, Shared> {
    STATE
        .get_or_init(|| Mutex::new(Shared::default()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn threads() -> &'static Mutex<Vec<JoinHandle<()>>> {
    THREADS.get_or_init(|| Mutex::new(Vec::new()))
}

fn conns() -> &'static Mutex<Vec<TcpStream>> {
    CONNS.get_or_init(|| Mutex::new(Vec::new()))
}

fn sink() -> Option<Arc<dyn EventSink>> {
    let st = state();
    st.sink.clone()
}

fn emit_log(level: LogLevel, message: impl Into<String>) {
    if let Some(s) = sink() {
        s.emit(PluginEvent::Log {
            level,
            message: message.into(),
        });
    }
}

// ─────────────────────────── 协议 ───────────────────────────

#[derive(Debug, Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
enum Msg {
    Hello {
        #[serde(default)]
        v: u32,
        #[serde(default)]
        app: String,
        #[serde(default)]
        dev: String,
        #[serde(default)]
        src: String,
        #[serde(default)]
        lang: String,
        #[serde(default)]
        rate: u32,
    },
    Seg {
        #[serde(default)]
        i: u64,
        #[serde(default)]
        text: String,
        #[serde(default)]
        partial: bool,
        #[serde(default)]
        src: String,
    },
    Ping {
        #[serde(default)]
        ts: Option<i64>,
    },
    Bye,
    #[serde(other)]
    Unknown,
}

enum Flow {
    Continue,
    Close,
}

// ─────────────────────────── 插件 ───────────────────────────

struct SpeechLan;

pub fn plugin() -> Box<dyn Plugin> {
    Box::new(SpeechLan)
}

// DLL 导出入口（tb_abi_version / tb_create / tb_manifest / tb_sbom），
// 缺了它 host 会报「DLL 缺少导出 tb_abi_version」。
plugin_api::export_plugin!(plugin);

impl Plugin for SpeechLan {
    fn manifest(&self) -> &Manifest {
        &MANIFEST
    }

    fn state(&self) -> PluginState {
        let st = state();
        if st.running {
            PluginState::Running
        } else if let Some(e) = st.error.clone() {
            PluginState::Error(e)
        } else {
            PluginState::Stopped
        }
    }

    fn start(&self, ctx: PluginCtx) -> Result<()> {
        if state().running {
            return Err(PluginError::Conflict {
                message: "局域网转写已经在运行了".into(),
            });
        }

        let cfg: Config = match ctx.config.get() {
            Value::Null => Config::default(),
            v => serde_json::from_value(v).unwrap_or_default(),
        };
        if cfg.port < 1024 {
            return Err(PluginError::invalid("port", "端口必须 ≥ 1024".to_string()));
        }
        if cfg.discovery && cfg.discovery_port < 1024 {
            return Err(PluginError::invalid(
                "discoveryPort",
                "发现端口必须 ≥ 1024".to_string(),
            ));
        }
        if cfg.discovery && cfg.port == cfg.discovery_port {
            return Err(PluginError::invalid(
                "discoveryPort",
                "发现端口不能和监听端口相同".to_string(),
            ));
        }

        let listener = TcpListener::bind(("0.0.0.0", cfg.port)).map_err(|e| {
            PluginError::business(
                "bind",
                format!("TCP {} 绑定失败：{e}（端口被占用？）", cfg.port),
            )
        })?;
        let _ = listener.set_nonblocking(true);

        let lan_ip = local_ipv4();
        let port = cfg.port;
        let discovery_port = cfg.discovery_port;
        let discovery = cfg.discovery;
        let device_name = clean_str(&cfg.device_name, "电脑(WinToolbox)");
        let data_dir = ctx.data_dir.clone();

        {
            let mut st = state();
            st.cfg = cfg;
            st.data_dir = data_dir;
            st.sink = Some(ctx.sink.clone());
            st.running = true;
            st.started_at = Some(Instant::now());
            st.error = None;
            st.peer = None;
            st.segments = 0;
            st.partials = 0;
            st.chars = 0;
            st.last_text = None;
            st.last_at = None;
            st.today_file = None;
        }
        STOP.store(false, Ordering::SeqCst);

        let sink = ctx.sink.clone();
        let listen_desc = match lan_ip {
            Some(ip) => format!("监听 TCP {port}（局域网 {ip}:{port}）"),
            None => format!("监听 TCP {port}（没拿到局域网 IP，手机请手动填电脑地址）"),
        };
        emit_log(LogLevel::Info, listen_desc);

        let accept_sink = sink.clone();
        let handle = thread::Builder::new()
            .name("speech-lan-accept".into())
            .spawn(move || accept_loop(listener, accept_sink))
            .map_err(|e| PluginError::internal(format!("accept 线程启动失败：{e}")))?;
        threads().lock().unwrap().push(handle);

        if discovery {
            let name = device_name.clone();
            let disc_sink = sink.clone();
            let h = thread::Builder::new()
                .name("speech-lan-discovery".into())
                .spawn(move || discovery_loop(discovery_port, port, name, disc_sink));
            match h {
                Ok(h) => threads().lock().unwrap().push(h),
                Err(e) => emit_log(
                    LogLevel::Warn,
                    format!("发现线程启动失败：{e}（只能手动填 IP）"),
                ),
            }
        }

        Ok(())
    }

    fn stop(&self) -> Result<()> {
        if !state().running {
            return Ok(());
        }
        STOP.store(true, Ordering::SeqCst);

        // 先断连接：读线程卡在 read_line 上，shutdown 会让它立刻返回
        for s in conns().lock().unwrap().iter() {
            let _ = s.shutdown(Shutdown::Both);
        }
        thread::sleep(Duration::from_millis(120));

        let handles: Vec<JoinHandle<()>> = std::mem::take(&mut *threads().lock().unwrap());
        for h in handles {
            let _ = h.join();
        }
        conns().lock().unwrap().clear();
        emit_log(LogLevel::Info, "已停止接收");

        {
            let mut st = state();
            st.running = false;
            st.peer = None;
            st.sink = None;
        }
        Ok(())
    }

    fn action(&self, name: &str, args: Value) -> Result<Value> {
        match name {
            "status" => Ok(status_json()),
            "recent" => recent(&args),
            "files" => files_json(),
            other => Err(PluginError::invalid(
                "action",
                format!("未知动作 `{other}`"),
            )),
        }
    }

    fn preview(&self, _name: &str, _args: Value) -> Result<Preview> {
        Ok(Preview {
            summary: "该插件只读转写结果，不改动任何文件".into(),
            items: Vec::new(),
            total_bytes: 0,
        })
    }
}

// ─────────────────────────── 接收线程 ───────────────────────────

fn accept_loop(listener: TcpListener, sink: Arc<dyn EventSink>) {
    let mut last_err = String::new();
    while !STOP.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, addr)) => {
                // Windows 上从非阻塞 listener accept 出来的 socket 会继承非阻塞标志，
                // 客户端慢一点 read_line 就会立刻 EWOULDBLOCK；这里显式改回阻塞。
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_nodelay(true);
                if let Ok(c) = stream.try_clone() {
                    conns().lock().unwrap().push(c);
                }
                sink.emit(PluginEvent::Log {
                    level: LogLevel::Info,
                    message: format!("手机连上了：{addr}"),
                });
                let conn_sink = sink.clone();
                match thread::Builder::new()
                    .name("speech-lan-conn".into())
                    .spawn(move || conn_loop(stream, conn_sink))
                {
                    Ok(h) => threads().lock().unwrap().push(h),
                    Err(e) => sink.emit(PluginEvent::Log {
                        level: LogLevel::Warn,
                        message: format!("连接线程启动失败：{e}"),
                    }),
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(80));
            }
            Err(e) => {
                let msg = format!("accept 失败：{e}");
                if msg != last_err {
                    sink.emit(PluginEvent::Log {
                        level: LogLevel::Warn,
                        message: msg.clone(),
                    });
                    last_err = msg;
                }
                thread::sleep(Duration::from_millis(300));
            }
        }
    }
}

fn conn_loop(stream: TcpStream, sink: Arc<dyn EventSink>) {
    let addr = stream
        .peer_addr()
        .map(|a| a.to_string())
        .unwrap_or_else(|_| "未知地址".to_string());
    let reader_stream = match stream.try_clone() {
        Ok(s) => s,
        Err(e) => {
            sink.emit(PluginEvent::Log {
                level: LogLevel::Warn,
                message: format!("复制 socket 失败：{e}"),
            });
            return;
        }
    };
    let mut reader = BufReader::new(reader_stream);
    let mut writer = stream;
    let mut line = String::new();

    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => {
                sink.emit(PluginEvent::Log {
                    level: LogLevel::Info,
                    message: format!("手机断开了：{addr}"),
                });
                break;
            }
            Ok(_) => {
                // 有的客户端会在第一行带上 UTF-8 BOM
                let text = line.trim().trim_start_matches('\u{feff}').trim();
                if text.is_empty() {
                    continue;
                }
                if let Flow::Close = handle_line(text, &addr, &mut writer, &sink) {
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(e) => {
                if !STOP.load(Ordering::SeqCst) {
                    sink.emit(PluginEvent::Log {
                        level: LogLevel::Warn,
                        message: format!("读取 {addr} 失败：{e}"),
                    });
                }
                break;
            }
        }
    }

    let mut st = state();
    if st.peer.as_ref().map(|p| p.addr == addr).unwrap_or(false) {
        st.peer = None;
    }
}

fn handle_line(line: &str, addr: &str, writer: &mut TcpStream, sink: &Arc<dyn EventSink>) -> Flow {
    let msg: Msg = match serde_json::from_str(line) {
        Ok(m) => m,
        Err(e) => {
            sink.emit(PluginEvent::Log {
                level: LogLevel::Warn,
                message: format!("手机发来无法解析的消息（{e}）：{}", truncate(line, 120)),
            });
            return Flow::Continue;
        }
    };

    match msg {
        Msg::Hello {
            v,
            app,
            dev,
            src,
            lang,
            rate,
        } => {
            if v != 0 && v != PROTOCOL_VERSION {
                sink.emit(PluginEvent::Log {
                    level: LogLevel::Warn,
                    message: format!("协议版本不一致：手机 v{v}，电脑 v{PROTOCOL_VERSION}"),
                });
            }
            let device = clean_str(&dev, "安卓设备");
            let source = if src == "system" { "系统音频" } else { "麦克风" };
            let lang = clean_str(&lang, "zh");
            {
                let mut st = state();
                st.peer = Some(Peer {
                    device: device.clone(),
                    addr: addr.to_string(),
                    source: source.to_string(),
                    lang: lang.clone(),
                    app: clean_str(&app, "speech-lan-android"),
                    since: Instant::now(),
                });
            }
            sink.emit(PluginEvent::Log {
                level: LogLevel::Info,
                message: format!(
                    "握手：{device} @ {addr}，源={source}，语言={lang}，采样率={rate}"
                ),
            });
            let (server_name, port) = {
                let st = state();
                (st.cfg.device_name.clone(), st.cfg.port)
            };
            let hello_ack = json!({
                "t": "hello_ack",
                "v": PROTOCOL_VERSION,
                "name": server_name,
                "port": port,
            });
            let _ = writer.write_all(hello_ack.to_string().as_bytes());
            let _ = writer.write_all(b"\n");
            let _ = writer.flush();
            Flow::Continue
        }

        Msg::Seg {
            i,
            text,
            partial,
            src,
        } => {
            let text = normalize_text(&text);
            if text.is_empty() {
                return Flow::Continue;
            }
            if partial {
                state().partials += 1;
                if state().cfg.show_partial {
                    sink.emit(PluginEvent::Log {
                        level: LogLevel::Debug,
                        message: format!("…{text}"),
                    });
                }
                return Flow::Continue;
            }

            match record_final(&text, &src) {
                Ok(()) => {
                    sink.emit(PluginEvent::Log {
                        level: LogLevel::Info,
                        message: text.clone(),
                    });
                    let ack = json!({ "t": "ack", "i": i }).to_string();
                    let _ = writer.write_all(ack.as_bytes());
                    let _ = writer.write_all(b"\n");
                    let _ = writer.flush();
                }
                Err(e) => {
                    sink.emit(PluginEvent::Log {
                        level: LogLevel::Error,
                        message: format!("落盘失败：{e}"),
                    });
                }
            }
            Flow::Continue
        }

        Msg::Ping { ts } => {
            let now = now_ms();
            let pong = match ts {
                Some(t) => json!({ "t": "pong", "ts": now, "echo": t }),
                None => json!({ "t": "pong", "ts": now }),
            };
            let _ = writer.write_all(pong.to_string().as_bytes());
            let _ = writer.write_all(b"\n");
            let _ = writer.flush();
            Flow::Continue
        }

        Msg::Bye => {
            sink.emit(PluginEvent::Log {
                level: LogLevel::Info,
                message: format!("手机主动结束（{addr}）"),
            });
            Flow::Close
        }

        Msg::Unknown => {
            sink.emit(PluginEvent::Log {
                level: LogLevel::Debug,
                message: format!("忽略未知消息：{}", truncate(line, 120)),
            });
            Flow::Continue
        }
    }
}

// ─────────────────────────── 发现 ───────────────────────────

fn discovery_loop(discovery_port: u16, tcp_port: u16, device_name: String, sink: Arc<dyn EventSink>) {
    let sock = match UdpSocket::bind(("0.0.0.0", discovery_port)) {
        Ok(s) => s,
        Err(e) => {
            sink.emit(PluginEvent::Log {
                level: LogLevel::Warn,
                message: format!(
                    "UDP {discovery_port} 绑定失败：{e}（手机只能手动填 IP；重启插件可再试）"
                ),
            });
            return;
        }
    };
    let _ = sock.set_broadcast(true);
    let _ = sock.set_read_timeout(Some(Duration::from_millis(300)));
    sink.emit(PluginEvent::Log {
        level: LogLevel::Info,
        message: format!("发现服务在 UDP {discovery_port}（手机点「查找电脑」即可）"),
    });

    let mut buf = [0u8; 512];
    while !STOP.load(Ordering::SeqCst) {
        match sock.recv_from(&mut buf) {
            Ok((n, from)) => {
                let probe = String::from_utf8_lossy(&buf[..n]);
                if probe.trim() != DISCOVERY_PROBE {
                    continue;
                }
                let reply = format!("{DISCOVERY_REPLY}{tcp_port}\t{device_name}");
                if let Err(e) = sock.send_to(reply.as_bytes(), from) {
                    sink.emit(PluginEvent::Log {
                        level: LogLevel::Debug,
                        message: format!("发现应答发送失败（{from}）：{e}"),
                    });
                }
            }
            Err(e) => {
                let kind = e.kind();
                if kind != std::io::ErrorKind::WouldBlock && kind != std::io::ErrorKind::TimedOut {
                    sink.emit(PluginEvent::Log {
                        level: LogLevel::Debug,
                        message: format!("发现服务读取失败：{e}"),
                    });
                    thread::sleep(Duration::from_millis(300));
                }
            }
        }
    }
}

/// 本机主用 IPv4（不依赖外网：连一个不可达地址只为让系统选出出口网卡）。
fn local_ipv4() -> Option<String> {
    let sock = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    if sock.connect(("8.8.8.8", 80)).is_err() {
        return None;
    }
    let ip = sock.local_addr().ok()?.ip();
    if ip.is_loopback() {
        None
    } else {
        Some(ip.to_string())
    }
}

// ─────────────────────────── 落盘 ───────────────────────────

fn record_final(text: &str, src: &str) -> std::result::Result<(), String> {
    let (save, data_dir) = {
        let st = state();
        (st.cfg.save_transcript, st.data_dir.clone())
    };
    let now = LocalTime::now();
    let stamp = now.hms();

    let mut saved_path = None;
    if save && !data_dir.as_os_str().is_empty() {
        let dir = data_dir.join("transcripts");
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = dir.join(now.file_name());
        let line = format!("[{stamp}] {text}");
        append_line(&path, &line).map_err(|e| format!("{}: {e}", path.display()))?;
        saved_path = Some(path);
    }

    let mut st = state();
    st.segments += 1;
    st.chars += text.chars().count() as u64;
    st.last_text = Some(text.to_string());
    st.last_at = Some(stamp);
    if let Some(p) = saved_path {
        st.today_file = Some(p);
    }
    if src == "system" || src == "mic" {
        let label = if src == "system" { "系统音频" } else { "麦克风" };
        if let Some(peer) = st.peer.as_mut() {
            peer.source = label.to_string();
        }
    }
    Ok(())
}

fn append_line(path: &Path, line: &str) -> std::io::Result<()> {
    let mut f = OpenOptions::new().create(true).append(true).open(path)?;
    f.write_all(line.as_bytes())?;
    f.write_all(b"\r\n")?;
    f.flush()
}

// ─────────────────────────── 动作 ───────────────────────────

fn status_json() -> Value {
    let st = state();
    if !st.running {
        return json!({
            "running": false,
            "error": st.error,
            "hint": "插件没在运行：点「启动」后，手机端再点「连接」",
        });
    }
    let ip = local_ipv4();
    let peer = st.peer.as_ref().map(|p| {
        json!({
            "device": p.device,
            "addr": p.addr,
            "source": p.source,
            "language": p.lang,
            "app": p.app,
            "connectedSecs": p.since.elapsed().as_secs(),
        })
    });
    json!({
        "running": true,
        "port": st.cfg.port,
        "discovery": st.cfg.discovery,
        "discoveryPort": st.cfg.discovery_port,
        "deviceName": st.cfg.device_name,
        "lanIp": ip,
        "phoneHint": ip.map(|ip| format!("{ip}:{}", st.cfg.port)),
        "peer": peer,
        "segments": st.segments,
        "partials": st.partials,
        "chars": st.chars,
        "lastText": st.last_text,
        "lastAt": st.last_at,
        "todayFile": st.today_file.as_ref().map(|p| p.display().to_string()),
        "saveTranscript": st.cfg.save_transcript,
        "serverTime": LocalTime::now().hms(),
    })
}

fn recent(args: &Value) -> Result<Value> {
    let limit = args
        .get("limit")
        .and_then(|v| v.as_u64())
        .unwrap_or(20)
        .clamp(1, 500) as usize;

    let data_dir = state().data_dir.clone();
    let readings = {
        let st = state();
        st.today_file.clone()
    };
    let path = match readings {
        Some(p) => p,
        None => {
            let p = data_dir.join("transcripts").join(LocalTime::now().file_name());
            if !p.exists() {
                return Ok(json!({ "file": Value::Null, "count": 0, "lines": [] }));
            }
            p
        }
    };

    let text = fs::read_to_string(&path)
        .map_err(|e| PluginError::business("read", format!("{}: {e}", path.display())))?;
    let all: Vec<&str> = text
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();
    let lines: Vec<&str> = all.iter().rev().take(limit).rev().copied().collect();
    Ok(json!({
        "file": path.display().to_string(),
        "count": all.len(),
        "lines": lines,
    }))
}

fn files_json() -> Result<Value> {
    let data_dir = state().data_dir.clone();
    let dir = data_dir.join("transcripts");
    if !dir.exists() {
        return Ok(json!({ "dir": dir.display().to_string(), "files": [] }));
    }
    let mut files: Vec<Value> = Vec::new();
    for entry in fs::read_dir(&dir)
        .map_err(|e| PluginError::business("read", format!("{}: {e}", dir.display())))?
        .flatten()
    {
        let meta = match entry.metadata() {
            Ok(m) if m.is_file() => m,
            _ => continue,
        };
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.ends_with(".txt") {
            continue;
        }
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| format_utc(d.as_secs()));
        files.push(json!({
            "name": name,
            "bytes": meta.len(),
            "modified": modified,
        }));
    }
    files.sort_by(|a, b| {
        b["name"]
            .as_str()
            .unwrap_or("")
            .cmp(a["name"].as_str().unwrap_or(""))
    });
    Ok(json!({ "dir": dir.display().to_string(), "files": files }))
}

// ─────────────────────────── 时间 ───────────────────────────

struct LocalTime {
    year: u16,
    month: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
}

impl LocalTime {
    fn now() -> Self {
        use windows_sys::Win32::Foundation::SYSTEMTIME;
        use windows_sys::Win32::System::SystemInformation::GetLocalTime;
        let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
        unsafe { GetLocalTime(&mut st) };
        Self {
            year: st.wYear,
            month: st.wMonth,
            day: st.wDay,
            hour: st.wHour,
            minute: st.wMinute,
            second: st.wSecond,
        }
    }

    fn hms(&self) -> String {
        format!("{:02}:{:02}:{:02}", self.hour, self.minute, self.second)
    }

    fn file_name(&self) -> String {
        format!("{:04}-{:02}-{:02}.txt", self.year, self.month, self.day)
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// UTC 秒 → `YYYY-MM-DD HH:MM:SS`（文件列表里显示修改时间，不引第三方时间库）。
fn format_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (y, m, d) = civil_from_days(days);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        y,
        m,
        d,
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Howard Hinnant `civil_from_days`：1970-01-01 起的天数 → 公历年月日。
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (y + i64::from(m <= 2), m, d)
}

// ─────────────────────────── 文本 ───────────────────────────

fn normalize_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut last_space = false;
    for ch in raw.chars() {
        let ch = if ch == '\u{3000}' { ' ' } else { ch };
        if ch.is_whitespace() {
            if !out.is_empty() && !last_space {
                out.push(' ');
                last_space = true;
            }
        } else if !ch.is_control() {
            out.push(ch);
            last_space = false;
        }
    }
    out.trim().to_string()
}

fn clean_str(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect::<String>()
        .trim()
        .to_string();
    if cleaned.is_empty() {
        fallback.to_string()
    } else {
        cleaned
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let cut: String = s.chars().take(max).collect();
        format!("{cut}…")
    }
}

// ─────────────────────────── 测试 ───────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_id_matches() {
        assert_eq!(MANIFEST.id, "speech-lan");
        assert!(MANIFEST.daemon);
        assert!(MANIFEST.actions.len() >= 3);
    }

    #[test]
    fn schema_is_valid_json() {
        let parsed: Value = serde_json::from_str(MANIFEST.config_schema).unwrap();
        assert_eq!(parsed["type"], "object");
        assert_eq!(parsed["properties"]["port"]["default"], 47820);
        assert_eq!(parsed["properties"]["discoveryPort"]["default"], 47821);
    }

    #[test]
    fn config_defaults_from_empty_json() {
        let cfg: Config = serde_json::from_value(json!({})).unwrap();
        assert_eq!(cfg.port, 47820);
        assert!(cfg.discovery);
        assert_eq!(cfg.discovery_port, 47821);
        assert!(cfg.save_transcript);
        assert!(!cfg.show_partial);
    }

    #[test]
    fn config_reads_camel_case() {
        let cfg: Config = serde_json::from_value(json!({
            "port": 50000,
            "discovery": false,
            "discoveryPort": 50001,
            "deviceName": "书房电脑",
            "saveTranscript": false,
            "showPartial": true
        }))
        .unwrap();
        assert_eq!(cfg.port, 50000);
        assert!(!cfg.discovery);
        assert_eq!(cfg.discovery_port, 50001);
        assert_eq!(cfg.device_name, "书房电脑");
        assert!(!cfg.save_transcript);
        assert!(cfg.show_partial);
    }

    #[test]
    fn parses_hello() {
        let line = r#"{"t":"hello","v":1,"app":"speech-lan-android","dev":"M2105K81AC","src":"system","lang":"zh-cn","rate":16000}"#;
        match serde_json::from_str::<Msg>(line).unwrap() {
            Msg::Hello {
                v, dev, src, lang, ..
            } => {
                assert_eq!(v, 1);
                assert_eq!(dev, "M2105K81AC");
                assert_eq!(src, "system");
                assert_eq!(lang, "zh-cn");
            }
            other => panic!("期望 hello，得到 {other:?}"),
        }
    }

    #[test]
    fn parses_segment_and_ping_and_unknown() {
        match serde_json::from_str::<Msg>(
            r#"{"t":"seg","i":7,"text":"你好","partial":false,"src":"mic"}"#,
        )
        .unwrap()
        {
            Msg::Seg {
                i, text, partial, ..
            } => {
                assert_eq!(i, 7);
                assert_eq!(text, "你好");
                assert!(!partial);
            }
            other => panic!("期望 seg，得到 {other:?}"),
        }

        assert!(matches!(
            serde_json::from_str::<Msg>(r#"{"t":"ping","ts":123}"#).unwrap(),
            Msg::Ping { ts: Some(123) }
        ));
        assert!(matches!(
            serde_json::from_str::<Msg>(r#"{"t":"whatever"}"#).unwrap(),
            Msg::Unknown
        ));
    }

    #[test]
    fn normalize_collapses_whitespace_and_strips_controls() {
        assert_eq!(normalize_text("  你好  世界 "), "你好 世界");
        assert_eq!(normalize_text("a\u{0007}b"), "ab");
        assert_eq!(normalize_text("　全角空格　"), "全角空格");
        assert_eq!(normalize_text("   "), "");
    }

    #[test]
    fn truncate_counts_chars() {
        assert_eq!(truncate("你好世界", 2), "你好…");
        assert_eq!(truncate("好", 2), "好");
    }

    #[test]
    fn civil_from_days_matches_known_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(10_957), (2000, 1, 1));
        assert_eq!(civil_from_days(19_000), (2022, 1, 8));
    }

    #[test]
    fn format_utc_formats() {
        assert_eq!(format_utc(0), "1970-01-01 00:00:00");
        assert_eq!(format_utc(1_640_995_207), "2022-01-01 00:00:07");
        assert_eq!(format_utc(1_640_947_200), "2021-12-31 10:40:00");
    }

    #[test]
    fn append_line_creates_and_appends() {
        let dir = std::env::temp_dir().join(format!("speech-lan-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        append_line(&path, "第一行").unwrap();
        append_line(&path, "第二行").unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text, "第一行\r\n第二行\r\n");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unknown_action_is_invalid_params() {
        let p = SpeechLan;
        let e = p.action("nope", json!({})).unwrap_err();
        assert_eq!(e.exit_code(), 2);
    }

    #[test]
    fn status_when_stopped_explains_how_to_start() {
        let v = status_json();
        assert_eq!(v["running"], false);
        assert!(v["hint"].as_str().unwrap().contains("启动"));
    }

    #[test]
    fn discovery_reply_roundtrip_shape() {
        let reply = format!("{DISCOVERY_REPLY}{}\t{}", 47820, "电脑(WinToolbox)");
        let body = reply.strip_prefix(DISCOVERY_REPLY).unwrap();
        let (port, name) = body.split_once('\t').unwrap();
        assert_eq!(port, "47820");
        assert_eq!(name, "电脑(WinToolbox)");
    }
}
