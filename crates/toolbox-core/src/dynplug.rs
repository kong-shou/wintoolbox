//! 运行时加载 DLL 插件（C ABI，见 `plugin_api::ffi`）。
//!
//! 目录：`<exe 同目录>\plugins\*.dll`。
//! 加载时先把每个 DLL 复制到 `plugins\.loaded\<名字>-<毫秒>.dll` 再加载，
//! 所以重新编译时原文件不会被占用。DLL 加载后不卸载（它要活到进程结束，
//! 插件线程可能还在跑；这一点与移交手册里 ViGEm DLL 的决定一致）。
//!
//! 版本不一致（ABI）的 DLL 会被跳过并在 stderr 说明，不影响其它插件。

use plugin_api::ffi::{self, HostCtx};
use plugin_api::{
    Action, Category, ConfigAccess, Concurrency, EventSink, Manifest, Plugin, PluginCtx,
    PluginError, PluginEvent, PluginState, Preview, Result,
};
use serde::Deserialize;
use serde_json::Value;
use std::ffi::{c_char, c_void, CString};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

type FnAbi = unsafe extern "C" fn() -> u32;
type FnCreate = unsafe extern "C" fn() -> *mut c_void;
type FnDestroy = unsafe extern "C" fn(*mut c_void);
type FnFree = unsafe extern "C" fn(*mut c_char);
type FnHandle = unsafe extern "C" fn(*mut c_void) -> *mut c_char;
type FnCtx = unsafe extern "C" fn(*mut c_void, *const HostCtx) -> *mut c_char;
type FnCfgSaved = unsafe extern "C" fn(*mut c_void, *const HostCtx, *const c_char) -> *mut c_char;
type FnAction = unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> *mut c_char;

/// 一个 DLL 导出的全部函数。
#[derive(Clone, Copy)]
struct Fns {
    create: FnCreate,
    destroy: FnDestroy,
    free: FnFree,
    manifest: FnHandle,
    state: FnHandle,
    init: FnCtx,
    start: FnCtx,
    stop: FnHandle,
    action: FnAction,
    preview: FnAction,
    initial_config: FnHandle,
    config_saved: FnCfgSaved,
}

/// 已加载的 DLL。清单在加载时读一次并泄漏（插件数量固定，代价可忽略）。
struct Lib {
    fns: Fns,
    manifest: &'static Manifest,
    path: PathBuf,
}
// 函数指针与 'static 清单都是只读的；插件的线程安全由插件自己的 trait 约定保证。
unsafe impl Send for Lib {}
unsafe impl Sync for Lib {}

/// 一个 DLL 插件实例（句柄指向 DLL 内部的 `Box<dyn Plugin>`）。
pub struct DynPlugin {
    lib: Arc<Lib>,
    h: *mut c_void,
}
unsafe impl Send for DynPlugin {}
unsafe impl Sync for DynPlugin {}

impl Drop for DynPlugin {
    fn drop(&mut self) {
        if !self.h.is_null() {
            unsafe { (self.lib.fns.destroy)(self.h) };
        }
    }
}

static LIBS: OnceLock<Vec<Arc<Lib>>> = OnceLock::new();

/// 当前动态加载的全部插件（每次调用都新建实例，与静态插件语义一致）。
pub fn plugins() -> Vec<Box<dyn Plugin>> {
    let libs = LIBS.get_or_init(load_dir);
    libs.iter()
        .filter_map(|lib| {
            let h = unsafe { (lib.fns.create)() };
            if h.is_null() {
                None
            } else {
                Some(Box::new(DynPlugin {
                    lib: lib.clone(),
                    h,
                }) as Box<dyn Plugin>)
            }
        })
        .collect()
}

fn plugin_dir() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join("plugins"))
}

const SOURCE: &str = "dynplug";

/// 缓存里每个插件保留的历史副本数量。
///
/// 每次加载都要把 DLL 复制到 `.loaded\` 才不会被占用（重新编译时锁文件），
/// 但不清理会无限堆积——每次启动都会新增一份。
///
/// 稳态是 `KEEP_CACHE + 1`：本轮刚映射的那份删不掉（上一个进程的句柄也可能
/// 还没完全释放），所以按 4 留 4 → 目录里稳定是 5 份左右。这是纯清理，
/// 删不掉就等下次，绝不影响加载。
const KEEP_CACHE: usize = 4;

fn load_dir() -> Vec<Arc<Lib>> {
    let Some(dir) = plugin_dir() else {
        let msg = "无法确定 exe 所在目录，动态插件不会加载";
        eprintln!("[dynplug] {msg}");
        crate::logging::warn(SOURCE, msg);
        return Vec::new();
    };
    let rd = match std::fs::read_dir(&dir) {
        Ok(rd) => rd,
        Err(e) => {
            // 目录不存在是**正常情况**（不是每个发行形态都带动态插件），
            // 但必须是**可见**的：曾经因为这里静默返回空表，
            // 重建后插件从列表里凭空少掉，没有任何提示。
            let msg = format!(
                "插件目录不可用 {}：{e}（动态插件不会加载；构建后用 scripts\\stage-plugins.ps1 投放）",
                dir.display()
            );
            eprintln!("[dynplug] {msg}");
            crate::logging::warn(SOURCE, msg);
            return Vec::new();
        }
    };
    let cache = dir.join(".loaded");
    let mut out = Vec::new();
    let mut seen = 0usize;
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().and_then(|s| s.to_str()) != Some("dll") {
            continue;
        }
        seen += 1;
        match load_one(&p, &cache) {
            Ok(lib) => {
                let msg = format!("已加载 {} ({})", lib.manifest.id, lib.path.display());
                eprintln!("[dynplug] {msg}");
                out.push(Arc::new(lib));
            }
            Err(e) => {
                let msg = format!("跳过 {}：{e}", p.display());
                eprintln!("[dynplug] {msg}");
                crate::logging::warn(SOURCE, msg);
            }
        }
    }
    if seen == 0 {
        let msg = format!(
            "插件目录里没有 DLL：{}（动态插件不会加载；构建后用 scripts\\stage-plugins.ps1 投放）",
            dir.display()
        );
        eprintln!("[dynplug] {msg}");
        crate::logging::warn(SOURCE, msg);
    }
    prune_cache(&cache);
    out
}

/// 清掉 `.loaded\` 里多余的旧副本。
///
/// 文件名是 `<stem>-<毫秒>.dll`。按修改时间排序后，同一个 stem 只留最近的
/// [`KEEP_CACHE`] 份。删不掉（被占用）就跳过——这是纯清理，失败不该影响加载。
fn prune_cache(cache: &Path) {
    let Ok(rd) = std::fs::read_dir(cache) else {
        return;
    };
    let mut by_stem: std::collections::HashMap<String, Vec<(std::time::SystemTime, PathBuf)>> =
        std::collections::HashMap::new();
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().and_then(|s| s.to_str()) != Some("dll") {
            continue;
        }
        let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        // `audio_lan-1730000000000` → `audio_lan`
        let key = stem.rsplit_once('-').map(|(k, _)| k).unwrap_or(stem);
        let mtime = e
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        by_stem
            .entry(key.to_string())
            .or_default()
            .push((mtime, p.clone()));
    }
    for (_, mut files) in by_stem {
        if files.len() <= KEEP_CACHE {
            continue;
        }
        files.sort_by(|a, b| b.0.cmp(&a.0)); // 新的在前
        for (_, p) in files.into_iter().skip(KEEP_CACHE) {
            if let Err(e) = std::fs::remove_file(&p) {
                // 上一个进程刚卸载、句柄还没释放时删不掉是正常的；
                // 下一轮启动会再试，目录不会因此无限增长。
                crate::logging::debug(SOURCE, format!("清理旧副本失败 {}：{e}", p.display()));
            }
        }
    }
}

fn load_one(src: &Path, cache: &Path) -> Result<Lib> {
    std::fs::create_dir_all(cache)?;
    let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("plugin");
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let dst = cache.join(format!("{stem}-{ms}.dll"));
    std::fs::copy(src, &dst)?;

    let wide: Vec<u16> = dst
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let m: HMODULE = unsafe { LoadLibraryW(wide.as_ptr()) };
    if m.is_null() {
        return Err(PluginError::internal(format!(
            "LoadLibrary 失败：{}",
            dst.display()
        )));
    }

    let abi: FnAbi = unsafe { sym(m, "tb_abi_version")? };
    let got = unsafe { abi() };
    if got != ffi::ABI_VERSION {
        return Err(PluginError::internal(format!(
            "ABI 版本不一致：DLL={got}，宿主={}",
            ffi::ABI_VERSION
        )));
    }

    let fns = unsafe { resolve(m)? };
    let tmp = unsafe { (fns.create)() };
    if tmp.is_null() {
        return Err(PluginError::internal("tb_create 返回空句柄"));
    }
    let manifest_v = unsafe { take(fns.free, (fns.manifest)(tmp)) };
    unsafe { (fns.destroy)(tmp) };
    let manifest = to_manifest(manifest_v?)?;
    Ok(Lib {
        fns,
        manifest,
        path: src.to_path_buf(),
    })
}

unsafe fn sym<T: Copy>(m: HMODULE, name: &str) -> Result<T> {
    let c = CString::new(name).map_err(|e| PluginError::internal(e.to_string()))?;
    match GetProcAddress(m, c.as_ptr() as *const u8) {
        Some(f) => Ok(std::mem::transmute_copy::<_, T>(&f)),
        None => Err(PluginError::internal(format!("DLL 缺少导出 {name}"))),
    }
}

unsafe fn resolve(m: HMODULE) -> Result<Fns> {
    Ok(Fns {
        create: sym(m, "tb_create")?,
        destroy: sym(m, "tb_destroy")?,
        free: sym(m, "tb_free_string")?,
        manifest: sym(m, "tb_manifest")?,
        state: sym(m, "tb_state")?,
        init: sym(m, "tb_init")?,
        start: sym(m, "tb_start")?,
        stop: sym(m, "tb_stop")?,
        action: sym(m, "tb_action")?,
        preview: sym(m, "tb_preview")?,
        initial_config: sym(m, "tb_initial_config")?,
        config_saved: sym(m, "tb_config_saved")?,
    })
}

/// 解信封：`{"ok":..}` 或 `{"err":..}`，并释放 DLL 分配的字符串。
unsafe fn take(free: FnFree, p: *mut c_char) -> Result<Value> {
    if p.is_null() {
        return Err(PluginError::internal("插件返回空指针"));
    }
    let text = ffi::from_c(p);
    free(p);
    let v: Value = serde_json::from_str(&text)
        .map_err(|e| PluginError::internal(format!("插件返回了无效 JSON：{e}")))?;
    if let Some(err) = v.get("err") {
        return Err(ffi::wire_err(err));
    }
    Ok(v.get("ok").cloned().unwrap_or(Value::Null))
}

#[derive(Deserialize)]
struct ManifestDto {
    id: String,
    name: String,
    version: String,
    category: Category,
    icon: String,
    concurrency: Concurrency,
    autostart: bool,
    daemon: bool,
    actions: Vec<ActionDto>,
    config_schema: String,
}

#[derive(Deserialize)]
struct ActionDto {
    name: String,
    label: String,
    danger: bool,
    requires_host: bool,
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn to_manifest(v: Value) -> Result<&'static Manifest> {
    let d: ManifestDto = serde_json::from_value(v)
        .map_err(|e| PluginError::internal(format!("清单格式不对：{e}")))?;
    let actions: Vec<Action> = d
        .actions
        .into_iter()
        .map(|a| Action {
            name: leak(a.name),
            label: leak(a.label),
            danger: a.danger,
            requires_host: a.requires_host,
        })
        .collect();
    let actions: &'static [Action] = Box::leak(actions.into_boxed_slice());
    Ok(Box::leak(Box::new(Manifest {
        id: leak(d.id),
        name: leak(d.name),
        version: leak(d.version),
        category: d.category,
        icon: leak(d.icon),
        concurrency: d.concurrency,
        autostart: d.autostart,
        daemon: d.daemon,
        actions,
        config_schema: leak(d.config_schema),
    })))
}

// ─────────────────────────── 宿主回调 ───────────────────────────

/// 每次 init/start 给插件的一份上下文。泄漏是有意的：插件线程可能比调用活得更久。
struct Bridge {
    cfg: Arc<dyn ConfigAccess>,
    sink: Arc<dyn EventSink>,
    data_dir: CString,
}

unsafe extern "C" fn cb_config_get(user: *mut c_void) -> *mut c_char {
    let b = &*(user as *const Bridge);
    ffi::to_c(b.cfg.get().to_string())
}

unsafe extern "C" fn cb_config_set(user: *mut c_void, json: *const c_char) -> *mut c_char {
    let b = &*(user as *const Bridge);
    match b.cfg.set(ffi::arg_json(json)) {
        Ok(()) => std::ptr::null_mut(),
        Err(e) => ffi::to_c(ffi::err_wire(&e).to_string()),
    }
}

unsafe extern "C" fn cb_emit(user: *mut c_void, json: *const c_char) {
    let b = &*(user as *const Bridge);
    if let Ok(ev) = serde_json::from_str::<PluginEvent>(&ffi::from_c(json)) {
        b.sink.emit(ev);
    }
}

unsafe extern "C" fn cb_free(s: *mut c_char) {
    ffi::free_c(s);
}

fn host_ctx(ctx: &PluginCtx) -> *const HostCtx {
    let data_dir = CString::new(ctx.data_dir.to_string_lossy().replace('\0', "")).unwrap_or_default();
    let bridge: &'static Bridge = Box::leak(Box::new(Bridge {
        cfg: ctx.config.clone(),
        sink: ctx.sink.clone(),
        data_dir,
    }));
    let hc: &'static HostCtx = Box::leak(Box::new(HostCtx {
        user: bridge as *const Bridge as *mut c_void,
        data_dir: bridge.data_dir.as_ptr(),
        config_get: cb_config_get,
        config_set: cb_config_set,
        emit: cb_emit,
        free_string: cb_free,
    }));
    hc
}

fn cstr(s: &str) -> Result<CString> {
    CString::new(s).map_err(|_| PluginError::invalid("参数", "含有非法的 \\0 字符"))
}

// ─────────────────────────── Plugin 实现 ───────────────────────────

impl DynPlugin {
    fn call(&self, f: FnHandle) -> Result<Value> {
        let p = unsafe { f(self.h) };
        unsafe { take(self.lib.fns.free, p) }
    }

    fn call_ctx(&self, f: FnCtx, ctx: &PluginCtx) -> Result<Value> {
        let hc = host_ctx(ctx);
        let p = unsafe { f(self.h, hc) };
        unsafe { take(self.lib.fns.free, p) }
    }

    fn call_named(&self, f: FnAction, name: &str, args: &Value) -> Result<Value> {
        let n = cstr(name)?;
        let a = cstr(&args.to_string())?;
        let p = unsafe { f(self.h, n.as_ptr(), a.as_ptr()) };
        unsafe { take(self.lib.fns.free, p) }
    }
}

impl Plugin for DynPlugin {
    fn manifest(&self) -> &Manifest {
        self.lib.manifest
    }

    fn state(&self) -> PluginState {
        self.call(self.lib.fns.state)
            .ok()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_else(|| PluginState::Error("读取插件状态失败".into()))
    }

    fn init(&self, ctx: PluginCtx) -> Result<()> {
        self.call_ctx(self.lib.fns.init, &ctx).map(|_| ())
    }

    fn initial_config(&self) -> Option<Value> {
        match self.call(self.lib.fns.initial_config) {
            Ok(Value::Null) | Err(_) => None,
            Ok(v) => Some(v),
        }
    }

    fn config_saved(&self, ctx: PluginCtx, config: &Value) -> Result<()> {
        let hc = host_ctx(&ctx);
        let c = cstr(&config.to_string())?;
        let p = unsafe { (self.lib.fns.config_saved)(self.h, hc, c.as_ptr()) };
        unsafe { take(self.lib.fns.free, p) }.map(|_| ())
    }

    fn start(&self, ctx: PluginCtx) -> Result<()> {
        self.call_ctx(self.lib.fns.start, &ctx).map(|_| ())
    }

    fn stop(&self) -> Result<()> {
        self.call(self.lib.fns.stop).map(|_| ())
    }

    fn action(&self, name: &str, args: Value) -> Result<Value> {
        self.call_named(self.lib.fns.action, name, &args)
    }

    fn preview(&self, name: &str, args: Value) -> Result<Preview> {
        let v = self.call_named(self.lib.fns.preview, name, &args)?;
        serde_json::from_value(v)
            .map_err(|e| PluginError::internal(format!("预演结果格式不对：{e}")))
    }
}
