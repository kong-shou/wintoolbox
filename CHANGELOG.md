# Changelog

本项目所有值得记录的改动都写在这里。
格式遵循 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，
版本号遵循 [Semantic Versioning](https://semver.org/lang/zh-CN/)。

## [Unreleased]

### Added

- **`scripts/stage-plugins.ps1`：把 cdylib 插件投放到宿主扫描的目录**
  / Stage cdylib plugins where the host expects them.
  `audio-lan` / `speech-lan` 编译成 DLL，宿主只扫 `<exe 目录>\plugins\`，
  以前这一步靠手工复制，正常构建后插件会从列表里静默消失。
- **CI / Release 工作流**：push 与 PR 跑测试，推 `v*` 标签自动打包并发布。
- **`LICENSE`（MIT）、本文件、`README.en.md`**。

### Changed

- **开源前的去标识化**：删掉所有本机绝对路径（`controller-media` 的程序路径、
  `bgi-harvest` 的旧状态文件、README/手册里的示例路径），默认值一律改为"未配置"，
  由用户自己选一次。
  / Removed hard-coded personal absolute paths; defaults are now "not configured".
- **`dynplug`：插件目录不可用或为空时明确告警**
  / Dynamic plugin loader now warns instead of silently returning an empty list.
  GUI 会写进日志中心，CLI 写 stderr，并提示用 `scripts/stage-plugins.ps1` 投放。
- **`dynplug`：`.loaded\` 会清理旧副本**，每个插件稳定保留最近几份
  （以前只增多不清理，实测积了 14 份）。
- `workspace.package.authors` 改为 `kong-shou`，Tauri `identifier` 改为
  `io.github.kongshou.wintoolbox`。
- `build.ps1` 在 `build` 成功后自动投放 DLL 插件；`package-portable.ps1`
  把 `plugins\` 一起打进便携包。

### Fixed

- `audio-lan` 的 `drift_ppm` 初值无效（`unused_assignments` 警告），改为延迟初始化。

## [0.1.0] - 2026-12-12

首个公开版本。功能面在此之前的内部迭代中已经成型，这里按能力归类。

### Added

- **双入口**：GUI（`toolbox-app.exe`，Tauri 2 + React 19）与 CLI（`toolbox.exe`，clap），
  共用 `toolbox-core`，CLI 的 stdout 固定一行 JSON，退出码 0–6 与错误类型一一对应。
- **插件框架**：`plugin-api` 契约（`Manifest` / `Plugin` / `PluginError` / `Preview`），
  静态注册 + 运行期 DLL 加载（C ABI，`ABI_VERSION` 不符直接拒绝）。
- **schema 驱动界面**：插件只声明 `config_schema`，表单由前端 `SchemaForm` 生成；
  富控件支持 `path-picker`（原生对话框）、`window-picker`（实时窗口列表）、`key-capture`。
- **危险动作预演**：`preview()` 是 trait 必需方法（不做 dry-run 编译不过）；
  GUI 二次确认，CLI 缺 `--yes` 返回退出码 3。
- **插件**：视频压缩器（CPU / NVENC）、音视频合并、窗口清理器、手柄媒体控制、
  BGI 每日收获、BGI 日志日报、局域网音频、局域网转写。
- **日志中心**：内存环形缓冲 2000 条 + JSONL 落盘，2 MB × 3 轮转，界面双视图 + 增量刷新。
- **计划任务**：每天 HH:MM 或每隔 N 分钟，串行执行，危险动作需显式授权无人值守。
- **设置页**：主题/强调色、图片背景（覆盖/适应/平铺 + 透明度/模糊/遮罩）、
  备份导出与恢复（逐插件按当前 schema 重新校验）、清理日志。
- **系统集成**：托盘、单实例、关闭进托盘、开机自启（HKCU Run）、旧启动项检测与清理。
- **环境自检** `doctor`：数据目录可写、外部依赖（ffmpeg 等）是否就绪。

### 说明

- 便携版需要 WebView2 运行时（Windows 11 自带）与 ffmpeg（仅压缩/合并插件需要）。
- 未做代码签名，SmartScreen 会提示"未知发布者"。
- 两个局域网插件（47810 / 47820）**没有认证**，只适合自己家/自己手机用；
  机器连到不可信网络时请先停掉它们。
