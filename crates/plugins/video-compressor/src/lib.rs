//! 视频压缩器 —— 基于 FFmpeg 的批量视频压缩插件。
//!
//! 支持两种编码后端：
//! | 后端   | 编码器          | 特点                          |
//! |--------|----------------|-------------------------------|
//! | CPU    | libx264/x265   | 通用，CRF + preset 控制       |
//! | NVENC  | h264/hevc_nvenc| NVIDIA GPU 硬件加速，快 5-10x |
//!
//! 三条关键实现约束（改之前先读源码注释）：
//!
//! | Win32 API                    | 用途               |
//! |------------------------------|--------------------|
//! | `std::process::Command`      | 调用 ffmpeg/ffprobe |
//! | 正则 `time=HH:MM:SS.ms`     | 从 stderr 解析进度  |
//! | `std::fs` / `walkdir` 风格  | 文件扫描与路径管理  |

use plugin_api::{
    Action, Category, Concurrency, Manifest, Plugin, PluginCtx, PluginError, PluginState, Preview,
    PreviewAction, PreviewItem, Result,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

/// xtask 会在 `registry.rs` 里插入 `plugins.push(video_compressor::plugin());`
pub fn plugin() -> Box<dyn Plugin> {
    Box::new(VideoCompressor::default())
}

static MANIFEST: Manifest = Manifest {
    id: "video-compressor",
    name: "视频压缩器",
    version: env!("CARGO_PKG_VERSION"),
    category: Category::Other,
    icon: "video-compressor.svg",
    concurrency: Concurrency::Exclusive,
    autostart: false,
    daemon: false,
    actions: &[
        Action { name: "scan", label: "扫描文件", danger: false, requires_host: false },
        Action { name: "compress", label: "开始压缩", danger: true, requires_host: false },
        Action { name: "cancel", label: "取消压缩", danger: false, requires_host: false },
        // 不渲染成按钮（前端过滤），仅供压缩期间轮询进度。
        Action { name: "progress", label: "查询进度", danger: false, requires_host: false },
    ],
    config_schema: include_str!("../schema.json"),
};

// ─────────────────────── 配置 ───────────────────────

#[derive(Debug, Deserialize)]
struct SourceFolder {
    path: String,
    #[serde(default = "default_true")]
    enabled: bool,
}

fn default_true() -> bool { true }

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Params {
    #[serde(default)]
    source_folders: Vec<SourceFolder>,
    #[serde(default)]
    output_folder: String,
    #[serde(default = "default_true")]
    output_to_original_dir: bool,
    #[serde(default = "default_true")]
    keep_original: bool,
    #[serde(default = "default_true")]
    keep_structure: bool,
    #[serde(default = "default_true")]
    recursive: bool,
    #[serde(default = "default_min_size")]
    min_size_mb: f64,
    #[serde(default = "default_crf")]
    crf: u8,
    #[serde(default = "default_preset")]
    preset: String,
    #[serde(default = "default_codec")]
    codec: String,
    #[serde(default)]
    resolution: String,
    #[serde(default = "default_gpu")]
    gpu_mode: String,
    #[serde(default = "default_audio")]
    audio_bitrate: String,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            source_folders: Vec::new(),
            output_folder: String::new(),
            output_to_original_dir: true,
            keep_original: true,
            keep_structure: true,
            recursive: true,
            min_size_mb: 10.0,
            crf: 23,
            preset: "medium".into(),
            codec: "libx264".into(),
            resolution: "none".into(),
            gpu_mode: "cpu".into(),
            audio_bitrate: "128k".into(),
        }
    }
}

fn default_min_size() -> f64 { 10.0 }
fn default_crf() -> u8 { 23 }
fn default_preset() -> String { "medium".into() }
fn default_codec() -> String { "libx264".into() }
fn default_gpu() -> String { "cpu".into() }
fn default_audio() -> String { "128k".into() }

impl Params {
    /// 只返回启用的源文件夹路径
    fn active_folders(&self) -> Vec<&str> {
        self.source_folders.iter()
            .filter(|f| f.enabled)
            .map(|f| f.path.as_str())
            .collect()
    }

    /// 是否使用 NVENC
    fn is_nvenc(&self) -> bool {
        self.gpu_mode != "cpu"
    }

    /// 分辨率缩放参数，返回 (w, h) 或 None
    fn resolution_wh(&self) -> Option<(u32, u32)> {
        match self.resolution.as_str() {
            "480p" => Some((854, 480)),
            "720p" => Some((1280, 720)),
            "1080p" => Some((1920, 1080)),
            _ => None,
        }
    }

    /// 是否需要 yuv420p 像素格式（H.265 必须用）
    fn needs_yuv420p(&self) -> bool {
        self.codec == "libx265" || self.gpu_mode == "hevc_nvenc"
    }
}

// ─────────────────────── 插件状态 ───────────────────────

struct VideoCompressor {
    cancel: Arc<AtomicBool>,
    progress: Arc<AtomicU8>, // 0-100
}

impl Default for VideoCompressor {
    fn default() -> Self {
        Self {
            cancel: Arc::new(AtomicBool::new(false)),
            progress: Arc::new(AtomicU8::new(0)),
        }
    }
}

impl Plugin for VideoCompressor {
    fn manifest(&self) -> &Manifest { &MANIFEST }

    fn state(&self) -> PluginState { PluginState::Stopped }

    fn start(&self, _ctx: PluginCtx) -> Result<()> {
        Ok(())
    }

    fn stop(&self) -> Result<()> {
        self.cancel.store(true, Ordering::Relaxed);
        Ok(())
    }

    fn action(&self, name: &str, args: Value) -> Result<Value> {
        match name {
            "scan" => {
                let p: Params = parse_args(args)?;
                self.scan(&p)
            }
            "compress" => {
                let p: Params = parse_args(args)?;
                self.compress(&p)
            }
            "cancel" => {
                self.cancel.store(true, Ordering::Relaxed);
                Ok(json!({"cancelled": true}))
            }
            // 只读查询：压缩期间前端轮询。0 表示尚未开始。
            "progress" => Ok(json!({
                "percent": self.progress.load(Ordering::Relaxed),
            })),
            other => Err(PluginError::invalid("action", format!("未知动作 `{other}`"))),
        }
    }

    fn preview(&self, name: &str, args: Value) -> Result<Preview> {
        // 只有 compress 会动文件；scan/cancel/progress 是只读或纯内存动作。
        if name != "compress" {
            return Ok(Preview {
                summary: "只读动作，不修改任何文件".into(),
                items: Vec::new(),
                total_bytes: 0,
            });
        }
        self.preview_compress(&parse_args(args)?)
    }
}

// ─────────────────────── 参数解析 ───────────────────────

fn parse_args(args: Value) -> Result<Params> {
    serde_json::from_value(args)
        .map_err(|e| PluginError::invalid("args", e.to_string()))
}

// ─────────────────────── 文件扫描 ───────────────────────

const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "avi", "mkv", "mov", "flv", "wmv",
    "webm", "m4v", "mpg", "mpeg", "3gp", "ts",
];

fn is_video(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| VIDEO_EXTENSIONS.contains(&e.to_lowercase().as_str()))
        .unwrap_or(false)
}

/// 我们自己产出的文件名后缀（`<stem>_compressed.mp4`）。
const OWN_OUTPUT_SUFFIX: &str = "_compressed";

/// 是不是插件自己压缩出来的文件。
///
/// 这个判断是**防重复压缩**的关键：`output_to_original_dir` 模式下产物与原件同目录，
/// 下一次扫描会把它当普通视频再压一遍，于是出现
/// `xxx_compressed_compressed.mp4`（实测踩到，用户截图里就是它）。
fn is_own_output(path: &Path) -> bool {
    path.file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_lowercase().ends_with(OWN_OUTPUT_SUFFIX))
        .unwrap_or(false)
}

/// 扫描条件。参数一多就集中成结构体，免得每个调用点都要跟着改签名。
struct ScanSpec<'a> {
    folders: &'a [&'a str],
    recursive: bool,
    min_size_bytes: u64,
    /// 输出目录：不进去，也不收里面的文件（默认输出目录就在源文件夹下）
    output_dir: Option<&'a Path>,
    /// 跳过 `*_compressed`：只在产物与原件同目录时才需要
    skip_own_outputs: bool,
}

#[derive(Default)]
struct ScanResult {
    files: Vec<VideoFile>,
    /// 因为是我们自己的产物而跳过的文件数，给界面/预演一个交代
    skipped_own_outputs: usize,
}

/// 扫描文件夹，返回符合条件的视频文件列表。
fn scan(spec: &ScanSpec) -> ScanResult {
    let mut result = ScanResult::default();

    for folder in spec.folders {
        let dir = Path::new(folder);
        if !dir.is_dir() {
            continue;
        }

        if spec.recursive {
            walk_dir(dir, &mut result, spec);
        } else {
            scan_flat(dir, &mut result, spec);
        }
    }

    // 同一个目录被写两遍（或嵌套在另一个源目录里）时，去重而不是压两次
    result.files.sort_by(|a, b| a.path.cmp(&b.path));
    result.files.dedup_by(|a, b| a.path == b.path);
    result
}

/// 收集一个文件；不满足条件时直接跳过。
fn consider(path: PathBuf, result: &mut ScanResult, spec: &ScanSpec) {
    if !is_video(&path) {
        return;
    }
    if spec.skip_own_outputs && is_own_output(&path) {
        result.skipped_own_outputs += 1;
        return;
    }
    if let Some(out) = spec.output_dir {
        if is_same_or_under(&path, out) {
            return;
        }
    }
    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() >= spec.min_size_bytes {
            result.files.push(VideoFile {
                path,
                size: meta.len(),
            });
        }
    }
}

fn walk_dir(dir: &Path, result: &mut ScanResult, spec: &ScanSpec) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    for entry in read.flatten() {
        let path = entry.path();
        if path.is_dir() {
            // 跳过隐藏目录
            if path
                .file_name()
                .and_then(|n| n.to_str())
                .map_or(false, |n| n.starts_with('.'))
            {
                continue;
            }
            // 输出目录整个不进：里面全是产物，扫进来只会重复压缩
            if let Some(out) = spec.output_dir {
                if is_same_or_under(&path, out) {
                    continue;
                }
            }
            walk_dir(&path, result, spec);
        } else {
            consider(path, result, spec);
        }
    }
}

fn scan_flat(dir: &Path, result: &mut ScanResult, spec: &ScanSpec) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    for entry in read.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        consider(path, result, spec);
    }
}

/// `path` 与 `dir` 是同一目录，或在其下。比较按目录边界，且不区分大小写、
/// 两种分隔符都认——用户填的路径可能是 `D:/videos`，枚举出来的是 `D:\videos`。
fn is_same_or_under(path: &Path, dir: &Path) -> bool {
    fn norm(p: &Path) -> String {
        p.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    }
    let p = norm(path);
    let d = norm(dir);
    if d.is_empty() {
        return false;
    }
    p == d || p.starts_with(&format!("{d}\\"))
}

#[derive(Debug)]
struct VideoFile {
    path: PathBuf,
    size: u64,
}

// ─────────────────────── 输出路径 ───────────────────────

fn output_path(
    input: &Path,
    params: &Params,
    default_output: &Path,
) -> PathBuf {
    if params.output_to_original_dir {
        // 与原文件同目录，加 _compressed 后缀
        let parent = input.parent().unwrap_or(Path::new(""));
        let stem = input.file_stem().unwrap_or_default().to_string_lossy();
        parent.join(format!("{stem}_compressed.mp4"))
    } else {
        // 输出到指定目录，可选保持结构
        if params.keep_structure {
            // 找到匹配的源文件夹作为根
            for src in params.active_folders() {
                let src_path = Path::new(src);
                if let Ok(rel) = input.strip_prefix(src_path) {
                    let stem = input.file_stem().unwrap_or_default().to_string_lossy();
                    return default_output.join(rel.with_file_name(format!("{stem}.mp4")));
                }
            }
        }
        // fallback：平铺到输出目录
        let stem = input.file_stem().unwrap_or_default().to_string_lossy();
        default_output.join(format!("{stem}.mp4"))
    }
}

/// 输出根目录：配置了就用配置，没配就落在第一个源文件夹下的 `compressed_output`。
///
/// compress 与 preview 共用，避免两处各写一份、预演与实跑对不上。
fn output_root(params: &Params, folders: &[&str]) -> PathBuf {
    if params.output_folder.is_empty() {
        Path::new(folders.first().copied().unwrap_or("")).join("compressed_output")
    } else {
        PathBuf::from(&params.output_folder)
    }
}

// ─────────────────────── FFmpeg 封装 ───────────────────────

/// 用 ffprobe 获取视频时长（秒）。
fn get_duration(input: &Path) -> f64 {
    let Ok(output) = Command::new("ffprobe")
        .args(["-v", "quiet", "-print_format", "json", "-show_format"])
        .arg(input)
        .output()
    else { return 0.0 };

    let Ok(data): std::result::Result<Value, _> = serde_json::from_slice(&output.stdout) else { return 0.0 };
    data["format"]["duration"].as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0)
}

/// 构建 ffmpeg 命令的输出（编码）选项段。
///
/// 注意：**不包含输入部分**。FFmpeg 语法是
/// `ffmpeg [全局] -i 输入 [输出选项] 输出`——
/// 编码选项如果出现在 `-i` 之前会被当作输入选项解析，
/// ffmpeg 立即以 EINVAL（退出码 -22）失败（实测踩坑）。
/// 完整命令由 [`build_command_args`] 组装。
fn build_ffmpeg_args(params: &Params) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();

    if params.is_nvenc() {
        args.extend(["-c:v".into(), params.gpu_mode.clone()]);
        args.extend(["-rc".into(), "constqp".into()]);
        args.extend(["-cq".into(), params.crf.to_string()]);
    } else {
        args.extend(["-c:v".into(), params.codec.clone()]);
        args.extend(["-crf".into(), params.crf.to_string()]);
        args.extend(["-preset".into(), params.preset.clone()]);
    }

    // 分辨率缩放
    if let Some((w, h)) = params.resolution_wh() {
        args.extend(["-vf".into(), format!("scale={w}:{h}")]);
    }

    // 音频
    args.extend(["-c:a".into(), "aac".into()]);
    args.extend(["-b:a".into(), params.audio_bitrate.clone()]);

    // H.265 需要 yuv420p
    if params.needs_yuv420p() {
        args.extend(["-pix_fmt".into(), "yuv420p".into()]);
    }

    // MP4 faststart（网页/移动端秒开）
    args.extend(["-movflags".into(), "+faststart".into()]);

    args
}

/// 组装完整 ffmpeg 命令行（全局 + 输入 + 输出选项 + 输出路径）。
fn build_command_args(params: &Params, input: &Path, output: &Path) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-y".into(), // 覆盖已有输出
        "-i".into(),
        input.to_string_lossy().into_owned(),
    ];
    args.extend(build_ffmpeg_args(params));
    args.push(output.to_string_lossy().into_owned());
    args
}

/// 压缩单个文件。返回 (success, message, original_size, compressed_size)。
fn compress_one(
    input: &Path,
    output: &Path,
    params: &Params,
    cancel: &Arc<AtomicBool>,
    progress: &Arc<AtomicU8>,
) -> (bool, String, u64, u64) {
    // 确保输出目录存在
    if let Some(parent) = output.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    let orig_size = std::fs::metadata(input).map(|m| m.len()).unwrap_or(0);

    let cmd_args = build_command_args(params, input, output);

    let total_duration = get_duration(input);

    let mut child = match Command::new("ffmpeg")
        .args(&cmd_args)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => return (false, format!("无法启动 ffmpeg: {e}"), orig_size, 0),
    };

    // 从 stderr 读取进度
    let re = regex::Regex::new(r"time=(\d+):(\d+):(\d+\.\d+)").unwrap();
    let dur_re = regex::Regex::new(r"Duration:\s*(\d+):(\d+):(\d+\.\d+)").unwrap();

    let stderr = child.stderr.take();
    let cancel_reader = cancel.clone();
    let prog_reader = progress.clone();

    let reader_handle = thread::spawn(move || {
        let Some(stderr) = stderr else { return; };
        // 关键：ffmpeg 的进度行用 \r 刷新且**不带换行符**，BufReader::lines()
        // 只按 \n 分帧 → 读线程阻塞到进程退出才拿到数据，进度永远停在 0。
        // 必须按 \r 和 \n 双分隔符手动分帧（实测踩坑）。
        use std::io::Read;
        let mut reader = stderr;
        let mut pending: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 4096];
        let mut local_duration = total_duration;

        loop {
            if cancel_reader.load(Ordering::Relaxed) { break; }
            let n = match reader.read(&mut chunk) {
                Ok(0) => break,          // EOF
                Ok(n) => n,
                Err(_) => break,
            };
            feed_ffmpeg_output(
                &chunk[..n],
                &mut pending,
                &re,
                &dur_re,
                &mut local_duration,
                &prog_reader,
            );
        }
    });

    // 等待进程结束（带取消检测）
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            break;
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                let _ = reader_handle.join();
                return (
                    status.success(),
                    if status.success() { "完成".into() } else { format!("失败 (code {:?})", status.code()) },
                    orig_size,
                    std::fs::metadata(output).map(|m| m.len()).unwrap_or(0),
                );
            }
            Ok(None) => {}
            Err(_) => {
                let _ = reader_handle.join();
                return (false, "进程异常退出".into(), orig_size, 0);
            }
        }
        thread::sleep(Duration::from_millis(100));
    }

    let _ = reader_handle.join();
    (false, "已取消".into(), orig_size, 0)
}

/// 正则捕获组解析为秒数
fn parse_time_cap(cap: &regex::Captures) -> f64 {
    let h: f64 = cap.get(1).and_then(|m| m.as_str().parse().ok()).unwrap_or(0.0);
    let m: f64 = cap.get(2).and_then(|m| m.as_str().parse().ok()).unwrap_or(0.0);
    let s: f64 = cap.get(3).and_then(|m| m.as_str().parse().ok()).unwrap_or(0.0);
    h * 3600.0 + m * 60.0 + s
}

/// 处理 ffmpeg stderr 的一帧输出：更新时长与进度。
fn handle_ffmpeg_line(
    line: &str,
    re: &regex::Regex,
    dur_re: &regex::Regex,
    local_duration: &mut f64,
    progress: &AtomicU8,
) {
    // 二次解析时长（如果 ffprobe 没拿到）
    if *local_duration <= 0.0 {
        if let Some(cap) = dur_re.captures(line) {
            *local_duration = parse_time_cap(&cap);
        }
    }
    // 解析当前进度
    if let Some(cap) = re.captures(line) {
        if *local_duration > 0.0 {
            let current = parse_time_cap(&cap);
            let pct = ((current / *local_duration) * 100.0).min(100.0) as u8;
            progress.store(pct, Ordering::Relaxed);
        }
    }
}

/// 把一段字节流按 `\r` / `\n` 双分隔符分帧并逐行处理。
///
/// `pending` 保存跨 chunk 的不完整行（ffmpeg 进度行以 `\r` 结尾且无换行，
/// 用 `BufReader::lines()` 只认 `\n` 会导致进度永远收不到——回归测试覆盖）。
fn feed_ffmpeg_output(
    data: &[u8],
    pending: &mut Vec<u8>,
    re: &regex::Regex,
    dur_re: &regex::Regex,
    local_duration: &mut f64,
    progress: &AtomicU8,
) {
    pending.extend_from_slice(data);
    while let Some(pos) = pending.iter().position(|&b| b == b'\r' || b == b'\n') {
        let line_bytes: Vec<u8> = pending.drain(..=pos).collect();
        let line = String::from_utf8_lossy(&line_bytes[..pos]);
        handle_ffmpeg_line(&line, re, dur_re, local_duration, progress);
    }
}

// ─────────────────────── 动作实现 ───────────────────────

impl VideoCompressor {
    /// 危险动作预演：复用扫描，返回将要写入哪些文件、共多少字节。
    ///
    /// **零副作用**（`Plugin::preview` 的契约）：不建输出目录、不调 ffmpeg，
    /// 只做读目录 + 读文件元数据。确认框本身不能已经在磁盘上动了东西。
    fn preview_compress(&self, p: &Params) -> Result<Preview> {
        let folders = p.active_folders();
        if folders.is_empty() {
            return Ok(Preview {
                summary: "尚未配置源文件夹，没有可预演的文件".into(),
                items: Vec::new(),
                total_bytes: 0,
            });
        }

        let min_bytes = (p.min_size_mb * 1024.0 * 1024.0) as u64;
        let root = output_root(p, &folders);
        let ScanResult {
            files,
            skipped_own_outputs,
        } = scan(&ScanSpec {
            folders: &folders,
            recursive: p.recursive,
            min_size_bytes: min_bytes,
            output_dir: Some(root.as_path()),
            skip_own_outputs: p.output_to_original_dir,
        });

        // 已存在的输出会被 compress 跳过，预演必须跟着跳过，
        // 否则确认框里报的数字比实际处理的多。
        let mut items: Vec<PreviewItem> = Vec::new();
        let mut total_bytes = 0u64;
        let mut skipped = 0usize;
        for f in &files {
            let out = output_path(&f.path, p, &root);
            if out.exists() {
                skipped += 1;
                continue;
            }
            total_bytes += f.size;
            items.push(PreviewItem {
                path: out,
                bytes: f.size,
                action: PreviewAction::Overwrite,
            });
        }

        let own_note = if skipped_own_outputs > 0 {
            format!("；忽略 {skipped_own_outputs} 个已压缩产物")
        } else {
            String::new()
        };

        let summary = if items.is_empty() {
            format!(
                "没有需要压缩的视频（阈值 {:.0} MB，跳过 {skipped} 个已存在{own_note}）",
                p.min_size_mb
            )
        } else {
            let mut s = format!(
                "将压缩 {} 个视频，输入共 {:.1} MB",
                items.len(),
                total_bytes as f64 / 1024.0 / 1024.0
            );
            if skipped > 0 {
                s.push_str(&format!("；跳过 {skipped} 个已存在的输出"));
            }
            s.push_str(&own_note);
            if !p.keep_original {
                s.push_str("；完成后替换原文件");
            }
            s
        };

        Ok(Preview {
            summary,
            items,
            total_bytes,
        })
    }

    /// 扫描：列出将处理的视频文件（只读）。
    fn scan(&self, p: &Params) -> Result<Value> {
        let folders = p.active_folders();
        if folders.is_empty() {
            return Err(PluginError::invalid("sourceFolders", "请至少添加一个源文件夹"));
        }

        let min_bytes = (p.min_size_mb * 1024.0 * 1024.0) as u64;
        let root = output_root(p, &folders);
        let ScanResult {
            files,
            skipped_own_outputs,
        } = scan(&ScanSpec {
            folders: &folders,
            recursive: p.recursive,
            min_size_bytes: min_bytes,
            output_dir: Some(root.as_path()),
            skip_own_outputs: p.output_to_original_dir,
        });

        let total_size: u64 = files.iter().map(|f| f.size).sum();

        let items: Vec<Value> = files.iter().map(|f| {
            json!({
                "path": f.path,
                "sizeMB": format!("{:.1}", f.size as f64 / 1024.0 / 1024.0),
            })
        }).collect();

        Ok(json!({
            "fileCount": items.len(),
            "totalSizeMB": format!("{:.1}", total_size as f64 / 1024.0 / 1024.0),
            // 被当作"我们自己的产物"跳过的数量：用户看到 3 个文件却只压 1 个时，
            // 这个数字能解释为什么（避免以为是 bug）
            "skippedOwnOutput": skipped_own_outputs,
            "files": items,
        }))
    }

    /// 批量压缩主入口。
    fn compress(&self, p: &Params) -> Result<Value> {
        let folders = p.active_folders();
        if folders.is_empty() {
            return Err(PluginError::invalid("sourceFolders", "请至少添加一个源文件夹"));
        }

        // 重置取消标志与进度
        self.cancel.store(false, Ordering::Relaxed);
        self.progress.store(0, Ordering::Relaxed);

        let min_bytes = (p.min_size_mb * 1024.0 * 1024.0) as u64;
        let root = output_root(p, &folders);
        let ScanResult {
            files,
            skipped_own_outputs,
        } = scan(&ScanSpec {
            folders: &folders,
            recursive: p.recursive,
            min_size_bytes: min_bytes,
            output_dir: Some(root.as_path()),
            // 产物与原件同目录时，`*_compressed` 必须排除，否则会压出
            // `xxx_compressed_compressed.mp4`（实测踩到的重复压缩）
            skip_own_outputs: p.output_to_original_dir,
        });

        if files.is_empty() {
            let mut message = "没有找到符合条件的视频文件".to_string();
            if skipped_own_outputs > 0 {
                message.push_str(&format!(
                    "（已忽略 {skipped_own_outputs} 个此前的压缩产物）"
                ));
            }
            return Ok(json!({
                "status": "done",
                "message": message,
                "total": 0,
                "success": 0,
                "skipped": 0,
                "failed": 0,
                "ignoredOwnOutput": skipped_own_outputs,
                "results": [],
            }));
        }

        // 只在真的要往外写时才建目录；输出到原目录时建一个空的 compressed_output 只会误导人
        if !p.output_to_original_dir {
            let _ = std::fs::create_dir_all(&root);
        }

        let total = files.len();
        let mut success_count = 0u32;
        let mut skipped_count = 0u32;
        let mut failed_count = 0u32;
        let mut results: Vec<Value> = Vec::new();

        for (idx, file) in files.iter().enumerate() {
            if self.cancel.load(Ordering::Relaxed) {
                break;
            }

            let out = output_path(&file.path, p, &root);

            // 跳过已存在
            if out.exists() {
                skipped_count += 1;
                results.push(json!({
                    "index": idx + 1,
                    "file": file.path.file_name().unwrap_or_default().to_string_lossy(),
                    "status": "skipped",
                    "reason": "已存在",
                }));
                continue;
            }

            let (ok, msg, orig_sz, comp_sz) = compress_one(
                &file.path, &out, p, &self.cancel, &self.progress,
            );

            // 删除原文件（如果配置不保留）
            if ok && !p.keep_original && comp_sz > 0 {
                if p.output_to_original_dir && out.to_string_lossy().ends_with("_compressed.mp4") {
                    // 替换原文件
                    let _ = std::fs::rename(&out, &file.path);
                } else {
                    let _ = std::fs::remove_file(&file.path);
                }
            }

            if ok { success_count += 1; } else { failed_count += 1; }

            results.push(json!({
                "index": idx + 1,
                "file": file.path.file_name().unwrap_or_default().to_string_lossy(),
                "status": if ok { "ok" } else { "fail" },
                "message": msg,
                "sizeBeforeMB": format!("{:.1}", orig_sz as f64 / 1024.0 / 1024.0),
                "sizeAfterMB": if comp_sz > 0 { Some(format!("{:.1}", comp_sz as f64 / 1024.0 / 1024.0)) } else { None },
                "savedPercent": if ok && orig_sz > 0 && comp_sz > 0 {
                    Some(format!("{:.1}", (1.0 - comp_sz as f64 / orig_sz as f64) * 100.0))
                } else { None },
            }));

            // 更新总体进度（基于文件数）
            let overall_pct = ((idx + 1) * 100 / total.max(1)) as u8;
            self.progress.store(overall_pct, Ordering::Relaxed);
        }

        let cancelled = self.cancel.load(Ordering::Relaxed);

        Ok(json!({
            "status": if cancelled { "cancelled" } else { "done" },
            "total": total,
            "success": success_count,
            "skipped": skipped_count,
            "failed": failed_count,
            "results": results,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_id_matches() {
        assert_eq!(MANIFEST.id, "video-compressor");
        assert_eq!(MANIFEST.actions.len(), 4);
        let names: Vec<&str> = MANIFEST.actions.iter().map(|a| a.name).collect();
        assert!(names.contains(&"scan"));
        assert!(names.contains(&"compress"));
        assert!(names.contains(&"cancel"));
        assert!(names.contains(&"progress"));
    }

    /// 回归测试：编码选项必须出现在 -i 之后，否则 ffmpeg 以 -22（EINVAL）退出。
    #[test]
    fn ffmpeg_input_precedes_codec_options() {
        let p = Params::default();
        let args = build_command_args(&p, Path::new("in.mp4"), Path::new("out.mp4"));
        let i_pos = args.iter().position(|a| a == "-i").expect("缺少 -i");
        let cv_pos = args.iter().position(|a| a == "-c:v").expect("缺少 -c:v");
        let out_pos = args.iter().rposition(|a| a.contains("out.mp4")).expect("缺少输出");
        assert!(i_pos < cv_pos, "编码选项不得出现在 -i 之前: {args:?}");
        assert!(cv_pos < out_pos, "编码选项必须在输出路径之前: {args:?}");
        assert_eq!(args[0], "-y");
    }

    /// 回归测试：ffmpeg 进度行以 \r 结尾（无换行），\n 分帧的读法会让进度
    /// 永远停在 0。必须按 \r/\n 双分隔符分帧。
    #[test]
    fn progress_parsed_from_cr_framed_output() {
        let re = regex::Regex::new(r"time=(\d+):(\d+):(\d+\.\d+)").unwrap();
        let dur_re = regex::Regex::new(r"Duration:\s*(\d+):(\d+):(\d+\.\d+)").unwrap();
        let progress = AtomicU8::new(0);
        let mut local_duration = 0.0f64;
        let mut pending: Vec<u8> = Vec::new();

        // 模拟 ffmpeg 真实输出：banner + \r 刷新的进度行，跨两次 read
        feed_ffmpeg_output(
            b"ffmpeg version 6.0\nInput #0 ...\n  Duration: 00:01:00.00,\r",
            &mut pending, &re, &dur_re, &mut local_duration, &progress,
        );
        assert_eq!(local_duration, 60.0, "时长应从 \\r 分帧的 Duration 行解析");

        // 进度行跨 chunk 到达
        feed_ffmpeg_output(
            b"frame= 10 fps=8 q=28.0 size= 256kB time=00:00:30.00 bitrate= 64.0kbits/s\r",
            &mut pending, &re, &dur_re, &mut local_duration, &progress,
        );
        assert_eq!(progress.load(Ordering::Relaxed), 50, "30s/60s 应为 50%");

        // 不完整的行留到下一轮
        feed_ffmpeg_output(
            b"frame= 20 time=00:00:4",
            &mut pending, &re, &dur_re, &mut local_duration, &progress,
        );
        assert_eq!(progress.load(Ordering::Relaxed), 50, "不完整行不应生效");
        feed_ffmpeg_output(
            b"5.00 bitrate=1k\r",
            &mut pending, &re, &dur_re, &mut local_duration, &progress,
        );
        assert_eq!(progress.load(Ordering::Relaxed), 75, "拼接后 45s/60s 应为 75%");
    }

    #[test]
    fn schema_is_valid_json() {
        let parsed: Value = serde_json::from_str(MANIFEST.config_schema).unwrap();
        assert_eq!(parsed["type"], "object");
        // 关键字段存在
        assert!(parsed["properties"]["sourceFolders"].is_object());
        assert!(parsed["properties"]["crf"].is_object());
        assert!(parsed["properties"]["gpuMode"].is_object());
    }

    #[test]
    fn params_defaults() {
        let p: Params = serde_json::from_value(json!({})).unwrap();
        assert_eq!(p.crf, 23);
        assert_eq!(p.preset, "medium");
        assert_eq!(p.codec, "libx264");
        assert_eq!(p.gpu_mode, "cpu");
        assert!(p.recursive);
        assert!(p.keep_original);
        assert!(p.output_to_original_dir);
    }

    #[test]
    fn parse_time_cap_correct() {
        let re = regex::Regex::new(r"time=(\d+):(\d+):(\d+\.\d+)").unwrap();
        let cap = re.captures("time=01:23:45.67").unwrap();
        assert!((parse_time_cap(&cap) - 5025.67).abs() < 0.01);
    }

    #[test]
    fn resolution_parsing() {
        let p = Params { resolution: "720p".into(), ..Default::default() };
        assert_eq!(p.resolution_wh(), Some((1280, 720)));

        let p2 = Params { resolution: "none".into(), ..Default::default() };
        assert_eq!(p2.resolution_wh(), None);
    }

    #[test]
    fn nvenc_detection() {
        let cpu = Params { gpu_mode: "cpu".into(), ..Default::default() };
        assert!(!cpu.is_nvenc());

        let gpu = Params { gpu_mode: "h264_nvenc".into(), ..Default::default() };
        assert!(gpu.is_nvenc());
    }

    #[test]
    fn video_extension_detection() {
        assert!(is_video(Path::new("test.mp4")), "mp4 should be video");
        assert!(is_video(Path::new("test.MKV")), "MKV should be video (case insensitive)");
        assert!(!is_video(Path::new("test.txt")), "txt should not be video");
        assert!(!is_video(Path::new("noext")), "no extension should not be video");
        // 直接检查扩展名列表
        assert!(VIDEO_EXTENSIONS.contains(&"mp4"));
        assert!(VIDEO_EXTENSIONS.contains(&"mkv"));
        assert!(!VIDEO_EXTENSIONS.contains(&"txt"));
    }

    #[test]
    fn empty_folders_error() {
        let p = VideoCompressor::default();
        let err = p.scan(&Params::default()).unwrap_err();
        assert_eq!(err.exit_code(), 2);
    }

    #[test]
    fn build_ffmpeg_args_cpu() {
        let p = Params::default();
        let args = build_ffmpeg_args(&p);
        let joined = args.join(" ");
        assert!(joined.contains("-c:v libx264"));
        assert!(joined.contains("-crf 23"));
        assert!(joined.contains("-preset medium"));
        assert!(joined.contains("-movflags +faststart"));
        // 不应有 NVENC 参数
        assert!(!joined.contains("-rc constqp"));
    }

    #[test]
    fn build_ffmpeg_args_nvenc() {
        let p = Params { gpu_mode: "hevc_nvenc".into(), crf: 20, ..Default::default() };
        let args = build_ffmpeg_args(&p);
        let joined = args.join(" ");
        assert!(joined.contains("-c:v hevc_nvenc"));
        assert!(joined.contains("-rc constqp"));
        assert!(joined.contains("-cq 20"));
        assert!(joined.contains("-pix_fmt yuv420p")); // H.265 强制 yuv420p
    }

    #[test]
    fn output_path_to_original_dir() {
        let input = Path::new("C:/Videos/movie.mp4");
        let p = Params { output_to_original_dir: true, ..Default::default() };
        let out = output_path(input, &p, Path::new("C:/Output"));
        assert_eq!(out, Path::new("C:/Videos/movie_compressed.mp4"));
    }

    #[test]
    fn output_path_external_dir_flat() {
        let input = Path::new("C:/Videos/sub/movie.mp4");
        let p = Params {
            output_to_original_dir: false,
            keep_structure: false,
            ..Default::default()
        };
        let out = output_path(input, &p, Path::new("C:/Output"));
        assert_eq!(out, Path::new("C:/Output/movie.mp4"));
    }

    // ── preview()：复用扫描，且必须零副作用 ──

    fn temp_dir(name: &str) -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 建一个"源目录 + 输出目录"的 Params（阈值 0，输出到外部目录并平铺）。
    fn params_for(src: &Path, out: &Path) -> Params {
        Params {
            source_folders: vec![SourceFolder {
                path: src.to_string_lossy().into_owned(),
                enabled: true,
            }],
            output_folder: out.to_string_lossy().into_owned(),
            output_to_original_dir: false,
            keep_structure: false,
            min_size_mb: 0.0,
            ..Default::default()
        }
    }

    #[test]
    fn preview_only_compresses_files_for_compress() {
        let p = VideoCompressor::default();
        for name in ["scan", "cancel", "progress"] {
            let pv = p.preview(name, json!({})).unwrap();
            assert!(pv.items.is_empty(), "{name} 是只读动作，不应列文件");
            assert_eq!(pv.total_bytes, 0);
        }
    }

    #[test]
    fn preview_reports_count_and_bytes_without_side_effects() {
        let src = temp_dir("vc-preview-src");
        let out = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join("vc-preview-out");
        let _ = std::fs::remove_dir_all(&out);

        std::fs::write(src.join("a.mp4"), vec![0u8; 2048]).unwrap();
        std::fs::write(src.join("b.mkv"), vec![0u8; 1024]).unwrap();
        std::fs::write(src.join("note.txt"), b"ignore me").unwrap();

        let p = VideoCompressor::default();
        let pv = p.preview_compress(&params_for(&src, &out)).unwrap();

        assert_eq!(pv.items.len(), 2, "只应列出视频：{:?}", pv.items);
        assert_eq!(pv.total_bytes, 3072);
        assert_eq!(pv.items[0].path, out.join("a.mp4"));
        assert!(matches!(pv.items[0].action, PreviewAction::Overwrite));
        assert!(pv.summary.contains("将压缩 2 个视频"), "{}", pv.summary);
        // 关键契约：预演不得创建输出目录
        assert!(!out.exists(), "preview 创建了输出目录，违反零副作用契约");
    }

    #[test]
    fn preview_skips_existing_outputs() {
        let src = temp_dir("vc-preview-skip-src");
        let out = temp_dir("vc-preview-skip-out");

        std::fs::write(src.join("a.mp4"), vec![0u8; 2048]).unwrap();
        std::fs::write(src.join("b.mp4"), vec![0u8; 1024]).unwrap();
        // a 的输出已存在 → 实跑会跳过，预演也必须跳过
        std::fs::write(out.join("a.mp4"), b"exists").unwrap();

        let pv = VideoCompressor::default()
            .preview_compress(&params_for(&src, &out))
            .unwrap();

        assert_eq!(pv.items.len(), 1, "{:?}", pv.items);
        assert_eq!(pv.items[0].path, out.join("b.mp4"));
        assert_eq!(pv.total_bytes, 1024);
        assert!(pv.summary.contains("跳过 1 个"), "{}", pv.summary);
    }

    #[test]
    fn preview_without_folders_is_empty_not_error() {
        let pv = VideoCompressor::default()
            .preview_compress(&Params::default())
            .unwrap();
        assert!(pv.items.is_empty());
        assert_eq!(pv.total_bytes, 0);
        assert!(pv.summary.contains("源文件夹"), "{}", pv.summary);
    }

    // ── 重复压缩：不能把上一轮的产物当输入（用户截图里的
    //    `0923_compressed_compressed.mp4` 就是这么来的）──

    #[test]
    fn own_output_detection() {
        assert!(is_own_output(Path::new("C:/v/0923_compressed.mp4")));
        assert!(is_own_output(Path::new("C:/v/0923_COMPRESSED.MP4")));
        assert!(!is_own_output(Path::new("C:/v/0923.mp4")));
        // 只在结尾才算，中间出现不算
        assert!(!is_own_output(Path::new("C:/v/compressed_0923.mp4")));
    }

    #[test]
    fn scan_skips_previous_outputs_in_same_dir() {
        let src = temp_dir("vc-dedupe-src");
        std::fs::write(src.join("0923.mp4"), vec![0u8; 2048]).unwrap();
        std::fs::write(src.join("0923_compressed.mp4"), vec![0u8; 1024]).unwrap();

        let out = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join("vc-dedupe-out");

        let pv = VideoCompressor::default()
            .preview_compress(&Params {
                source_folders: vec![SourceFolder {
                    path: src.to_string_lossy().into_owned(),
                    enabled: true,
                }],
                output_folder: out.to_string_lossy().into_owned(),
                output_to_original_dir: true,
                min_size_mb: 0.0,
                ..Default::default()
            })
            .unwrap();

        // 只有一个待压文件：0923.mp4 → 0923_compressed.mp4，而它已存在 → 跳过
        assert!(pv.items.is_empty(), "不该再压已存在的产物: {:?}", pv.items);
        assert!(pv.summary.contains("已压缩产物") || pv.summary.contains("已存在"), "{}", pv.summary);
    }

    #[test]
    fn scan_ignores_output_directory_inside_source() {
        let src = temp_dir("vc-outdir-src");
        let out = src.join("compressed_output");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(src.join("a.mp4"), vec![0u8; 2048]).unwrap();
        std::fs::write(out.join("a_compressed.mp4"), vec![0u8; 1024]).unwrap();

        let spec = ScanSpec {
            folders: &[src.to_str().unwrap()],
            recursive: true,
            min_size_bytes: 0,
            output_dir: Some(out.as_path()),
            // 输出到独立目录时后缀判断关掉，这里单测"输出目录整个不进"
            skip_own_outputs: false,
        };
        let result = scan(&spec);
        assert_eq!(result.files.len(), 1, "{:?}", result.files);
        assert!(result.files[0].path.ends_with("a.mp4"));
    }

    #[test]
    fn scan_dedupes_overlapping_source_folders() {
        let src = temp_dir("vc-overlap-src");
        std::fs::write(src.join("a.mp4"), vec![0u8; 2048]).unwrap();
        let sub = src.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("b.mp4"), vec![0u8; 2048]).unwrap();

        let spec = ScanSpec {
            // 父目录 + 子目录同时配进来
            folders: &[src.to_str().unwrap(), sub.to_str().unwrap()],
            recursive: true,
            min_size_bytes: 0,
            output_dir: None,
            skip_own_outputs: true,
        };
        let result = scan(&spec);
        assert_eq!(result.files.len(), 2, "重复路径应去重: {:?}", result.files);
    }
}
