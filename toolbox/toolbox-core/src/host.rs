//! 插件宿主：实例管理、配置读写、动作执行。
//!
//! # 为什么不在这里依赖 tauri
//!
//! GUI 与 CLI 共用本模块。事件通过 [`EventSink`] 注入，M1 先给空实现，
//! 后续 GUI 侧会换成转发到前端的 sink。

use crate::config::ConfigStore;
use crate::logging;
use crate::paths;
use plugin_api::{
    ConfigAccess, EventSink, Manifest, Plugin, PluginCtx, PluginError, PluginEvent, PluginState,
    Result,
};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

/// 列表项：manifest + 当前状态。
///
/// **不要改成 `#[serde(flatten)]`**。GUI、CLI、前端三处的消费方都按
/// `{ manifest: {...}, state: {...} }` 读取；扁平化会让 `detail.manifest`
/// 变成 `undefined`，且在渲染深处才炸（实测：点「插件」整页空白）。
/// 形状由 `serialized_shape_is_nested` 测试钉死。
#[derive(Debug, Serialize)]
pub struct PluginInfo {
    pub manifest: Manifest,
    pub state: PluginState,
    /// 启动时是否会自动拉起：`manifest.autostart` 或用户在插件页勾的（B2 逐插件自启）。
    /// 停用的插件也会如实报告这个"意愿"，界面据此显示开关状态。
    pub autostart: bool,
}

/// 详情：额外带上解析后的 schema 与已保存的配置。
#[derive(Debug, Serialize)]
pub struct PluginDetail {
    pub manifest: Manifest,
    pub state: PluginState,
    #[serde(rename = "configSchema")]
    pub config_schema: Value,
    pub config: Value,
    /// 见 [`PluginInfo::autostart`]
    pub autostart: bool,
}

pub struct PluginHost {
    plugins: Vec<Box<dyn Plugin>>,
    store: ConfigStore,
    /// GUI 在 setup 阶段注入；CLI 保持 NoopSink（进度走 stderr 由 CLI 自己打）。
    ///
    /// 用 `Arc<Mutex<..>>` 而不是 `Mutex<..>`：插件在 `init` 阶段就拿走了 sink，
    /// 而 GUI 的真实 sink 是构造之后才注入的。捕获一个"可后填"的句柄，
    /// 才能让早初始化的插件日志也进日志中心。
    sink: Arc<Mutex<Arc<dyn EventSink>>>,
    /// 已 start 的 daemon 插件。用于防重复启动，也是 stop 的合法前提。
    running: Mutex<HashSet<String>>,
    /// 被停用的插件 id（来自设置）。停用只影响"能不能用"，不影响是否注册。
    disabled: Mutex<HashSet<String>>,
    /// 用户勾了「随工具箱启动」的插件 id（B2）。与 `manifest.autostart` 取并集。
    autostart: Mutex<HashSet<String>>,
}

impl PluginHost {
    pub fn new(store: ConfigStore) -> Self {
        Self::build(store, crate::registry::all_plugins())
    }

    #[cfg(test)]
    pub(crate) fn with_plugins(store: ConfigStore, plugins: Vec<Box<dyn Plugin>>) -> Self {
        Self::build(store, plugins)
    }

    fn build(store: ConfigStore, plugins: Vec<Box<dyn Plugin>>) -> Self {
        let host = Self {
            plugins,
            store,
            sink: Arc::new(Mutex::new(Arc::new(NoopSink))),
            running: Mutex::new(HashSet::new()),
            disabled: Mutex::new(HashSet::new()),
            autostart: Mutex::new(HashSet::new()),
        };

        // 依赖注入（data_dir / config / sink）。**不是** start：不会起线程、不会抓窗口。
        // 失败只记日志——注入失败时插件会在动作里报"宿主未注入数据目录"，
        // 不影响其它插件与主界面。
        for plugin in &host.plugins {
            let id = plugin.manifest().id;
            match host.ctx(id) {
                Ok(ctx) => {
                    if let Err(e) = plugin.init(ctx) {
                        logging::warn(id, format!("依赖注入失败: {e}"));
                    }
                }
                Err(e) => logging::warn(id, format!("构造插件上下文失败: {e}")),
            }
        }

        host
    }

    /// 由 GUI 在启动时注入（设置里存的停用列表），也是启用/停用切换的入口。
    pub fn set_disabled(&self, ids: &[String]) {
        let mut guard = self.disabled.lock().expect("disabled 锁中毒");
        guard.clear();
        guard.extend(ids.iter().cloned());
    }

    pub fn is_disabled(&self, id: &str) -> bool {
        self.disabled.lock().expect("disabled 锁中毒").contains(id)
    }

    /// 由 GUI 在启动时注入，也是插件页开关的入口（B2 逐插件自启）。
    ///
    /// 只存"用户的意愿"；`manifest.autostart` 仍然算数（插件作者声明默认要自启）。
    pub fn set_autostart(&self, ids: &[String]) {
        let mut guard = self.autostart.lock().expect("autostart 锁中毒");
        guard.clear();
        guard.extend(ids.iter().cloned());
    }

    /// 这个插件启动时要不要自己起来。非 daemon 插件永远 false——
    /// 否则设置里残留的 id 会让界面显示一个不可能生效的开关。
    fn wants_autostart(&self, manifest: &Manifest) -> bool {
        manifest.daemon
            && (manifest.autostart
                || self.autostart.lock().expect("autostart 锁中毒").contains(manifest.id))
    }

    /// 启动时拉起所有"要自启"的常驻插件，返回每个插件的启动结果。
    ///
    /// 单个插件失败不中断其余——用户配错一个插件不该让其它自启也跟着不生效。
    pub fn start_autostart(&self) -> Vec<(String, Result<PluginState>)> {
        let mut out = Vec::new();
        for info in self.list() {
            if !info.autostart {
                continue;
            }
            if info.state == PluginState::Disabled {
                logging::debug(
                    "host",
                    format!("插件 `{}` 勾了自启但已被停用，跳过", info.manifest.id),
                );
                continue;
            }
            let id = info.manifest.id.to_string();
            let result = self.start(&id);
            out.push((id, result));
        }
        out
    }

    /// 由 GUI 在 Tauri setup 里调用，把插件事件转发到前端。
    pub fn set_sink(&self, sink: Arc<dyn EventSink>) {
        *self.sink.lock().expect("sink 锁中毒") = sink;
    }

    pub fn with_default_store() -> Result<Self> {
        Ok(Self::new(ConfigStore::from_env()?))
    }

    pub fn list(&self) -> Vec<PluginInfo> {
        self.plugins
            .iter()
            .map(|p| {
                let m = p.manifest();
                PluginInfo {
                    manifest: *m,
                    // 停用态由宿主覆盖：插件自己不知道被停用了
                    state: if self.is_disabled(m.id) {
                        PluginState::Disabled
                    } else {
                        p.state()
                    },
                    autostart: self.wants_autostart(m),
                }
            })
            .collect()
    }

    pub fn detail(&self, id: &str) -> Result<PluginDetail> {
        let plugin = self.expect(id)?;
        let m = plugin.manifest();
        let schema: Value = serde_json::from_str(m.config_schema)
            .map_err(|e| PluginError::internal(format!("插件 `{id}` 的 schema 非法: {e}")))?;

        Ok(PluginDetail {
            manifest: *m,
            state: if self.is_disabled(id) {
                PluginState::Disabled
            } else {
                plugin.state()
            },
            config_schema: schema,
            // 没保存过就让插件提供外部导入的初始值（只读），避免第一次保存把
            // 外部配置（如第三方 INI/JSON）用 schema 默认值覆盖掉。
            config: {
                let saved = self.store.load(id)?;
                if saved.is_null() {
                    plugin.initial_config().unwrap_or(Value::Null)
                } else {
                    saved
                }
            },
            autostart: self.wants_autostart(m),
        })
    }

    /// 已保存的配置；未保存过返回 `Null`。
    pub fn config(&self, id: &str) -> Result<Value> {
        self.expect(id)?;
        self.store.load(id)
    }

    /// 外部（界面 / 命令行）写入配置：先按插件 schema 校验，再原子落盘，
    /// 最后给插件一次"配置已保存"的钩子（保存即应用）。
    pub fn save_config(&self, id: &str, value: &Value) -> Result<()> {
        let plugin = self.expect(id)?;
        self.store
            .save(id, plugin.manifest().config_schema, value)?;

        let ctx = self.ctx(id)?;
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            plugin.config_saved(ctx, value)
        })) {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => {
                // 配置已经落盘了：错误语义是"保存成功但应用失败"，界面要提示清楚。
                logging::warn(id, format!("配置已保存，但应用失败: {e}"));
                Err(e)
            }
            Err(payload) => {
                let message = format!("插件 `{id}` 应用配置时 panic：{}", panic_text(payload));
                logging::error(id, &message);
                Err(PluginError::internal(message))
            }
        }
    }

    /// 执行动作。
    ///
    /// 参数按插件自己的 `config_schema` 校验——动作参数与配置字段共用同一套定义，
    /// 插件作者不需要为两者各写一遍。
    pub fn run_action(&self, id: &str, action: &str, args: Value) -> Result<Value> {
        let plugin = self.expect(id)?;
        let m = plugin.manifest();

        if self.is_disabled(id) {
            let message = format!("插件 `{id}` 已被停用，先在插件页启用");
            logging::warn(id, &message);
            return Err(PluginError::Conflict { message });
        }

        if !m.actions.iter().any(|a| a.name == action) {
            let message = format!("插件 `{id}` 没有声明动作 `{action}`");
            logging::warn(id, &message);
            return Err(PluginError::invalid("action", message));
        }

        if !args.is_null() {
            if let Err(e) = plugin_api::schema::check_str(m.config_schema, &args) {
                logging::warn(id, format!("动作 `{action}` 参数校验失败: {e}"));
                return Err(e);
            }
        }

        // M1 只跑无状态动作：不调用 start()/stop()，因此不需要构造 PluginCtx。
        // daemon 类插件（钩子、常驻线程）的生命周期管理在 M2 接。
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            plugin.action(action, args)
        }));

        match outcome {
            Ok(Ok(value)) => {
                logging::debug(id, format!("动作 `{action}` 完成"));
                Ok(value)
            }
            Ok(Err(e)) => {
                // 失败进日志中心；界面照样拿到结构化错误。
                logging::warn(id, format!("动作 `{action}` 失败: {e}"));
                Err(e)
            }
            Err(payload) => {
                let message = format!(
                    "插件 `{id}` 执行 `{action}` 时 panic：{}",
                    panic_text(payload)
                );
                logging::error(id, &message);
                Err(PluginError::internal(message))
            }
        }
    }

    /// 危险动作的预演（dry-run）。
    ///
    /// 与 [`PluginHost::run_action`] 的区别只有一点：不执行，只让插件说"会发生什么"。
    /// 契约要求插件的 `preview` 零副作用（不建目录、不写文件），所以这里可以放心
    /// 在用户点「确认」之前调用。
    ///
    /// 校验顺序与 `run_action` 保持一致：停用 → 动作存在 → 参数合法。
    pub fn preview(&self, id: &str, action: &str, args: Value) -> Result<plugin_api::Preview> {
        let plugin = self.expect(id)?;
        let m = plugin.manifest();

        if self.is_disabled(id) {
            let message = format!("插件 `{id}` 已被停用，先在插件页启用");
            return Err(PluginError::Conflict { message });
        }
        if !m.actions.iter().any(|a| a.name == action) {
            return Err(PluginError::invalid(
                "action",
                format!("插件 `{id}` 没有声明动作 `{action}`"),
            ));
        }
        if !args.is_null() {
            if let Err(e) = plugin_api::schema::check_str(m.config_schema, &args) {
                return Err(e);
            }
        }

        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| plugin.preview(action, args))) {
            Ok(result) => result,
            Err(payload) => {
                let message = format!(
                    "插件 `{id}` 预演 `{action}` 时 panic：{}",
                    panic_text(payload)
                );
                logging::error(id, &message);
                Err(PluginError::internal(message))
            }
        }
    }

    /// 启动常驻插件。只有 `daemon: true` 的插件有这个生命周期。
    ///
    /// 失败时把 id 从 running 里撤回——否则一次启动失败会让插件永久处于
    /// "已在运行"，之后既不能再启动也不能停止。
    pub fn start(&self, id: &str) -> Result<PluginState> {
        let plugin = self.expect(id)?;
        if !plugin.manifest().daemon {
            return Err(PluginError::invalid(
                "id",
                format!("插件 `{id}` 不是常驻型（daemon: false），没有启停生命周期"),
            ));
        }

        if self.is_disabled(id) {
            let message = format!("插件 `{id}` 已被停用，先在插件页启用");
            logging::warn(id, &message);
            return Err(PluginError::Conflict { message });
        }

        {
            let mut running = self.running.lock().expect("running 锁中毒");
            if !running.insert(id.to_string()) {
                return Err(PluginError::Conflict {
                    message: format!("插件 `{id}` 已在运行"),
                });
            }
        }

        let ctx = self.ctx(id)?;
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| plugin.start(ctx)));

        match outcome {
            Ok(Ok(())) => {
                logging::info(id, "已启动");
                Ok(plugin.state())
            }
            Ok(Err(e)) => {
                self.running.lock().expect("running 锁中毒").remove(id);
                logging::warn(id, format!("启动失败: {e}"));
                Err(e)
            }
            Err(payload) => {
                self.running.lock().expect("running 锁中毒").remove(id);
                let message = format!(
                    "插件 `{id}` 启动时 panic：{}",
                    panic_text(payload)
                );
                logging::error(id, &message);
                Err(PluginError::internal(message))
            }
        }
    }

    /// 停止常驻插件。未启动时报参数错误，而不是静默成功——
    /// 静默成功会掩盖"界面以为停了、实际还在跑"的状态不一致。
    pub fn stop(&self, id: &str) -> Result<PluginState> {
        let plugin = self.expect(id)?;

        let was_running = self.running.lock().expect("running 锁中毒").remove(id);
        if !was_running {
            return Err(PluginError::invalid(
                "id",
                format!("插件 `{id}` 当前未在运行"),
            ));
        }

        plugin.stop()?;
        logging::info(id, "已停止");
        Ok(plugin.state())
    }

    /// 插件是否处于已启动状态（宿主视角，不依赖插件自报）。
    pub fn is_running(&self, id: &str) -> bool {
        self.running.lock().expect("running 锁中毒").contains(id)
    }

    fn ctx(&self, id: &str) -> Result<PluginCtx> {
        // 延迟绑定：插件拿到的 sink 指向宿主当前持有的那个，宿主换 sink 后自动生效
        let inner: Arc<dyn EventSink> = Arc::new(SharedSink {
            target: self.sink.clone(),
        });
        Ok(PluginCtx {
            data_dir: paths::plugin_data_dir(id)?,
            config: Arc::new(FileConfig {
                id: id.to_string(),
                store: self.store.clone(),
            }),
            // 插件 emit 的事件里没有 id，这里包一层补上来源，
            // 否则日志中心里所有插件日志都归到同一个来源、无法筛。
            sink: Arc::new(NamedSink {
                id: id.to_string(),
                inner,
            }),
        })
    }

    fn expect(&self, id: &str) -> Result<&dyn Plugin> {
        paths::validate_id(id)?;
        self.plugins
            .iter()
            .map(AsRef::as_ref)
            .find(|p| p.manifest().id == id)
            .ok_or_else(|| PluginError::invalid("id", format!("没有 id 为 `{id}` 的插件")))
    }
}

fn panic_text(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "未知 panic".to_string()
    }
}

/// 注入给插件的配置读写。宿主代为落盘（原子写），插件不直接碰 config.json。
struct FileConfig {
    id: String,
    store: ConfigStore,
}

impl ConfigAccess for FileConfig {
    fn get(&self) -> Value {
        self.store.load(&self.id).unwrap_or(Value::Null)
    }

    fn set(&self, value: Value) -> Result<()> {
        // 插件写自己的配置不走 schema 校验：它已经在自己手里，
        // 外部（界面/CLI）写入才会校验。
        self.store.save_raw(&self.id, &value)
    }
}

/// 默认事件出口：丢弃。GUI 会用转发到前端的实现替换它。
struct NoopSink;

impl EventSink for NoopSink {
    fn emit(&self, _event: PluginEvent) {}
}

/// 给插件事件补上来源 id。
///
/// 分流规则：`Log` 事件进日志中心（按插件 id 归档）；其余（进度、状态）交给
/// 宿主 sink 推给前端——日志不走 IPC 实时推送，界面用轮询查，避免高频日志
/// 把 WebView 的 IPC 通道打满。
struct NamedSink {
    id: String,
    inner: Arc<dyn EventSink>,
}

impl EventSink for NamedSink {
    fn emit(&self, event: PluginEvent) {
        match event {
            PluginEvent::Log { level, message } => logging::log(level, &self.id, message),
            other => self.inner.emit(other),
        }
    }
}

/// 转发到宿主**当前**的 sink。
///
/// 存在的理由：插件在 `init` 时拿走 ctx，而 GUI 的真实 sink 是之后才 `set_sink` 的。
/// 若直接捕获当时的 `Arc`，先初始化的插件就会一直往 NoopSink 里写。
struct SharedSink {
    target: Arc<Mutex<Arc<dyn EventSink>>>,
}

impl EventSink for SharedSink {
    fn emit(&self, event: PluginEvent) {
        let sink = self.target.lock().expect("sink 锁中毒").clone();
        sink.emit(event);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    fn host(name: &str) -> PluginHost {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(name);
        let _ = std::fs::remove_dir_all(&root);
        PluginHost::new(ConfigStore::new(root))
    }

    pub(crate) fn mock_task_plugin() -> Box<dyn Plugin> {
        use plugin_api::{Action, Category, Concurrency, Manifest, Preview};

        static MOCK_MANIFEST: Manifest = Manifest {
            id: "mock-task",
            name: "测试任务插件",
            version: "0.1.0",
            category: Category::Other,
            icon: "mock-task.svg",
            concurrency: Concurrency::Exclusive,
            autostart: false,
            daemon: false,
            actions: &[
                Action {
                    name: "scan",
                    label: "扫描",
                    danger: false,
                    requires_host: false,
                },
                Action {
                    name: "run",
                    label: "执行",
                    danger: true,
                    requires_host: false,
                },
                Action {
                    name: "progress",
                    label: "查询进度",
                    danger: false,
                    requires_host: false,
                },
                Action {
                    name: "cancel",
                    label: "取消",
                    danger: false,
                    requires_host: false,
                },
            ],
            config_schema: r#"{"type":"object","properties":{"limit":{"type":"integer","minimum":1,"maximum":10}}}"#,
        };

        struct MockTask;
        impl Plugin for MockTask {
            fn manifest(&self) -> &Manifest {
                &MOCK_MANIFEST
            }
            fn state(&self) -> PluginState {
                PluginState::Stopped
            }
            fn start(&self, _ctx: plugin_api::PluginCtx) -> Result<()> {
                Err(PluginError::invalid("plugin", "mock-task 不是常驻插件"))
            }
            fn stop(&self) -> Result<()> {
                Err(PluginError::invalid("plugin", "mock-task 未在运行"))
            }
            fn action(&self, name: &str, _args: Value) -> Result<Value> {
                match name {
                    "scan" | "run" | "progress" | "cancel" => Ok(json!({ "ok": true })),
                    other => Err(PluginError::invalid("action", format!("未知动作 `{other}`"))),
                }
            }
            fn preview(&self, _name: &str, _args: Value) -> Result<Preview> {
                Ok(Preview {
                    summary: "mock".into(),
                    items: Vec::new(),
                    total_bytes: 0,
                })
            }
        }

        Box::new(MockTask)
    }

    #[test]
    fn lists_registered_plugins() {
        let h = host("host-list");
        let ids: Vec<&str> = h.list().iter().map(|p| p.manifest.id).collect();
        assert!(ids.contains(&"window-closer"), "实际: {ids:?}");
        // 脚手架插件已删除；它若再次出现，说明注册表没清干净
        assert!(!ids.contains(&"demo-count"), "demo-count 应已移除: {ids:?}");
    }

    #[test]
    fn unknown_plugin_is_invalid_params() {
        assert_eq!(
            host("host-unknown").detail("nope").unwrap_err().exit_code(),
            2
        );
    }

    #[test]
    fn runs_declared_action() {
        // scan 是只读动作：只枚举窗口，不会关掉任何东西。
        let out = host("host-run")
            .run_action("window-closer", "scan", Value::Null)
            .unwrap();
        assert!(out["windowCount"].is_number());
        assert!(out["windows"].is_array());
        assert!(out["matched"].is_array());
    }

    #[test]
    fn rejects_undeclared_action() {
        let e = host("host-badaction")
            .run_action("window-closer", "nope", Value::Null)
            .unwrap_err();
        assert_eq!(e.exit_code(), 2);
    }

    #[test]
    fn validates_args_against_schema() {
        // targets[].title 的 schema 要求 minLength: 1，传空串必须被拦下
        let e = host("host-badargs")
            .run_action(
                "window-closer",
                "scan",
                json!({ "targets": [{ "title": "" }] }),
            )
            .unwrap_err();
        assert_eq!(e.exit_code(), 2);
        assert!(e.to_payload().message.contains("不得少于"));
    }

    #[test]
    fn save_then_read_config() {
        let h = host("host-config");
        assert_eq!(h.config("window-closer").unwrap(), Value::Null);
        h.save_config(
            "window-closer",
            &json!({ "targets": [{ "title": "Notepad", "action": "minimize" }] }),
        )
        .unwrap();
        assert_eq!(
            h.config("window-closer").unwrap()["targets"][0]["title"],
            "Notepad"
        );
    }

    /// 非 daemon 插件没有启停生命周期，start 必须是参数错误。
    #[test]
    fn start_rejects_non_daemon() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp/host-start-nondaemon");
        let _ = std::fs::remove_dir_all(&root);
        let h = PluginHost::with_plugins(ConfigStore::new(root), vec![mock_task_plugin()]);
        let e = h.start("mock-task").unwrap_err();
        assert_eq!(e.exit_code(), 2);
        assert!(e.to_payload().message.contains("常驻"));
    }

    /// 未启动就停止必须是参数错误，不能静默成功。
    /// 静默成功会让界面显示"已停止"，实际资源（线程/钩子）从未释放。
    #[test]
    fn stop_without_start_is_invalid() {
        let e = host("host-stop-idle").stop("window-closer").unwrap_err();
        assert_eq!(e.exit_code(), 2);
    }

    #[test]
    fn running_set_starts_empty() {
        let h = host("host-running-empty");
        assert!(!h.is_running("window-closer"));
    }

    /// 插件在 `init` 阶段就拿到 sink，而 GUI 的 sink 是构造之后才注入的。
    /// `SharedSink` 必须让它照样收到事件——否则先初始化的插件日志会静默丢失。
    #[test]
    fn sink_injected_after_init_still_receives_events() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct Counting(Arc<AtomicUsize>);
        impl EventSink for Counting {
            fn emit(&self, _event: PluginEvent) {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }

        let h = host("host-late-sink");
        // 等价于插件 init 时拿到的那个 ctx
        let ctx = h.ctx("window-closer").unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        h.set_sink(Arc::new(Counting(hits.clone())));

        ctx.sink.emit(PluginEvent::Progress {
            percent: 1.0,
            message: "x".into(),
        });
        assert_eq!(hits.load(Ordering::Relaxed), 1, "晚注入的 sink 收不到事件");
    }

    /// 停用：列表里显示 `disabled`，动作与启动都被拒绝（冲突类，退出码 5），
    /// 但插件仍在注册表里——停用不是"删除"。
    #[test]
    fn disabled_plugin_is_listed_but_unusable() {
        let h = host("host-disabled");
        h.set_disabled(&["window-closer".to_string()]);

        let list = h.list();
        let wc = list
            .iter()
            .find(|p| p.manifest.id == "window-closer")
            .expect("停用不等于移除");
        assert_eq!(wc.state, PluginState::Disabled);

        let e = h
            .run_action("window-closer", "scan", Value::Null)
            .unwrap_err();
        assert_eq!(e.exit_code(), 5, "停用应报冲突类错误");

        // 启用后恢复可用
        h.set_disabled(&[]);
        assert_eq!(
            h.detail("window-closer").unwrap().state,
            PluginState::Stopped
        );
        assert!(h.run_action("window-closer", "scan", Value::Null).is_ok());
    }

    // ── B2 逐插件自启 ──

    /// 自启意愿 = `manifest.autostart` ∪ 用户勾的清单；非 daemon 插件永远 false。
    #[test]
    fn autostart_is_daemon_only_and_merges_user_list() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp/host-autostart-overlay");
        let _ = std::fs::remove_dir_all(&root);
        let h = PluginHost::with_plugins(
            ConfigStore::new(root),
            vec![window_closer::plugin(), mock_task_plugin()],
        );
        let wc = |h: &PluginHost| {
            h.list()
                .into_iter()
                .find(|p| p.manifest.id == "window-closer")
                .unwrap()
                .autostart
        };
        assert!(!wc(&h), "默认不自启");

        h.set_autostart(&["window-closer".into()]);
        assert!(wc(&h), "用户勾了就该自启");
        assert!(h.detail("window-closer").unwrap().autostart, "详情页也要能读到");

        // 非 daemon 插件即使用户清单里写了，也不会被标记（界面不会显示一个不可能生效的开关）
        h.set_autostart(&["mock-task".into()]);
        let mock = h
            .list()
            .into_iter()
            .find(|p| p.manifest.id == "mock-task")
            .unwrap();
        assert!(!mock.autostart, "非 daemon 插件没有自启概念");
    }

    /// 启动时真正把勾了的常驻插件拉起来；停用的跳过。
    #[test]
    fn start_autostart_launches_only_enabled_daemons() {
        let h = host("host-autostart-start");
        // 给 window-closer 一个永远不会匹配的标题：安全（不会真去关窗口），
        // 但足以让它通过参数校验并进入 running
        h.save_config(
            "window-closer",
            &json!({ "targets": [{ "title": "绝不存在的窗口标题-自启测试", "action": "minimize" }] }),
        )
        .unwrap();

        h.set_autostart(&["window-closer".into()]);
        let started = h.start_autostart();
        assert_eq!(started.len(), 1, "{started:?}");
        assert_eq!(started[0].0, "window-closer");
        assert!(started[0].1.is_ok(), "启动失败: {:?}", started[0].1);
        assert!(h.is_running("window-closer"));
        h.stop("window-closer").unwrap();

        // 停用后连尝试都不尝试
        h.set_disabled(&["window-closer".into()]);
        assert!(h.start_autostart().is_empty());
    }

    /// 一个插件自启失败不能挡住别的（这里 window-closer 没配目标 → 参数错误）。
    #[test]
    fn autostart_failure_is_reported_not_fatal() {
        let h = host("host-autostart-fail");
        h.set_autostart(&["window-closer".into()]);
        let started = h.start_autostart();
        assert_eq!(started.len(), 1);
        let err = started[0].1.as_ref().unwrap_err();
        assert_eq!(err.exit_code(), 2, "没配目标应是参数错误: {err}");
        assert!(!h.is_running("window-closer"));
    }

    /// 失败必须进日志中心，并且带上插件 id 作来源。
    ///
    /// 日志中心的来源字段靠 `NamedSink` / 这里的显式 record 补，插件自己 emit
    /// 的事件里没有 id；漏了它，界面上按来源筛就永远筛不出东西。
    #[test]
    fn failed_action_is_logged_with_plugin_source() {        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp/host-log");
        let _ = std::fs::remove_dir_all(&dir);
        // 全局日志只会初始化一次；本进程里只有这条测试调用 init。
        let store = logging::init(dir);
        let before = store.last_seq();

        let e = host("host-logaction")
            .run_action("window-closer", "nope", Value::Null)
            .unwrap_err();
        assert_eq!(e.exit_code(), 2);

        let recs = store.query(&logging::LogQuery {
            source: Some("window-closer".into()),
            after_seq: Some(before),
            ..Default::default()
        });
        assert!(!recs.is_empty(), "动作失败应写入日志中心");
        assert!(
            recs.iter().any(|r| r.message.contains("nope")),
            "日志里应带上动作名: {recs:?}"
        );
    }

    /// schema 字段顺序必须与 `schema.json` 的声明顺序一致。
    ///
    /// `serde_json::Value` 默认用 `BTreeMap`，会把字段按字母序重排，
    /// 配置界面的字段顺序因此被字母序接管（实测截图里「重复次数」跑到了「示例文本」前面）。
    /// 依赖 workspace 里 `serde_json` 的 `preserve_order` feature。
    #[test]
    fn schema_field_order_is_preserved() {
        let detail = host("host-order").detail("window-closer").unwrap();
        let keys: Vec<&str> = detail.config_schema["properties"]["targets"]["items"]["properties"]
            .as_object()
            .expect("properties 应为对象")
            .keys()
            .map(String::as_str)
            .collect();
        // 取前两个：字母序会是 action 先出现，声明序才是 title, matchMode 打头
        assert_eq!(
            &keys[..2],
            &["title", "matchMode"],
            "字段顺序被重排，检查 serde_json 是否漏了 preserve_order；实际: {keys:?}"
        );
    }

    /// 跨 IPC / CLI 的 JSON 形状必须固定为嵌套结构。
    ///
    /// 这条测试是为一个真实故障加的：`PluginInfo` 曾用 `#[serde(flatten)]`，
    /// 前端按 `detail.manifest.name` 读取 → `Cannot read properties of undefined`，
    /// 而当时所有测试都断言结构体字段，完全绕过了 serde，因此全绿。
    #[test]
    fn serialized_shape_is_nested() {
        let h = host("host-shape");

        // 按 id 取，不用 list()[0]：注册顺序随 xtask 生成顺序变化，
        // 索引断言会在新增插件后无故失败。
        let list = h.list();
        let item = list
            .iter()
            .find(|p| p.manifest.id == "window-closer")
            .expect("window-closer 应已注册");
        let info: Value = serde_json::to_value(item).unwrap();
        assert_eq!(info["manifest"]["id"], "window-closer");
        assert!(info["manifest"]["name"].is_string());
        assert!(info["state"]["state"].is_string());
        // 扁平化的标志：顶层不该出现 id
        assert!(info.get("id").is_none(), "顶层出现了 id，说明 manifest 被 flatten 了");

        let detail: Value = serde_json::to_value(h.detail("window-closer").unwrap()).unwrap();
        assert_eq!(detail["manifest"]["id"], "window-closer");
        assert!(detail["configSchema"].is_object());
        assert!(detail.get("id").is_none(), "顶层出现了 id，说明 manifest 被 flatten 了");
    }
}
