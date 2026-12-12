//! 内置插件注册表。
//!
//! 用显式表而不是 `inventory` / `linkme` 分布式注册：可读、可调试、IDE 能跳转，
//! 代价只是加一行；分布式注册在 LTO + 静态链接下有被优化掉的历史问题。
//!
//! `cargo xtask new-plugin` 会自动维护下方的注册锚点，不需要手改。

use plugin_api::Plugin;

/// 返回全部内置插件。
///
/// `cargo xtask new-plugin` 会在注册锚点后插入 `plugins.push(<mod>::plugin());`。
pub fn all_plugins() -> Vec<Box<dyn Plugin>> {
    // `mut` 由 xtask 插入的 push 使用；插件还没接入时看着像多余，故显式允许
    #[allow(unused_mut)]
    let mut plugins: Vec<Box<dyn Plugin>> = Vec::new();
    // @@AUTO-REGISTER@@ 以下由 xtask 自动维护，请勿手改
    // audio-lan 已改成 DLL 插件，由 dynplug 从 <exe 目录>\plugins\ 加载（见 dynplug.rs）
    plugins.push(controller_media::plugin());
    plugins.push(av_merger::plugin());
    plugins.push(bgi_log::plugin());
    plugins.push(bgi_harvest::plugin());
    plugins.push(video_compressor::plugin());
    plugins.push(window_closer::plugin());
    plugins.extend(crate::dynplug::plugins());
    plugins
}

/// 按 id 查插件。
pub fn find(id: &str) -> Option<Box<dyn Plugin>> {
    all_plugins().into_iter().find(|p| p.manifest().id == id)
}
