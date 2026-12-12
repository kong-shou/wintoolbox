//! C ABI 边界：DLL 插件与宿主之间只走 C 函数 + UTF-8 JSON 字符串。
//!
//! 为什么不直接跨 DLL 传 `Box<dyn Plugin>`：trait object 的虚表、分配器都绑定在编译产物上，
//! 跨 DLL 不安全。插件对象只在插件 DLL 里创建和销毁，宿主只拿到一个不透明句柄。
//!
//! 内存约定：谁分配谁释放。插件返回的字符串用 `tb_free_string` 释放；
//! 宿主回调给插件的字符串用 `HostCtx::free_string` 释放。
//!
//! 返回值统一是信封 JSON：`{"ok": <值>}` 或 `{"err": {exit, code, message, hint, field}}`。
//! 插件侧用 [`export_plugin!`] 一行导出全部符号。

use crate::{ConfigAccess, EventSink, Plugin, PluginCtx, PluginError, PluginEvent, Result};
use serde::Serialize;
use serde_json::json;
/// 宏展开时用（插件 crate 不必直接依赖 serde_json）。
pub use serde_json::Value;
use std::ffi::{c_char, c_void, CStr, CString};
use std::path::PathBuf;
use std::sync::Arc;

/// ABI 版本。宿主与插件不一致时拒绝加载。
pub const ABI_VERSION: u32 = 1;

/// 宿主传给插件的回调表。字段在宿主里分配并泄漏（插件线程可能比调用更长）。
#[repr(C)]
pub struct HostCtx {
    pub user: *mut c_void,
    /// UTF-8，`\0` 结尾，生命周期同 `HostCtx`。
    pub data_dir: *const c_char,
    /// 返回配置 JSON（宿主分配，插件用 `free_string` 释放）。
    pub config_get: unsafe extern "C" fn(user: *mut c_void) -> *mut c_char,
    /// 写配置。成功返回空指针；失败返回错误 JSON（`wire_err` 格式，宿主分配）。
    pub config_set: unsafe extern "C" fn(user: *mut c_void, json: *const c_char) -> *mut c_char,
    /// 事件 JSON（`PluginEvent`）。
    pub emit: unsafe extern "C" fn(user: *mut c_void, json: *const c_char),
    pub free_string: unsafe extern "C" fn(s: *mut c_char),
}

// ─────────────────────────── 插件侧：包装宿主回调 ───────────────────────────

struct FfiConfig(*const HostCtx);
struct FfiSink(*const HostCtx);
// 宿主保证回调函数本身线程安全（内部是 Arc<dyn ConfigAccess>/EventSink）。
unsafe impl Send for FfiConfig {}
unsafe impl Sync for FfiConfig {}
unsafe impl Send for FfiSink {}
unsafe impl Sync for FfiSink {}

impl ConfigAccess for FfiConfig {
    fn get(&self) -> Value {
        let h = unsafe { &*self.0 };
        let p = unsafe { (h.config_get)(h.user) };
        if p.is_null() {
            return Value::Null;
        }
        let v = unsafe { serde_json::from_str(&from_c(p)).unwrap_or(Value::Null) };
        unsafe { (h.free_string)(p) };
        v
    }

    fn set(&self, value: Value) -> Result<()> {
        let h = unsafe { &*self.0 };
        let s = CString::new(value.to_string())
            .map_err(|e| PluginError::internal(format!("配置含非法字符：{e}")))?;
        let p = unsafe { (h.config_set)(h.user, s.as_ptr()) };
        if p.is_null() {
            return Ok(());
        }
        let text = unsafe { from_c(p) };
        unsafe { (h.free_string)(p) };
        Err(match serde_json::from_str::<Value>(&text) {
            Ok(v) => wire_err(&v),
            Err(_) => PluginError::internal(text),
        })
    }
}

impl EventSink for FfiSink {
    fn emit(&self, event: PluginEvent) {
        let h = unsafe { &*self.0 };
        if let Ok(s) = CString::new(serde_json::to_string(&event).unwrap_or_default()) {
            unsafe { (h.emit)(h.user, s.as_ptr()) };
        }
    }
}

/// 插件侧把宿主给的回调表还原成 `PluginCtx`。
///
/// # Safety
/// `ctx` 必须是宿主传入的有效 `HostCtx` 指针，且宿主保证其永不释放。
pub unsafe fn ctx_of(ctx: *const HostCtx) -> PluginCtx {
    let hc = &*ctx;
    PluginCtx {
        data_dir: PathBuf::from(from_c(hc.data_dir)),
        config: Arc::new(FfiConfig(ctx)),
        sink: Arc::new(FfiSink(ctx)),
    }
}

// ─────────────────────────── 插件侧：导出辅助 ───────────────────────────

/// # Safety
/// `h` 必须是 `tb_create` 返回的句柄。
pub unsafe fn plugin_ref<'a>(h: *mut c_void) -> &'a dyn Plugin {
    &**(h as *const Box<dyn Plugin>)
}

/// # Safety
/// `p` 为空或由 `to_c` / 信封函数分配。
pub unsafe fn from_c(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    CStr::from_ptr(p).to_string_lossy().into_owned()
}

/// # Safety
/// `s` 必须由本侧 `to_c` 分配，且只释放一次。
pub unsafe fn free_c(s: *mut c_char) {
    if !s.is_null() {
        drop(CString::from_raw(s));
    }
}

/// 把 Rust 字符串交给对方（所有权转移，对方用对应的 free 释放）。
pub fn to_c(s: String) -> *mut c_char {
    CString::new(s)
        .unwrap_or_else(|_| CString::new("{}").expect("static"))
        .into_raw()
}

/// 把参数 JSON 字符串解析成 `Value`；解析失败给 `Null`。
///
/// # Safety
/// `p` 为空或为有效的以 `\0` 结尾字符串。
pub unsafe fn arg_json(p: *const c_char) -> Value {
    serde_json::from_str(&from_c(p)).unwrap_or(Value::Null)
}

/// 序列化为 `Value`（导出辅助用）。
pub fn ser<T: Serialize>(t: &T) -> Value {
    serde_json::to_value(t).unwrap_or(Value::Null)
}

/// 错误 → 线上格式。
pub fn err_wire(e: &PluginError) -> Value {
    let p = e.to_payload();
    json!({
        "exit": e.exit_code(),
        "code": p.code,
        "message": p.message,
        "hint": p.hint,
        "field": p.field,
    })
}

/// 线上格式 → 错误（宿主侧还原成同一个 `PluginError` 变体）。
pub fn wire_err(v: &Value) -> PluginError {
    let exit = v["exit"].as_i64().unwrap_or(6);
    let message = v["message"].as_str().unwrap_or("").to_string();
    let hint = v["hint"].as_str().map(str::to_string);
    let field = v["field"].as_str().unwrap_or("").to_string();
    match exit {
        2 => PluginError::InvalidParams {
            field,
            reason: message,
        },
        3 => PluginError::ConfirmRequired { action: message },
        4 => PluginError::EnvMissing {
            what: message,
            hint: hint.unwrap_or_default(),
        },
        5 => PluginError::Conflict { message },
        6 => PluginError::Internal { message },
        _ if v["code"] == "IO_ERROR" => PluginError::Io { message },
        _ => PluginError::Business {
            code: v["code"].as_str().unwrap_or("BUSINESS").to_string(),
            message,
            hint,
        },
    }
}

/// 信封：成功。
pub fn ok_env(v: Value) -> *mut c_char {
    to_c(json!({ "ok": v }).to_string())
}

/// 信封：失败。
pub fn err_env(e: &PluginError) -> *mut c_char {
    to_c(json!({ "err": err_wire(e) }).to_string())
}

/// 执行一段导出逻辑：panic 也被兜住，变成 INTERNAL 错误，不会跨 FFI 边界炸掉宿主。
pub fn guard(f: impl FnOnce() -> Result<Value>) -> *mut c_char {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(Ok(v)) => ok_env(v),
        Ok(Err(e)) => err_env(&e),
        Err(_) => err_env(&PluginError::internal("插件内部 panic，已被隔离")),
    }
}

/// 在插件 DLL 里导出全部 C 符号。用法：`plugin_api::export_plugin!(plugin);`
///
/// 参数是一个返回 `Box<dyn Plugin>` 的函数路径（同 `plugin()`）。
#[macro_export]
macro_rules! export_plugin {
    ($ctor:path) => {
        #[no_mangle]
        pub extern "C" fn tb_abi_version() -> u32 {
            $crate::ffi::ABI_VERSION
        }

        #[no_mangle]
        pub extern "C" fn tb_create() -> *mut ::std::ffi::c_void {
            let p: ::std::boxed::Box<dyn $crate::Plugin> = $ctor();
            ::std::boxed::Box::into_raw(::std::boxed::Box::new(p)) as *mut ::std::ffi::c_void
        }

        #[no_mangle]
        pub unsafe extern "C" fn tb_destroy(h: *mut ::std::ffi::c_void) {
            if !h.is_null() {
                let _ = ::std::panic::catch_unwind(::std::panic::AssertUnwindSafe(|| {
                    drop(::std::boxed::Box::from_raw(
                        h as *mut ::std::boxed::Box<dyn $crate::Plugin>,
                    ));
                }));
            }
        }

        #[no_mangle]
        pub unsafe extern "C" fn tb_free_string(s: *mut ::std::ffi::c_char) {
            $crate::ffi::free_c(s)
        }

        #[no_mangle]
        pub unsafe extern "C" fn tb_manifest(h: *mut ::std::ffi::c_void) -> *mut ::std::ffi::c_char {
            $crate::ffi::guard(|| Ok($crate::ffi::ser($crate::ffi::plugin_ref(h).manifest())))
        }

        #[no_mangle]
        pub unsafe extern "C" fn tb_state(h: *mut ::std::ffi::c_void) -> *mut ::std::ffi::c_char {
            $crate::ffi::guard(|| Ok($crate::ffi::ser(&$crate::ffi::plugin_ref(h).state())))
        }

        #[no_mangle]
        pub unsafe extern "C" fn tb_init(
            h: *mut ::std::ffi::c_void,
            ctx: *const $crate::ffi::HostCtx,
        ) -> *mut ::std::ffi::c_char {
            $crate::ffi::guard(|| {
                $crate::ffi::plugin_ref(h).init($crate::ffi::ctx_of(ctx))?;
                Ok($crate::ffi::Value::Null)
            })
        }

        #[no_mangle]
        pub unsafe extern "C" fn tb_initial_config(
            h: *mut ::std::ffi::c_void,
        ) -> *mut ::std::ffi::c_char {
            $crate::ffi::guard(|| {
                Ok($crate::ffi::plugin_ref(h)
                    .initial_config()
                    .unwrap_or($crate::ffi::Value::Null))
            })
        }

        #[no_mangle]
        pub unsafe extern "C" fn tb_config_saved(
            h: *mut ::std::ffi::c_void,
            ctx: *const $crate::ffi::HostCtx,
            config: *const ::std::ffi::c_char,
        ) -> *mut ::std::ffi::c_char {
            $crate::ffi::guard(|| {
                let cfg = $crate::ffi::arg_json(config);
                $crate::ffi::plugin_ref(h).config_saved($crate::ffi::ctx_of(ctx), &cfg)?;
                Ok($crate::ffi::Value::Null)
            })
        }

        #[no_mangle]
        pub unsafe extern "C" fn tb_start(
            h: *mut ::std::ffi::c_void,
            ctx: *const $crate::ffi::HostCtx,
        ) -> *mut ::std::ffi::c_char {
            $crate::ffi::guard(|| {
                $crate::ffi::plugin_ref(h).start($crate::ffi::ctx_of(ctx))?;
                Ok($crate::ffi::Value::Null)
            })
        }

        #[no_mangle]
        pub unsafe extern "C" fn tb_stop(h: *mut ::std::ffi::c_void) -> *mut ::std::ffi::c_char {
            $crate::ffi::guard(|| {
                $crate::ffi::plugin_ref(h).stop()?;
                Ok($crate::ffi::Value::Null)
            })
        }

        #[no_mangle]
        pub unsafe extern "C" fn tb_action(
            h: *mut ::std::ffi::c_void,
            name: *const ::std::ffi::c_char,
            args: *const ::std::ffi::c_char,
        ) -> *mut ::std::ffi::c_char {
            $crate::ffi::guard(|| {
                let n = $crate::ffi::from_c(name);
                let a = $crate::ffi::arg_json(args);
                $crate::ffi::plugin_ref(h).action(&n, a)
            })
        }

        #[no_mangle]
        pub unsafe extern "C" fn tb_preview(
            h: *mut ::std::ffi::c_void,
            name: *const ::std::ffi::c_char,
            args: *const ::std::ffi::c_char,
        ) -> *mut ::std::ffi::c_char {
            $crate::ffi::guard(|| {
                let n = $crate::ffi::from_c(name);
                let a = $crate::ffi::arg_json(args);
                Ok($crate::ffi::ser(&$crate::ffi::plugin_ref(h).preview(&n, a)?))
            })
        }
    };
}
