//! 诊断：定位「同一个用户、同一目录，PowerShell 能写而本 exe 不能写」的根因。
//!
//! 依次报告：令牌完整性级别、是否 AppContainer、以及五个典型路径的创建/写入结果。
//! 输出全部是英文，避免控制台代码页影响判读。

use std::ffi::c_void;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_MANDATORY_LABEL, TOKEN_QUERY};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

// TOKEN_INFORMATION_CLASS 在 windows-sys 里是 u32 别名，直接用数值更稳
const TOKEN_IS_APPCONTAINER: i32 = 29;
const TOKEN_INTEGRITY_LEVEL: i32 = 25;
const TOKEN_ELEVATION: i32 = 20;

fn main() {
    report_token();
    println!();
    println!("APPDATA  = {:?}", std::env::var("APPDATA").unwrap_or_else(|_| "<none>".into()));
    println!("exe      = {:?}", std::env::current_exe().ok());
    println!("cwd      = {:?}", std::env::current_dir().ok());
    println!();

    let appdata = std::env::var("APPDATA").unwrap_or_default();
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let profile = std::env::var("USERPROFILE").unwrap_or_default();
    try_dir("env + join  ", &format!(r"{appdata}\WinToolbox"));
    try_dir("hardcoded   ", &format!(r"{profile}\AppData\Roaming\WinToolbox"));
    try_dir("local appdata", &format!(r"{local}\WinToolbox"));
    try_dir("d root      ", r"D:\WinToolbox");
    // exe 同目录下的子目录：验证"程序旁边能不能写"
    let exe_side = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("WinToolbox")))
        .unwrap_or_else(|| std::path::PathBuf::from("WinToolbox"));
    try_dir("exe side    ", &exe_side.display().to_string());
}

fn report_token() {
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            println!("OpenProcessToken failed: {}", std::io::Error::last_os_error());
            return;
        }

        let mut is_ac: u32 = 0;
        let mut ret: u32 = 0;
        let rc = GetTokenInformation(
            token,
            TOKEN_IS_APPCONTAINER,
            &mut is_ac as *mut u32 as *mut c_void,
            std::mem::size_of::<u32>() as u32,
            &mut ret,
        );
        println!("AppContainer = {} (rc={rc})", is_ac != 0);

        let mut buf = [0u8; 128];
        let mut ret2: u32 = 0;
        let rc2 = GetTokenInformation(
            token,
            TOKEN_INTEGRITY_LEVEL,
            buf.as_mut_ptr() as *mut c_void,
            buf.len() as u32,
            &mut ret2,
        );
        if rc2 != 0 {
            let label = &*(buf.as_ptr() as *const TOKEN_MANDATORY_LABEL);
            let sid = label.Label.Sid;
            // 手动解析 SID：Revision(1) + SubAuthorityCount(1) + IdentifierAuthority(6)
            // 然后 SubAuthority[count] 各 4 字节，最后一个就是完整性 RID。
            // 比依赖 GetSidSubAuthority* 更省事（那些导出的位置随 windows-sys 版本变动）。
            let p = sid as *const u8;
            let sub_count = *p.add(1) as usize;
            let rid = *(p.add(8 + (sub_count.saturating_sub(1)) * 4) as *const u32);
            let name = match rid {
                0x0000 => "Untrusted",
                0x1000 => "Low",
                0x2000 => "Medium",
                0x2100 => "MediumPlus",
                0x3000 => "High",
                0x4000 => "System",
                _ => "Other",
            };
            println!("IntegrityLevel = 0x{rid:04x} ({name})");
        } else {
            println!(
                "GetTokenInformation(IntegrityLevel) failed: {}",
                std::io::Error::last_os_error()
            );
        }

        let mut elev: u32 = 0;
        let mut ret3: u32 = 0;
        let rc3 = GetTokenInformation(
            token,
            TOKEN_ELEVATION,
            &mut elev as *mut u32 as *mut c_void,
            std::mem::size_of::<u32>() as u32,
            &mut ret3,
        );
        println!("Elevated = {} (rc={rc3})", elev != 0);
    }
}

fn try_dir(label: &str, p: &str) {
    let dir = std::path::Path::new(p);
    let existed = dir.exists();
    let created = std::fs::create_dir_all(dir);
    let wrote = created.and_then(|_| std::fs::write(dir.join("diag.txt"), b"ok"));
    match &wrote {
        Ok(()) => println!("  [{label}] OK    {p}"),
        Err(e) => println!("  [{label}] FAIL  {p}  ->  {e}"),
    }
    // 只删自己创建的，绝不碰用户已有目录
    if !existed {
        let _ = std::fs::remove_dir_all(dir);
    }
}
