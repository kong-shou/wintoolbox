//! Win32 薄封装。
//!
//! # 为什么单独一个 crate
//!
//! 窗口枚举有两类使用方：宿主（GUI 的窗口选择器、CLI）和插件（窗口清理器）。
//! 插件**不能**依赖 `toolbox-core`——core 依赖插件，会形成循环。也不能塞进
//! `plugin-api`——那是契约，表面积必须小（<400 行）。
//!
//! 所以共享的系统能力放这里：只依赖 `windows-sys` 与 `serde`，不依赖
//! `plugin-api`、不依赖 `toolbox-core`，任何一方都能用。
//!
//! # 边界
//!
//! 这里只放"多个插件都要用、且与业务无关"的调用。带策略的（如何匹配、
//! 如何处理窗口）留在插件自己那里——否则这个 crate 会长成第二层框架。

use serde::Serialize;
use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
    SetForegroundWindow, ShowWindow, SW_RESTORE,
};

/// 一个可见的顶层窗口。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WindowInfo {
    /// 窗口句柄。用 `isize` 而不是 `*mut c_void`，因为要序列化给前端，
    /// 而且跨线程/跨函数传递时裸指针需要 `Send` 包装。
    pub hwnd: isize,
    pub title: String,
    /// 进程可执行文件名（不含路径）。拿不到权限时为空串——部分系统进程
    /// 即使 `PROCESS_QUERY_LIMITED_INFORMATION` 也读不到，这不该让整次枚举失败。
    pub process: String,
}

/// 列出所有可见、标题非空的顶层窗口，按标题排序。
pub fn list_windows() -> Vec<WindowInfo> {
    let mut out: Vec<WindowInfo> = Vec::new();
    let ptr = &mut out as *mut Vec<WindowInfo> as isize;

    unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> i32 {
        if IsWindowVisible(hwnd) == 0 {
            return 1; // 继续枚举
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return 1;
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), len + 1);
        if n > 0 {
            let list = &mut *(lparam as *mut Vec<WindowInfo>);
            list.push(WindowInfo {
                hwnd: hwnd as isize,
                title: String::from_utf16_lossy(&buf[..n as usize]),
                process: process_name(hwnd),
            });
        }
        1 // TRUE：继续枚举
    }

    unsafe {
        EnumWindows(Some(collect), ptr);
    }

    out.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    out
}

/// 取窗口所属进程的可执行文件名。任何一步失败都返回空串。
fn process_name(hwnd: HWND) -> String {
    unsafe {
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return String::new();
        }

        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return String::new();
        }

        // 1024 个 wchar 足够放长路径下的 exe 全路径
        let mut buf = [0u16; 1024];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size);
        let _ = CloseHandle(handle);

        if ok == 0 || size == 0 {
            return String::new();
        }

        let full = String::from_utf16_lossy(&buf[..size as usize]);
        full.rsplit(['\\', '/']).next().unwrap_or("").to_string()
    }
}

/// 把窗口从最小化/隐藏状态拉到前台。
///
/// 单实例（B6）用：第二次启动时不去开新进程，而是把已有窗口叫出来。
/// 不用 `SW_SHOW`：`SW_RESTORE` 才能同时处理"最小化"和"被 hide"两种状态。
pub fn activate_window(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    unsafe {
        let h = hwnd as HWND;
        ShowWindow(h, SW_RESTORE);
        SetForegroundWindow(h);
    }
}

/// 找窗口，**包含被隐藏的**。
///
/// `list_windows()` 只返回可见窗口，而"收进托盘"的窗口是隐藏的——单实例要靠这个函数
/// 才能把藏在托盘里的主窗口叫出来。匹配口径：进程名相同，且标题包含 `title`。
pub fn find_window(process: &str, title_contains: &str) -> Option<isize> {
    struct Search<'a> {
        process: &'a str,
        title_contains: &'a str,
        found: isize,
    }

    let mut search = Search {
        process,
        title_contains,
        found: 0,
    };
    let ptr = &mut search as *mut Search as isize;

    unsafe extern "system" fn scan(hwnd: HWND, lparam: LPARAM) -> i32 {
        let s = &mut *(lparam as *mut Search);

        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return 1;
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), len + 1);
        if n <= 0 {
            return 1;
        }
        let title = String::from_utf16_lossy(&buf[..n as usize]);
        if !title.contains(s.title_contains) {
            return 1;
        }
        // 进程名匹配不上就不认：标题可能被别的程序占用
        let proc = process_name(hwnd);
        if s.process.is_empty() || proc.eq_ignore_ascii_case(s.process) {
            s.found = hwnd as isize;
            return 0;
        }
        1
    }

    unsafe {
        EnumWindows(Some(scan), ptr);
    }
    (search.found != 0).then_some(search.found)
}

/// 用命名互斥量占位，判断是不是第一个实例。
///
/// 返回 `false` 表示已有实例在跑。句柄**故意不关**：它就是占位凭据，进程退出时系统回收。
/// 创建失败时返回 `true`（宁可多开一次，也不要因为拿不到互斥量而起不来）。
pub fn acquire_single_instance(name: &str) -> bool {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;

    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, wide.as_ptr()) };
    if handle.is_null() {
        return true;
    }
    // 分开写：`unsafe { .. } != x` 会被当成语句块 + 悬空运算符，编译不过
    let last = unsafe { GetLastError() };
    last != ERROR_ALREADY_EXISTS
}

#[cfg(test)]
mod tests {    use super::*;

    /// 只验证不 panic、结构合理。窗口内容随环境变化，不能断言具体值。
    #[test]
    fn list_windows_returns_visible_titled_windows() {
        let windows = list_windows();
        // 测试进程自身没有可见窗口，但桌面至少有任务栏等；CI 上可能为 0
        for w in &windows {
            assert!(!w.title.is_empty(), "标题非空是过滤条件");
            assert_ne!(w.hwnd, 0, "句柄不应为 0");
        }
    }

    #[test]
    fn sorted_by_title() {
        let windows = list_windows();
        let titles: Vec<String> = windows.iter().map(|w| w.title.to_lowercase()).collect();
        let mut sorted = titles.clone();
        sorted.sort();
        assert_eq!(titles, sorted, "结果应按标题排序，便于前端按顺序展示");
    }
}
