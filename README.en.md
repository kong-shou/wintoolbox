# WinToolbox

[简体中文](README.md) · English

![platform](https://img.shields.io/badge/platform-Windows%2010%20%2F%2011-0078D6)
![rust](https://img.shields.io/badge/Rust-2021-DEA584)
![tauri](https://img.shields.io/badge/Tauri-2-24C8DB)
![license](https://img.shields.io/badge/license-MIT-green)

A Windows 10/11 toolbox with **one GUI and one CLI over the same plugin runtime**.
Every capability is a plugin crate; the configuration UI is generated from the
plugin's `config_schema`, so adding a feature means writing one Rust crate —
not touching the frontend.

> Status, build/ops notes and the scars behind the design decisions live in
> `docs/移交手册.md` (Chinese). Changelog: `CHANGELOG.md`. License: MIT.

## Stack

| Layer | Choice |
|---|---|
| Core + plugins | Rust, raw P/Invoke through `windows-sys` (no async runtime, no logging framework) |
| GUI | Tauri 2 + React 19 + TypeScript + Vite |
| CLI | `clap`, sharing `toolbox-core` with the GUI |

## Two rules the codebase does not bend

1. **`toolbox-core` and `plugin-api` must not depend on `tauri`.**
   The CLI reuses the same plugin logic; binding plugins to Tauri's event system
   would make the CLI uncompilable. Events go through `plugin_api::EventSink`.

2. **Never set `panic = "abort"`.**
   Plugin actions rely on `catch_unwind` to turn a plugin panic into an `error`
   state; abort would kill the host instead.

## What's inside

| Plugin | Loaded as | Kind | Actions |
|---|---|---|---|
| `video-compressor` | static | batch | scan / compress / cancel / progress — FFmpeg batch compression, CPU (x264/x265) or NVENC |
| `av-merger` | static | batch | scan / merge / cancel / progress — mux video picture with an audio track, `copy` first |
| `controller-media` | static | daemon | status / openSettings / tailLog — thin wrapper around an existing exe, no duplicated config |
| `window-closer` | static | daemon | start / stop / scan — close or minimize matching windows |
| `bgi-harvest` | static | report | scan / run / listLogs — daily stats from BetterGI logs, Markdown report |
| `bgi-log` | static | report | report / checkLogs — failure ratio, crash windows, repeat failures (read-only) |
| `audio-lan` | DLL | daemon | status — play PCM pushed from an Android device over the LAN |
| `speech-lan` | DLL | daemon | status / recent / files — collect on-device speech-to-text results, one file per day |

Dangerous actions (`danger: true`) implement `preview()` — a zero-side-effect
dry run — because it is a required trait method: forgetting it is a compile
error. GUI asks for confirmation; CLI exits `3` unless `--yes` is given.

## Build

Prerequisites: MSVC build tools (C++ workload), Rust 1.83+, Node 20+, and
FFmpeg on `PATH` if you want the compression / merge plugins.

```powershell
cd renderer
npm install
npm run build          # the Tauri app embeds renderer/dist, rebuild after UI changes

cd ..
.\scripts\build.ps1 build --release --workspace        # GUI, CLI and every plugin
.\scripts\stage-plugins.ps1                            # cdylib plugins -> target\release\plugins\
.\scripts\package-portable.ps1 -SkipBuild               # optional portable zip
```

`build.ps1` injects the MSVC `LIB`/`INCLUDE` environment; plain `cargo build`
in a shell without those variables fails at link time. To build a single crate,
splat an array — PowerShell would otherwise read `-p` as its own parameter:

```powershell
$ca = @('build','--release','-p','toolbox-cli'); .\scripts\build.ps1 @ca
```

> **DLL plugins are not staged by `cargo build`.** The host only scans
> `<exe dir>\plugins\*.dll`, so `stage-plugins.ps1` must run after a build —
> `build.ps1` calls it automatically, and it warns through the log center if the
> directory is missing instead of silently dropping the plugins.

## CLI

`toolbox.exe` prints exactly one JSON object on stdout and uses stable exit codes.

```powershell
.\toolbox.exe doctor                       # environment self-check
.\toolbox.exe plugin list                  # ids, states, actions
.\toolbox.exe plugin info bgi-log          # manifest + config schema + saved config
.\toolbox.exe plugin run bgi-log report --args '{"date":"latest"}'
.\toolbox.exe plugin run av-merger merge --args '{...}' --dry-run   # preview only
.\toolbox.exe plugin run av-merger merge --args '{...}' --yes       # required for danger actions
```

| Exit code | Meaning |
|---|---|
| 0 | success |
| 1 | business / IO failure |
| 2 | invalid parameters |
| 3 | dangerous action without `--yes` |
| 4 | missing external dependency (e.g. ffmpeg) |
| 5 | instance conflict |
| 6 | internal error (includes a caught panic) |

## Data locations

| Path | Content |
|---|---|
| `%APPDATA%\WinToolbox\config.json` | app settings (theme, background, disabled plugins, autostart list) |
| `%APPDATA%\WinToolbox\plugins\<id>\config.json` | per-plugin configuration |
| `%APPDATA%\WinToolbox\data\<id>\` | plugin-owned data (reports, state, transcripts) |
| `%APPDATA%\WinToolbox\logs\` | rotating logs (2 MB × 3) |

A portable build still uses `%APPDATA%`, so it and an installed copy share state.

## Sandbox tests

```powershell
.\scripts\build.ps1 test --workspace     # 225 tests
.\scripts\build.ps1 check --workspace
```

## Notes and limitations

- **No code signing.** SmartScreen will show "unknown publisher".
- **The two LAN plugins have no authentication.** Anyone on your network can push
  audio to your speakers (47810) or text into your transcript files (47820).
  That is fine for a home network between your own devices; stop them before
  joining an untrusted network.
- Anything dropped into `plugins\` next to the exe gets loaded — treat that
  directory as executable code.

## License

MIT — see [LICENSE](LICENSE).
