//! 手柄媒体控制（ControllerMedia）—— 把已有的 `ControllerMedia.exe` 包进工具箱。
//!
//! # 只做四件事
//!
//! **启动 / 停止 / 查看日志 / 打开设置窗口**。所有配置都在 exe 自己的设置窗口里改
//! （exe 自动保存到同目录的 `ControllerMedia.ini`），插件不再复制一份表单，也不再写 INI。
//!
//! # 为什么删掉了「映射表 / 键盘热键 / 模拟手柄输入」
//!
//! 2026-11 之前这些能力在插件里又实现了一遍，于是同一个功能有两个入口：
//! exe 的托盘设置窗口 + 工具箱插件页 —— 两套配置、两个保存按钮、热键还要同时填
//! “键盘按键”和“手柄输入”。确认过方向以后，这些东西全部收回 exe：
//!
//! - 映射表：一行一个触发键（手柄 / 键盘 / 鼠标任选）+ 一个动作，动作分
//!   电脑 / 手机 / 手柄输出三组；
//! - 手柄输出：exe 自己动态加载 `ViGEmClient.dll`，不再需要插件的 `simulate`；
//! - ADB：exe 设置窗口里有设备下拉，不再需要插件反复跑 `adb devices`。
//!
//! 背景与当初的验收清单在上游项目（`xbox-home-media`）的交接文档里，不在本仓库。
//!
//! # 三条仍然成立的约束
//!
//! 1. **停止要优雅**：exe 没有 `--quit`。先给主窗口 `WM_CLOSE`（走
//!    `WM_DESTROY → PostQuitMessage`，托盘图标会正常移除），3 秒没退再
//!    `taskkill /PID /T /F` 兜底。
//! 2. **打开设置走 `--settings` 是安全的**：exe 的单实例分支会把它转成
//!    `WM_OPENSETTINGS` 发给已经在跑的实例，所以不会出现第二个窗口；
//!    没在跑时它就是“启动 + 打开设置”，等价于 exe 自带的 `打开设置.bat`。
//! 3. **找窗口用窗口类名**（`ControllerMediaMain`）而不是枚举进程：托盘程序没有可见
//!    主窗口，`toolbox_win::list_windows()` 看不到它。
//!
//! 已知限制（别当 bug）：
//! - 游戏以管理员运行时，普通权限的钩子收不到输入；exe 托盘菜单里有
//!   「以管理员身份重启」，提权之后未提权的工具箱就停不掉它了（UIPI）。
//! - 双 INI 的坑：根目录与 `ControllerMedia\` 子目录各有一份，实际生效的是 exe 同目录那份。

use plugin_api::{
    Action, Category, Concurrency, Manifest, Plugin, PluginCtx, PluginError, PluginEvent,
    PluginState, Preview, Result,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
};

/// xtask 已在 `registry.rs` 里插入 `plugins.push(controller_media::plugin());`
pub fn plugin() -> Box<dyn Plugin> {
    Box::new(ControllerMedia::default())
}

/// 主窗口的窗口类名（exe 里 `CreateWindowW(L"ControllerMediaMain", ...)`）。
const MAIN_WINDOW_CLASS: &str = "ControllerMediaMain";

/// 默认不猜安装位置：这是别人机器上的路径，写死只会让人以为配置坏了。
///
/// 留空时 `status` 会报 `ENV_MISSING` 并说明去哪儿选；用户第一次在配置页
/// 选一次「程序路径」即可，之后走 `config.json`。
const DEFAULT_EXE: &str = "";

static MANIFEST: Manifest = Manifest {
    id: "controller-media",
    name: "手柄媒体控制",
    category: Category::Input,
    icon: "controller-media.svg",
    version: env!("CARGO_PKG_VERSION"),
    concurrency: Concurrency::Exclusive,
    autostart: false,
    // 常驻：宿主「启动」= 拉起 exe，「停止」= 优雅关掉；勾「随工具箱启动」后开机可用
    daemon: true,
    // 只有只读动作：没有任何写文件/删文件的操作，不需要 danger 与 --yes。
    actions: &[
        Action { name: "status", label: "检查状态", danger: false, requires_host: false },
        Action { name: "openSettings", label: "打开设置窗口", danger: false, requires_host: false },
        Action { name: "tailLog", label: "查看日志", danger: false, requires_host: false },
    ],
    config_schema: include_str!("../schema.json"),
};

// ─────────────────────── 配置 ───────────────────────
//
// 只有“去哪儿找文件”这几项。监听开关、映射表、ADB 设备全在 exe 里，
// 这里再放一份就是第二套配置（本次重构删掉的就是它）。

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Params {
    /// `ControllerMedia.exe` 的完整路径
    exe_path: String,
    /// 留空 = 与 exe 同目录的 `ControllerMedia.ini`（只用于在状态里显示路径）
    ini_path: String,
    /// 「查看日志」返回最后多少行
    tail_lines: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            exe_path: DEFAULT_EXE.into(),
            ini_path: String::new(),
            tail_lines: 40,
        }
    }
}

impl Params {
    fn exe(&self) -> PathBuf {
        PathBuf::from(self.exe_path.trim())
    }

    fn exe_dir(&self) -> PathBuf {
        self.exe().parent().map(Path::to_path_buf).unwrap_or_default()
    }

    /// INI 路径：配置优先；否则 exe 同目录。
    ///
    /// **必须是 exe 同目录**：exe 用 `ExeDir() + "ControllerMedia.ini"` 读配置，
    /// 根目录那份是旧版本的，改了也没用（交接文档 §4.5 的风险项）。
    fn ini(&self) -> PathBuf {
        let configured = self.ini_path.trim();
        if !configured.is_empty() {
            return PathBuf::from(configured);
        }
        self.exe_dir().join("ControllerMedia.ini")
    }

    fn log(&self) -> PathBuf {
        self.exe_dir().join("ControllerMedia.log")
    }
}

/// 参数解析。`null` 当作 `{}`（全默认）：
/// 宿主对查询类动作会原样传 null，插件不能因此报“参数不合法”。
fn parse_args(args: Value) -> Result<Params> {
    let args = if args.is_null() { json!({}) } else { args };
    serde_json::from_value(args).map_err(|e| PluginError::invalid("args", e.to_string()))
}

// ─────────────────────── 插件 ───────────────────────

struct ControllerMedia {
    /// 由我们拉起的那个进程。用户手动启动 / 开机自启的实例不在这里。
    child: Mutex<Option<Child>>,
}

impl Default for ControllerMedia {
    fn default() -> Self {
        Self { child: Mutex::new(None) }
    }
}

impl Plugin for ControllerMedia {
    fn manifest(&self) -> &Manifest {
        &MANIFEST
    }

    fn state(&self) -> PluginState {
        if let Ok(mut guard) = self.child.lock() {
            if let Some(child) = guard.as_mut() {
                match child.try_wait() {
                    Ok(Some(_)) => {
                        *guard = None;
                    }
                    Ok(None) => return PluginState::Running,
                    Err(_) => {
                        *guard = None;
                    }
                }
            }
        }
        // 不是我们拉起的也算在跑：否则界面显示“未运行”，用户点启动会撞上单实例提示框
        if is_running() {
            PluginState::Running
        } else {
            PluginState::Stopped
        }
    }

    fn init(&self, _ctx: PluginCtx) -> Result<()> {
        Ok(())
    }

    fn start(&self, ctx: PluginCtx) -> Result<()> {
        let params = match ctx.config.get() {
            Value::Null => Params::default(),
            v => serde_json::from_value(v).unwrap_or_default(),
        };

        if is_running() {
            // 已经在跑（用户手动启动 / 旧自启项）：接管即可，别起第二个实例
            // —— exe 的单实例逻辑会弹一个“已在运行中”的 MessageBox。
            plugin_log(&ctx, "检测到已在运行，接管现有实例");
            return Ok(());
        }

        let exe = params.exe();
        if !exe.is_file() {
            return Err(PluginError::env_missing(
                format!("找不到 ControllerMedia.exe：{}", exe.display()),
                "在插件配置里把「程序路径」指到 ControllerMedia.exe（旧版在 桌面\\Python脚本\\xbox-home-media\\ControllerMedia\\）",
            ));
        }
        let child = spawn_exe(&exe, &[])?;
        *self.child.lock().expect("child 锁中毒") = Some(child);
        plugin_log(&ctx, "已启动 ControllerMedia");
        Ok(())
    }

    fn stop(&self) -> Result<()> {
        stop_running()?;
        *self.child.lock().expect("child 锁中毒") = None;
        Ok(())
    }

    fn action(&self, name: &str, args: Value) -> Result<Value> {
        let params = parse_args(args)?;
        match name {
            "status" => Ok(self.status(&params)),
            "openSettings" => open_settings(&params),
            "tailLog" => Ok(tail_log(&params)),
            other => Err(PluginError::invalid("action", format!("未知动作 `{other}`"))),
        }
    }

    fn preview(&self, _name: &str, _args: Value) -> Result<Preview> {
        // 三个动作都不写文件；危险动作的预演机制在这里用不上。
        Ok(Preview {
            summary: "只读动作，不修改任何文件".into(),
            items: Vec::new(),
            total_bytes: 0,
        })
    }
}

// ─────────────────────── 动作：检查状态 ───────────────────────

impl ControllerMedia {
    fn status(&self, p: &Params) -> Value {
        let exe = p.exe();
        let ini = p.ini();
        let log = p.log();
        let running = is_running();

        json!({
            "exePath": exe.to_string_lossy(),
            "exeExists": exe.is_file(),
            "iniPath": ini.to_string_lossy(),
            "iniExists": ini.is_file(),
            "running": running,
            "pid": main_window_pid().unwrap_or(0),
            "log": {
                "path": log.to_string_lossy(),
                "exists": log.is_file(),
                "bytes": std::fs::metadata(&log).map(|m| m.len()).unwrap_or(0),
                "lastLine": last_line(&log),
            },
            "hint": "映射表、Home 键、监听开关、手机设备都在程序自带的设置窗口里改（改完自动保存）。\
                    插件只负责启动、停止、看日志；点「打开设置窗口」即可。",
        })
    }
}

// ─────────────────────── 动作：打开设置 ───────────────────────

/// 让 exe 打开设置窗口。
///
/// 已在运行时，新进程会被 exe 的单实例逻辑拦住，转而向旧实例发 `WM_OPENSETTINGS`，
/// 所以这里不会出现“第二个设置窗口”。不等待子进程：它在“已在运行”时会立刻退出，
/// 在“没运行”时会把整个 daemon 拉起来并留在托盘（与 exe 自带的「打开设置.bat」一致）。
fn open_settings(p: &Params) -> Result<Value> {
    let exe = p.exe();
    if !exe.is_file() {
        return Err(PluginError::invalid(
            "exePath",
            format!("找不到 ControllerMedia.exe：{}", exe.display()),
        )
        .with_hint("在插件配置里重新选一次「程序路径」"));
    }
    let child = spawn_exe(&exe, &["--settings"])?;
    drop(child);
    Ok(json!({
        "exePath": exe.to_string_lossy(),
        "message": "已请求打开设置窗口（已在运行时会把窗口叫到前面）",
    }))
}

// ─────────────────────── 动作：看日志 ───────────────────────

fn tail_log(p: &Params) -> Value {
    let log = p.log();
    let want = p.tail_lines.clamp(1, 500) as usize;
    let text = read_text(&log).unwrap_or_default();
    let all: Vec<&str> = text.lines().collect();
    let start = all.len().saturating_sub(want);
    json!({
        "path": log.to_string_lossy(),
        "exists": log.is_file(),
        "totalLines": all.len(),
        "returned": all.len() - start,
        "lines": &all[start..],
    })
}

fn last_line(path: &Path) -> String {
    let text = read_text(path).unwrap_or_default();
    text.lines().last().unwrap_or("").to_string()
}

// ─────────────────────── 文件 ───────────────────────

fn read_text(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ─────────────────────── 进程 ───────────────────────

fn main_window() -> Option<isize> {
    let class = wide(MAIN_WINDOW_CLASS);
    let hwnd = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
    if hwnd.is_null() {
        None
    } else {
        Some(hwnd as isize)
    }
}

/// 托盘程序的“进程在不在”：主窗口存在即视为在跑（窗口不可见，但句柄在）。
fn is_running() -> bool {
    main_window().is_some()
}

fn main_window_pid() -> Option<u32> {
    let hwnd = main_window()?;
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd as _, &mut pid) };
    (pid != 0).then_some(pid)
}

fn spawn_exe(exe: &Path, extra_args: &[&str]) -> Result<Child> {
    let mut cmd = Command::new(exe);
    cmd.current_dir(exe.parent().unwrap_or(Path::new(".")))
        .args(extra_args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.spawn().map_err(|e| {
        PluginError::env_missing(
            format!("无法启动 {}：{e}", exe.display()),
            "确认路径正确、文件没被杀毒软件隔离",
        )
    })
}

/// 优雅关闭：`WM_CLOSE` → 等 3 秒 → `taskkill /T /F` 兜底。
///
/// 为什么不用 `taskkill` 直接杀：直接杀会跳过 `WM_DESTROY`，托盘图标可能残留到鼠标划过。
/// 为什么最后还要兜底：exe 里可能开着模态对话框，`WM_CLOSE` 不一定立刻退。
fn stop_running() -> Result<bool> {
    let Some(hwnd) = main_window() else {
        return Ok(false);
    };
    let pid = main_window_pid().unwrap_or(0);

    unsafe { PostMessageW(hwnd as _, WM_CLOSE, 0, 0) };

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if !is_running() {
            return Ok(true);
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    if pid != 0 {
        let mut cmd = Command::new("taskkill");
        cmd.args(["/PID", &pid.to_string(), "/T", "/F"]);
        // 别闪黑框（GUI 进程里起控制台程序）
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let _ = cmd.status();
    }

    if is_running() {
        return Err(PluginError::Business {
            code: "STOP_FAILED".into(),
            message: "ControllerMedia 没有退出（可能被别的进程占用或权限不足）".into(),
            hint: Some("到托盘图标右键「退出」，或任务管理器结束 ControllerMedia.exe".into()),
        });
    }
    Ok(true)
}

fn plugin_log(ctx: &PluginCtx, msg: &str) {
    ctx.sink.emit(PluginEvent::Log {
        level: plugin_api::LogLevel::Info,
        message: msg.to_string(),
    });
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

    /// 造一个“假 exe（MZ 两个字节）+ 真 INI”的安装目录
    fn fixture(name: &str) -> (Params, PathBuf) {
        let dir = temp_dir(name);
        let exe = dir.join("ControllerMedia.exe");
        std::fs::write(&exe, b"MZ").unwrap();
        let ini = dir.join("ControllerMedia.ini");
        std::fs::write(
            &ini,
            "[General]\nEnabled=0\nLogEnabled=0\n\
             [Home]\nSingle=playpause\nDouble=next\nTriple=prev\n\
             [Adb]\nPath=\nSerial=\nBackend=0\n\
             [Keys]\n; 1 = 拦截\nSwallow=0\nAllowInjected=0\n\
             [Maps]\nCount=1\n1=0x0040,rewind,1\n",
        )
        .unwrap();
        (
            Params {
                exe_path: exe.to_string_lossy().into_owned(),
                ..Default::default()
            },
            ini,
        )
    }

    #[test]
    fn manifest_is_thin_wrapper() {
        assert_eq!(MANIFEST.id, "controller-media");
        assert!(MANIFEST.daemon, "包住外部进程 → 常驻型");
        let names: Vec<&str> = MANIFEST.actions.iter().map(|a| a.name).collect();
        assert_eq!(names, vec!["status", "openSettings", "tailLog"]);
        // 重复功能已经收回 exe，插件这边不该再出现它们
        for gone in ["simulate", "restartAsAdmin", "releasePad", "adbDevices", "apply"] {
            assert!(!names.contains(&gone), "`{gone}` 应该已经删掉");
        }
        assert!(
            MANIFEST.actions.iter().all(|a| !a.danger),
            "只剩只读动作，不该再有危险动作"
        );
    }

    /// 移除动作名必须报“参数不合法”，而不是静默成功——
    /// 老界面/老脚本还按名字调用时能立刻发现。
    #[test]
    fn removed_actions_are_invalid() {
        for name in ["simulate", "restartAsAdmin", "releasePad", "adbDevices", "apply"] {
            let e = ControllerMedia::default().action(name, json!({})).unwrap_err();
            assert_eq!(e.exit_code(), 2, "{name} 不该还能用");
        }
    }

    #[test]
    fn schema_only_has_lookup_fields() {
        let parsed: Value = serde_json::from_str(MANIFEST.config_schema).unwrap();
        assert_eq!(parsed["type"], "object");
        let props = parsed["properties"].as_object().unwrap();
        let mut keys: Vec<&str> = props.keys().map(String::as_str).collect();
        keys.sort();
        assert_eq!(keys, vec!["exePath", "iniPath", "tailLines"]);

        // 有默认值就不能 required：CLI 没保存过配置时传 {}
        assert!(parsed.get("required").is_none());
        plugin_api::schema::check_str(MANIFEST.config_schema, &json!({})).unwrap();
    }

    #[test]
    fn default_install_path_is_empty() {
        let p = Params::default();
        // 不再内置任何本机绝对路径：开源版的默认值必须是"未配置"
        assert_eq!(p.exe_path, DEFAULT_EXE);
        assert!(p.exe_path.is_empty(), "{}", p.exe_path);
        // 未配置时 ini/log 退化成当前目录下的文件名，只用于展示，不会被写
        assert_eq!(p.ini(), std::path::PathBuf::from("ControllerMedia.ini"));
    }

    #[test]
    fn explicit_ini_path_wins() {
        let p = Params {
            ini_path: r"D:\somewhere\other.ini".into(),
            ..Default::default()
        };
        assert_eq!(p.ini(), PathBuf::from(r"D:\somewhere\other.ini"));
    }

    /// 老配置里还留着 simTarget / mappings 之类的字段：必须照常读出来，
    /// 不能因为“未知字段”让整个配置反序列化失败。
    #[test]
    fn legacy_config_fields_are_ignored() {
        let p: Params = serde_json::from_value(json!({
            "exePath": r"D:\x\ControllerMedia.exe",
            "iniPath": "",
            "enabled": true,
            "swallow": true,
            "simTarget": "pc",
            "simInput": "A",
            "hotkeyEnabled": true,
            "mappings": [{ "key": "F9", "input": "A", "mode": "once" }],
            "tailLines": 20,
        }))
        .unwrap();
        assert_eq!(p.exe_path, r"D:\x\ControllerMedia.exe");
        assert_eq!(p.tail_lines, 20);
    }

    /// 状态是只读的：exe/ini 不存在也不报错，如实说“不存在”。
    #[test]
    fn status_reports_missing_files_without_error() {
        let dir = temp_dir("cm-status");
        let p = Params {
            exe_path: dir.join("absent.exe").to_string_lossy().into_owned(),
            ..Default::default()
        };
        let v = ControllerMedia::default().status(&p);
        assert_eq!(v["exeExists"], false);
        assert_eq!(v["iniExists"], false);
        assert!(v["running"].is_boolean(), "{v}");
        // 重复功能删掉以后，状态里也不该再有 config / gamepad / hotkeys / adb 这几块
        assert!(v.get("config").is_none(), "{v}");
        assert!(v.get("gamepad").is_none(), "{v}");
        assert!(v.get("hotkeys").is_none(), "{v}");
        assert!(v.get("adb").is_none(), "{v}");
    }

    #[test]
    fn status_reports_paths_of_fixture() {
        let (p, ini) = fixture("cm-status-ini");
        let v = ControllerMedia::default().status(&p);
        assert_eq!(v["iniPath"], ini.to_string_lossy().as_ref());
        assert_eq!(v["iniExists"], true);
        assert_eq!(v["exeExists"], true);
    }

    #[test]
    fn tail_log_returns_last_lines() {
        let dir = temp_dir("cm-log");
        std::fs::write(dir.join("ControllerMedia.log"), "l1\nl2\nl3\nl4\nl5\n").unwrap();
        let p = Params {
            exe_path: dir.join("x.exe").to_string_lossy().into_owned(),
            tail_lines: 2,
            ..Default::default()
        };
        let v = tail_log(&p);
        assert_eq!(v["totalLines"], 5);
        assert_eq!(v["lines"].as_array().unwrap().len(), 2);
        assert_eq!(v["lines"][1], "l5");
    }

    #[test]
    fn tail_lines_are_clamped() {
        let dir = temp_dir("cm-log-clamp");
        std::fs::write(dir.join("ControllerMedia.log"), "a\nb\n").unwrap();
        let p = Params {
            exe_path: dir.join("x.exe").to_string_lossy().into_owned(),
            tail_lines: 0,
            ..Default::default()
        };
        let v = tail_log(&p);
        assert_eq!(v["lines"].as_array().unwrap().len(), 1, "0 应夹到 1");
    }

    #[test]
    fn unknown_action_is_invalid_params() {
        let e = ControllerMedia::default().action("nope", json!({})).unwrap_err();
        assert_eq!(e.exit_code(), 2);
    }

    /// 「打开设置」找不到 exe 时报参数错误，别去启动一个不存在的文件。
    #[test]
    fn open_settings_requires_existing_exe() {
        let dir = temp_dir("cm-open-missing");
        let p = Params {
            exe_path: dir.join("nope.exe").to_string_lossy().into_owned(),
            ..Default::default()
        };
        let e = open_settings(&p).unwrap_err();
        assert_eq!(e.exit_code(), 2);
        assert_eq!(e.to_payload().field.as_deref(), Some("exePath"));
    }

    /// CLI 从没保存过配置时传的是 `{}`：默认值必须能直接跑。
    #[test]
    fn params_default_when_args_missing() {
        let p: Params = serde_json::from_value(json!({})).unwrap();
        assert_eq!(p.exe_path, DEFAULT_EXE);
        assert_eq!(p.tail_lines, 40);
    }

    /// 宿主对查询类动作可能原样传 `null`（界面轮询 progress 就是这么传的）。
    #[test]
    fn null_args_fall_back_to_defaults() {
        let p = parse_args(Value::Null).unwrap();
        assert_eq!(p.exe_path, DEFAULT_EXE);
        let v = ControllerMedia::default().action("status", Value::Null).unwrap();
        assert!(v["running"].is_boolean(), "{v}");
    }

    #[test]
    fn preview_is_empty_for_readonly_actions() {
        let p = ControllerMedia::default();
        for name in ["status", "openSettings", "tailLog"] {
            let pv = p.preview(name, json!({})).unwrap();
            assert!(pv.items.is_empty(), "{name} 不应列出文件");
        }
    }
}
