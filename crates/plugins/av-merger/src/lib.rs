//! 音视频合并 —— 把「视频的画面 + 音频的声音」合成一个文件。
//!
//! 来源是旧脚本 `合并音视频.py`（ffmpeg 一行命令 + 进度条），但**没有**移植它的
//! 交互式菜单和 `Documents\av_merger_config.ini`：配置走插件自己的 config.json，
//! 入口是工具箱的 GUI 与 CLI。
//!
//! 两种输入形态（`mode`）：
//!
//! | 模式 | 输入 | 用途 |
//! |---|---|---|
//! | `pair` | 一个视频 + 一个音频 | 临时合一条 |
//! | `folder` | 两个目录，按文件名或顺序配对 | 录播批量补音轨 |
//!
//! 四条关键约束（改之前先读）：
//!
//! 1. **`-i` 必须在编码选项之前**：FFmpeg 的语法是 `[全局] -i 输入 [输出选项] 输出`，
//!    把 `-c:v` 放到 `-i` 之前会被当成输入选项，直接 EINVAL（退出码 -22）。
//!    video-compressor 踩过，这里用 `ffmpeg_input_precedes_codec_options` 钉住。
//! 2. **进度行以 `\r` 结尾且不带换行**：`BufReader::lines()` 只认 `\n`，进度会永远 0。
//!    必须按 `\r` / `\n` 双分隔符分帧（有回归测试）。
//! 3. **必须显式 `-map`**：不写的话 ffmpeg 会从输入 0 里同时挑音频，
//!    于是"合并"出来的文件里还是原视频的声音，用户以为没生效。
//! 4. **自己的产物不进输入**：输出默认落在视频旁边、名字带 `_merged`，
//!    下一轮扫描必须跳过它，否则会拿合成文件当视频再合一遍（video-compressor 的
//!    `*_compressed_compressed` 就是同一个坑）。

use plugin_api::{
    Action, Category, Concurrency, Manifest, Plugin, PluginCtx, PluginError, PluginState, Preview,
    PreviewAction, PreviewItem, Result,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

/// xtask 已在 `registry.rs` 里插入 `plugins.push(av_merger::plugin());`
pub fn plugin() -> Box<dyn Plugin> {
    Box::new(AvMerger::default())
}

static MANIFEST: Manifest = Manifest {
    id: "av-merger",
    name: "音视频合并",
    version: env!("CARGO_PKG_VERSION"),
    category: Category::Media,
    icon: "av-merger.svg",
    concurrency: Concurrency::Exclusive,
    autostart: false,
    daemon: false,
    actions: &[
        Action { name: "scan", label: "扫描配对", danger: false, requires_host: false },
        Action { name: "merge", label: "开始合并", danger: true, requires_host: false },
        Action { name: "cancel", label: "取消合并", danger: false, requires_host: false },
        // 不渲染成按钮（前端过滤），仅供合并期间轮询进度。
        Action { name: "progress", label: "查询进度", danger: false, requires_host: false },
    ],
    config_schema: include_str!("../schema.json"),
};

// ─────────────────────── 配置 ───────────────────────

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Params {
    /// `pair` = 单对文件；`folder` = 成对目录
    #[serde(default = "default_mode")]
    mode: String,
    #[serde(default)]
    video_file: String,
    #[serde(default)]
    audio_file: String,
    #[serde(default)]
    output_name: String,
    #[serde(default)]
    video_dir: String,
    #[serde(default)]
    audio_dir: String,
    /// `name` = 按文件名配对；`order` = 两边排序后按序号配对
    #[serde(default = "default_match")]
    match_by: String,
    #[serde(default)]
    output_folder: String,
    #[serde(default = "default_video_codec")]
    video_codec: String,
    #[serde(default = "default_audio_codec")]
    audio_codec: String,
    #[serde(default = "default_audio_bitrate")]
    audio_bitrate: String,
    #[serde(default = "default_true")]
    shortest: bool,
    #[serde(default = "default_true")]
    overwrite: bool,
    #[serde(default)]
    recursive: bool,
}

/// 手写 `Default`：`#[derive(Default)]` 不走 serde 的 `default = "fn"`，
/// 两边不一致会让"CLI 传 {}"与"GUI 新建表单"出现两套默认值。
impl Default for Params {
    fn default() -> Self {
        Self {
            mode: default_mode(),
            video_file: String::new(),
            audio_file: String::new(),
            output_name: String::new(),
            video_dir: String::new(),
            audio_dir: String::new(),
            match_by: default_match(),
            output_folder: String::new(),
            video_codec: default_video_codec(),
            audio_codec: default_audio_codec(),
            audio_bitrate: default_audio_bitrate(),
            shortest: true,
            overwrite: true,
            recursive: false,
        }
    }
}

fn default_mode() -> String { "pair".into() }
fn default_match() -> String { "name".into() }
fn default_video_codec() -> String { "copy".into() }
fn default_audio_codec() -> String { "aac".into() }
fn default_audio_bitrate() -> String { "192k".into() }
fn default_true() -> bool { true }

impl Params {
    fn is_folder_mode(&self) -> bool {
        self.mode == "folder"
    }
}

// ─────────────────────── 插件状态 ───────────────────────

struct AvMerger {
    cancel: Arc<AtomicBool>,
    /// 0–100 的整段进度（不是单个文件的）
    progress: Arc<AtomicU8>,
}

impl Default for AvMerger {
    fn default() -> Self {
        Self {
            cancel: Arc::new(AtomicBool::new(false)),
            progress: Arc::new(AtomicU8::new(0)),
        }
    }
}

impl Plugin for AvMerger {
    fn manifest(&self) -> &Manifest { &MANIFEST }

    fn state(&self) -> PluginState { PluginState::Stopped }

    fn start(&self, _ctx: PluginCtx) -> Result<()> { Ok(()) }

    fn stop(&self) -> Result<()> {
        self.cancel.store(true, Ordering::Relaxed);
        Ok(())
    }

    fn action(&self, name: &str, args: Value) -> Result<Value> {
        match name {
            "scan" => {
                let p = parse_args(args)?;
                self.scan(&p)
            }
            "merge" => {
                let p = parse_args(args)?;
                self.merge(&p)
            }
            "cancel" => {
                self.cancel.store(true, Ordering::Relaxed);
                Ok(json!({"cancelled": true}))
            }
            "progress" => Ok(json!({
                "percent": self.progress.load(Ordering::Relaxed),
            })),
            other => Err(PluginError::invalid("action", format!("未知动作 `{other}`"))),
        }
    }

    fn preview(&self, name: &str, args: Value) -> Result<Preview> {
        // 只有 merge 会动文件；scan/cancel/progress 都是只读或纯内存动作。
        if name != "merge" {
            return Ok(Preview {
                summary: "只读动作，不修改任何文件".into(),
                items: Vec::new(),
                total_bytes: 0,
            });
        }
        self.preview_merge(&parse_args(args)?)
    }
}

fn parse_args(args: Value) -> Result<Params> {
    serde_json::from_value(args).map_err(|e| PluginError::invalid("args", e.to_string()))
}

// ─────────────────────── 配对计划 ───────────────────────

/// 一条待合并的任务。
#[derive(Debug, Clone, PartialEq)]
struct Job {
    video: PathBuf,
    audio: PathBuf,
    output: PathBuf,
}

/// 配对结果。`jobs` 之外的东西都要报给用户：**不硬凑**是这行的规矩，
/// 对不上就明说，别把人家的第 3 集配到第 7 集的音轨上。
#[derive(Debug, Default)]
struct Plan {
    jobs: Vec<Job>,
    /// 输出已存在且关闭了覆盖 → 跳过
    skipped_existing: Vec<PathBuf>,
    unpaired_videos: Vec<PathBuf>,
    unpaired_audios: Vec<PathBuf>,
}

const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "mkv", "mov", "avi", "webm", "flv", "m4v", "ts", "wmv", "mpg", "mpeg",
];
const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "aac", "m4a", "wav", "flac", "ogg", "opus", "wma", "ac3", "aiff",
];

/// 我们自己产出的后缀（`<名字>_merged.mp4`）。
const OWN_OUTPUT_SUFFIX: &str = "_merged";

fn has_ext(path: &Path, allowed: &[&str]) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| allowed.contains(&e.to_lowercase().as_str()))
        .unwrap_or(false)
}

fn is_video(path: &Path) -> bool {
    has_ext(path, VIDEO_EXTENSIONS)
}

fn is_audio(path: &Path) -> bool {
    has_ext(path, AUDIO_EXTENSIONS)
}

/// 是不是我们自己合并出来的文件。跟 video-compressor 的防重复压缩同源：
/// 输出默认落在视频旁边，下一次扫描不能再把它当输入。
fn is_own_output(path: &Path) -> bool {
    path.file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_lowercase().ends_with(OWN_OUTPUT_SUFFIX))
        .unwrap_or(false)
}

/// 配对用的键：文件名（不含扩展名）小写。
fn pair_key(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().trim().to_lowercase())
        .unwrap_or_default()
}

/// 收集目录下的文件（只收扩展名匹配的），按路径排序保证结果稳定。
fn list_media(dir: &Path, want_video: bool, recursive: bool, out: &mut Vec<PathBuf>) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            if recursive {
                list_media(&path, want_video, recursive, out);
            }
            continue;
        }
        // 自己的产物永远不算输入
        if is_own_output(&path) {
            continue;
        }
        let hit = if want_video { is_video(&path) } else { is_audio(&path) };
        if hit {
            out.push(path);
        }
    }
}

/// 按配置算出"要合并哪些、输出到哪"。scan / merge / preview 共用这一份逻辑，
/// 避免三处各写一遍、预演与实际对不上。
fn plan(p: &Params) -> Result<Plan> {
    if p.is_folder_mode() {
        plan_folder(p)
    } else {
        plan_pair(p)
    }
}

fn plan_pair(p: &Params) -> Result<Plan> {
    let video = p.video_file.trim();
    let audio = p.audio_file.trim();
    if video.is_empty() {
        return Err(PluginError::invalid(
            "videoFile",
            "单对模式需要选一个视频文件（或把「合并方式」改成成对目录）",
        ));
    }
    if audio.is_empty() {
        return Err(PluginError::invalid(
            "audioFile",
            "单对模式需要选一个音频文件（或把「合并方式」改成成对目录）",
        ));
    }

    let video = PathBuf::from(video);
    let audio = PathBuf::from(audio);
    if !video.is_file() {
        return Err(PluginError::invalid(
            "videoFile",
            format!("视频文件不存在：{}", video.display()),
        ));
    }
    if !audio.is_file() {
        return Err(PluginError::invalid(
            "audioFile",
            format!("音频文件不存在：{}", audio.display()),
        ));
    }

    let output = pair_output(p, &video, &audio)?;
    if output == video || output == audio {
        return Err(PluginError::invalid(
            "outputName",
            "输出文件不能覆盖输入的视频或音频，请换个名字",
        ));
    }

    let mut plan = Plan::default();
    push_job(&mut plan, Job { video, audio, output }, p);
    Ok(plan)
}

/// 单对模式的输出路径：`outputName` 优先，否则 `<视频名>_with_<音频名>.mp4`。
fn pair_output(p: &Params, video: &Path, audio: &Path) -> Result<PathBuf> {
    let name = p.output_name.trim();
    let file_name = if name.is_empty() {
        format!(
            "{}_with_{}.mp4",
            video.file_stem().unwrap_or_default().to_string_lossy(),
            audio.file_stem().unwrap_or_default().to_string_lossy()
        )
    } else if Path::new(name).extension().is_some() {
        name.to_string()
    } else {
        // 用户只写了名字：补一个和视频同名的容器扩展名（默认 mp4）
        format!("{name}.mp4")
    };

    // 只写名字时必须过滤路径穿越：`..\..\x.mp4` 不该把文件写到输出目录之外
    if file_name.contains('/') || file_name.contains('\\') || file_name.contains("..") {
        return Err(PluginError::invalid(
            "outputName",
            "输出文件名不能包含路径分隔符，请只写文件名（目录用「输出目录」选）",
        ));
    }

    let dir = output_root_for(p, video);
    Ok(dir.join(file_name))
}

/// 输出根目录：配了用配置，没配就写在视频旁边。
fn output_root_for(p: &Params, video: &Path) -> PathBuf {
    let configured = p.output_folder.trim();
    if configured.is_empty() {
        video.parent().unwrap_or(Path::new("")).to_path_buf()
    } else {
        PathBuf::from(configured)
    }
}

fn plan_folder(p: &Params) -> Result<Plan> {
    let video_dir = p.video_dir.trim();
    let audio_dir = p.audio_dir.trim();
    if video_dir.is_empty() {
        return Err(PluginError::invalid("videoDir", "成对目录模式需要选视频目录"));
    }
    if audio_dir.is_empty() {
        return Err(PluginError::invalid("audioDir", "成对目录模式需要选音频目录"));
    }
    let video_root = PathBuf::from(video_dir);
    let audio_root = PathBuf::from(audio_dir);
    if !video_root.is_dir() {
        return Err(PluginError::invalid(
            "videoDir",
            format!("视频目录不存在：{}", video_root.display()),
        ));
    }
    if !audio_root.is_dir() {
        return Err(PluginError::invalid(
            "audioDir",
            format!("音频目录不存在：{}", audio_root.display()),
        ));
    }

    let mut videos = Vec::new();
    let mut audios = Vec::new();
    list_media(&video_root, true, p.recursive, &mut videos);
    list_media(&audio_root, false, p.recursive, &mut audios);

    let mut plan = Plan::default();
    if videos.is_empty() || audios.is_empty() {
        plan.unpaired_videos = videos;
        plan.unpaired_audios = audios;
        return Ok(plan);
    }

    let pairs: Vec<(PathBuf, PathBuf)> = if p.match_by == "order" {
        let mut v = videos.clone();
        let mut a = audios.clone();
        v.sort_by_key(|p| p.file_name().map(|n| n.to_owned()));
        a.sort_by_key(|p| p.file_name().map(|n| n.to_owned()));
        let n = v.len().min(a.len());
        let leftover_v: Vec<PathBuf> = v.iter().skip(n).cloned().collect();
        let leftover_a: Vec<PathBuf> = a.iter().skip(n).cloned().collect();
        plan.unpaired_videos = leftover_v;
        plan.unpaired_audios = leftover_a;
        v.iter().take(n).cloned().zip(a.iter().take(n).cloned()).collect()
    } else {
        // 同名配对：一份音频只能配一条视频，重复的键留给用户看
        let mut by_key: HashMap<String, Vec<PathBuf>> = HashMap::new();
        for a in &audios {
            by_key.entry(pair_key(a)).or_default().push(a.clone());
        }
        let mut pairs = Vec::new();
        for v in &videos {
            let key = pair_key(v);
            match by_key.get_mut(&key).and_then(|list| (!list.is_empty()).then(|| list.remove(0))) {
                Some(audio) => pairs.push((v.clone(), audio)),
                None => plan.unpaired_videos.push(v.clone()),
            }
        }
        // 没被用掉的音频（包括重复同名）也列出来
        for list in by_key.into_values() {
            plan.unpaired_audios.extend(list);
        }
        pairs
    };

    for (video, audio) in pairs {
        let out = folder_output(p, &video_root, &video);
        if out == video {
            // 输出会盖掉输入：情况罕见（视频本身以 _merged 结尾时已被过滤），
            // 但宁可报错也不静默毁文件
            return Err(PluginError::invalid(
                "outputFolder",
                format!("输出路径与输入相同：{}", out.display()),
            ));
        }
        push_job(&mut plan, Job { video, audio, output: out }, p);
    }

    Ok(plan)
}

/// 成对目录模式的输出：`{输出目录}/<视频相对目录>/<视频名>_merged.mp4`。
///
/// 保留相对目录是为了递归时不同子目录里的同名文件不互相覆盖。
fn folder_output(p: &Params, video_root: &Path, video: &Path) -> PathBuf {
    let name = format!(
        "{}_merged.mp4",
        video.file_stem().unwrap_or_default().to_string_lossy()
    );
    let configured = p.output_folder.trim();
    if configured.is_empty() {
        return video.parent().unwrap_or(Path::new("")).join(name);
    }
    let out_root = PathBuf::from(configured);
    let rel_dir = video
        .strip_prefix(video_root)
        .ok()
        .and_then(|rel| rel.parent().map(Path::to_path_buf))
        .unwrap_or_default();
    out_root.join(rel_dir).join(name)
}

/// 入列：输出已存在且不允许覆盖时只记"跳过"，不进 jobs——
/// 这样预演里的数字与实跑完全一致。
fn push_job(plan: &mut Plan, job: Job, p: &Params) {
    if job.output.exists() && !p.overwrite {
        plan.skipped_existing.push(job.output);
        return;
    }
    plan.jobs.push(job);
}

// ─────────────────────── FFmpeg 封装 ───────────────────────

/// 组装 ffmpeg 参数：`-y -i 视频 -i 音频 [映射] [编码选项] 输出`。
///
/// 顺序是硬约束（见文件头第 1 条）：`-i` 之后才允许出现输出选项。
fn build_command_args(p: &Params, video: &Path, audio: &Path, output: &Path) -> Vec<String> {
    let mut args: Vec<String> = vec![
        // 已存在的输出在 plan 阶段就跳过了（overwrite=false），这里统一 -y
        "-y".into(),
        "-i".into(),
        video.to_string_lossy().into_owned(),
        "-i".into(),
        audio.to_string_lossy().into_owned(),
        // 显式映射：画面只取视频、声音只取音频
        "-map".into(),
        "0:v:0".into(),
        "-map".into(),
        "1:a:0".into(),
        "-c:v".into(),
        p.video_codec.clone(),
    ];

    if p.video_codec != "copy" {
        args.extend(["-preset".into(), "medium".into()]);
        if p.video_codec == "libx265" {
            // H.265 + 某些播放器/浏览器需要 yuv420p
            args.extend(["-pix_fmt".into(), "yuv420p".into()]);
        }
    }

    if p.audio_codec == "copy" {
        args.extend(["-c:a".into(), "copy".into()]);
    } else {
        args.extend(["-c:a".into(), p.audio_codec.clone()]);
        args.extend(["-b:a".into(), p.audio_bitrate.clone()]);
    }

    if p.shortest {
        args.push("-shortest".into());
    }

    // MP4/MOV 才认 faststart（其它容器加了会报错）
    if matches!(
        output.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).as_deref(),
        Some("mp4") | Some("m4v") | Some("mov")
    ) {
        args.extend(["-movflags".into(), "+faststart".into()]);
    }

    args.push(output.to_string_lossy().into_owned());
    args
}

/// 外部依赖检查。缺 ffmpeg 是环境问题（退出码 4），不是参数问题。
fn ensure_ffmpeg() -> Result<()> {
    match Command::new("ffmpeg")
        .arg("-version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
    {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(PluginError::env_missing(
            "找不到 ffmpeg",
            "安装 FFmpeg 并加入 PATH（winGet: winget install Gyan.FFmpeg），然后重开工具箱",
        )),
        Err(e) => Err(PluginError::env_missing(
            format!("无法启动 ffmpeg：{e}"),
            "检查杀毒软件是否拦了子进程，或 ffmpeg.exe 是否损坏",
        )),
    }
}

/// 用 ffprobe 取媒体时长（秒）。拿不到就 0，进度会退化成"按文件数"。
fn get_duration(input: &Path) -> f64 {
    let Ok(output) = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=noprint_wrappers=1:nokey=1",
        ])
        .arg(input)
        .output()
    else {
        return 0.0;
    };
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse::<f64>()
        .unwrap_or(0.0)
}

fn parse_time_cap(cap: &regex::Captures) -> f64 {
    let h: f64 = cap.get(1).and_then(|m| m.as_str().parse().ok()).unwrap_or(0.0);
    let m: f64 = cap.get(2).and_then(|m| m.as_str().parse().ok()).unwrap_or(0.0);
    let s: f64 = cap.get(3).and_then(|m| m.as_str().parse().ok()).unwrap_or(0.0);
    h * 3600.0 + m * 60.0 + s
}

/// 把"第 idx 个文件的 f 进度"折算成整段进度写进去。
fn store_overall(progress: &AtomicU8, idx: usize, total: usize, file_pct: f64) {
    let total = total.max(1) as f64;
    let overall = ((idx as f64 + file_pct / 100.0) / total * 100.0).clamp(0.0, 100.0);
    progress.store(overall as u8, Ordering::Relaxed);
}

/// 处理一行 ffmpeg 输出：必要时补时长，再按 `time=` 更新整段进度。
fn handle_ffmpeg_line(
    line: &str,
    re: &regex::Regex,
    dur_re: &regex::Regex,
    local_duration: &mut f64,
    progress: &AtomicU8,
    idx: usize,
    total: usize,
) {
    if *local_duration <= 0.0 {
        if let Some(cap) = dur_re.captures(line) {
            *local_duration = parse_time_cap(&cap);
        }
    }
    if let Some(cap) = re.captures(line) {
        if *local_duration > 0.0 {
            let current = parse_time_cap(&cap);
            let file_pct = ((current / *local_duration) * 100.0).clamp(0.0, 100.0);
            store_overall(progress, idx, total, file_pct);
        }
    }
}

/// 按 `\r` / `\n` 双分隔符分帧（ffmpeg 的进度行只有 `\r`，见文件头第 2 条）。
#[allow(clippy::too_many_arguments)]
fn feed_ffmpeg_output(
    data: &[u8],
    pending: &mut Vec<u8>,
    re: &regex::Regex,
    dur_re: &regex::Regex,
    local_duration: &mut f64,
    progress: &AtomicU8,
    idx: usize,
    total: usize,
) {
    pending.extend_from_slice(data);
    while let Some(pos) = pending.iter().position(|&b| b == b'\r' || b == b'\n') {
        let line_bytes: Vec<u8> = pending.drain(..=pos).collect();
        let line = String::from_utf8_lossy(&line_bytes[..pos]);
        handle_ffmpeg_line(&line, re, dur_re, local_duration, progress, idx, total);
    }
}

/// 失败时给用户看的错误尾巴：ffmpeg 真正的原因总在最后几行。
fn tail_lines(text: &str, max_lines: usize) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let start = lines.len().saturating_sub(max_lines);
    let mut out = lines[start..].join("\n");
    if out.chars().count() > 600 {
        out = out.chars().take(600).collect::<String>() + "…";
    }
    out
}

/// 合并一个文件。返回 (成功, 说明)。失败说明里带上 ffmpeg 的报错尾巴。
fn merge_one(
    job: &Job,
    p: &Params,
    cancel: &Arc<AtomicBool>,
    progress: &Arc<AtomicU8>,
    idx: usize,
    total: usize,
) -> Result<(bool, String)> {
    if let Some(parent) = job.output.parent() {
        std::fs::create_dir_all(parent).map_err(|e| PluginError::Io {
            message: format!("创建输出目录失败 {}: {e}", parent.display()),
        })?;
    }

    let duration = get_duration(&job.video);
    let args = build_command_args(p, &job.video, &job.audio, &job.output);

    let mut child = Command::new("ffmpeg")
        .args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| PluginError::env_missing(
            format!("无法启动 ffmpeg：{e}"),
            "安装 FFmpeg 并加入 PATH 后重试",
        ))?;

    let re = regex::Regex::new(r"time=(\d+):(\d+):(\d+\.\d+)").unwrap();
    let dur_re = regex::Regex::new(r"Duration:\s*(\d+):(\d+):(\d+\.\d+)").unwrap();

    let stderr = child.stderr.take();
    let cancel_reader = Arc::clone(cancel);
    let prog_reader = Arc::clone(progress);

    // 读线程同时做两件事：更新进度、留一份输出尾巴给失败信息
    let reader_handle = thread::spawn(move || {
        let mut buf = String::new();
        let Some(stderr) = stderr else { return buf };
        use std::io::Read;
        let mut reader = stderr;
        let mut pending: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 4096];
        let mut local_duration = duration;

        loop {
            if cancel_reader.load(Ordering::Relaxed) {
                break;
            }
            let n = match reader.read(&mut chunk) {
                Ok(0) => break,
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
                idx,
                total,
            );
            buf.push_str(&String::from_utf8_lossy(&chunk[..n]));
            // 只留最后一段，几百 MB 的日志不该堆在内存里
            if buf.len() > 64 * 1024 {
                let cut = buf.len() - 32 * 1024;
                buf = buf[cut..].to_string();
            }
        }
        buf
    });

    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = reader_handle.join();
            let _ = std::fs::remove_file(&job.output);
            return Ok((false, "已取消".into()));
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                let tail = reader_handle.join().unwrap_or_default();
                let size = std::fs::metadata(&job.output).map(|m| m.len()).unwrap_or(0);
                if status.success() && size > 0 {
                    return Ok((true, "完成".into()));
                }
                if status.success() && size == 0 {
                    return Ok((false, "ffmpeg 退出码为 0，但输出文件是空的".into()));
                }
                return Ok((
                    false,
                    format!(
                        "ffmpeg 失败（code {:?}）：{}",
                        status.code(),
                        tail_lines(&tail, 6)
                    ),
                ));
            }
            Ok(None) => {}
            Err(e) => {
                let _ = reader_handle.join();
                return Ok((false, format!("等待 ffmpeg 退出失败：{e}")));
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
}

// ─────────────────────── 动作实现 ───────────────────────

impl AvMerger {
    /// 危险动作预演：复用同一个 `plan()`，**不建目录、不调 ffmpeg**。
    fn preview_merge(&self, p: &Params) -> Result<Preview> {
        let plan = plan(p)?;

        let mut items = Vec::new();
        let mut total_bytes = 0u64;
        for job in &plan.jobs {
            let bytes = std::fs::metadata(&job.video).map(|m| m.len()).unwrap_or(0)
                + std::fs::metadata(&job.audio).map(|m| m.len()).unwrap_or(0);
            total_bytes += bytes;
            items.push(PreviewItem {
                path: job.output.clone(),
                bytes,
                action: PreviewAction::Overwrite,
            });
        }

        let mut summary = if items.is_empty() {
            "没有可合并的配对".to_string()
        } else {
            format!(
                "将合并 {} 对（视频 + 音频），输入共 {:.1} MB",
                items.len(),
                total_bytes as f64 / 1024.0 / 1024.0
            )
        };
        if !plan.skipped_existing.is_empty() {
            summary.push_str(&format!("；跳过 {} 个已存在的输出", plan.skipped_existing.len()));
        }
        if !plan.unpaired_videos.is_empty() || !plan.unpaired_audios.is_empty() {
            summary.push_str(&format!("；{}没有配对", unpaired_text(&plan)));
        }
        if p.video_codec != "copy" {
            summary.push_str("；画面将重新编码");
        }

        Ok(Preview {
            summary,
            items,
            total_bytes,
        })
    }

    /// 扫描配对（只读）：把"要合哪些、输出到哪、哪些没配上"列清楚。
    fn scan(&self, p: &Params) -> Result<Value> {
        let plan = plan(p)?;
        let pairs: Vec<Value> = plan
            .jobs
            .iter()
            .map(|j| {
                json!({
                    "video": j.video,
                    "audio": j.audio,
                    "output": j.output,
                    "outputExists": j.output.exists(),
                })
            })
            .collect();

        Ok(json!({
            "mode": if p.is_folder_mode() { "folder" } else { "pair" },
            "pairCount": pairs.len(),
            "pairs": pairs,
            "skippedExisting": plan.skipped_existing,
            "unpairedVideos": plan.unpaired_videos,
            "unpairedAudios": plan.unpaired_audios,
            "message": if pairs.is_empty() {
                "没有可合并的配对".to_string()
            } else {
                format!("配到 {} 对", pairs.len())
            },
        }))
    }

    /// 批量合并主入口。
    fn merge(&self, p: &Params) -> Result<Value> {
        let plan = plan(p)?;

        if plan.jobs.is_empty() {
            return Ok(json!({
                "status": "done",
                "message": empty_message(&plan, p),
                "total": 0,
                "success": 0,
                "skipped": plan.skipped_existing.len(),
                "failed": 0,
                "unpairedVideos": plan.unpaired_videos,
                "unpairedAudios": plan.unpaired_audios,
                "results": [],
            }));
        }

        ensure_ffmpeg()?;

        self.cancel.store(false, Ordering::Relaxed);
        self.progress.store(0, Ordering::Relaxed);

        let total = plan.jobs.len();
        let mut success = 0u32;
        let mut failed = 0u32;
        let mut results: Vec<Value> = Vec::new();
        let mut last_error = String::new();

        for (idx, job) in plan.jobs.iter().enumerate() {
            if self.cancel.load(Ordering::Relaxed) {
                break;
            }
            if job.output.exists() && !p.overwrite {
                // plan 之后才出现（并发/别的程序刚写了）——照样跳过
                results.push(json!({
                    "index": idx + 1,
                    "video": job.video,
                    "audio": job.audio,
                    "output": job.output,
                    "status": "skipped",
                    "message": "输出已存在",
                }));
                continue;
            }

            let (ok, message) = merge_one(job, p, &self.cancel, &self.progress, idx, total)?;
            if ok {
                success += 1;
                // 这一对走完，进度直接推到该文件末尾，避免最后一个文件停在 99%
                store_overall(&self.progress, idx, total, 100.0);
            } else {
                failed += 1;
                if message != "已取消" && last_error.is_empty() {
                    last_error = message.clone();
                }
            }

            results.push(json!({
                "index": idx + 1,
                "video": job.video,
                "audio": job.audio,
                "output": job.output,
                "status": if ok { "ok" } else if message == "已取消" { "cancelled" } else { "fail" },
                "message": message,
            }));
        }

        let cancelled = self.cancel.load(Ordering::Relaxed);

        // 全部失败就别返回 0 退出码：自动化脚本需要能判断这次到底成没成。
        if success == 0 && failed > 0 && !cancelled {
            return Err(PluginError::business(
                "MERGE_FAILED",
                format!("{total} 对全部合并失败"),
            )
            .with_hint(last_error));
        }

        if !cancelled {
            self.progress.store(100, Ordering::Relaxed);
        }

        Ok(json!({
            "status": if cancelled { "cancelled" } else { "done" },
            "total": total,
            "success": success,
            "skipped": plan.skipped_existing.len(),
            "failed": failed,
            "unpairedVideos": plan.unpaired_videos,
            "unpairedAudios": plan.unpaired_audios,
            "results": results,
        }))
    }
}

/// "3 个视频 / 1 个音频"——只报非零的那边，别写"0 个视频 / 1 个音频"。
fn unpaired_text(plan: &Plan) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !plan.unpaired_videos.is_empty() {
        parts.push(format!("{} 个视频", plan.unpaired_videos.len()));
    }
    if !plan.unpaired_audios.is_empty() {
        parts.push(format!("{} 个音频", plan.unpaired_audios.len()));
    }
    parts.join(" / ")
}

fn empty_message(plan: &Plan, p: &Params) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !plan.skipped_existing.is_empty() {
        parts.push(format!("{} 个输出已存在（按设置跳过）", plan.skipped_existing.len()));
    }
    if !plan.unpaired_videos.is_empty() || !plan.unpaired_audios.is_empty() {
        parts.push(format!("{}没有配上", unpaired_text(plan)));
    }
    if parts.is_empty() {
        return if p.is_folder_mode() {
            "两个目录里没找到能配对的文件".into()
        } else {
            "没有可合并的文件".into()
        };
    }
    format!("没有需要合并的文件：{}", parts.join("；"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn touch(path: &Path) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, b"x").unwrap();
    }

    fn pair_params(video: &Path, audio: &Path) -> Params {
        Params {
            mode: "pair".into(),
            video_file: video.to_string_lossy().into_owned(),
            audio_file: audio.to_string_lossy().into_owned(),
            ..Default::default()
        }
    }

    #[test]
    fn manifest_shape() {
        assert_eq!(MANIFEST.id, "av-merger");
        assert_eq!(MANIFEST.category.label(), "媒体");
        let names: Vec<&str> = MANIFEST.actions.iter().map(|a| a.name).collect();
        assert_eq!(names, vec!["scan", "merge", "cancel", "progress"]);
        // merge 会写文件 → 必须标危险，CLI 才会要 --yes
        assert!(MANIFEST.actions[1].danger);
        assert!(!MANIFEST.actions[0].danger);
    }

    #[test]
    fn schema_is_valid_json_and_has_key_fields() {
        let parsed: Value = serde_json::from_str(MANIFEST.config_schema).unwrap();
        assert_eq!(parsed["type"], "object");
        for key in ["mode", "videoFile", "audioFile", "videoDir", "audioDir", "overwrite"] {
            assert!(parsed["properties"][key].is_object(), "缺少字段 {key}");
        }
        // 有默认值的字段不能出现在 required 里：CLI 没保存过配置时传 `{}`
        assert!(parsed.get("required").is_none());
    }

    /// 回归：编码选项必须在两个 `-i` 之后，输出路径在最后。
    /// 顺序错了 ffmpeg 直接 EINVAL（退出码 -22），video-compressor 踩过。
    #[test]
    fn ffmpeg_input_precedes_codec_options() {
        let p = Params::default();
        let args = build_command_args(&p, Path::new("v.mp4"), Path::new("a.mp3"), Path::new("o.mp4"));
        assert_eq!(args[0], "-y");

        let first_i = args.iter().position(|a| a == "-i").unwrap();
        let second_i = args.iter().skip(first_i + 1).position(|a| a == "-i").unwrap() + first_i + 1;
        let cv = args.iter().position(|a| a == "-c:v").unwrap();
        let out = args.len() - 1;
        assert!(first_i < second_i && second_i < cv, "两个 -i 必须都在编码选项之前: {args:?}");
        assert!(cv < out, "编码选项必须在输出之前: {args:?}");
        assert_eq!(args[out], "o.mp4");
    }

    /// 必须显式 map：画面取输入 0、声音取输入 1，否则合并完还是原视频的声音。
    #[test]
    fn maps_video0_and_audio1() {
        let args = build_command_args(
            &Params::default(),
            Path::new("v.mp4"),
            Path::new("a.mp3"),
            Path::new("o.mp4"),
        );
        let joined = args.join(" ");
        assert!(joined.contains("-map 0:v:0"), "{joined}");
        assert!(joined.contains("-map 1:a:0"), "{joined}");
        assert!(joined.contains("-c:v copy"), "{joined}");
        assert!(joined.contains("-c:a aac"), "{joined}");
        assert!(joined.contains("-b:a 192k"), "{joined}");
        assert!(joined.contains("-shortest"), "{joined}");
        assert!(joined.contains("-movflags +faststart"), "{joined}");
    }

    /// 音频选"不重新编码"时不能带 -b:a（ffmpeg 会忽略，但更容易误导人）。
    #[test]
    fn audio_copy_has_no_bitrate() {
        let p = Params { audio_codec: "copy".into(), ..Default::default() };
        let joined = build_command_args(&p, Path::new("v.mp4"), Path::new("a.m4a"), Path::new("o.mp4"))
            .join(" ");
        assert!(joined.contains("-c:a copy"), "{joined}");
        assert!(!joined.contains("-b:a"), "{joined}");
    }

    /// 非 MP4 容器不加 faststart。
    #[test]
    fn faststart_only_for_mp4_family() {
        let p = Params::default();
        let mkv = build_command_args(&p, Path::new("v.mp4"), Path::new("a.mp3"), Path::new("o.mkv"))
            .join(" ");
        assert!(!mkv.contains("-movflags"), "{mkv}");
    }

    /// 重编码视频时才带 preset / pix_fmt。
    #[test]
    fn reencode_adds_preset_and_pixfmt() {
        let p = Params { video_codec: "libx265".into(), ..Default::default() };
        let joined = build_command_args(&p, Path::new("v.mp4"), Path::new("a.mp3"), Path::new("o.mp4"))
            .join(" ");
        assert!(joined.contains("-c:v libx265"), "{joined}");
        assert!(joined.contains("-preset medium"), "{joined}");
        assert!(joined.contains("-pix_fmt yuv420p"), "{joined}");

        let copy = build_command_args(&Params::default(), Path::new("v.mp4"), Path::new("a.mp3"), Path::new("o.mp4")).join(" ");
        assert!(!copy.contains("-preset"), "{copy}");
    }

    #[test]
    fn default_output_name_uses_both_stems() {
        let dir = temp_dir("avm-out-name");
        let video = dir.join("ep01.mp4");
        let audio = dir.join("ost.flac");
        touch(&video);
        touch(&audio);

        let plan = plan(&pair_params(&video, &audio)).unwrap();
        assert_eq!(plan.jobs.len(), 1);
        assert_eq!(plan.jobs[0].output, dir.join("ep01_with_ost.mp4"));
    }

    #[test]
    fn custom_output_name_gets_mp4_extension() {
        let dir = temp_dir("avm-out-custom");
        let video = dir.join("ep01.mp4");
        let audio = dir.join("ep01.mp3");
        let out = dir.join("out");
        touch(&video);
        touch(&audio);

        let p = Params {
            output_name: "我的成品".into(),
            output_folder: out.to_string_lossy().into_owned(),
            ..pair_params(&video, &audio)
        };
        let plan = plan(&p).unwrap();
        assert_eq!(plan.jobs[0].output, out.join("我的成品.mp4"));
    }

    /// 输出文件名里不许出现路径分隔符：这个字段只写文件名，
    /// 目录由「输出目录」决定（否则等于任意位置写文件）。
    #[test]
    fn output_name_rejects_path_separators() {
        let dir = temp_dir("avm-out-traversal");
        let video = dir.join("ep01.mp4");
        let audio = dir.join("ep01.mp3");
        touch(&video);
        touch(&audio);

        for bad in [r"..\..\evil.mp4", "sub/evil.mp4", "sub\\evil.mp4"] {
            let p = Params { output_name: bad.into(), ..pair_params(&video, &audio) };
            let err = plan(&p).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{bad} 应被拒绝");
            assert_eq!(err.to_payload().field.as_deref(), Some("outputName"));
        }
    }

    #[test]
    fn pair_mode_requires_both_files() {
        let p = Params { mode: "pair".into(), video_file: "v.mp4".into(), ..Default::default() };
        let err = plan(&p).unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert_eq!(err.to_payload().field.as_deref(), Some("audioFile"));
    }

    #[test]
    fn missing_input_file_is_invalid_params() {
        let dir = temp_dir("avm-missing");
        let p = pair_params(&dir.join("nope.mp4"), &dir.join("nope.mp3"));
        let err = plan(&p).unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(err.to_payload().message.contains("不存在"));
    }

    #[test]
    fn folder_mode_pairs_by_name_and_reports_unpaired() {
        let vdir = temp_dir("avm-folder-v");
        let adir = temp_dir("avm-folder-a");
        touch(&vdir.join("ep01.mp4"));
        touch(&vdir.join("ep02.mp4"));
        touch(&vdir.join("ep03.mp4"));
        touch(&adir.join("ep01.mp3"));
        touch(&adir.join("EP02.M4A")); // 大小写不敏感
        touch(&adir.join("other.mp3"));

        let p = Params {
            mode: "folder".into(),
            video_dir: vdir.to_string_lossy().into_owned(),
            audio_dir: adir.to_string_lossy().into_owned(),
            ..Default::default()
        };
        let plan = plan(&p).unwrap();
        assert_eq!(plan.jobs.len(), 2, "{:?}", plan.jobs);
        assert_eq!(plan.unpaired_videos.len(), 1);
        assert_eq!(plan.unpaired_videos[0].file_name().unwrap(), "ep03.mp4");
        assert_eq!(plan.unpaired_audios.len(), 1);
        assert_eq!(plan.unpaired_audios[0].file_name().unwrap(), "other.mp3");
        // 输出落在视频旁边，名字带 _merged
        assert_eq!(plan.jobs[0].output, vdir.join("ep01_merged.mp4"));
    }

    #[test]
    fn folder_mode_pairs_by_order() {
        let vdir = temp_dir("avm-order-v");
        let adir = temp_dir("avm-order-a");
        touch(&vdir.join("a.mp4"));
        touch(&vdir.join("b.mp4"));
        touch(&adir.join("x.mp3"));
        touch(&adir.join("y.mp3"));
        touch(&adir.join("z.mp3"));

        let p = Params {
            mode: "folder".into(),
            video_dir: vdir.to_string_lossy().into_owned(),
            audio_dir: adir.to_string_lossy().into_owned(),
            match_by: "order".into(),
            ..Default::default()
        };
        let plan = plan(&p).unwrap();
        assert_eq!(plan.jobs.len(), 2);
        assert_eq!(plan.jobs[0].video.file_name().unwrap(), "a.mp4");
        assert_eq!(plan.jobs[0].audio.file_name().unwrap(), "x.mp3");
        assert_eq!(plan.jobs[1].video.file_name().unwrap(), "b.mp4");
        assert_eq!(plan.jobs[1].audio.file_name().unwrap(), "y.mp3");
        assert_eq!(plan.unpaired_audios.len(), 1, "多出来的音频要列出来");
    }

    /// 我们的产物不能被当成输入（否则 `_merged_merged.mp4` 会一直滚下去）。
    #[test]
    fn own_outputs_are_not_inputs() {
        let vdir = temp_dir("avm-own-v");
        let adir = temp_dir("avm-own-a");
        touch(&vdir.join("ep01.mp4"));
        touch(&vdir.join("ep01_merged.mp4"));
        touch(&adir.join("ep01.mp3"));

        let p = Params {
            mode: "folder".into(),
            video_dir: vdir.to_string_lossy().into_owned(),
            audio_dir: adir.to_string_lossy().into_owned(),
            ..Default::default()
        };
        let plan = plan(&p).unwrap();
        assert_eq!(plan.jobs.len(), 1, "只应配对 ep01.mp4：{:?}", plan.jobs);
        assert!(is_own_output(Path::new("C:/v/ep01_merged.mp4")));
        assert!(is_own_output(Path::new("C:/v/EP01_MERGED.MP4")));
        assert!(!is_own_output(Path::new("C:/v/merged_ep01.mp4")));
    }

    /// 递归时输出保留相对目录，避免不同子目录的同名文件互相覆盖。
    #[test]
    fn recursive_output_keeps_relative_dir() {
        let vdir = temp_dir("avm-rec-v");
        let adir = temp_dir("avm-rec-a");
        let out = temp_dir("avm-rec-out");
        touch(&vdir.join("s1").join("ep01.mp4"));
        touch(&adir.join("s1").join("ep01.mp3"));

        let p = Params {
            mode: "folder".into(),
            video_dir: vdir.to_string_lossy().into_owned(),
            audio_dir: adir.to_string_lossy().into_owned(),
            output_folder: out.to_string_lossy().into_owned(),
            recursive: true,
            ..Default::default()
        };
        let plan = plan(&p).unwrap();
        assert_eq!(plan.jobs.len(), 1);
        assert_eq!(plan.jobs[0].output, out.join("s1").join("ep01_merged.mp4"));
    }

    /// 关掉覆盖时，已存在的输出只记跳过，不进 jobs —— 预演数字才会与实际一致。
    #[test]
    fn existing_output_skipped_when_overwrite_off() {
        let dir = temp_dir("avm-skip");
        let video = dir.join("ep01.mp4");
        let audio = dir.join("ep01.mp3");
        touch(&video);
        touch(&audio);
        touch(&dir.join("ep01_with_ep01.mp4"));

        let p = Params { overwrite: false, ..pair_params(&video, &audio) };
        let plan = plan(&p).unwrap();
        assert!(plan.jobs.is_empty());
        assert_eq!(plan.skipped_existing.len(), 1);
    }

    #[test]
    fn preview_is_read_only_and_summarizes() {
        let vdir = temp_dir("avm-pv-v");
        let adir = temp_dir("avm-pv-a");
        let out = vdir.join("merged_out");
        touch(&vdir.join("ep01.mp4"));
        touch(&adir.join("ep01.mp3"));

        let p = Params {
            mode: "folder".into(),
            video_dir: vdir.to_string_lossy().into_owned(),
            audio_dir: adir.to_string_lossy().into_owned(),
            output_folder: out.to_string_lossy().into_owned(),
            ..Default::default()
        };
        let pv = AvMerger::default().preview_merge(&p).unwrap();
        assert_eq!(pv.items.len(), 1);
        assert_eq!(pv.total_bytes, 2, "两个 1 字节的输入");
        assert!(pv.summary.contains("将合并 1 对"), "{}", pv.summary);
        // 关键契约：预演不得创建输出目录
        assert!(!out.exists(), "preview 创建了输出目录，违反零副作用契约");
    }

    #[test]
    fn preview_for_readonly_actions_has_no_items() {
        let p = AvMerger::default();
        for name in ["scan", "cancel", "progress"] {
            let pv = p.preview(name, json!({})).unwrap();
            assert!(pv.items.is_empty(), "{name} 不应列出文件");
        }
    }

    /// 进度行以 `\r` 结尾、跨 chunk 到达：必须能解析，且折算成整段进度。
    #[test]
    fn progress_parsed_from_cr_framed_output() {
        let re = regex::Regex::new(r"time=(\d+):(\d+):(\d+\.\d+)").unwrap();
        let dur_re = regex::Regex::new(r"Duration:\s*(\d+):(\d+):(\d+\.\d+)").unwrap();
        let progress = AtomicU8::new(0);
        let mut local_duration = 0.0f64;
        let mut pending: Vec<u8> = Vec::new();

        feed_ffmpeg_output(
            b"ffmpeg version 7.0\n  Duration: 00:01:00.00, start: 0.0\r",
            &mut pending, &re, &dur_re, &mut local_duration, &progress, 0, 2,
        );
        assert_eq!(local_duration, 60.0);

        feed_ffmpeg_output(
            b"frame=10 time=00:00:30.00 bitrate=64.0kbits/s\r",
            &mut pending, &re, &dur_re, &mut local_duration, &progress, 0, 2,
        );
        // 第一个文件（共 2 个）走到 50% → 整段 25%
        assert_eq!(progress.load(Ordering::Relaxed), 25);

        // 不完整行留到下一轮
        feed_ffmpeg_output(
            b"frame=20 time=00:00:4",
            &mut pending, &re, &dur_re, &mut local_duration, &progress, 1, 2,
        );
        assert_eq!(progress.load(Ordering::Relaxed), 25);
        feed_ffmpeg_output(
            b"5.00 bitrate=1k\r",
            &mut pending, &re, &dur_re, &mut local_duration, &progress, 1, 2,
        );
        // 第二个文件 45/60 = 75% → (1 + 0.75) / 2 = 87%
        assert_eq!(progress.load(Ordering::Relaxed), 87);
    }

    #[test]
    fn tail_lines_keeps_last_lines_only() {
        let text = "a\n\nb\nc\nd\n";
        assert_eq!(tail_lines(text, 2), "c\nd");
        assert_eq!(tail_lines("only", 5), "only");
    }

    #[test]
    fn unknown_action_is_invalid_params() {
        let e = AvMerger::default().action("nope", json!({})).unwrap_err();
        assert_eq!(e.exit_code(), 2);
    }

    /// 空目录跑 merge：不该报错（那是"没东西可做"，不是故障），
    /// 但要把"为什么没有"说清楚。
    #[test]
    fn merge_with_nothing_to_do_is_done_not_error() {
        let vdir = temp_dir("avm-empty-v");
        let adir = temp_dir("avm-empty-a");
        // 用 camelCase 的 JSON 走一遍：这就是 GUI / CLI 真正传进来的形状
        let args = json!({
            "mode": "folder",
            "videoDir": vdir.to_string_lossy(),
            "audioDir": adir.to_string_lossy(),
        });
        let out = AvMerger::default().action("merge", args).unwrap();
        assert_eq!(out["status"], "done");
        assert_eq!(out["total"], 0);
        assert!(out["message"].as_str().unwrap().contains("没找到"), "{out}");
    }
}
