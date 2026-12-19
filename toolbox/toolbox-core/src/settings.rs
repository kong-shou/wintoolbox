//! 应用级设置（A7）：界面偏好与运行环境条目。
//!
//! # 与插件配置分开放
//!
//! 插件配置在 `plugins\<id>\config.json`，由各自的 `config_schema` 校验；
//! 这里是**应用自己的**设置，文件是 `%APPDATA%\WinToolbox\config.json`
//! （与技术方案第 7 节的数据目录一致）。两者生命周期、校验方式都不同，
//! 混在一份文件里会让"恢复默认设置"顺手清掉用户的插件配置。
//!
//! # 读取永不失败
//!
//! 设置文件损坏、字段是未来的未知枚举值、文件被占用——一律退回默认值并记一条警告。
//! 设置页打不开比"配色丢了"严重得多，用户没法自己修。

use crate::config::atomic_replace;
use crate::logging;
use crate::paths;
use plugin_api::{PluginError, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// 主题模式。`system` 表示跟随 Windows 的浅色/深色，由前端解析。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// 强调色预设。具体色值在 `renderer/src/lib/accent.ts`，Rust 只存名字——
/// 配色属于表现层，改颜色不该要求重编译 Rust。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Accent {
    #[default]
    Blue,
    Teal,
    Purple,
    Rose,
    Green,
}

/// 背景图片的填充方式（A5）。CSS 细节与色值都在前端
/// （`renderer/src/lib/appearance.ts`），Rust 只存用户的选择——
/// 调背景效果不该要求重编译 Rust。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum BackgroundFill {
    /// 铺满窗口，超出部分裁掉
    #[default]
    Cover,
    /// 完整放进窗口，可能留边
    Contain,
    /// 原尺寸平铺
    Tile,
}

/// 滑块上限。前端 `input[type=range]` 用同一组数字，改这里要同步改前端。
pub const BACKGROUND_OPACITY_MAX: u32 = 100;
pub const BACKGROUND_BLUR_MAX: u32 = 40;
pub const BACKGROUND_MASK_MAX: u32 = 60;

/// 皮肤轴。`classic` 保持原有外观，`leafy-mist` 由前端随明暗模式切换
/// 晨露叶雾 / 月夜叶雾。Rust 只持久化名字，颜色和动效全部在前端。
pub const SKIN_CLASSIC: &str = "classic";
pub const SKIN_LEAFY_MIST: &str = "leafy-mist";

fn default_skin() -> String {
    SKIN_CLASSIC.to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub theme: Theme,
    /// 皮肤（`classic` / `leafy-mist`）。旧配置没有这个字段时取 classic。
    #[serde(default = "default_skin")]
    pub skin: String,
    pub accent: Accent,
    /// 关闭按钮最小化到托盘（而不是退出）。交接文档的默认行为。
    pub close_to_tray: bool,
    /// 启动时直接收进托盘，不闪窗口。
    pub start_minimized: bool,
    /// 被停用的插件 id。
    ///
    /// 停用不是"删除"：插件仍编译在程序里、仍在列表中，只是不能启动/执行动作
    /// （`PluginState::Disabled`，冲突类错误退出码 5）。UI 的启用/停用开关写这里。
    pub disabled_plugins: Vec<String>,

    /// 勾了「随工具箱启动」的插件 id（B2 逐插件自启）。
    ///
    /// 只对 `daemon: true` 的插件有意义。宿主启动时对
    /// `manifest.autostart || 这个列表` 的常驻插件调 `start()`；
    /// 清单里的非 daemon 插件会被忽略（不让 UI 的记忆值变成错误）。
    pub autostart_plugins: Vec<String>,

    /// 背景图片的绝对路径（A5）。空串 = 不启用背景，界面就是原来的纯色外观。
    ///
    /// 这里只存路径，**不读图片内容**：显示由前端 `applyBackground()` 通过 Tauri 的
    /// asset 协议完成（`main.rs` 在启动与保存时只放行这一个文件）。
    pub background_image: String,
    /// 填充方式：覆盖 / 适应 / 平铺
    pub background_fill: BackgroundFill,
    /// 图片透明度，0–100（%）。0 = 完全看不见，100 = 不透明
    pub background_opacity: u32,
    /// 高斯模糊半径，0–40（px）。0 = 不模糊
    pub background_blur: u32,
    /// 遮罩强度，0–60（%）：浅色主题压一层白、深色压一层黑，保证文字可读
    pub background_mask: u32,
}

impl AppSettings {
    /// 把数值字段夹回合法区间，并去掉路径两端的空白。
    ///
    /// 设置文件是**用户可以手改的**（也是旧备份、旧版本恢复的来源），
    /// 越界值不该让整份文件报废（`u32` 能装下 500，但 CSS `opacity: 500%` 是错的），
    /// 也不该让一个 `300` 把主题一起退回默认。
    pub fn normalize(mut self) -> Self {
        // 只认两个已知皮肤；手改出的未知值退回经典，不让整份设置作废。
        let skin = self.skin.trim().to_ascii_lowercase();
        self.skin = match skin.as_str() {
            SKIN_LEAFY_MIST => SKIN_LEAFY_MIST.to_string(),
            _ => SKIN_CLASSIC.to_string(),
        };
        self.background_image = self.background_image.trim().to_string();
        self.background_opacity = self.background_opacity.min(BACKGROUND_OPACITY_MAX);
        self.background_blur = self.background_blur.min(BACKGROUND_BLUR_MAX);
        self.background_mask = self.background_mask.min(BACKGROUND_MASK_MAX);
        // 手改/合并过多次的设置文件里可能出现重复 id：排序去重，读出来就是稳定的
        self.disabled_plugins.sort();
        self.disabled_plugins.dedup();
        self.autostart_plugins.sort();
        self.autostart_plugins.dedup();
        self
    }
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            skin: default_skin(),
            accent: Accent::Blue,
            close_to_tray: true,
            start_minimized: false,
            disabled_plugins: Vec::new(),
            autostart_plugins: Vec::new(),
            background_image: String::new(),
            background_fill: BackgroundFill::Cover,
            background_opacity: 100,
            background_blur: 0,
            // 默认压 20%：不压的话浅色文字直接落在照片上会看不清
            background_mask: 20,
        }
    }
}

/// `%APPDATA%\WinToolbox\config.json`
pub struct SettingsStore {
    root: PathBuf,
}

impl SettingsStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn from_env() -> Result<Self> {
        Ok(Self::new(paths::data_root()?))
    }

    pub fn path(&self) -> PathBuf {
        self.root.join("config.json")
    }

    /// 读设置。任何异常都退回默认值，只记警告不报错。
    pub fn load(&self) -> AppSettings {
        let path = self.path();
        match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<AppSettings>(crate::config::strip_bom(&bytes)) {
                // 手改过的文件可能带越界值：夹回区间，但保留其它字段
                Ok(s) => s.normalize(),
                Err(e) => {
                    logging::warn(
                        "app",
                        format!("设置文件无法解析（{}），使用默认设置: {e}", path.display()),
                    );
                    AppSettings::default()
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => AppSettings::default(),
            Err(e) => {
                logging::warn(
                    "app",
                    format!("设置文件读取失败（{}），使用默认设置: {e}", path.display()),
                );
                AppSettings::default()
            }
        }
    }

    /// 原子写。与插件配置共用 `atomic_replace`（MoveFileEx + 写穿）。
    ///
    /// 写之前同样 `normalize()`：拖滑块时前端可能送来 100.4 之类的边界值，
    /// 落盘的必须是合法区间内的整数。
    pub fn save(&self, settings: &AppSettings) -> Result<()> {
        let settings = settings.clone().normalize();
        let path = self.path();
        if let Some(dir) = path.parent() {
            paths::ensure_dir(dir)?;
        }

        let bytes = serde_json::to_vec_pretty(&settings).map_err(|e| PluginError::Io {
            message: format!("序列化设置失败: {e}"),
        })?;

        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, &bytes).map_err(|e| PluginError::Io {
            message: format!("写设置临时文件失败 {}: {e}", tmp.display()),
        })?;

        if let Err(e) = atomic_replace(&tmp, &path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }

        logging::info(
            "app",
            format!(
                "设置已保存（皮肤 {}，主题 {}，强调色 {}）",
                skin_name(&settings.skin),
                theme_name(settings.theme),
                accent_name(settings.accent)
            ),
        );
        Ok(())
    }

    /// 恢复默认值并落盘。
    pub fn reset(&self) -> Result<AppSettings> {
        let defaults = AppSettings::default();
        self.save(&defaults)?;
        Ok(defaults)
    }
}

fn theme_name(t: Theme) -> &'static str {
    match t {
        Theme::System => "跟随系统",
        Theme::Light => "浅色",
        Theme::Dark => "深色",
    }
}

fn accent_name(a: Accent) -> &'static str {
    match a {
        Accent::Blue => "蓝",
        Accent::Teal => "青",
        Accent::Purple => "紫",
        Accent::Rose => "玫红",
        Accent::Green => "绿",
    }
}

fn skin_name(s: &str) -> &'static str {
    match s {
        SKIN_LEAFY_MIST => "晨露工坊",
        _ => "经典",
    }
}

/// 判断路径是否落在数据目录里。`open_path` 只允许打开这些位置，
/// 避免 IPC 被当成任意目录启动器。
pub fn is_inside_data_root(path: &Path) -> bool {
    let Ok(root) = paths::data_root() else {
        return false;
    };
    let norm = |p: &Path| -> String {
        p.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    };
    let p = norm(path);
    let r = norm(&root);
    p == r || p.starts_with(&format!("{r}\\"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> SettingsStore {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(name);
        let _ = std::fs::remove_dir_all(&root);
        SettingsStore::new(root)
    }

    #[test]
    fn defaults_are_system_and_blue() {
        let s = AppSettings::default();
        assert_eq!(s.theme, Theme::System);
        assert_eq!(s.skin, SKIN_CLASSIC);
        assert_eq!(s.accent, Accent::Blue);
        // 交接文档定下的默认行为：关闭按钮收进托盘，启动时正常显示
        assert!(s.close_to_tray);
        assert!(!s.start_minimized);
    }

    #[test]
    fn missing_file_yields_defaults() {
        let s = store("settings-missing").load();
        assert_eq!(s, AppSettings::default());
    }

    #[test]
    fn save_then_load_roundtrip() {
        let store = store("settings-roundtrip");
        let v = AppSettings {
            theme: Theme::Dark,
            accent: Accent::Purple,
            ..Default::default()
        };
        store.save(&v).unwrap();
        assert_eq!(store.load(), v);
        // 临时文件必须清掉
        assert!(!store.path().with_extension("json.tmp").exists());
    }

    /// 设置文件坏了不能让设置页打不开：退回默认值即可。
    #[test]
    fn corrupt_file_falls_back_to_defaults() {
        let store = store("settings-corrupt");
        std::fs::create_dir_all(store.path().parent().unwrap()).unwrap();
        std::fs::write(store.path(), b"{ this is not json").unwrap();
        assert_eq!(store.load(), AppSettings::default());
    }

    /// 未来版本写入的未知枚举值，同样退回默认。
    #[test]
    fn unknown_enum_falls_back_to_defaults() {
        let store = store("settings-unknown");
        std::fs::create_dir_all(store.path().parent().unwrap()).unwrap();
        std::fs::write(store.path(), br#"{"theme":"solarized","accent":"blue"}"#).unwrap();
        assert_eq!(store.load(), AppSettings::default());
    }

    #[test]
    fn partial_file_uses_defaults_for_missing_fields() {
        let store = store("settings-partial");
        std::fs::create_dir_all(store.path().parent().unwrap()).unwrap();
        std::fs::write(store.path(), br#"{"theme":"dark"}"#).unwrap();
        let s = store.load();
        assert_eq!(s.theme, Theme::Dark);
        assert_eq!(s.accent, Accent::Blue, "缺失字段应取默认值");
    }

    /// A5 背景的默认值：不启用、覆盖、不透明、不模糊、压 20% 薄纱。
    #[test]
    fn background_defaults_are_neutral() {
        let s = AppSettings::default();
        assert_eq!(s.background_image, "", "默认不该有背景图");
        assert_eq!(s.background_fill, BackgroundFill::Cover);
        assert_eq!(s.background_opacity, 100);
        assert_eq!(s.background_blur, 0);
        assert_eq!(s.background_mask, 20);
    }

    /// 旧设置文件（A5 之前写的、或旧备份）没有 background* 字段，必须仍能读。
    #[test]
    fn old_settings_without_background_fields_use_defaults() {
        let store = store("settings-old-no-background");
        std::fs::create_dir_all(store.path().parent().unwrap()).unwrap();
        std::fs::write(store.path(), br#"{"theme":"dark","accent":"teal"}"#).unwrap();
        let s = store.load();
        assert_eq!(s.theme, Theme::Dark);
        assert_eq!(s.background_image, "");
        assert_eq!(s.background_fill, BackgroundFill::Cover);
        assert_eq!(s.background_opacity, 100);
        assert_eq!(s.background_mask, 20);
        assert_eq!(s.skin, SKIN_CLASSIC, "旧配置没有 skin 字段时应保持经典外观");
    }

    #[test]
    fn leafy_skin_roundtrip_and_shape() {
        let store = store("settings-skin-roundtrip");
        let v = AppSettings {
            skin: SKIN_LEAFY_MIST.to_string(),
            theme: Theme::Dark,
            ..Default::default()
        };
        store.save(&v).unwrap();
        assert_eq!(store.load(), v);
        let json = serde_json::to_value(AppSettings::default()).unwrap();
        assert_eq!(json["skin"], "classic", "跨 IPC 字段名必须是 skin");
        assert!(json.get("skin").is_some());
    }

    #[test]
    fn unknown_skin_falls_back_to_classic() {
        let store = store("settings-skin-unknown");
        std::fs::create_dir_all(store.path().parent().unwrap()).unwrap();
        std::fs::write(store.path(), br#"{"theme":"dark","skin":"solarized"}"#).unwrap();
        let s = store.load();
        assert_eq!(s.theme, Theme::Dark, "未知皮肤不该把主题一起丢掉");
        assert_eq!(s.skin, SKIN_CLASSIC);
    }

    /// 手改出来的越界值夹回区间，不能让整份设置退回默认（那会连主题一起丢）。
    #[test]
    fn out_of_range_background_values_are_clamped() {
        let store = store("settings-bg-clamp");
        std::fs::create_dir_all(store.path().parent().unwrap()).unwrap();
        std::fs::write(
            store.path(),
            br#"{"theme":"dark","backgroundOpacity":500,"backgroundBlur":999,"backgroundMask":300}"#,
        )
        .unwrap();
        let s = store.load();
        assert_eq!(s.theme, Theme::Dark, "越界背景值不该把主题一起丢掉");
        assert_eq!(s.background_opacity, BACKGROUND_OPACITY_MAX);
        assert_eq!(s.background_blur, BACKGROUND_BLUR_MAX);
        assert_eq!(s.background_mask, BACKGROUND_MASK_MAX);
    }

    /// 落盘也要夹一次：前端滑块在拖动过程中可能送来越界值。
    #[test]
    fn save_clamps_and_trims_background_fields() {
        let store = store("settings-bg-save-clamp");
        store
            .save(&AppSettings {
                background_image: "  C:\\pics\\bg.png  ".into(),
                background_opacity: 101,
                background_blur: 41,
                background_mask: 61,
                ..Default::default()
            })
            .unwrap();
        let s = store.load();
        assert_eq!(s.background_image, "C:\\pics\\bg.png", "路径两端空白应去掉");
        assert_eq!(s.background_opacity, 100);
        assert_eq!(s.background_blur, 40);
        assert_eq!(s.background_mask, 60);
    }

    /// 跨 IPC 的形状守卫：字段必须是 camelCase，枚举是 `cover` 这类小写串。
    /// 前端 `AppSettings` 接口按这些名字读，改名字必须两处一起改（README 的约定）。
    #[test]
    fn background_settings_shape_is_camel_case() {
        let v = serde_json::to_value(AppSettings::default()).unwrap();
        for key in [
            "backgroundImage",
            "backgroundFill",
            "backgroundOpacity",
            "backgroundBlur",
            "backgroundMask",
        ] {
            assert!(v.get(key).is_some(), "缺少字段 {key}，实际：{v}");
        }
        assert_eq!(v["backgroundFill"], "cover");
        assert_eq!(v["backgroundOpacity"], 100);
        // 反序列化也要认这三个小写串
        for (raw, expected) in [
            ("cover", BackgroundFill::Cover),
            ("contain", BackgroundFill::Contain),
            ("tile", BackgroundFill::Tile),
        ] {
            let s: AppSettings =
                serde_json::from_str(&format!(r#"{{"backgroundFill":"{raw}"}}"#)).unwrap();
            assert_eq!(s.background_fill, expected);
        }
    }

    /// 带 UTF-8 BOM 的文件也要能读。PowerShell 5.1 的 `Set-Content -Encoding utf8`
    /// 和记事本默认都会写 BOM，用户手改一次就会踩到；这种文件不该让设置被重置。
    #[test]
    fn bom_file_is_still_parsed() {
        let store = store("settings-bom");
        std::fs::create_dir_all(store.path().parent().unwrap()).unwrap();
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(br#"{"theme":"dark","accent":"teal"}"#);
        std::fs::write(store.path(), bytes).unwrap();

        let s = store.load();
        assert_eq!(s.theme, Theme::Dark, "BOM 不该让设置退回默认");
        assert_eq!(s.accent, Accent::Teal);
    }

    /// B2 逐插件自启：默认空；往返保留；重复 id 在读时就排好序去重（手改过也不会双启动）。
    #[test]
    fn autostart_plugins_default_empty_and_deduped() {
        assert!(AppSettings::default().autostart_plugins.is_empty());

        let store = store("settings-autostart");
        store
            .save(&AppSettings {
                autostart_plugins: vec!["window-closer".into(), "window-closer".into()],
                ..Default::default()
            })
            .unwrap();
        assert_eq!(store.load().autostart_plugins, vec!["window-closer"]);

        // 跨 IPC 的形状：前端按 `autostartPlugins` 读
        let v = serde_json::to_value(AppSettings::default()).unwrap();
        assert!(v.get("autostartPlugins").is_some(), "{v}");
    }

    #[test]
    fn reset_writes_defaults() {        let store = store("settings-reset");
        store
            .save(&AppSettings {
                theme: Theme::Light,
                accent: Accent::Rose,
                ..Default::default()
            })
            .unwrap();
        let back = store.reset().unwrap();
        assert_eq!(back, AppSettings::default());
        assert_eq!(store.load(), AppSettings::default());
    }

    #[test]
    fn data_root_guard_rejects_outside_paths() {
        let root = paths::data_root().unwrap();
        assert!(is_inside_data_root(&root));
        assert!(is_inside_data_root(&root.join("logs")));
        assert!(!is_inside_data_root(Path::new("C:\\Windows")));
        // 前缀相同但不同目录，不能放过
        let sibling = root.with_file_name("WinToolboxEvil");
        assert!(!is_inside_data_root(&sibling));
    }
}
