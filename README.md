# WinToolbox (Starter / Core Edition)

简体中文 · [English](README.en.md)

![platform](https://img.shields.io/badge/platform-Windows%2010%20%2F%2011-0078D6)
![rust](https://img.shields.io/badge/Rust-2021-DEA584)
![tauri](https://img.shields.io/badge/Tauri-2-24C8DB)
![license](https://img.shields.io/badge/license-MIT-green)

Windows 10/11 轻量插件化脚本工具箱骨架：**单窗口 GUI + 命令行双入口**，配置界面由插件声明的 `config_schema` 自动生成。

本版为精简的**空白起步版**：仅内置 1 个轻量通用示例插件 `window-closer`（窗口清理器），并附带 `plugins/_template/` 脚手架与完整的动态 DLL 热加载机制，适合直接作为二次开发底座。

## 技术栈

| 层 | 选型 |
| --- | --- |
| 核心 + 插件 | Rust（`windows-sys` 直接调用 Win32 API，无 async 运行时） |
| GUI | Tauri 2 + React 19 + TypeScript + Vite |
| CLI | `clap`，与 GUI 共享 `toolbox-core` |

## 两条核心约束

1. **`toolbox-core` 与 `plugin-api` 不得依赖 `tauri`。**  
   `toolbox-cli` 复用同一套插件逻辑，事件统一通过 `plugin_api::EventSink` 输出。
2. **`Cargo.toml` 中不得设置 `panic = "abort"`。**  
   插件 `action` 依赖 `std::panic::catch_unwind` 隔离 panic 并转为错误状态。

## 目录结构

```text
.
├── toolbox/
│   ├── plugin-api/         插件契约（Manifest / Plugin trait / Schema 校验 / C ABI）
│   ├── toolbox-core/       运行时：注册表、宿主、配置、日志、调度器、备份、动态插件加载
│   ├── toolbox-app/        GUI 入口（toolbox-app.exe，windows subsystem）
│   ├── toolbox-cli/        CLI 入口（toolbox.exe，console subsystem）
│   ├── toolbox-win/        Win32 薄封装（窗口枚举、单实例）
│   ├── xtask/              脚手架工具（cargo xtask new-plugin）
│   └── renderer/           React + TypeScript 前端
├── plugins/
│   ├── window-closer/      轻量通用示例插件（按标题关闭/最小化窗口）
│   └── _template/          新插件模板脚手架
├── scripts/                构建、插件投放、便携版打包脚本
├── docs/                   便携版说明文档
└── Cargo.toml              Cargo Workspace 根配置
```

## 快速开始

> 请在 **PowerShell** 中使用 `scripts\build.ps1` 构建（会自动注入 MSVC / Windows SDK 环境变量；请勿在 Git Bash 下运行 cargo）。

```powershell
# 1. 构建前端（Tauri 编译时会嵌入 toolbox/renderer/dist）
Push-Location toolbox\renderer
npm ci
npm run build
Pop-Location

# 2. 检查与测试
.\scripts\build.ps1 check --workspace
.\scripts\build.ps1 test --workspace

# 3. Release 构建与便携版打包
.\scripts\build.ps1 build --release --workspace
.\scripts\package-portable.ps1 -SkipBuild
```

## CLI 常用命令

```powershell
.\target\release\toolbox.exe doctor
.\target\release\toolbox.exe plugin list
.\target\release\toolbox.exe plugin info window-closer
.\target\release\toolbox.exe plugin run window-closer scan
```

所有 CLI 输出均为 JSON（结果走 `stdout`，日志走 `stderr`）。

## 新增插件

### 方式一：静态内置插件（使用脚手架）

```powershell
.\scripts\build.ps1 xtask new-plugin my-tool "我的工具"
```

脚手架会自动完成：复制 `plugins/_template/`、替换占位符、注册到 `toolbox/toolbox-core/src/registry.rs`、添加到 `toolbox-core/Cargo.toml` 与根 `Cargo.toml`。

### 方式二：动态 DLL 插件

将插件 `Cargo.toml` 的 `[lib]` 设为 `crate-type = ["cdylib", "rlib"]` 并使用 `plugin_api::export_plugin!(plugin);`。  
编译后将 `.dll` 放入 `<exe 同目录>\plugins\`（或运行 `.\scripts\stage-plugins.ps1`），宿主启动时会自动复制进 `.loaded\` 热加载。

## 数据目录

| 用途 | 路径 |
| --- | --- |
| 全局设置 | `%APPDATA%\WinToolbox\config.json` |
| 插件配置 | `%APPDATA%\WinToolbox\plugins\<id>\config.json` |
| 插件数据 | `%APPDATA%\WinToolbox\data\<id>\` |
| 运行日志 | `%APPDATA%\WinToolbox\logs\toolbox.log` |

## 许可

[MIT](LICENSE)
