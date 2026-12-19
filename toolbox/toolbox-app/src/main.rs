// 无条件使用 windows subsystem：GUI 应用不该附带控制台黑框。
// 代价是 stdout/stderr 无处可去，因此用 install_crash_handler 把 panic 落到文件。
// debug 构建保留控制台：panic 信息（含 backtrace）直接打到终端，便于复现闪退。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use plugin_api::{EventSink, LogLevel, PluginError, PluginEvent, PluginState};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::{Manager, State};
use toolbox_core::host::{PluginDetail, PluginHost, PluginInfo};
use toolbox_core::autostart::{AutostartState, LegacyEntry};
use toolbox_core::logging::{self, LogQuery, LogRecord};
use toolbox_core::scheduler::{Schedule, ScheduleStore, Scheduler};
use toolbox_core::settings::{AppSettings, SettingsStore};

/// 把 panic 写进 `%APPDATA%\WinToolbox\logs\crash.log`。
///
/// 没有控制台时，崩溃表现为"窗口凭空消失"，没有这个文件就完全无法排查。
fn install_crash_handler() {
    // 预创建日志目录：panic 时目录必须已存在，否则写不进去
    if let Ok(root) = toolbox_core::paths::data_root() {
        let _ = std::fs::create_dir_all(root.join("logs"));
    }

    std::panic::set_hook(Box::new(|info| {
        let mut text = String::new();
        text.push_str(&format!("time    : {:?}\n", std::time::SystemTime::now()));
        text.push_str(&format!("panic   : {info}\n"));
        if let Some(loc) = info.location() {
            text.push_str(&format!("location: {loc}\n"));
        }
        text.push('\n');

        if let Ok(root) = toolbox_core::paths::data_root() {
            let logs = root.join("logs");
            let _ = std::fs::create_dir_all(&logs);
            let _ = std::fs::write(logs.join("crash.log"), text.as_bytes());
        }
    }));
}

/// 跨 IPC 的错误形态。前端拿到的就是这几个字段，不用再解析字符串。
#[derive(Debug, Serialize)]
struct IpcError {
    code: String,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<String>,
    /// 出错的字段路径（如 `targets[0].title`）。界面据此把错误标到具体控件上，
    /// 而不是只在结果区丢一段文字。
    #[serde(skip_serializing_if = "Option::is_none")]
    field: Option<String>,
}

impl From<PluginError> for IpcError {
    fn from(e: PluginError) -> Self {
        let payload = e.to_payload();
        Self {
            code: payload.code,
            message: payload.message,
            hint: payload.hint,
            field: payload.field,
        }
    }
}

type IpcResult<T> = std::result::Result<T, IpcError>;

/// 把插件事件（进度、状态变更）推给前端。
///
/// 日志事件不在这里——`PluginHost` 在 `ctx()` 里用 `NamedSink` 就地把它们
/// 收进日志中心了，界面靠轮询 `logs_query` 查。高频日志走实时 IPC 会把
/// WebView 的通道打满。
struct GuiSink {
    app: tauri::AppHandle,
}

impl EventSink for GuiSink {
    fn emit(&self, event: PluginEvent) {
        use tauri::Emitter;
        // 前端没监听、或窗口正在重建时会失败；事件是旁路信息，不该影响后端
        if let Err(e) = self.app.emit("plugin-event", &event) {
            logging::debug("app", format!("推送插件事件失败: {e}"));
        }
    }
}

/// spawn_blocking 的 join 失败（任务 panic / 运行时关闭）统一转成 IPC 错误。
fn join_err(e: tauri::Error) -> IpcError {
    IpcError {
        code: "internal".into(),
        message: format!("动作执行线程异常: {e}"),
        hint: None,
        field: None,
    }
}

#[tauri::command]
fn doctor() -> Value {
    let checks = toolbox_core::env::doctor();
    let failed: Vec<&str> = checks
        .iter()
        .filter(|c| c.required && !c.ok)
        .map(|c| c.name)
        .collect();
    let optional_missing: Vec<&str> = checks
        .iter()
        .filter(|c| !c.required && !c.ok)
        .map(|c| c.name)
        .collect();

    json!({
        "healthy": failed.is_empty(),
        "failedRequired": failed,
        "optionalMissing": optional_missing,
        "checks": checks,
    })
}

#[tauri::command]
fn plugins_list(host: State<'_, Arc<PluginHost>>) -> Vec<PluginInfo> {
    host.list()
}

/// 可见顶层窗口列表。供 `window-picker` 富控件使用。
///
/// 不接收 host：这是纯系统查询，与插件状态无关，也不需要锁。
#[tauri::command]
fn list_windows() -> Vec<toolbox_win::WindowInfo> {
    toolbox_win::list_windows()
}

#[tauri::command]
fn plugin_detail(host: State<'_, Arc<PluginHost>>, id: String) -> IpcResult<PluginDetail> {
    host.detail(&id).map_err(Into::into)
}

#[tauri::command]
fn plugin_config_get(host: State<'_, Arc<PluginHost>>, id: String) -> IpcResult<Value> {
    host.config(&id).map_err(Into::into)
}

/// 外部写入配置：先按插件 schema 校验，再原子落盘，然后跑插件的"保存即应用"钩子。
///
/// 钩子可能写 INI、重启外部进程（几百毫秒），所以走阻塞线程池，别卡主事件循环。
#[tauri::command]
async fn plugin_config_set(
    host: State<'_, Arc<PluginHost>>,
    id: String,
    value: Value,
) -> IpcResult<()> {
    let host = Arc::clone(&host);
    tauri::async_runtime::spawn_blocking(move || {
        host.save_config(&id, &value).map_err(Into::into)
    })
    .await
    .map_err(join_err)?
}

/// 动作执行走阻塞线程池：视频压缩这类长动作曾把 Tauri 主事件循环
/// 冻结几十分钟（窗口拖不动、取消按钮无效）。同步命令在主线程上跑，
/// 所以必须 async + spawn_blocking。
///
/// PluginHost 不可 Clone（内含 Box<dyn Plugin>），因此用 Arc 注入。
#[tauri::command]
async fn plugin_run_action(
    host: State<'_, Arc<PluginHost>>,
    id: String,
    action: String,
    args: Value,
) -> IpcResult<Value> {
    let host = Arc::clone(&host);
    tauri::async_runtime::spawn_blocking(move || {
        host.run_action(&id, &action, args).map_err(Into::into)
    })
    .await
    .map_err(join_err)?
}

/// 危险动作预演（dry-run）。前端在弹「确认执行？」之前调它。
///
/// 走阻塞线程池：插件的 preview 可能要枚举几个目录（合并插件要扫描两个目录），
/// 同步命令会把主事件循环卡住。
#[tauri::command]
async fn plugin_preview(
    host: State<'_, Arc<PluginHost>>,
    id: String,
    action: String,
    args: Value,
) -> IpcResult<plugin_api::Preview> {
    let host = Arc::clone(&host);
    tauri::async_runtime::spawn_blocking(move || {
        host.preview(&id, &action, args).map_err(Into::into)
    })
    .await
    .map_err(join_err)?
}

/// 启动常驻插件（daemon: true）。同样走阻塞线程池：start 可能耗时
/// （创建线程、等待设备就绪），不能卡主事件循环。
#[tauri::command]
async fn plugin_start(host: State<'_, Arc<PluginHost>>, id: String) -> IpcResult<PluginState> {
    let host = Arc::clone(&host);
    tauri::async_runtime::spawn_blocking(move || host.start(&id).map_err(Into::into))
        .await
        .map_err(join_err)?
}

/// 停止常驻插件。
#[tauri::command]
async fn plugin_stop(host: State<'_, Arc<PluginHost>>, id: String) -> IpcResult<PluginState> {
    let host = Arc::clone(&host);
    tauri::async_runtime::spawn_blocking(move || host.stop(&id).map_err(Into::into))
        .await
        .map_err(join_err)?
}

// ─────────────────────── 日志中心 ───────────────────────

/// 前端的过滤条件。级别传字符串（`debug` / `info` / `warn` / `error`）；
/// 解析不出来就当没传——筛选器是界面工具栏，不该因为一个拼错的值报错。
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct LogFilter {
    min_level: Option<String>,
    source: Option<String>,
    text: Option<String>,
    /// 增量拉取：只要 seq 比它大的。
    after_seq: Option<u64>,
    limit: Option<usize>,
}

/// 一页日志 + 界面要的元信息（文件列表、占用、目录）。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LogPage {
    records: Vec<LogRecord>,
    last_seq: u64,
    total_bytes: u64,
    files: Vec<String>,
    dir: String,
}

fn parse_level(raw: Option<&String>) -> Option<LogLevel> {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("debug") => Some(LogLevel::Debug),
        Some("info") => Some(LogLevel::Info),
        Some("warn") => Some(LogLevel::Warn),
        Some("error") => Some(LogLevel::Error),
        _ => None,
    }
}

fn empty_page() -> LogPage {
    LogPage {
        records: Vec::new(),
        last_seq: 0,
        total_bytes: 0,
        files: Vec::new(),
        dir: String::new(),
    }
}

/// 查日志。纯内存读取（顺带 stat 几个文件算占用），同步命令即可，不必走阻塞池。
#[tauri::command]
fn logs_query(filter: Option<LogFilter>) -> LogPage {
    let Some(store) = logging::global() else {
        return empty_page();
    };
    let f = filter.unwrap_or_default();
    let query = LogQuery {
        min_level: parse_level(f.min_level.as_ref()),
        source: f.source,
        text: f.text,
        after_seq: f.after_seq,
        limit: f.limit,
    };

    LogPage {
        records: store.query(&query),
        last_seq: store.last_seq(),
        total_bytes: store.total_bytes(),
        files: store
            .file_paths()
            .iter()
            .map(|p| p.display().to_string())
            .collect(),
        dir: store.dir().display().to_string(),
    }
}

/// 从磁盘读历史日志（含轮转文件）。界面切到「历史文件」时用。
///
/// 走阻塞池：大文件读取 + JSON 解析是 IO 活，别占主线程。
#[tauri::command]
async fn logs_history(limit: Option<usize>) -> Vec<LogRecord> {
    let Some(store) = logging::global() else {
        return Vec::new();
    };
    let limit = limit.unwrap_or(500).clamp(1, 5000);
    tauri::async_runtime::spawn_blocking(move || store.read_history(limit))
        .await
        .unwrap_or_default()
}

// ─────────────────────── 设置（A7） ───────────────────────

/// 把背景图片加进 asset 协议白名单（A5）。
///
/// 只放行**设置里这一张图**，不用 `scope: ["**"]` 把整块磁盘开给 webview——
/// 设置文件里的路径是用户可以手改的，asset 协议等于读文件能力，白名单必须窄。
/// `allow_file` 内部会做 glob 转义与 canonicalize，路径带空格/中文都没问题。
///
/// 白名单是运行时的，所以启动时放行一次、设置保存时再放行新选的文件。
fn allow_background_asset(app: &tauri::AppHandle, path: &str) {
    let path = path.trim();
    if path.is_empty() {
        return;
    }
    let p = std::path::Path::new(path);
    if !p.is_absolute() {
        logging::warn("app", format!("背景图片不是绝对路径，已忽略：{path}"));
        return;
    }
    match app.asset_protocol_scope().allow_file(p) {
        Ok(()) => logging::debug("app", format!("背景图片已放行：{path}")),
        Err(e) => logging::warn("app", format!("背景图片放行失败（{path}）：{e}")),
    }
}

#[tauri::command]
fn settings_get() -> IpcResult<AppSettings> {
    Ok(SettingsStore::from_env()?.load())
}

/// 保存设置。返回**落盘后的值**：前端拿它校准本地镜像
/// （数值越界会被夹回区间，返回原样会让界面与磁盘不一致）。
#[tauri::command]
fn settings_set(app: tauri::AppHandle, settings: AppSettings) -> IpcResult<AppSettings> {
    let store = SettingsStore::from_env()?;
    let saved = settings.normalize();
    store.save(&saved)?;
    // 新选的背景图要立刻能显示，不能等下次启动
    allow_background_asset(&app, &saved.background_image);
    Ok(saved)
}

#[tauri::command]
fn settings_reset() -> IpcResult<AppSettings> {
    Ok(SettingsStore::from_env()?.reset()?)
}

/// 背景图片文件是否存在（设置页用来提示"找不到这个文件"）。
///
/// 走阻塞池：路径可能在慢速盘/断开的网络位置上，`is_file()` 会真的等 IO。
/// 只读元数据，不读内容、不建目录。
#[tauri::command]
async fn background_check(path: String) -> bool {
    tauri::async_runtime::spawn_blocking(move || std::path::Path::new(path.trim()).is_file())
        .await
        .unwrap_or(false)
}

/// 路径是文件、目录、还是不存在。
///
/// 拖放（WebviewWindow 的 drag-drop）只给路径字符串，前端无法自己判断类型；
/// 但"文件拖进文件字段、目录拖进目录字段"必须分得清，否则会把目录填进视频文件。
#[tauri::command]
async fn path_probe(path: String) -> &'static str {
    tauri::async_runtime::spawn_blocking(move || {
        let p = std::path::Path::new(path.trim());
        if p.is_dir() {
            "dir"
        } else if p.is_file() {
            "file"
        } else {
            "missing"
        }
    })
    .await
    .unwrap_or("missing")
}

/// 关于页要的信息。都从真实环境取，不写死。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    version: &'static str,
    os: String,
    webview2: Option<String>,
    data_dir: String,
    log_dir: String,
    config_path: String,
    /// 数据目录是否可写（doctor 里那条检查的结果，设置页直接展示）
    data_writable: bool,
    components: Vec<Component>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Component {
    name: &'static str,
    version: String,
    role: &'static str,
}

#[tauri::command]
fn app_info() -> AppInfo {
    let store = SettingsStore::from_env().ok();
    let data_dir = toolbox_core::paths::data_root().ok();
    let writable = data_dir
        .as_deref()
        .map(|d| toolbox_core::paths::probe_writable(d).is_ok())
        .unwrap_or(false);

    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        os: toolbox_core::winreg::windows_version(),
        webview2: toolbox_core::winreg::webview2_version(),
        data_dir: data_dir
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        log_dir: toolbox_core::paths::log_dir()
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        config_path: store
            .map(|s| s.path().display().to_string())
            .unwrap_or_default(),
        data_writable: writable,
        components: vec![
            Component {
                name: "WinToolbox",
                version: env!("CARGO_PKG_VERSION").to_string(),
                role: "应用本体",
            },
            Component {
                name: "Tauri",
                version: tauri::VERSION.to_string(),
                role: "窗口与 IPC",
            },
            Component {
                name: "React",
                version: "19".into(),
                role: "界面（renderer）",
            },
            Component {
                name: "Rust std + windows-sys",
                version: windows_sys_version(),
                role: "系统调用，无运行时依赖",
            },
            Component {
                name: "FFmpeg",
                version: toolbox_core::env::find_exe("ffmpeg.exe")
                    .map(|_| "已安装".to_string())
                    .unwrap_or_else(|| "未安装".into()),
                role: "外部可选依赖（视频压缩）",
            },
        ],
    }
}

fn windows_sys_version() -> String {
    // workspace 里 windows-sys 的版本在编译期已知；这里只为展示，不必精确到补丁号
    "0.59".to_string()
}

/// 在资源管理器中打开一个目录。
///
/// **只允许数据目录内的路径**：这个命令如果接受任意路径，就等于给前端开了一个
/// 任意程序/目录启动器。`is_inside_data_root` 负责这道闸。
#[tauri::command]
fn open_path(path: String) -> IpcResult<()> {
    let p = std::path::PathBuf::from(&path);
    if !toolbox_core::settings::is_inside_data_root(&p) {
        return Err(IpcError {
            code: "INVALID_PARAMS".into(),
            message: format!("拒绝打开数据目录之外的路径：{path}"),
            hint: None,
            field: Some("path".into()),
        });
    }
    // explorer 打不开时（精简系统/被策略禁用）也把路径回显给用户
    std::process::Command::new("explorer")
        .arg(&p)
        .spawn()
        .map(|_| ())
        .map_err(|e| IpcError {
            code: "IO_ERROR".into(),
            message: format!("启动资源管理器失败：{e}"),
            hint: None,
            field: None,
        })
}

/// 导出设置为 + 全部插件配置到一个 JSON 文件。返回导出的插件数。
///
/// 由前端 `dialog.save()` 选路径后调用——后端不去弹框，保持"弹框在前端"的一致做法。
#[tauri::command]
fn config_export(host: State<'_, Arc<PluginHost>>, path: String) -> IpcResult<usize> {
    let settings = SettingsStore::from_env()?.load();
    let backup = toolbox_core::backup::build(&host, settings)?;
    toolbox_core::backup::write_file(&backup, std::path::Path::new(&path))?;
    logging::info(
        "app",
        format!("已导出备份（{} 个插件配置）到 {path}", backup.plugins.len()),
    );
    Ok(backup.plugins.len())
}

/// 从备份文件恢复。返回实际写入的插件数。
#[tauri::command]
fn config_import(
    app: tauri::AppHandle,
    host: State<'_, Arc<PluginHost>>,
    path: String,
) -> IpcResult<usize> {
    let backup = toolbox_core::backup::read_file(std::path::Path::new(&path))?;
    let report = toolbox_core::backup::apply(&host, &backup)?;
    // 设置放最后：插件校验失败时不会留下"设置已改、配置没恢复"的半成品
    SettingsStore::from_env()?.save(&backup.settings)?;
    // 备份里可能带着另一张背景图，恢复后要能直接显示
    allow_background_asset(&app, &backup.settings.background_image);
    Ok(report.applied)
}

// ─────────────────────── 调度器（B5） ───────────────────────

#[tauri::command]
fn schedule_list(scheduler: State<'_, Arc<Scheduler>>) -> Vec<Value> {
    scheduler.list()
}

/// 保存（新建或覆盖）一个定时任务。
///
/// 校验在宿主侧：插件/动作必须存在、参数按插件 schema、危险动作必须显式授权。
/// 定时任务是"无人值守地调用插件"，这层漏了就等于后门。
#[tauri::command]
fn schedule_save(
    host: State<'_, Arc<PluginHost>>,
    scheduler: State<'_, Arc<Scheduler>>,
    mut schedule: Schedule,
) -> IpcResult<Value> {
    if schedule.id.trim().is_empty() {
        let millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        schedule.id = format!("sched-{millis}");
    }
    toolbox_core::scheduler::validate(&host, &schedule)?;

    let store = scheduler.store();
    let mut list = store.load();
    match list.iter_mut().find(|s| s.id == schedule.id) {
        Some(slot) => *slot = schedule.clone(),
        None => list.push(schedule.clone()),
    }
    store.save(&list)?;
    logging::info(
        "app",
        format!("定时任务已保存：「{}」{}", schedule.name, schedule.trigger.text()),
    );
    Ok(toolbox_core::scheduler::view(
        &host,
        &schedule,
        &toolbox_core::scheduler::local_time(),
        toolbox_core::scheduler::epoch_now(),
    ))
}

#[tauri::command]
fn schedule_delete(scheduler: State<'_, Arc<Scheduler>>, id: String) -> IpcResult<()> {
    let store = scheduler.store();
    let mut list = store.load();
    let before = list.len();
    list.retain(|s| s.id != id);
    if list.len() == before {
        return Err(IpcError {
            code: "INVALID_PARAMS".into(),
            message: format!("没有 id 为 `{id}` 的定时任务"),
            hint: None,
            field: Some("id".into()),
        });
    }
    store.save(&list)?;
    logging::info("app", format!("定时任务已删除：{id}"));
    Ok(())
}

#[tauri::command]
fn schedule_toggle(
    host: State<'_, Arc<PluginHost>>,
    scheduler: State<'_, Arc<Scheduler>>,
    id: String,
    enabled: bool,
) -> IpcResult<Value> {
    let store = scheduler.store();
    let mut list = store.load();
    let Some(s) = list.iter_mut().find(|s| s.id == id) else {
        return Err(IpcError {
            code: "INVALID_PARAMS".into(),
            message: format!("没有 id 为 `{id}` 的定时任务"),
            hint: None,
            field: Some("id".into()),
        });
    };
    s.enabled = enabled;
    let updated = s.clone();
    store.save(&list)?;
    Ok(toolbox_core::scheduler::view(
        &host,
        &updated,
        &toolbox_core::scheduler::local_time(),
        toolbox_core::scheduler::epoch_now(),
    ))
}

/// 立即执行一次。可能跑很久（压缩/合并），所以走阻塞池。
#[tauri::command]
async fn schedule_run_now(scheduler: State<'_, Arc<Scheduler>>, id: String) -> IpcResult<Value> {
    let scheduler = Arc::clone(&scheduler);
    tauri::async_runtime::spawn_blocking(move || scheduler.run_now(&id).map_err(Into::into))
        .await
        .map_err(join_err)?
}

// ─────────────────────── 系统集成（B6） ───────────────────────

/// 单实例：用命名互斥量占位。已存在同名互斥量说明有实例在跑。
///
/// 为什么不用 `tauri-plugin-single-instance`：它自带一套 IPC，而我们只需要
/// "发现已有实例 → 把它的窗口叫出来"，十几行 P/Invoke 就够，还少一个依赖。
fn acquire_single_instance() -> bool {
    // Local\（本会话）而不是 Global\：Global 需要 SeCreateGlobalPrivilege
    toolbox_win::acquire_single_instance("Local\\WinToolboxSingleInstance")
}

/// 已有实例时把它的窗口叫到前台。窗口可能藏在托盘里，必须找**隐藏**窗口。
fn activate_existing_window() {
    for _ in 0..20 {
        if let Some(hwnd) = toolbox_win::find_window("toolbox-app.exe", "工具箱") {
            toolbox_win::activate_window(hwnd);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
}

fn show_main(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// 托盘菜单「暂停所有插件」：停掉所有正在跑的常驻插件。
fn pause_all_plugins(app: &tauri::AppHandle) {
    use tauri::Emitter;

    let host = app.state::<Arc<PluginHost>>().inner().clone();
    let mut stopped = 0usize;
    for info in host.list() {
        let id = info.manifest.id;
        if host.is_running(id) && host.stop(id).is_ok() {
            stopped += 1;
        }
    }
    logging::info("app", format!("托盘：暂停所有插件（停止 {stopped} 个）"));
    // 通知界面刷新状态点；没窗口时 emit 失败也无所谓
    let _ = app.emit("plugins-changed", stopped);
}

fn handle_tray_menu(app: &tauri::AppHandle, event: tauri::menu::MenuEvent) {
    use tauri::Emitter;

    match event.id().as_ref() {
        "show" => show_main(app),
        "settings" => {
            show_main(app);
            // 前端 App 监听 "navigate" 切到设置页
            let _ = app.emit("navigate", "settings");
        }
        "pause" => pause_all_plugins(app),
        "quit" => {
            logging::info("app", "托盘：退出");
            app.exit(0);
        }
        other => logging::debug("app", format!("未处理的托盘菜单项 `{other}`")),
    }
}

fn build_tray(app: &tauri::App) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let show = MenuItem::with_id(app, "show", "显示主窗口", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "打开设置", true, None::<&str>)?;
    let pause = MenuItem::with_id(app, "pause", "暂停所有插件", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&show, &settings, &pause, &sep, &quit])?;

    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip("WinToolbox")
        .menu(&menu)
        // 左键直接开窗，右键才出菜单（Windows 托盘的常见习惯）
        .show_menu_on_left_click(false)
        .on_menu_event(handle_tray_menu)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    } else {
        logging::warn("app", "没有可用的窗口图标，托盘图标可能不显示");
    }

    builder.build(app)?;
    logging::info("app", "托盘已就绪");
    Ok(())
}

// ─────────────────────── 自启（B6） ───────────────────────

#[tauri::command]
fn autostart_get() -> AutostartState {
    toolbox_core::autostart::state()
}

/// 开关开机自启。写入的是**当前 exe 路径**——用户从哪儿跑就注册哪儿。
#[tauri::command]
fn autostart_set(enabled: bool) -> IpcResult<AutostartState> {
    if enabled {
        let exe = std::env::current_exe().map_err(|e| IpcError {
            code: "IO_ERROR".into(),
            message: format!("取当前程序路径失败：{e}"),
            hint: None,
            field: None,
        })?;
        Ok(toolbox_core::autostart::enable(&exe)?)
    } else {
        Ok(toolbox_core::autostart::disable()?)
    }
}

#[tauri::command]
fn legacy_scan() -> Vec<LegacyEntry> {
    toolbox_core::autostart::detect_legacy()
}

/// 清理旧启动项。**只由用户点按钮触发**，启动时不自动删——那是用户机器上的既有配置。
#[tauri::command]
fn legacy_clean() -> IpcResult<Vec<String>> {
    Ok(toolbox_core::autostart::clean_legacy()?)
}

// ─────────────────────── 插件启用/停用（A8） ───────────────────────

/// 启用/停用插件。停用 = 仍在列表里但不可启动、不可执行动作。
///
/// 停用正在运行的插件时先把它停掉：否则界面显示"已停用"，后台线程还在跑。
#[tauri::command]
fn plugin_set_enabled(
    host: State<'_, Arc<PluginHost>>,
    id: String,
    enabled: bool,
) -> IpcResult<()> {
    let store = SettingsStore::from_env()?;
    let mut settings = store.load();
    settings.disabled_plugins.retain(|p| p != &id);

    if !enabled {
        if host.is_running(&id) {
            host.stop(&id)?;
        }
        settings.disabled_plugins.push(id.clone());
        settings.disabled_plugins.sort();
    }

    store.save(&settings)?;
    host.set_disabled(&settings.disabled_plugins);
    logging::info(
        "app",
        format!("插件 `{id}` {}", if enabled { "已启用" } else { "已停用" }),
    );
    Ok(())
}

/// 在资源管理器中打开某个插件的数据目录（不存在就先建）。
#[tauri::command]
fn plugin_open_data_dir(id: String) -> IpcResult<()> {
    let dir = toolbox_core::paths::plugin_data_dir(&id)?;
    toolbox_core::paths::ensure_dir(&dir)?;
    open_path(dir.display().to_string())
}

/// 勾选/取消「随工具箱启动」（B2 逐插件自启）。
///
/// 只对常驻插件有意义：一次性插件没有"启动"这个状态，写了也会被忽略——
/// 所以这里直接把非 daemon 插件拒掉，避免设置里攒一堆死 id。
///
/// 只影响**下次启动**；正在跑的插件不会因为关掉自启就被停掉（那是「停止」按钮的事）。
#[tauri::command]
fn plugin_set_autostart(
    host: State<'_, Arc<PluginHost>>,
    id: String,
    enabled: bool,
) -> IpcResult<()> {
    let detail = host.detail(&id)?;
    if !detail.manifest.daemon {
        return Err(IpcError {
            code: "INVALID_PARAMS".into(),
            message: format!("插件 `{id}` 不是常驻型，没有「随工具箱启动」这个概念"),
            hint: Some("一次性插件只能在需要时点动作按钮，或被定时任务调用".into()),
            field: Some("id".into()),
        });
    }

    let store = SettingsStore::from_env()?;
    let mut settings = store.load();
    settings.autostart_plugins.retain(|p| p != &id);
    if enabled {
        settings.autostart_plugins.push(id.clone());
    }
    store.save(&settings)?;
    host.set_autostart(&settings.autostart_plugins);
    logging::info(
        "app",
        format!("插件 `{id}` 随工具箱启动{}", if enabled { "已开启" } else { "已关闭" }),
    );
    Ok(())
}

/// 清空内存与磁盘上的日志文件，返回删掉的文件数。
#[tauri::command]
fn logs_clear() -> usize {
    let Some(store) = logging::global() else {
        return 0;
    };
    let removed = store.clear().len();
    // 清空动作本身留一条痕：下次打开日志页能看到"谁清过"
    logging::info("app", format!("日志已清空（删除 {removed} 个文件）"));
    removed
}

fn main() {
    install_crash_handler();

    // 单实例必须最早判定：第二次启动不该把日志、宿主、托盘都再初始化一遍
    if !acquire_single_instance() {
        activate_existing_window();
        return;
    }

    // 日志中心要在插件宿主之前就位：宿主一构造就可能写日志。
    let logs_ready = logging::init_default().is_some();
    logging::info(
        "app",
        format!(
            "工具箱启动 v{}（日志{}）",
            env!("CARGO_PKG_VERSION"),
            if logs_ready { "写入 %APPDATA%\\WinToolbox\\logs" } else { "仅内存" }
        ),
    );

    // 旧脚本的自启入口：只报告，不自动删。删不删由用户在设置页决定。
    let legacy = toolbox_core::autostart::detect_legacy();
    if !legacy.is_empty() {
        let names: Vec<&str> = legacy.iter().map(|e| e.name.as_str()).collect();
        logging::warn(
            "app",
            format!("检测到旧启动项 {}，可在设置页清理", names.join(", ")),
        );
    }

    let host = Arc::new(PluginHost::with_default_store().expect("初始化插件宿主失败"));
    let settings = SettingsStore::from_env().expect("初始化设置存储失败");

    // 调度器在 GUI 里常驻：它要等时间、要调插件，CLI 是一次性进程不需要
    let scheduler = Arc::new(Scheduler::new(
        Arc::clone(&host),
        ScheduleStore::from_env().expect("初始化定时任务存储失败"),
    ));

    // 设置里存的停用列表要在任何插件操作之前生效
    let startup_settings = settings.load();
    host.set_disabled(&startup_settings.disabled_plugins);
    host.set_autostart(&startup_settings.autostart_plugins);

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(host)
        .manage(settings)
        .manage(scheduler)
        .setup(|app| {
            use tauri::Manager;

            // 把插件事件接到前端。CLI 永远不调这个，默认是 NoopSink。
            let host = app.state::<Arc<PluginHost>>().inner().clone();
            host.set_sink(Arc::new(GuiSink {
                app: app.handle().clone(),
            }));
            logging::info("app", "插件宿主已就绪");

            // B2 逐插件自启：把勾了「随工具箱启动」的常驻插件拉起来。
            // 放在 sink 就绪之后：这些插件一开始工作就会写日志，日志要能进日志中心。
            // 单个插件失败只记 warn，不影响其它插件与主界面。
            for (id, result) in host.start_autostart() {
                match result {
                    Ok(state) => logging::info("app", format!("自启：`{id}` → {state:?}")),
                    Err(e) => logging::warn("app", format!("自启失败：`{id}`：{e}")),
                }
            }

            // 调度线程要等宿主 sink 就绪再起：它第一次 tick 就可能跑动作，
            // 那些动作的日志必须能进日志中心。
            app.state::<Arc<Scheduler>>().start();
            logging::info("app", "调度器已启动（15 秒一轮）");

            let window = app
                .get_webview_window("main")
                .ok_or_else(|| "找不到主窗口 main".to_string())?;

            // 关闭按钮行为：默认收进托盘继续跑（交接文档的默认值）
            let handle = app.handle().clone();
            window.on_window_event(move |event| {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    // 每次现读设置：用户在设置页改完立即生效，不用重启
                    if handle.state::<SettingsStore>().load().close_to_tray {
                        api.prevent_close();
                        if let Some(w) = handle.get_webview_window("main") {
                            let _ = w.hide();
                        }
                        logging::debug("app", "关闭按钮 → 收进托盘");
                    }
                }
            });

            // 启动行为与背景白名单读同一份设置，读一次盘就够
            let startup = app.state::<SettingsStore>().load();

            // 启动时直接进托盘（自启场景不想闪窗口）
            if startup.start_minimized {
                let _ = window.hide();
                logging::info("app", "按设置启动时最小化到托盘");
            }

            // 背景图片（A5）：asset 协议的白名单是运行时的，启动时先放行一次。
            // setup 早于 webview 加载，所以第一次绘制时这张图就已经可用；
            // 漏掉这一步的表现是"重启后背景没了（asset 404）"。
            allow_background_asset(app.handle(), &startup.background_image);

            build_tray(app)?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            doctor,
            plugins_list,
            list_windows,
            plugin_detail,
            plugin_config_get,
            plugin_config_set,
            plugin_run_action,
            plugin_preview,
            plugin_start,
            plugin_stop,
            plugin_set_enabled,
            plugin_set_autostart,
            plugin_open_data_dir,
            logs_query,
            logs_history,
            logs_clear,
            settings_get,
            settings_set,
            settings_reset,
            background_check,
            path_probe,
            schedule_list,
            schedule_save,
            schedule_delete,
            schedule_toggle,
            schedule_run_now,
            app_info,
            open_path,
            config_export,
            config_import,
            autostart_get,
            autostart_set,
            legacy_scan,
            legacy_clean,
        ])
        .run(tauri::generate_context!())
        .expect("启动 Tauri 应用失败");
}
