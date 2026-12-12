//! 注册表读写（只读部分用于 doctor，写入部分只服务于 B6 自启项）。
//!
//! 写入范围被刻意收窄：只有 [`current_user`] 分支（HKCU），从不碰 HKLM——
//! 改机器级自启需要管理员，而工具箱按普通权限运行。

use std::ffi::c_void;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegDeleteValueW, RegGetValueW, RegOpenKeyExW,
    RegSetValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE,
    REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
};

#[derive(Debug, Clone, Copy)]
pub enum Hive {
    LocalMachine,
    CurrentUser,
}

impl Hive {
    fn raw(self) -> HKEY {
        match self {
            Self::LocalMachine => HKEY_LOCAL_MACHINE,
            Self::CurrentUser => HKEY_CURRENT_USER,
        }
    }
}

/// 读取一个 `REG_SZ` 值。不存在或类型不符时返回 `None`。
pub fn read_string(hive: Hive, subkey: &str, value: &str) -> Option<String> {
    let subkey_w = wide(subkey);
    let value_w = wide(value);

    let mut size: u32 = 0;
    // 第一次调用只取所需字节数
    let rc = unsafe {
        RegGetValueW(
            hive.raw(),
            subkey_w.as_ptr(),
            value_w.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut size,
        )
    };
    if rc != 0 || size == 0 {
        return None;
    }

    // 多留一个宽字符，避免驱动/系统写入时缺少结尾 0 导致缓冲区越界读
    let mut buf = vec![0u16; (size as usize / 2) + 1];
    let mut size2 = (buf.len() * 2) as u32;
    let rc = unsafe {
        RegGetValueW(
            hive.raw(),
            subkey_w.as_ptr(),
            value_w.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut c_void,
            &mut size2,
        )
    };
    if rc != 0 {
        return None;
    }

    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ─────────────────────── 写入（只 HKCU） ───────────────────────

/// 创建/打开一个可写的键。返回的句柄必须由调用方 `RegCloseKey`。
fn create_writable(hive: Hive, subkey: &str) -> std::io::Result<HKEY> {
    let sub = wide(subkey);
    let mut handle: HKEY = std::ptr::null_mut();
    let rc = unsafe {
        RegCreateKeyExW(
            hive.raw(),
            sub.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE | KEY_READ,
            std::ptr::null(),
            &mut handle,
            std::ptr::null_mut(),
        )
    };
    if rc != 0 {
        return Err(std::io::Error::from_raw_os_error(rc as i32));
    }
    Ok(handle)
}

/// 写一个 `REG_SZ` 值（不存在则创建键）。
pub fn set_string(hive: Hive, subkey: &str, value: &str, data: &str) -> std::io::Result<()> {
    let handle = create_writable(hive, subkey)?;
    let name = wide(value);
    let data_w = wide(data);
    let bytes = (data_w.len() * 2) as u32;

    let rc = unsafe {
        RegSetValueExW(
            handle,
            name.as_ptr(),
            0,
            REG_SZ,
            data_w.as_ptr() as *const u8,
            bytes,
        )
    };
    unsafe { RegCloseKey(handle) };

    if rc != 0 {
        return Err(std::io::Error::from_raw_os_error(rc as i32));
    }
    Ok(())
}

/// 删除一个值。值本来就不存在视为成功——清理旧启动项要能被重复调用。
pub fn delete_value(hive: Hive, subkey: &str, value: &str) -> std::io::Result<()> {
    const ERROR_FILE_NOT_FOUND: i32 = 2;
    const ERROR_PATH_NOT_FOUND: i32 = 3;

    let sub = wide(subkey);
    let mut handle: HKEY = std::ptr::null_mut();
    let rc = unsafe {
        RegOpenKeyExW(
            hive.raw(),
            sub.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut handle,
        )
    };
    if rc != 0 {
        let err = std::io::Error::from_raw_os_error(rc as i32);
        return match err.raw_os_error() {
            Some(ERROR_FILE_NOT_FOUND) | Some(ERROR_PATH_NOT_FOUND) => Ok(()),
            _ => Err(err),
        };
    }

    let name = wide(value);
    let rc = unsafe { RegDeleteValueW(handle, name.as_ptr()) };
    unsafe { RegCloseKey(handle) };

    if rc == 0 {
        return Ok(());
    }
    let err = std::io::Error::from_raw_os_error(rc as i32);
    match err.raw_os_error() {
        Some(ERROR_FILE_NOT_FOUND) => Ok(()),
        _ => Err(err),
    }
}

/// 删除一个子键（值必须先删空）。测试收尾与旧数据清理用。
pub fn delete_key(hive: Hive, subkey: &str) -> std::io::Result<()> {
    let sub = wide(subkey);
    let rc = unsafe { RegDeleteKeyW(hive.raw(), sub.as_ptr()) };
    if rc != 0 {
        return Err(std::io::Error::from_raw_os_error(rc as i32));
    }
    Ok(())
}

const CURRENT_VERSION: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";

/// `Windows 11 (26100)` 这样的可读版本串。
pub fn windows_version() -> String {
    let product = read_string(Hive::LocalMachine, CURRENT_VERSION, "ProductName")
        .unwrap_or_else(|| "Windows".into());
    let build = read_string(Hive::LocalMachine, CURRENT_VERSION, "CurrentBuildNumber")
        .unwrap_or_else(|| "?".into());
    let display = read_string(Hive::LocalMachine, CURRENT_VERSION, "DisplayVersion").unwrap_or_default();

    // Win11 的 ProductName 在注册表里仍是 "Windows 10"，用 build 号校正
    let name = match build.parse::<u32>() {
        Ok(b) if b >= 22000 => product.replace("Windows 10", "Windows 11"),
        _ => product,
    };

    if display.is_empty() {
        format!("{name} ({build})")
    } else {
        format!("{name} {display} ({build})")
    }
}

/// WebView2 Runtime 版本。没装返回 `None`。
pub fn webview2_version() -> Option<String> {
    const GUID: &str = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    let sub_machine = format!(r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{GUID}");
    let sub_user = format!(r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{GUID}");

    read_string(Hive::LocalMachine, &sub_machine, "pv")
        .or_else(|| read_string(Hive::LocalMachine, &format!(r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{GUID}"), "pv"))
        .or_else(|| read_string(Hive::CurrentUser, &sub_user, "pv"))
        .filter(|v| !v.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_product_name() {
        assert!(read_string(Hive::LocalMachine, CURRENT_VERSION, "ProductName").is_some());
    }

    #[test]
    fn missing_value_is_none() {
        assert!(read_string(Hive::LocalMachine, CURRENT_VERSION, "NoSuchValue__").is_none());
    }

    #[test]
    fn version_string_has_build() {
        let v = windows_version();
        assert!(v.contains('('), "{v}");
    }

    /// 写入/读取/删除的完整往返。写在**我们自己的测试子键**下，用完删干净，
    /// 绝不碰 `HKCU\...\Run` —— 那会把开发机的自启项搞乱。
    #[test]
    fn write_read_delete_roundtrip() {
        const KEY: &str = r"Software\WinToolbox\TestOnly";
        let _ = delete_key(Hive::CurrentUser, KEY);

        set_string(Hive::CurrentUser, KEY, "probe", "hello").unwrap();
        assert_eq!(
            read_string(Hive::CurrentUser, KEY, "probe").as_deref(),
            Some("hello")
        );

        // 覆盖写
        set_string(Hive::CurrentUser, KEY, "probe", "world").unwrap();
        assert_eq!(
            read_string(Hive::CurrentUser, KEY, "probe").as_deref(),
            Some("world")
        );

        delete_value(Hive::CurrentUser, KEY, "probe").unwrap();
        assert_eq!(read_string(Hive::CurrentUser, KEY, "probe"), None);

        // 重复删除必须成功（清理旧启动项会被重复调用）
        delete_value(Hive::CurrentUser, KEY, "probe").unwrap();
        // 键不存在时删除值也算成功
        delete_value(Hive::CurrentUser, r"Software\WinToolbox\NoSuchKey", "x").unwrap();

        delete_key(Hive::CurrentUser, KEY).unwrap();
    }
}
