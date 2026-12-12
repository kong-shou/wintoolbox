//! 局域网音频（audio-lan）—— 电脑端接收，安卓端发。
//!
//! 传输借鉴 AudioMixing（github.com/haop2922-ai/AudioMixing）的做法：
//! **UDP + 序号 + 抖动缓冲**，不是 TCP。
//!
//! - UDP：丢一个包只损失 10ms，不会像 TCP 那样因为一次重传把后面的声音全堵住；
//! - 序号：缺口按帧数补静音，时间轴不乱；
//! - 抖动缓冲：收满 `buffer_ms` 才开始播，按本地时钟匀速取块；
//! - 漂移补偿：按缓冲深度微调播放速度（±1% 线性插值），而不是丢弃整块数据；
//! - 欠载：5ms 淡出到静音再淡回来，不留直流台阶（那才是"嘶/咔"）。
//!
//! 音频格式端到端固定：PCM 16bit / 48kHz / 立体声，不重采样、不压缩。
//!
//! 包格式（12 字节头 + PCM 数据）：`AMX2` | seq u16 | frames u16 | ts_ms u32，全部大端。

use plugin_api::{
    Action, Category, Concurrency, LogLevel, Manifest, Plugin, PluginCtx, PluginError, PluginEvent,
    PluginState, Preview, Result,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::Media::Audio::{
    waveOutClose, waveOutOpen, waveOutPrepareHeader, waveOutReset, waveOutUnprepareHeader,
    waveOutWrite, HWAVEOUT, WAVEFORMATEX, WAVEHDR, CALLBACK_NULL, WAVE_FORMAT_PCM, WAVE_MAPPER,
    WHDR_DONE, WHDR_INQUEUE,
};

pub fn plugin() -> Box<dyn Plugin> {
    Box::new(AudioLan::default())
}

// DLL 导出（tb_create / tb_start / ...）。静态链接时它只是多几个符号，无副作用。
plugin_api::export_plugin!(plugin);

const MAGIC2: [u8; 4] = *b"AMX2";
const HDR: usize = 12;
const DISC_REQ: &str = "AUDIOLAN?";
const DISC_REP: &str = "AUDIOLAN!";

const RATE: u32 = 48000;
const CH: u16 = 2;

static MANIFEST: Manifest = Manifest {
    id: "audio-lan",
    name: "局域网音频",
    version: env!("CARGO_PKG_VERSION"),
    category: Category::Media,
    icon: "audio-lan.svg",
    concurrency: Concurrency::Exclusive,
    autostart: false,
    daemon: true,
    actions: &[Action {
        name: "status",
        label: "查看状态",
        danger: false,
        requires_host: false,
    }],
    config_schema: include_str!("../schema.json"),
};

#[derive(Default)]
struct AudioLan {
    handle: Mutex<Option<std::thread::JoinHandle<()>>>,
    stop: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
    bytes: Arc<AtomicU64>,
    peer: Arc<Mutex<String>>,
    started: Arc<Mutex<Option<Instant>>>,
    err: Arc<Mutex<Option<String>>>,
    port: Arc<AtomicU64>,
}

#[derive(Deserialize)]
struct Params {
    #[serde(default = "default_port")]
    port: u16,
    #[serde(default = "default_name")]
    device_name: String,
    #[serde(default = "default_buffer")]
    buffer_ms: u32,
}

fn default_port() -> u16 {
    47810
}
fn default_name() -> String {
    "电脑(WinToolbox)".into()
}
fn default_buffer() -> u32 {
    150
}

impl Plugin for AudioLan {
    fn manifest(&self) -> &Manifest {
        &MANIFEST
    }

    fn state(&self) -> PluginState {
        if self.running.load(Ordering::SeqCst) {
            PluginState::Running
        } else if let Some(e) = self.err.lock().unwrap().clone() {
            PluginState::Error(e)
        } else {
            PluginState::Stopped
        }
    }

    fn start(&self, ctx: PluginCtx) -> Result<()> {
        if self.running.load(Ordering::SeqCst) {
            return Err(PluginError::Conflict {
                message: "局域网音频已经在运行了".into(),
            });
        }
        let p: Params = serde_json::from_value(ctx.config.get()).unwrap_or(Params {
            port: default_port(),
            device_name: default_name(),
            buffer_ms: default_buffer(),
        });
        let buffer_ms = p.buffer_ms.clamp(60, 500);
        let port = p.port;
        self.port.store(port as u64, Ordering::SeqCst);
        let name = if p.device_name.trim().is_empty() {
            default_name()
        } else {
            p.device_name.clone()
        };

        let stop = self.stop.clone();
        let running = self.running.clone();
        let bytes = self.bytes.clone();
        let peer = self.peer.clone();
        let started = self.started.clone();
        let err = self.err.clone();
        stop.store(false, Ordering::SeqCst);
        *err.lock().unwrap() = None;
        *peer.lock().unwrap() = String::new();
        bytes.store(0, Ordering::SeqCst);

        let sink = ctx.sink.clone();
        let h = std::thread::Builder::new()
            .name("audio-lan".into())
            .spawn(move || {
                let log = |lv: LogLevel, m: &str| {
                    sink.emit(PluginEvent::Log {
                        level: lv,
                        message: m.to_string(),
                    })
                };
                let sock = match UdpSocket::bind(("0.0.0.0", port)) {
                    Ok(s) => s,
                    Err(e) => {
                        let msg = format!("UDP {port} 绑定失败：{e}");
                        *err.lock().unwrap() = Some(msg.clone());
                        log(LogLevel::Error, &msg);
                        return;
                    }
                };
                let _ = sock.set_read_timeout(Some(Duration::from_millis(200)));
                log(LogLevel::Info, &format!("监听 UDP {port}（抖动缓冲 {buffer_ms}ms）"));

                // 发现应答
                {
                    let stop2 = stop.clone();
                    let name2 = name.clone();
                    std::thread::spawn(move || {
                        let s = match UdpSocket::bind(("0.0.0.0", 47811)) {
                            Ok(s) => s,
                            Err(_) => return,
                        };
                        let _ = s.set_read_timeout(Some(Duration::from_millis(500)));
                        let mut buf = [0u8; 64];
                        while !stop2.load(Ordering::SeqCst) {
                            if let Ok((n, from)) = s.recv_from(&mut buf) {
                                if String::from_utf8_lossy(&buf[..n]).trim() == DISC_REQ {
                                    let rep = format!("{DISC_REP}{name2}");
                                    let _ = s.send_to(rep.as_bytes(), from);
                                }
                            }
                        }
                    });
                }

                running.store(true, Ordering::SeqCst);
                *started.lock().unwrap() = Some(Instant::now());
                if let Err(e) = run_receiver(sock, buffer_ms, &stop, &bytes, &peer, &sink) {
                    let msg = format!("接收出错：{e}");
                    *err.lock().unwrap() = Some(msg.clone());
                    log(LogLevel::Error, &msg);
                }
                running.store(false, Ordering::SeqCst);
                log(LogLevel::Info, "已停止监听");
            })
            .map_err(|e| PluginError::Internal {
                message: format!("启动线程失败：{e}"),
            })?;

        *self.handle.lock().unwrap() = Some(h);
        Ok(())
    }

    fn stop(&self) -> Result<()> {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.lock().unwrap().take() {
            let _ = h.join();
        }
        self.running.store(false, Ordering::SeqCst);
        Ok(())
    }

    fn action(&self, name: &str, _args: Value) -> Result<Value> {
        match name {
            "status" => {
                let secs = self
                    .started
                    .lock()
                    .unwrap()
                    .map(|t| t.elapsed().as_secs())
                    .unwrap_or(0);
                Ok(json!({
                    "running": self.running.load(Ordering::SeqCst),
                    "peer": self.peer.lock().unwrap().clone(),
                    "bytes": self.bytes.load(Ordering::SeqCst),
                    "seconds": secs,
                    "port": match self.port.load(Ordering::SeqCst) {
                        0 => default_port(),
                        p => p as u16,
                    },
                }))
            }
            other => Err(PluginError::invalid(
                "action",
                format!("未知动作 `{other}`"),
            )),
        }
    }

    fn preview(&self, _name: &str, _args: Value) -> Result<Preview> {
        Ok(Preview {
            summary: "只读：这个插件不写任何文件".into(),
            items: Vec::new(),
            total_bytes: 0,
        })
    }
}

/// 当前独占音源超过这个时间没包，才允许别的设备接管。
const SWITCH_AFTER: Duration = Duration::from_millis(500);

/// 当前音源的状态（同一时间只有一个）。
struct ActiveSrc {
    ip: std::net::IpAddr,
    last_seq: Option<u16>,
    last_seen: Instant,
}

/// 每 10 秒输出一次的收包统计。
#[derive(Default)]
struct RecvStats {
    got: u64,
    lost: u64,
    late: u64,
    ignored: u64,
    max_stall_ms: u128,
}

/// 收包线程 + 播放线程。
fn run_receiver(
    sock: UdpSocket,
    buffer_ms: u32,
    stop: &Arc<AtomicBool>,
    bytes: &Arc<AtomicU64>,
    peer: &Arc<Mutex<String>>,
    sink: &Arc<dyn plugin_api::EventSink>,
) -> std::io::Result<()> {
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let stop_play = stop.clone();
    let bytes_play = bytes.clone();
    let sink_play = sink.clone();
    let target_ms = buffer_ms;

    let play = std::thread::spawn(move || {
        let mut player = match Player::open(RATE, CH) {
            Some(p) => p,
            None => {
                sink_play.emit(PluginEvent::Log {
                    level: LogLevel::Error,
                    message: "打开声卡失败".into(),
                });
                return;
            }
        };
        let chunk_frames = (RATE as usize / 1000) * 20; // 20ms
        let chunk_bytes = chunk_frames * 4;
        let mut bufs: Vec<Buf> = (0..4).map(|_| Buf::new(chunk_bytes)).collect();
        for b in bufs.iter_mut() {
            player.prepare(b);
        }

        // 环形缓冲：f32 交织立体声，按帧推进（pos 带小数，用于重采样）
        let mut ring: Vec<f32> = Vec::with_capacity(RATE as usize * 2);
        let mut pos: f64 = 0.0;
        let target_frames = (RATE as f64 / 1000.0) * target_ms as f64;
        let hard_cap_frames = (RATE as f64 / 1000.0) * 500.0;

        let mut underruns = 0u64;
        // 每轮循环都会先算出这一轮的补偿量再被日志读到，所以不需要初值
        let mut drift_ppm: i32;
        let mut idx = 0usize;
        let mut primed = false;
        let mut last_log = Instant::now();
        let mut last_l = 0f32;
        let mut last_r = 0f32;

        loop {
            if stop_play.load(Ordering::SeqCst) {
                break;
            }
            while let Ok(payload) = rx.try_recv() {
                for c in payload.chunks_exact(4) {
                    ring.push(i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0);
                    ring.push(i16::from_le_bytes([c[2], c[3]]) as f32 / 32768.0);
                }
                bytes_play.fetch_add(payload.len() as u64, Ordering::SeqCst);
            }

            let mut depth = ring.len() as f64 / 2.0 - pos;
            // 软上限：只在失控时丢（正常靠重采样收敛）
            if depth > hard_cap_frames {
                let drop = (depth - target_frames) as usize;
                let drop = drop.min(ring.len() / 2);
                ring.drain(0..drop * 2);
                // 丢弃边界做 5ms 交叉淡化，避免波形突变（"咔"声）
                let fade = ((RATE as usize / 1000) * 5).min(ring.len() / 2);
                for i in 0..fade {
                    let g = i as f32 / fade as f32;
                    ring[i * 2] *= g;
                    ring[i * 2 + 1] *= g;
                }
                pos = 0.0;
                depth = ring.len() as f64 / 2.0;
            }

            if !primed {
                if depth < target_frames {
                    std::thread::sleep(Duration::from_millis(4));
                    continue;
                }
                primed = true;
                sink_play.emit(PluginEvent::Log {
                    level: LogLevel::Info,
                    message: format!("开始播放（目标 {target_ms}ms 缓冲）"),
                });
            }

            // 漂移补偿：深了就放快一点，浅了就放慢一点（±1%，实测两端时钟差能到 0.4%）
            let err = depth - target_frames;
            let corr = (err * 0.00001).clamp(-0.01, 0.01);
            let step = 1.0 + corr;
            drift_ppm = (corr * 1_000_000.0) as i32;

            let need_span = chunk_frames as f64 * step + 2.0;
            let avail = ring.len() as f64 / 2.0 - pos;

            if avail >= need_span {
                for i in 0..chunk_frames {
                    let pf = pos + i as f64 * step;
                    let i0 = pf.floor() as usize;
                    let frac = (pf - i0 as f64) as f32;
                    let l0 = ring[i0 * 2];
                    let r0 = ring[i0 * 2 + 1];
                    let l1 = ring[(i0 + 1) * 2];
                    let r1 = ring[(i0 + 1) * 2 + 1];
                    let l = l0 + (l1 - l0) * frac;
                    let r = r0 + (r1 - r0) * frac;
                    last_l = l;
                    last_r = r;
                    put_i16(&mut bufs[idx].data, i, l, r);
                }
                pos += chunk_frames as f64 * step;
                let drop = pos.floor() as usize;
                if drop > 0 {
                    let drop = drop.min(ring.len() / 2);
                    ring.drain(0..drop * 2);
                    pos -= drop as f64;
                }
            } else {
                // 欠载：5ms 内从上一个采样淡到静音，再补静音
                if primed {
                    underruns += 1;
                }
                let fade = (RATE as usize / 1000) * 5;
                let fade = fade.min(chunk_frames);
                for i in 0..chunk_frames {
                    let g = if i < fade {
                        1.0 - (i as f32 / fade as f32)
                    } else {
                        0.0
                    };
                    put_i16(&mut bufs[idx].data, i, last_l * g, last_r * g);
                }
                last_l = 0.0;
                last_r = 0.0;
            }

            player.wait_free(&mut bufs[idx]);
            player.write(&mut bufs[idx]);
            idx = (idx + 1) % bufs.len();

            if last_log.elapsed() > Duration::from_secs(10) {
                let depth_ms = (ring.len() as f64 / 2.0 - pos) * 1000.0 / RATE as f64;
                sink_play.emit(PluginEvent::Log {
                    level: if underruns > 0 { LogLevel::Warn } else { LogLevel::Info },
                    message: format!(
                        "缓冲 {depth_ms:.0}ms · 欠载 {underruns} 次 · 漂移补偿 {drift_ppm}ppm"
                    ),
                });
                last_log = Instant::now();
            }
        }

        for b in bufs.iter_mut() {
            player.unprepare(b);
        }
        player.close();
    });

    let mut buf = vec![0u8; 4096];
    let mut active: Option<ActiveSrc> = None;
    let mut stats = RecvStats::default();
    let mut last_stat = Instant::now();
    while !stop.load(Ordering::SeqCst) {
        if last_stat.elapsed() >= Duration::from_secs(10) {
            sink.emit(PluginEvent::Log {
                level: if stats.lost > 0 || stats.max_stall_ms > 300 {
                    LogLevel::Warn
                } else {
                    LogLevel::Info
                },
                message: format!(
                    "收包 {} · 丢包 {} · 迟到丢弃 {} · 非当前设备 {} · 最长停顿 {}ms",
                    stats.got, stats.lost, stats.late, stats.ignored, stats.max_stall_ms
                ),
            });
            stats = RecvStats::default();
            last_stat = Instant::now();
        }
        match sock.recv_from(&mut buf) {
            Ok((n, from)) => {
                if n <= HDR || buf[0..4] != MAGIC2 {
                    continue;
                }
                let seq = u16::from_be_bytes([buf[4], buf[5]]);
                let frames = u16::from_be_bytes([buf[6], buf[7]]) as usize;
                let payload = &buf[HDR..n];
                if frames == 0 || payload.len() < frames * 4 {
                    continue;
                }

                // 多设备：同一时间只跟一台设备，避免多路序号互相打架
                let ip = from.ip();
                let now = Instant::now();
                let takeover = match &active {
                    Some(a) if a.ip == ip => false,
                    Some(a) if now.duration_since(a.last_seen) < SWITCH_AFTER => {
                        stats.ignored += 1;
                        continue;
                    }
                    _ => true,
                };
                if takeover {
                    let msg = match &active {
                        Some(a) => format!("切换音源到 {ip}（原 {} 超过 500ms 没包）", a.ip),
                        None => format!("接入音源 {ip}"),
                    };
                    sink.emit(PluginEvent::Log {
                        level: LogLevel::Info,
                        message: msg,
                    });
                    active = Some(ActiveSrc {
                        ip,
                        last_seq: None,
                        last_seen: now,
                    });
                }
                let a = active.as_mut().unwrap();
                let stall = now.duration_since(a.last_seen).as_millis();
                stats.max_stall_ms = stats.max_stall_ms.max(stall);
                a.last_seen = now;
                *peer.lock().unwrap() = ip.to_string();

                // 序号：差 1..=10 视为丢包，补静音；0 或小幅回退是迟到/重复包，直接丢
                if let Some(prev) = a.last_seq {
                    let diff = seq.wrapping_sub(prev) as i16;
                    if (-1000..=0).contains(&diff) {
                        stats.late += 1;
                        continue;
                    }
                    if (1..=10).contains(&diff) {
                        let lost = (diff - 1) as usize;
                        stats.lost += lost as u64;
                        if lost > 0 {
                            let _ = tx.send(vec![0u8; frames * 4 * lost]);
                        }
                    }
                }
                a.last_seq = Some(seq);
                stats.got += 1;

                if tx.send(payload.to_vec()).is_err() {
                    break;
                }
            }
            Err(ref e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(_) => break,
        }
    }

    stop.store(true, Ordering::SeqCst);
    let _ = play.join();
    Ok(())
}

fn put_i16(data: &mut [u8], frame: usize, l: f32, r: f32) {
    let li = (l.clamp(-1.0, 1.0) * 32767.0) as i16;
    let ri = (r.clamp(-1.0, 1.0) * 32767.0) as i16;
    let o = frame * 4;
    data[o] = (li as u16 & 0xFF) as u8;
    data[o + 1] = ((li as u16 >> 8) & 0xFF) as u8;
    data[o + 2] = (ri as u16 & 0xFF) as u8;
    data[o + 3] = ((ri as u16 >> 8) & 0xFF) as u8;
}

/// 一块待写入的音频缓冲。`data` 放在 Box 里，指针不会因为移动而失效。
struct Buf {
    data: Box<[u8]>,
    hdr: Box<WAVEHDR>,
}

impl Buf {
    fn new(len: usize) -> Self {
        let mut data = vec![0u8; len].into_boxed_slice();
        let ptr = data.as_mut_ptr();
        let mut hdr = Box::new(unsafe { std::mem::zeroed::<WAVEHDR>() });
        hdr.lpData = ptr;
        hdr.dwBufferLength = len as u32;
        Buf { data, hdr }
    }
}

struct Player {
    h: HWAVEOUT,
}

impl Player {
    fn open(rate: u32, ch: u16) -> Option<Self> {
        let fmt = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: ch,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate * ch as u32 * 2,
            nBlockAlign: ch * 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let mut h: HWAVEOUT = std::ptr::null_mut();
        let rc = unsafe { waveOutOpen(&mut h, WAVE_MAPPER, &fmt, 0, 0, CALLBACK_NULL) };
        if rc != 0 {
            None
        } else {
            Some(Player { h })
        }
    }

    fn prepare(&mut self, b: &mut Buf) -> bool {
        let sz = std::mem::size_of::<WAVEHDR>() as u32;
        unsafe { waveOutPrepareHeader(self.h, b.hdr.as_mut(), sz) == 0 }
    }

    fn wait_free(&mut self, b: &mut Buf) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(4) {
            let f = b.hdr.dwFlags;
            if f & WHDR_INQUEUE == 0 || f & WHDR_DONE != 0 {
                b.hdr.dwFlags &= !WHDR_DONE;
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn write(&mut self, b: &mut Buf) {
        let sz = std::mem::size_of::<WAVEHDR>() as u32;
        unsafe {
            b.hdr.dwBufferLength = b.data.len() as u32;
            waveOutWrite(self.h, b.hdr.as_mut(), sz);
        }
    }

    fn unprepare(&mut self, b: &mut Buf) {
        let sz = std::mem::size_of::<WAVEHDR>() as u32;
        unsafe {
            waveOutUnprepareHeader(self.h, b.hdr.as_mut(), sz);
        }
    }

    fn close(&mut self) {
        unsafe {
            waveOutReset(self.h);
            waveOutClose(self.h);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_id_matches() {
        assert_eq!(MANIFEST.id, "audio-lan");
        assert!(MANIFEST.daemon);
    }

    #[test]
    fn schema_is_valid_json() {
        let parsed: Value = serde_json::from_str(MANIFEST.config_schema).unwrap();
        assert_eq!(parsed["type"], "object");
    }

    #[test]
    fn unknown_action_is_invalid_params() {
        let p = AudioLan::default();
        let e = p.action("nope", json!({})).unwrap_err();
        assert_eq!(e.exit_code(), 2);
    }

    #[test]
    fn status_when_stopped() {
        let p = AudioLan::default();
        let v = p.action("status", json!({})).unwrap();
        assert_eq!(v["running"], false);
    }
}
