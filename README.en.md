# WinToolbox (Starter / Core Edition)

[简体中文](README.md) · English

![platform](https://img.shields.io/badge/platform-Windows%2010%20%2F%2011-0078D6)
![rust](https://img.shields.io/badge/Rust-2021-DEA584)
![tauri](https://img.shields.io/badge/Tauri-2-24C8DB)
![license](https://img.shields.io/badge/license-MIT-green)

A lightweight, plugin-based Windows 10/11 script toolbox starter: **single-window GUI + JSON CLI**, with configuration forms generated automatically from each plugin's `config_schema`.

This clean starter edition ships with only one minimal example plugin (`window-closer`), the `plugins/_template/` scaffold, and full dynamic `.dll` plugin loading.

## Stack

| Layer | Choice |
| --- | --- |
| Core & plugins | Rust (`windows-sys` directly, no async runtime) |
| GUI | Tauri 2 + React 19 + TypeScript + Vite |
| CLI | `clap`, sharing `toolbox-core` with the GUI |

## Layout

```text
.
├── toolbox/
│   ├── plugin-api/         Plugin contract (Manifest / Plugin trait / schema validator / C ABI)
│   ├── toolbox-core/       Runtime: registry, host, config, logging, scheduler, backup, dynamic loader
│   ├── toolbox-app/        GUI binary (toolbox-app.exe)
│   ├── toolbox-cli/        CLI binary (toolbox.exe)
│   ├── toolbox-win/        Thin Win32 wrappers (window enumeration, single instance)
│   ├── xtask/              Scaffold tool (cargo xtask new-plugin)
│   └── renderer/           React + TypeScript frontend
├── plugins/
│   ├── window-closer/      Minimal example plugin (close/minimize matching windows)
│   └── _template/          New plugin template
├── scripts/                Build, plugin staging, and portable packaging scripts
├── docs/                   Portable build notes
└── Cargo.toml              Cargo workspace root
```

## Build & Test

Run in **PowerShell** via `scripts\build.ps1` (injects MSVC / Windows SDK environment automatically; do not run cargo from Git Bash).

```powershell
# Build frontend (embedded at compile time from toolbox/renderer/dist)
Push-Location toolbox\renderer
npm ci
npm run build
Pop-Location

# Check and test
.\scripts\build.ps1 check --workspace
.\scripts\build.ps1 test --workspace

# Release build and portable zip
.\scripts\build.ps1 build --release --workspace
.\scripts\package-portable.ps1 -SkipBuild
```

## Adding Plugins

- **Static built-in plugin**: `.\scripts\build.ps1 xtask new-plugin my-tool "My Tool"` (scaffolds from `plugins/_template/` and wires up registration automatically).
- **Dynamic DLL plugin**: set `crate-type = ["cdylib", "rlib"]`, export via `plugin_api::export_plugin!(plugin);`, and place the built `.dll` in `<exe dir>\plugins\` (or run `.\scripts\stage-plugins.ps1`).

## License

[MIT](LICENSE)
