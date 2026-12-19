//! 外部依赖探测。`toolbox doctor` 与 GUI 设置页共用。

use crate::{paths, winreg};
use serde::Serialize;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub name: &'static str,
    pub ok: bool,
    /// 必需项失败会让 `doctor` 以退出码 4 结束。
    pub required: bool,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

/// 在 PATH 与自定义环境变量里找可执行文件。
pub fn find_exe(file: &str) -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("WINTOOLBOX_BIN") {
        let p = PathBuf::from(dir).join(file);
        if p.is_file() {
            return Some(p);
        }
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(file))
        .find(|p| p.is_file())
}

fn exe_check(name: &'static str, file: &str, hint: &str) -> Check {
    match find_exe(file) {
        Some(p) => Check {
            name,
            ok: true,
            required: false,
            detail: p.display().to_string(),
            hint: None,
        },
        None => Check {
            name,
            ok: false,
            required: false,
            detail: format!("未在 PATH 中找到 {file}"),
            hint: Some(hint.to_string()),
        },
    }
}

/// 跑一遍全部检查。顺序按"出错时排查优先级"排。
pub fn doctor() -> Vec<Check> {
    let mut checks = Vec::new();

    checks.push(Check {
        name: "windows",
        ok: true,
        required: true,
        detail: winreg::windows_version(),
        hint: None,
    });

    match winreg::webview2_version() {
        Some(v) => checks.push(Check {
            name: "webview2",
            ok: true,
            required: false,
            detail: format!("Runtime {v}"),
            hint: None,
        }),
        None => checks.push(Check {
            name: "webview2",
            ok: false,
            required: false,
            detail: "未检测到 WebView2 Runtime".into(),
            hint: Some("Win11 自带；若缺失请安装 Microsoft Edge WebView2 Runtime".into()),
        }),
    }

    let root = paths::data_root();
    match &root {
        Ok(dir) => match paths::probe_writable(dir) {
            Ok(()) => checks.push(Check {
                name: "data_dir",
                ok: true,
                required: true,
                detail: dir.display().to_string(),
                hint: None,
            }),
            Err(e) => checks.push(Check {
                name: "data_dir",
                ok: false,
                required: true,
                detail: e.to_string(),
                hint: Some("检查目录权限，或清理磁盘空间".into()),
            }),
        },
        Err(e) => checks.push(Check {
            name: "data_dir",
            ok: false,
            required: true,
            detail: e.to_string(),
            hint: Some("环境变量 APPDATA 指向了无效路径".into()),
        }),
    }

    checks.push(exe_check(
        "ffmpeg",
        "ffmpeg.exe",
        "视频压缩、音视频合并、开机动画需要它。放到 PATH 或设置 WINTOOLBOX_BIN",
    ));
    checks.push(exe_check(
        "ffprobe",
        "ffprobe.exe",
        "与 ffmpeg 同包，用于读取时长做进度计算",
    ));
    checks.push(exe_check(
        "adb",
        "adb.exe",
        "手柄媒体控制（手机播放/暂停）需要它",
    ));

    checks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doctor_returns_all_sections() {
        let checks = doctor();
        let names: Vec<&str> = checks.iter().map(|c| c.name).collect();
        assert!(names.contains(&"windows"));
        assert!(names.contains(&"data_dir"));
        assert!(names.contains(&"ffmpeg"));
    }

    #[test]
    fn data_dir_is_required() {
        let c = doctor().into_iter().find(|c| c.name == "data_dir").unwrap();
        assert!(c.required);
    }

    #[test]
    fn missing_exe_reports_hint() {
        let c = exe_check("nope", "definitely-not-installed-xyz.exe", "装一下");
        assert!(!c.ok);
        assert!(c.hint.is_some());
    }
}
