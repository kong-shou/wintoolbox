# WinToolbox

简体中文 · [English](README.en.md)

![platform](https://img.shields.io/badge/platform-Windows%2010%20%2F%2011-0078D6)
![rust](https://img.shields.io/badge/Rust-2021-DEA584)
![tauri](https://img.shields.io/badge/Tauri-2-24C8DB)
![license](https://img.shields.io/badge/license-MIT-green)

Windows 10/11 脚本工具箱：**单窗口 GUI + 命令行双入口，能力以插件形式扩展**。
界面由插件声明的 `config_schema` 自动生成，新增一个功能只需要写一个 Rust crate。

> 当前状态、构建运维、已踩过的坑：`docs/移交手册.md`
> 版本变更：`CHANGELOG.md` · 许可：`LICENSE`（MIT）

## 技术栈

| 层 | 选型 |
|---|---|
| 核心 + 插件 | Rust（`windows-sys` 直接 P/Invoke，无运行时、无 async 执行器） |
| GUI | Tauri 2 + React 19 + TypeScript + Vite |
| CLI | `clap`，与 GUI 共享同一套 `toolbox-core` |

## 两条不可违反的约束

1. **`toolbox-core` 与 `plugin-api` 不得依赖 `tauri`。**
   `toolbox-cli` 复用同一套插件逻辑，一旦绑上 Tauri 事件系统，CLI 就编译不出来。
   事件一律走 `plugin_api::EventSink`。

2. **`Cargo.toml` 里不得设 `panic = "abort"`。**
   插件 `action` 依赖 `catch_unwind` 兜住 panic 并转成 `error` 状态，abort 会让它失效。

## 目录

```
crates/
├─ plugin-api/      插件契约（Manifest / Plugin trait / 错误与预演 + C ABI）
├─ toolbox-core/    运行时：注册表、宿主、配置、日志、调度、数据目录、动态插件加载
├─ toolbox-app/     GUI 入口（WinToolbox.exe，windows subsystem）
├─ toolbox-cli/     命令行入口（toolbox.exe，console subsystem）
├─ toolbox-win/     Win32 薄封装（窗口枚举、单实例），不依赖上面两个
├─ xtask/           工程自动化：new-plugin 生成骨架并注册
└─ plugins/         8 个插件 + _template 脚手架（2 个编译成 DLL，其余静态内置）
renderer/           React 前端
docs/               移交手册（当前状态、构建运维、已踩过的坑、剩余工作）
scripts/            构建、打包、投放插件，以及开发期的 GUI 自检脚本
```


## 常用命令

**统一用 `scripts/build.ps1` 构建**（它负责注入 MSVC 链接所需的环境变量）：

```powershell
.\scripts\build.ps1 check --workspace          # 类型检查
.\scripts\build.ps1 test --workspace           # 跑测试
.\scripts\build.ps1 build -p toolbox-cli       # 产出 target\debug\toolbox.exe
.\scripts\build.ps1 run -p toolbox-cli -- doctor
.\scripts\build.ps1 xtask new-plugin <id> <显示名>   # 生成插件骨架并自动注册

# 执行插件动作（自动化任务/批处理调插件的主入口）
.\target\debug\toolbox.exe plugin run bgi-harvest run
.\target\debug\toolbox.exe plugin run bgi-harvest scan --args '{"date":"20261024"}'
.\target\debug\toolbox.exe plugin run video-compressor compress --yes    # 危险动作必须 --yes
.\target\debug\toolbox.exe plugin run av-merger merge --dry-run          # 只预演，不需要 --yes
```

新增插件后立刻验证：

```powershell
.\scripts\build.ps1 test -p <id>
.\target\debug\toolbox.exe plugin list
```

直接跑 `cargo` 也行，但要先有 `LIB` / `INCLUDE`（否则 `LNK1181: cannot open input file 'kernel32.lib'`）。
仓库根有 `.cargo/config.toml` 别名，`cargo xtask <cmd>` 等价于 `cargo run -p xtask -- <cmd>`。

## 构建与发布（便携版）

```powershell
.\scripts\build.ps1 build --release --workspace   # release 二进制（LTO + strip，首次约 4 分钟）；成功后自动投放 DLL 插件
.\scripts\stage-plugins.ps1 -Profile release      # 单独补投放（只改了插件 DLL、不想重编宿主时）
.\scripts\package-portable.ps1                    # 打便携版 zip（加 -SkipBuild 复用刚出的二进制）
```

> PowerShell 会把 `-p` 当成自己的参数名（报 `参数 PipelineVariable 被指定了多次`），
> 按包构建要 splat 一个数组：
> ```powershell
> $ca = @('build','--release','-p','toolbox-cli'); .\scripts\build.ps1 @ca
> ```

产物：

| 内容 | 位置 |
|---|---|
| 便携版目录 | `target\release\WinToolbox-<版本>-portable\`（`toolbox-app.exe` + `toolbox.exe` + `plugins\` + `README.txt`） |
| 便携版 zip | `target\release\WinToolbox-<版本>-portable.zip`（约 6 MB，脚本会打印 SHA256） |
| DLL 插件 | `target\release\plugins\`（**不带这一步，audio-lan / speech-lan 不会出现在插件列表里**） |
| 说明文本源 | `docs\portable-notes.txt`（WebView2 / FFmpeg 依赖、SmartScreen、数据目录、CLI 用法） |

- **打 release 前必须先关掉正在跑的 `toolbox-app.exe`**：它会锁住 exe，报 `os error 5`
  （和 `cargo run` 替换 exe 是同一个坑）。
- **exe 没签名**：SmartScreen 会提示"未知发布者"，README 里已写明怎么继续。
- **安装包（MSI/NSIS）暂时打不出来**：`tauri build` 会先去 GitHub 下载 WiX 3 / NSIS 二进制，
  这台机器上两次都是 `failed to bundle project: timeout: global`（网络问题，不是工程问题）。
  工程侧的编译是通的（`tauri build --no-bundle` 能出 exe），有网/有代理时再跑 `tauri build` 即可；
  也可以提前把工具包丢进 `%LOCALAPPDATA%\tauri\`。
- 中文文件名的 zip 条目在资源管理器里可能显示成乱码（PS 5.1 的 `Compress-Archive` 不一定写
  UTF-8 名字标志），所以包内说明固定叫 `README.txt`。

## 自动化任务接插件（CLI）

定时任务不该再调旧 Python 脚本，统一走 `toolbox.exe plugin run`：

```powershell
toolbox plugin run <插件id> <动作名> [--args '<JSON>'] [--yes]
```

- **参数来源**：`--args` 优先；省略则用该插件已保存的配置；都没保存就传 `{}`，
  由插件自己的默认值兜底（所以 `bgi-harvest` 的配置 schema 里不设 `required`——
  它的 `logDir` 有默认值，强制必填只会让"还没打开过界面"的机器跑不起来）。
- **危险动作的闸**：`danger: true` 且没 `--yes` → 输出
  `{"ok":false,"error":{"code":"CONFIRM_REQUIRED",...}}` 并**退出码 3**，
  不会执行任何动作。这条以前只有文档、没有实现（`PluginError` 缺 3 号变体）。
- **`--dry-run`**：调插件的 `preview()` 把"将写入哪些文件"打出来就退出（退出码 0）。
  预演不执行任何东西，所以**危险动作也不需要 `--yes`**——否则想先看看的人只能真跑一次。
  输出里 `items` 是 `[{path, bytes, action:{kind}}]`，`summary` 是给人看的一句话。
- **输出契约**：stdout 只有一行 `{"ok":true,"data":...}` 或 `{"ok":false,"error":{...}}`，
  日志走 stderr；退出码 0/1/2/3/4/5/6 见上表。

每日收获的现成入口（release 优先、退回 debug，供定时任务直接调）：

```powershell
.\scripts\bgi-harvest.ps1              # 增量统计 + 出报告
.\scripts\bgi-harvest.ps1 scan         # 只预览
.\scripts\bgi-harvest.ps1 run --args '{"date":"20261024"}'
```

> 该脚本必须存成 **UTF-8 带 BOM**：Windows PowerShell 5.1 读无 BOM 的 UTF-8 脚本会按 ANSI
> 解码，中文注释会串行把代码吃掉（实测踩到，报 `Missing closing '}'`）。

DSH 的「BetterGI 每日收获汇报」定时提醒（每天 22:00）提示词已改为调用上面这个脚本，
不再运行 `bgi_harvest_report.py`。

## 退出码

| 码 | 含义 |
|---|---|
| 0 | 成功 |
| 1 | 插件业务失败 |
| 2 | 参数或用法错误 |
| 3 | 危险操作缺少 `--yes` |
| 4 | 环境依赖缺失 |
| 5 | 插件禁用或实例冲突 |
| 6 | 内部错误（panic 兜底） |

## 故障排查

### GUI 崩溃后窗口直接消失，看不到任何报错

`toolbox-app.exe` 用 windows subsystem，**没有控制台**（这是刻意的，GUI 不该挂黑框）。
panic 会写进：

```
%APPDATA%\WinToolbox\logs\crash.log
```

debug 构建例外：它是 console 子系统，会带一个控制台窗口（panic 直接打屏，方便排查）。
截图/自测时不想让它挡住界面：

```powershell
Start-Process target\debug\toolbox-app.exe -WindowStyle Hidden
# 还想留输出就加：-RedirectStandardOutput target\logs\gui.out.log -RedirectStandardError target\logs\gui.err.log
```

不要用 `ShowWindow(GetConsoleWindow(), SW_HIDE)` 去藏——从终端启动时那可能是你自己的终端。

含时间、panic 内容、源文件与行号。查看：

```powershell
Get-Content "$env:APPDATA\WinToolbox\logs\crash.log"
```

CLI（`toolbox.exe`）是 console subsystem，报错直接打屏，不受此影响。

### 双击 `toolbox.exe` 被 SmartScreen 拦截，或窗口一闪而过

这是**两个独立现象**，都不是代码故障。

**1. SmartScreen 拦截**（"Windows 已保护你的电脑 / 发布者：未知"）

exe 未做代码签名，Windows 11 对无信誉记录的未知程序会拦。点「更多信息」→「仍要运行」可继续。
开发期更省事的做法是**从终端启动**——命令行启动不经过 SmartScreen：

```powershell
.\scripts\build.ps1 run -p toolbox-cli -- doctor
```

**2. 窗口一闪而过**

`toolbox.exe` 是 console 子系统程序。双击时系统给它开一个控制台，程序打印完 JSON 就退出，
窗口随之关闭——这是**正常行为**。要看输出必须从终端运行，不要双击。

> 结论：**CLI 版永远不要双击**。将来只有 GUI 版（`WinToolbox.exe`）才适合双击启动。

**正式分发时的处理**：代码签名证书。EV 证书可立即建立 SmartScreen 信誉；OV 证书需要累积下载量。
自用可以关掉「基于声誉的保护 → 检查应用和文件」，或把 exe 所在目录加进 Defender 排除。

### `link: extra operand` / `link.exe returned an unexpected error`

**在 Git Bash 里是必然出现的，不是代码问题。**

Git Bash 的 `/usr/bin/link` 是 Unix 硬链接工具，rustc 会发现它并当成 MSVC 链接器调用，
于是报 `link: extra operand` 或 `Try 'link --help'`。PowerShell 下没有这个冲突。

**约定：所有 cargo 构建都用 PowerShell 跑，不要用 Git Bash。**

```powershell
& "$env:USERPROFILE\.cargo\bin\cargo.exe" check --workspace
```

### `note: you may need to install Visual Studio build tools`

MSVC 链接器与 Windows SDK 缺失。装：

```powershell
winget install Microsoft.VisualStudio.2022.BuildTools --override "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

### `toolbox doctor` 报 `目录不可写 … (os error 5)`

**先查工程目录的完整性标签**：

```powershell
icacls "D:\toolbox" | Select-String "Mandatory"
```

如果输出是 `Mandatory Label\Low Mandatory Level`，根因就是它。

Windows 对带 Low 完整性标签的可执行文件**以 Low 完整性启动进程**。Low 进程只能写同样是 Low 的目录，
写 `%APPDATA%`（Medium）一律 `ACCESS_DENIED`。表现为"程序能读不能写，并且只有本目录内能写"。

修复（把工程目录及其所有子项改回 Medium）：

```powershell
icacls "D:\toolbox" /setintegritylevel "(OI)(CI)Medium" /T
```

> **PowerShell 里括号必须加引号**，否则会被当成语法解析，报
> `无法将"OI"项识别为 cmdlet`。

改完验证：

```powershell
icacls "D:\toolbox" | Select-String "Mandatory"   # 应为 Medium
.\target\debug\toolbox.exe doctor                      # data_dir 应为 ok
```

`(I)` 前缀表示标签继承自父目录。2026-10-25 本机的实际情况是
`D:\` 被直接设成了 Low（无 `I` 标记），导致其下所有子目录与 exe 全部继承 Low。
若其他程序也有同样毛病，改父目录：`icacls "D:\" /setintegritylevel "(OI)(CI)Medium" /T`。

排查时可用诊断程序一次看清令牌与各路径的写入结果：

```powershell
.\scripts\build.ps1 build -p toolbox-cli --example fscheck
.\target\debug\examples\fscheck.exe
```

**已排除的干扰项**（不必重复排查）：DACL（正常，无 DENY）、文件属性、Defender 实时保护（关闭）、
第三方杀软（仅注册 Defender）、Smart App Control（=0）、WDAC/DeviceGuard 用户态策略（=0）、
AppCompat Layers（无相关条目）、MOTW（无）、数字签名（只影响 SmartScreen）。

## GUI ↔ Rust 的 JSON 形状（固定，改动前先看这里）

GUI、CLI、前端三处消费同一份数据，**形状只有一种**：

```jsonc
// plugins_list → PluginInfo[]
[{ "manifest": { "id": "window-closer", "name": "窗口清理器", "actions": [...] },
   "state": { "state": "stopped" },
   "autostart": false }]

// plugin_detail → PluginDetail
{ "manifest": {...}, "state": {...}, "configSchema": {...}, "config": null, "autostart": false }
```

`autostart` 是宿主算出来的**有效值**（`manifest.autostart` ∪ 用户在插件页勾的清单），
不是 manifest 里那个字段——前者代表"这次启动会不会真的拉起来"，后者只是插件作者的默认。
非 daemon 插件恒为 `false`。

**`manifest` 必须是嵌套对象，不得对 `PluginInfo` / `PluginDetail` 用 `#[serde(flatten)]`。**

这一条是拿 bug 换来的：曾因 flatten 导致顶层直接是 `id` / `name`，
前端按 `detail.manifest.name` 读取 → `Cannot read properties of undefined`，
而界面上表现为「点插件整页空白」，堆栈全是压缩后的 `index-*.js:48:xxxxx`，无法定位。

两道防线：

| 防线 | 位置 | 作用 |
|---|---|---|
| 后端测试 | `toolbox-core/src/host.rs` → `serialized_shape_is_nested` | 断言顶层不出现 `id`，形状漂移时测试直接红 |
| 前端守卫 | `renderer/src/lib/ipc.ts` → `expectManifest` | IPC 边界报出「缺少哪个字段」，而不是渲染深处抛 TypeError |

后端的 6 个功能测试都用结构体字段断言，**完全绕过 serde**，所以当初全绿却没拦住这个 bug。
新增任何跨 IPC 的结构体，都要配一条序列化形状测试。

### 字段顺序：必须依赖 `preserve_order`

`schema.json` 里声明的字段顺序就是界面上的顺序。但 `serde_json::Value` 的 Object 默认是 `BTreeMap`,
键会被**按字典序重排**——`message, count` 到前端变成 `count, message`，字段内部的键也会被排成
`default, maximum, minimum, title, type`。

因此 workspace 的 `serde_json` **必须带 `features = ["preserve_order"]`**（底层换成 IndexMap）。
去掉它，所有插件的配置界面字段顺序都会失控。

防线：`host.rs` → `schema_field_order_is_preserved` 断言 `properties` 的键序列与 `schema.json` 一致。

## 日志中心（B3）

`toolbox-core/src/logging.rs`：**内存环形缓冲 + JSONL 文件**，不引第三方日志 crate
（`tracing` 会把插件作者一起拖进宏生态，与「插件只依赖 plugin-api」冲突）。

| 层 | 位置 | 说明 |
|---|---|---|
| 采集 | `PluginHost::run_action/start/stop` + `NamedSink` | 插件动作成败、启停、参数校验失败、panic 全部入库；`NamedSink` 给插件 `Log` 事件补上来源 id |
| 存储 | `%APPDATA%\WinToolbox\logs\toolbox.log` | 一行一条 JSON（`LogRecord`），到 2 MB 轮转成 `toolbox.1.log`、`toolbox.2.log`，最多 3 个文件 |
| 内存 | 环形缓冲 2000 条 | 界面「本次运行」视图用它，关掉重开就没了 |
| 历史 | 读所有 `toolbox*.log` | 界面「历史文件」视图，跨轮转按时间拼好 |

- **写日志失败不影响业务**：磁盘满、目录不可写只打一行 stderr，绝不返回错误
  （日志是旁路，不是前置条件）。有测试 `unwritable_dir_does_not_panic` 钉死。
- **`seq` 只在单进程内单调**，重启从头开始；历史里会出现重复 `seq`，
  所以前端拿「模式 + 索引」当 key，增量轮询也只在本次运行内用 `afterSeq`。
- IPC：`logs_query`（支持 `minLevel`/`source`/`text`/`afterSeq`/`limit`）、
  `logs_history`（阻塞池读盘）、`logs_clear`（删内存 + 全部文件）。
- 界面：日志页 = 本次运行 / 历史文件 双视图 + 级别筛选 + 搜索 + 自动刷新（1.5 s 增量）。

## 设置页（A7）

应用级设置与插件配置**分两份文件**，生命周期不同：

| 内容 | 文件 | 校验方式 |
|---|---|---|
| 应用设置 | `%APPDATA%\WinToolbox\config.json` | `AppSettings` 枚举字段，坏文件退回默认值 |
| 插件配置 | `%APPDATA%\WinToolbox\plugins\<id>\config.json` | 各自的 `config_schema` |

- `toolbox-core/src/settings.rs`：主题（`system`/`light`/`dark`）+ 强调色（5 个预设名）。
  **读设置永不失败**：文件损坏、未知枚举值、被占用，一律退回默认并记一条警告——
  设置页打不开比"配色丢了"严重得多。
- 色值留在前端（`renderer/src/lib/accent.ts`）：Rust 只存名字，改配色不用重编译 Rust。
  主题切换要重算强调色（浅/深两套色值）。
- `open_path` 只接受**数据目录内**的路径（`settings::is_inside_data_root`）。
  否则这个命令等于给前端开了一个任意目录/程序启动器。
- 备份（`toolbox-core/src/backup.rs`）：`{format:"wintoolbox-backup", version, exportedAt,
  appVersion, settings, plugins:{id: config}}`。恢复时：
  1. `format` 必须匹配；
  2. 每个插件配置走 `host.save_config` —— **按当前 schema 重新校验**，旧的废弃字段会被拦下；
  3. 备份里有、当前版本没有的插件跳过并记日志；
  4. **先插件、后设置**：插件校验失败时设置还没动，不留半成品状态。

> 开机自启、托盘、关闭按钮行为属于 B6，设置页暂不提供这些开关——
> 不放"点了没反应"的控件是刻意的，等 B6 落地再挂上来。

### 背景图（A5）

- **Rust 只存 5 个字段**：`backgroundImage`（路径，空串=不启用）、`backgroundFill`
  （`cover`/`contain`/`tile`）、`backgroundOpacity` 0–100、`backgroundBlur` 0–40、
  `backgroundMask` 0–60。色值、填充、模糊、遮罩全在前端 `renderer/src/lib/appearance.ts`
  的 `applyBackground()` 里，落到 `--bg-image` / `--bg-fill-size` / `--bg-fill-repeat` /
  `--bg-opacity` / `--bg-blur` / `--bg-scrim`。改背景效果不用重编译 Rust。
- 图片由 webview 通过 **asset 协议**加载。白名单是运行时的：`main.rs::allow_background_asset()`
  在启动、保存设置、恢复备份时调 `asset_protocol_scope().allow_file()`，**只放行设置里那一张图**。
  不要图省事写 `scope: ["**"]`——那等于把整个磁盘的读能力交给 webview。
- `data-bg="on"` 时卡片/标题栏/侧栏换成半透明面（`--bg-card-floating` / `--bg-surface`），
  遮罩**跟主题走**：浅色压白、深色压黑（同一个 30% 在两种主题下都是"一层纱"）。
  外壳自己保留纯色底，"适应/平铺"留边时看到的是应用底色而不是桌面。
- **首帧不白闪**：设置每次变更都镜像进 localStorage；`main.tsx` 在 React 挂载**之前**
  `bootstrapAppearance()` 同步套一遍（主题/强调色/背景都提前落地），IPC 回来后再由 App 校准。
  镜像是缓存，后端仍是唯一真相。
- 拖滑块**防抖 200 ms** 落盘，写盘走**串行队列 + 代次校验**：队列执行时才取最新快照。
  否则"拖滑块的同时顺手点了主题"会被晚到的旧快照回滚（实测踩到，见移交手册 §10.3）。

## 计划页（B5 调度器）

`toolbox-core/src/scheduler.rs`：GUI 进程里的一个后台线程，每 **15 秒**重读
`%APPDATA%\WinToolbox\schedules.json`，到点就调 `PluginHost::run_action`。
状态也写回这个文件（上次时间/结果），界面直接读。

| 项 | 规则 |
|---|---|
| 触发 | 每天 `HH:MM`，或每隔 N 分钟（1–10080） |
| 每日语义 | **当天只跑一次**；错过时刻后当晚补一次（22:00 的任务 23:00 启动会补跑，03:00 启动不会补昨天的） |
| 间隔语义 | 距上次满 N 分钟即跑；从没跑过 = 立即。**只补一次**，不会把错过的 N 次一口气补出来 |
| 并发 | 动作在同一个调度线程里串行执行，两个任务不会同时开跑 |
| 参数 | `args` 为 `null` = 用插件已保存的配置（与 CLI 口径一致）；非 null 则逐次覆盖 |
| 危险动作 | 必须勾「允许无人值守执行」（`allowDanger`）；保存时拒绝，执行时再兜一层 |
| 停用 | 不自动触发，但「立即执行」照常可用 |

- **为什么每 15 秒重读文件**：界面保存后立刻生效、用户手改文件也被尊重，不需要两套内存状态。
  代价是文件读取要忍：读失败按"没有任务"处理并记 warn，不让一个逗号弄停整个调度器。
- **`progress` / `cancel` 不能排期**：它们是运行期动作，排期没有意义，后端直接拒。
- 停用的插件到点会照常尝试，`run_action` 返回冲突错误，状态记成 `failed: ...`——
  这比"悄悄跳过"更诚实：用户能看出是插件被停用了。

### 拖放填路径

窗口开了 `dragDropEnabled`（Tauri 原生拖放），文件/目录可以直接拖进**插件配置页**：

- 拖放事件只给路径字符串，前端分不清文件还是目录，所以走 `path_probe`（后端 `is_dir/is_file`）。
- 落点规则：**填进第一个空着的同类型 `path-picker` 字段**——文件进 `format:"file"` 的字段、
  目录进 `format:"directory"` 的字段。已经填了的不覆盖（避免误改用户输入）。
- 填完只是改了表单，**不会自动保存**；要写盘还是点「保存」。
- 不在配置页时拖动也会弹提示层，但松开只得到一句"先打开配置页"。

## 系统集成（B6）

| 能力 | 实现 | 说明 |
|---|---|---|
| 单实例 | 命名互斥量 `Local\WinToolboxSingleInstance` | 第二次启动把已有窗口叫到前台后退出——窗口可能藏在托盘里，所以用 `toolbox_win::find_window`（**含隐藏窗口**，`list_windows()` 只列可见的） |
| 托盘 | Tauri `tray-icon` feature | 左键开窗、右键菜单：显示主窗口 / 打开设置 / 暂停所有插件 / 退出。用 `toolbox_win`/窗口 API，不额外引插件 |
| 关闭按钮 | `WindowEvent::CloseRequested` + `prevent_close` | 按设置决定"收进托盘"还是真退出；设置**每次现读**，改完不用重启 |
| 开机自启 | 直接写 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\WinToolbox` | 不用 `tauri-plugin-autostart`：我们还要列出旧入口、展示注册表里真实的命令行。值名固定，重复开启是覆盖写 |
| 旧启动项 | 只检测 + 用户点按钮才清理 | 旧脚本的 `WindowCloser` / `ControllerMedia`（Run）与 `WindowCloserUI` / `WindowCloserMonitor`（计划任务）。**启动时绝不自动删**——那是用户机器上的既有配置 |

设置项：`startMinimized`（启动直接进托盘）、`closeToTray`（默认 true，交接文档的默认行为）。

### 逐插件自启（B2，已完成）

常驻插件（`daemon: true`）的概览页有「启动行为 → 随工具箱启动」开关：

- 有效自启 = `manifest.autostart`（插件作者声明的默认）**或** 用户勾的清单
  （`AppSettings.autostart_plugins`）。两者取并集——用户的手动选择不会因为插件更新就丢掉。
- 宿主在 `setup` 里（sink 就绪之后）调 `start_autostart()`：只拉起 daemon + 勾了自启 + **没被停用**
  的插件。单个插件启动失败只记 warn，不影响其它插件与主界面。
- 开关**只影响下次启动**：关掉自启不会停掉正在跑的实例（那是「停止」按钮的事）。
- 非 daemon 插件调 `plugin_set_autostart` 会被拒（参数错误）——不给设置里攒死 id。
- 为什么没有默认开启任何插件：窗口清理器这类"启动就动手"的插件，自启必须是用户明确选的，
  不能由程序替用户决定。

### `serde_json` 不认 UTF-8 BOM

Windows PowerShell 5.1 的 `Set-Content -Encoding utf8`、记事本默认都会写 BOM，
而 `serde_json` 会报 `expected value at line 1 column 1`。用户手改一次配置，
设置就会"莫名其妙被重置"。所以 `config.rs` 的 `strip_bom()` 在读配置和读设置前统一剥掉 BOM。

## 插件页交互（A8）

左侧栏只有**插件列表**（状态点 + 名称 + 状态文字）。点进去不是直接给表单，而是三级：

```
插件列表 ──左键──▶ 插件概览 ──「配置…」──▶ 配置子页（SchemaForm）
                     └─ 动作清单 / 最近日志 / 在文件夹中显示
```

- 左键 = 概览页；右键 = 上下文菜单：配置… / 启用·停用 / 启动·停止（仅 daemon）/ 查看日志 / 在文件夹中显示。
- 概览页的「最近日志」按 `logs_query({source: id, limit: 20})` 取，来源就是插件 id；
  「查看全部」跳到日志页并带上来源过滤（日志页顶部会多一条 `来源：xxx` 的过滤条，可一键清除）。
- **启用/停用是真语义，不是灰按钮**：停用的插件仍在列表里、仍编译在程序内，但
  `PluginHost` 会把它的状态报成 `disabled`，`run_action` / `start` 直接返回冲突类错误（退出码 5）。
  停用列表存在设置文件 `disabledPlugins` 里，重启后仍然生效；停用一个正在跑的 daemon 插件时
  会先 `stop` 它，避免"界面显示已停用、后台线程还在跑"。
- 「在文件夹中显示」打开 `%APPDATA%\WinToolbox\data\<id>`（先建目录），走的是数据目录白名单内的 `open_path`。
- 常驻插件的概览页多一张「启动行为」卡片：**随工具箱启动**开关（见上一节「逐插件自启」）。
  一次性插件不显示这张卡——它们没有"启动"状态，显示开关只会误导。

## 主界面（A6）

首页三块，全部由已有 IPC 数据组装，**没有为它新增后端命令**：

| 区块 | 数据来源 | 说明 |
|---|---|---|
| 概览卡片 | `plugins_list` + `logs_query` + `doctor` | 插件总数/运行中、本次运行日志条数（`lastSeq`）与磁盘占用、环境自检结论 |
| 运行中插件 | `plugins_list` 过滤 `state === "running"` | 每行可直接「停止」；空态给的是"插件按需启动"的引导，不是一句"暂无数据" |
| 最近活动 | `logs_query({limit: 8})` | 时间/级别/来源/消息；「查看全部」跳日志页并清掉来源过滤 |
| 环境自检 | `doctor` | **挂载时自动跑一次**（本地探测，不联网），可「重新检查」 |

跨页跳转的两条链路（状态都在 App 里，页面不互相 import）：

- 首页点插件 → `setFocusPlugin(id)` + 切到插件页，`PluginsPage` 用 `focusId` 预选并停在概览。
- 插件概览「查看日志」→ `setLogSource(id)` + 切到日志页，日志页顶部出现可清除的来源过滤。

首页也监听 `plugins-changed`（托盘「暂停所有插件」会发），所以托盘操作后卡片数字会跟着变。

## BGI 每日收获（bgi-harvest）

从 BetterGI 日志统计「今天捡了什么」：拾取次数、采集路线、钓鱼、脚本耗时、按背包页签分类的明细。

| 动作 | 行为 | 写盘 |
|---|---|---|
| `scan` | 预览：按当前进度读日志、算统计、回 JSON | 否（不推状态、不出报告） |
| `run` | 真正统计：同一套计算 + 写报告 + 推进进度 | 报告 + `state.json` |
| `listLogs` | 列出可用日志（文件名 + MB） | 否 |

- **进度模型是「日志文件 + 字节偏移」**，不是「按日期重读」：积压多天能补齐，
  今天没玩也不会漏。指定 `date=YYYYMMDD` 才是整日重算且不推进进度（对账用）。
- **数据是资产**：`assets/taxonomy.json`（分类集合/别名，来自旧 `item_taxonomy.py`）与
  `assets/item_types.json`（632 项物品的页签+类型）都由旧脚本导出，**不要手写进 Rust**。
  白名单优先读 `<BetterGI 根目录>\Assets\Config\Pick\default_pick_white_lists.json`，
  读不到就用内置词表兜底。
- **OCR 纠错的闸门**：编辑距离 ≤1 **且** 相似度达标（短词 0.80 / 长词 0.72，与旧 difflib 口径一致）。
  只看编辑距离会把脱敏名 `某晶蝶` 硬配成 `草晶蝶`——统计里凭空多出一堆不存在的掉落。
- 报告写到 `%APPDATA%\WinToolbox\data\bgi-harvest\reports\daily_<时间戳>.md`。

与旧 Python 版对账（同一份真实日志）：

| 日期 | 拾取 | 耗时 | 分类 | 未识别 |
|---|---|---|---|---|
| 20261024 | 15 / 15 | 97.1 / 97.1 min | 圣遗物 9（4/3/2）、食材 6（禽肉 6） | 11 / 11 |
| 20261023 | 301 / 301 | 768.3 / 768.3 min | 圣遗物 182、食材 69、地方特产 30… | 147 / 147 |

```powershell
# 对账用：只读预览，不写任何东西
.\scripts\build.ps1 run -p bgi-harvest --example harvest -- 20261024
```

> 尚未做：从旧脚本 `harvest_state.json`（累计 3177 次）一次性导入历史累计。
> 归在 D1 旧数据迁移里；在那之前新插件的 `historyTotal` 从 0 起算。

## BGI 日志日报（bgi-log）

统计「失败时间占比」，判定当天是正常 / 略偏高 / 偏高 / 异常，并给出重灾配置组与重复失败路线。

| 动作 | 行为 | 写盘 |
|---|---|---|
| `report` | 解析一天日志（默认昨天，`latest` 或 `YYYYMMDD` 可选），写 Markdown 日报 | 只写报告 |
| `checkLogs` | 列出超过解析上限的日志与「可清理候选」 | 不写 |

- **解析模型和旧 Python 版一致**：header 行只带时间/级别，正文在下一行；告警关键词归到最内层活动任务；
  同组内被完全包含的任务算容器（不进分母）；含「打开地图失败」的任务连续 ≥5 条、间隔 ≤300s 算云游戏窗口，
  窗口内失败不计入坏路线。
- **清理彻底移除**：旧脚本日常运行会 `auto_cleanup` 且默认删 >20MB 日志。这里没有任何删除动作，
  `checkLogs` 只给清单（`cleanupCandidates`），删不删由人决定。
- 与旧 Python 版对账（20261023）：任务 316、容器 2、未闭合 2、失败 21 条 / 42m28s、占比 **7.94%**、
  卡死 7 条 14 次、告警 3/7/11 —— 两边完全一致。

```powershell
.\scripts\bgi-log-report.ps1               # 昨天
.\scripts\bgi-log-report.ps1 report latest # 最新一份日志
.\scripts\bgi-log-report.ps1 checkLogs     # 体检清单（不删）
```

## 已实现的插件

「加载」列：`静态` = 编译进宿主；`DLL` = 运行期从 `<exe 目录>\plugins\` 加载（见下节）。

| id | 名称 | 加载 | daemon | 动作 | 说明 |
|---|---|---|---|---|---|
| `video-compressor` | 视频压缩器 | 静态 | 否 | scan / compress / cancel / progress | 基于 FFmpeg 的批量视频压缩；支持 CPU (libx264/x265) 和 NVIDIA NVENC 硬件加速；12 个配置字段；`path-picker` 富控件选目录；`preview` 复用扫描，给出待处理文件数与总大小 |
| `av-merger` | 音视频合并 | 静态 | 否 | scan / merge / cancel / progress | 把视频的画面 + 音频的声音合成一个文件；单对或成对目录批量；画面默认 `copy`、音频默认 AAC；显式 `-map`；`preview` 列出将要写入的路径 |
| `controller-media` | 手柄媒体控制 | 静态 | 是 | status / openSettings / tailLog | 包住已有的 `ControllerMedia.exe`：启停进程、看日志、打开它自己的设置窗口。**所有配置（映射表 / Home 键 / 手机设备 / 虚拟手柄输出）都在 exe 里**，插件不再复制第二套 |
| `window-closer` | 窗口清理器 | 静态 | 是 | start / stop / scan | 发现目标窗口后关闭或最小化；`scan` 只读列出当前窗口；标题字段带 `window-picker` 富控件 |
| `bgi-harvest` | BGI 每日收获 | 静态 | 否 | scan / run / listLogs | 从 BetterGI 日志增量统计拾取/路线/钓鱼/耗时，按背包页签分类，写 Markdown 报告 |
| `bgi-log` | BGI 日志日报 | 静态 | 否 | report / checkLogs | 失败时间占比、云游戏崩溃窗口、重灾配置组、同日重复失败；**只读，不删日志** |
| `audio-lan` | 局域网音频 | DLL | 是 | status | 接收安卓端推来的 PCM 裸流（16bit/48kHz/立体声）直接 `waveOut` 播放；UDP 47811 应答发现、TCP 47810 收流 |
| `speech-lan` | 局域网转写 | DLL | 是 | status / recent / files | 接收安卓端离线识别出来的文字，按天追加到 `transcripts\YYYY-MM-DD.txt`；UDP 47821 应答发现、TCP 47820 收文本流 |

> `demo-count`（脚手架样板）已于 2026-10-25 移除，新增插件仍从 `_template` 起步。

### 运行期 DLL 插件（audio-lan / speech-lan）

这两个插件编译成 `cdylib`，宿主启动时扫 **`<exe 同目录>\plugins\*.dll`**：

- **必须先投放**：`cargo build` 只会把 `audio_lan.dll` / `speech_lan.dll` 放在 `target\<profile>\`，
  而宿主只认 `target\<profile>\plugins\`。用脚本补这一步：

  ```powershell
  .\scripts\stage-plugins.ps1                 # release，构建 + 投放
  .\scripts\stage-plugins.ps1 -Profile debug  # 调试构建
  ```

  `build.ps1 build …` 成功后会自动调它；`package-portable.ps1` 也会先把 `plugins\` 打进便携包。
  **漏了这一步的表现**：插件列表里凭空少了这两个，日志中心有一条 `dynplug` 的 Warning——
  以前这里是静默返回空表，所以这次专门加了告警。

- **加载方式**：先把 DLL 复制到 `plugins\.loaded\<名字>-<毫秒>.dll` 再 `LoadLibraryW`，
  这样重新编译时原文件不会被占用；`.loaded\` 只保留最近 5 份，旧的在下次启动时清掉。
- **ABI 闸**：导出函数带 `tb_abi_version()`，与宿主的 `ABI_VERSION` 不一致就跳过该 DLL 并在 stderr 说明，
  不影响其它插件。跨 DLL 只传 C 函数与 UTF-8 JSON 字符串，插件对象只在 DLL 内创建与销毁
  （`Box<dyn Plugin>` 的虚表和分配器不能跨 DLL）。
- **Panic 隔离**：每个导出函数都包在 `catch_unwind` 里，插件炸了只会得到 `INTERNAL` 错误，宿主继续跑。
- **安全边界**：`plugins\` 里放什么就会被加载什么，等同可执行代码目录，别把它指向共享/可写目录。

### 局域网音频（audio-lan）

安卓 App「局域网音频」把手机正在播放的声音抓成 **PCM 16bit / 48kHz / 立体声**，用 TCP 裸流推到这台电脑，
插件收到后**原样**交给 `waveOut` 播放：不解码、不重采样、不做任何 DSP，网络不断就是逐样本一致。
延迟不做优化——收 3 块 250 ms 的缓冲再播，抖动全被吃掉。

| 动作 | 说明 |
|---|---|
| `status` | 只读：是否在监听、当前连接的对端 IP、已收字节数、运行秒数 |

- **启停走宿主**：插件是 daemon，GUI 里「启动」= 开始监听，「停止」= 断开并关闭声卡。
- **发现协议**：UDP 47811 收到 `AUDIOLAN?` 就回 `AUDIOLAN!<device_name>`，安卓端一搜就能看到这台电脑，
  不用手输 IP；TCP 固定 47810。
- **头部格式**：4 字节 `AUD1` + 三个大端 i32（采样率、声道数、位深）。安卓端与插件必须一致。
- **静音不会断线**：手机上没声音时对端只是不下发数据，接收端按超时重试处理，不会把连接掐掉。
- **防火墙**：第一次启动会弹「允许访问」，要选允许（专用/公用都勾），否则手机连不上；
  实测本机规则只对 `listen.exe` 放行过，正式用 `toolbox-app.exe` 时要再放行一次。
- 已知限制：部分 App（DRM/版权保护）禁止被录制，手机上录不到是对方的限制，不是插件的问题。

### 音视频合并（av-merger）

旧脚本 `合并音视频.py` 的移植，但去掉了交互菜单与 `Documents\av_merger_config.ini`
（配置走插件自己的 `config.json`，GUI 与 CLI 共用）。

| 模式 | 输入 | 输出 |
|---|---|---|
| `pair` | 一个视频 + 一个音频 | `outputName` 或 `<视频名>_with_<音频名>.mp4` |
| `folder` | 视频目录 + 音频目录，按文件名或顺序配对 | `{输出目录}/<相对目录>/<视频名>_merged.mp4`，留空则写在视频旁边 |

- **不硬凑**：按文件名配对时，对不上的视频/音频分别列在 `unpairedVideos` / `unpairedAudios`，
  绝不会把第 3 集配到第 7 集的音轨上。`scan` 与 `preview` 都会把这些说出来。
- **必须显式 `-map 0:v:0 -map 1:a:0`**：不写的话 ffmpeg 会从输入 0 里也挑一条音频，
  "合并"完还是原视频的声音——用户以为没生效。
- **`-shortest` 默认开**：音频比视频短时画面一起停，不留一段无声画面（实测 8s 视频 + 3s 音频 → 3s 输出）。
- **自己的产物不当输入**：输出名带 `_merged`，扫描时跳过（与 video-compressor 的
  `*_compressed` 同源教训）。
- **输出文件名不允许带路径分隔符**：目录只由「输出目录」决定，否则等于任意位置写文件。
- **全部失败才算失败**：`success == 0 && failed > 0` 返回 `Business`（CLI 退出码 1），
  批量里部分失败则照常返回结果 JSON，逐条带 ffmpeg 报错的尾巴。
- 画面选 `copy` 时几乎瞬间完成；只有目标容器放不下原编码时才需要重编码。

### 手柄媒体控制（controller-media）

旧 exe（`ControllerMedia.exe`：XInput + 键鼠钩子 + ADB + 虚拟手柄）的**包装**，不重写。
2026-11-05 之前插件里还实现过一套「模拟手柄输入 + 键盘热键表 + 写 INI 表单」，
结果是同一个功能有两个入口（两套配置、两个保存按钮、热键要同时填键盘和手柄）——
**重复的那套已经全部删掉**，配置只剩 exe 一份。

| 动作 | 说明 |
|---|---|
| `status` | 只读：exe/INI/日志路径是否存在、进程在不在（PID）、日志最后一行 |
| `openSettings` | 打开 exe 自带的设置窗口。已在运行时走它的单实例通道叫到前面，不会开第二个窗口 |
| `tailLog` | 只读：日志最后 N 行（`tailLines`，1–500） |

配置字段只剩 `exePath` / `iniPath` / `tailLines`——只决定「去哪儿找文件」：

- 映射表、Home 键、监听开关、手机设备、虚拟手柄输出都在 exe 的设置窗口里改，exe 自动保存 INI。
  插件**不写**这个文件，所以不存在两个保存按钮。（2026-11 起 exe 的映射表支持
  「手柄 / 键盘 / 鼠标 → 电脑媒体 / 手机 / 虚拟手柄」三组动作。）
- **停止要优雅**：exe 没有 `--quit`，先给它主窗口（类名 `ControllerMediaMain`）发 `WM_CLOSE`
  （走 `WM_DESTROY → PostQuitMessage`，托盘图标正常移除），3 秒没退再 `taskkill /PID /T /F` 兜底。
- **找窗口用类名**：托盘程序没有可见主窗口，`toolbox_win::list_windows()` 看不到它。
- **双版本 INI**：根目录与 `ControllerMedia\` 子目录各有一份，实际生效的是 **exe 同目录**那份。
- 已知限制：游戏以管理员运行时，普通权限的钩子收不到输入（exe 托盘菜单有「以管理员身份重启」，
  触发后未提权的工具箱会因 UIPI 停不掉它）；反作弊可能拦钩子。
- 虚拟手柄（ViGEmBus）也由 exe 负责：`ViGEmClient.dll` 放在 exe 同目录，按下 60 ms 再松开。
  它是系统级 XInput 设备，ControllerMedia 自己也会把它当「已连接的手柄」——
  别让「手柄 A」既是触发键又是输出动作，否则会自己触发自己。

### 危险动作现在真的会先预演

`danger: true` 的动作在 GUI 里点击后，先调 `plugin_preview` 让插件说"将写入哪些文件"，
再弹确认框（列前 10 项 + 总数）；用户取消就什么都不做。契约要求 `preview` 零副作用，
所以这一步不会已经在磁盘上动东西。CLI 侧仍是 `--yes` 闸（退出码 3）。


### video-compressor 不会重复压缩自己的产物

`outputToOriginalDir` 模式下产物 `<stem>_compressed.mp4` 与原件同目录，下一轮扫描会把它当输入，
于是出现 `xxx_compressed_compressed.mp4`（实测踩到，只省 8 MB 却掉了一轮画质）。防护有三层：

1. `is_own_output()`：文件名以 `_compressed` 结尾的当作自己的产物跳过（仅 `outputToOriginalDir` 模式）；
2. 扫描**不进入输出目录**（默认的 `compressed_output` 就在源文件夹下），也不收里面的文件；
3. 源目录重复/嵌套时按路径去重，避免同一文件被列两次。

`scan` 的返回里带 `skippedOwnOutput`，`compress` 的空结果 message 与 `preview` 的 summary 也会写明
"已忽略 N 个已压缩产物"——用户看到 3 个文件只压 1 个时能知道原因。

排查扫描结果可以在终端里直接看（只读，不会压缩）：

```powershell
.\scripts\build.ps1 run -p toolbox-core --example scan -- video-compressor
```

### 共享 crate

| crate | 用途 |
|---|---|
| `toolbox-win` | Win32 系统能力薄封装（窗口枚举等），插件与宿主共用，不依赖 plugin-api/toolbox-core |

`window-closer` 的两个移植取舍：

- **最小化必须用 `SetWindowPlacement`**，不能用 `WM_SYSCOMMAND`——WPF/WinForms 的窗口会拦截后者。
  原 Python 版就是踩了这个坑才改的。
- **不持久化"已处理"集合**。原脚本用 `boot_id` + `state.json` 跨开机记录，避免用户手动重开窗口又被关掉；
  但那个语义只在"常驻守护"下成立。本工程每次 `start` 是一次明确的清理意图，持久化会导致
  "点了启动却什么都没发生"。代价是崩溃重启后可能重复处理一次。

## 开发期自检脚本

GUI 是 `windows` 子系统、无控制台，界面上出错也看不到堆栈，所以配了一组脚本：

```powershell
python scripts\shot.py                    # 截当前窗口
python scripts\ui_click.py <rx> <ry>      # 按窗口相对比例点击后截图（SendInput + Alt 激活）
python scripts\hover_alive.py             # hover 像素 diff：检测渲染器是否卡死
python scripts\hit_test.py                # WindowFromPoint：验证点击落点
python scripts\minimize_console.py        # 最小化 debug 控制台（它会盖住应用、拦截点击）
python scripts\calib.py                   # 打印窗口 rect 与光标，校准坐标
```

用 `ctypes` + Pillow 而不是 `Add-Type`：本机安全策略禁止现场编译 C#。
需要带 Pillow 的解释器（开发期用的私有 Python 环境，路径按本机填）。

> **限制**：注入的 `mouse_event` 能切换导航，但点不动标题栏右侧的动作按钮（实测）。
> 动作按钮的验证仍需人工点击，不要指望脚本。

## 2026-10-25 会话经验（这部分是踩坑换来的）

### Tauri capabilities 是编译期嵌入的

前端调 Tauri 插件 API（`dialog.open` 等）必须在 `crates/toolbox-app/capabilities/default.json`
声明权限，例如 `"dialog:default"`。**改完必须重编译**，否则报
`xxx not allowed. Permissions associated with this command: ...`。
`PathPicker` 的「浏览」按钮当初就栽在这里。

### 长动作 IPC 必须 async + spawn_blocking

同步命令跑在 Tauri 主事件循环上。视频压缩第一版是同步命令，压缩期间窗口拖不动、
取消按钮点了没反应。现在 `plugin_run_action` / `plugin_start` / `plugin_stop` 全是
`async` + `tauri::async_runtime::spawn_blocking`，`PluginHost` 不可 Clone，用
`Arc<PluginHost>` 注入（`State<'_, Arc<PluginHost>>`）。

### ffmpeg 参数顺序：编码选项必须在 `-i` 之后

`ffmpeg [全局] -i 输入 [输出选项] 输出`。编码选项跑到 `-i` 前面会被当成**输入选项**，
ffmpeg 立刻以 EINVAL（退出码 -22）失败。组装统一走 `build_command_args()`，
回归测试 `ffmpeg_input_precedes_codec_options` 钉死顺序。

### ffmpeg 进度行以 `\r` 结尾，不能用 `BufReader::lines()`

`lines()` 只认 `\n`，而 ffmpeg 的 `time=...` 进度行用 `\r` 原地刷新且不带换行，
于是读线程阻塞到进程退出，进度永远停在 0。必须按 `\r`/`\n` 双分隔符手动分帧
（`feed_ffmpeg_output`），并把跨 chunk 的不完整行留在 `pending` 里。
回归测试 `progress_parsed_from_cr_framed_output` 覆盖了跨 chunk 拼接。

### 改了 `renderer/` 必须 `npm run build`，然后**重新编译 toolbox-app**

前端产物是**编译期嵌入**的：`tauri::generate_context!()` 读 `renderer/dist`
并把文件塞进 exe。所以只跑 `npm run build` 不重编译，界面上看到的还是旧资源
（实测：CSS 改动不生效，因为 webview 加载的是 exe 里那份副本）。

```powershell
cd renderer; npm run build
cd ..; .\scripts\build.ps1 build -p toolbox-app
```

判断有没有生效：`renderer/dist/index.html` 里的资源哈希必须和重编译后的界面行为一致；
最简单是看界面有没有变。**发布前必须两步都做。**

### `preview()` 必须零副作用

`Plugin::preview` 是危险动作的预演，契约是**不产生任何写入**。video-compressor 的
preview 只读目录与文件元数据，**不创建输出目录**；否则点开确认框就等于已经在磁盘上动了东西。
回归测试 `preview_reports_count_and_bytes_without_side_effects` 断言输出目录不存在。

### 本机：Low 完整性进程写不了 Medium 工程目录

`D:\` 带着 Low 完整性标签（`Mandatory Label\Low Mandatory Level`），而
`D:\toolbox` 及其子目录被改成 Medium。于是任何 **Low 完整性**的进程（例如受限的
沙箱 shell）写工程目录一律 `Access is denied`，cargo 连
`target\debug\.cargo-build-lock` 都打不开，表现为
`error: failed to open: ... (os error 5)`。

判断方法：

```powershell
whoami /groups | Select-String 'Mandatory Label'      # 当前 shell 的完整性
icacls "D:\toolbox" | Select-String 'Mandatory'   # 目录的完整性
```

Low 进程写 Medium 对象属于 write-up，必被拒绝；反过来把 exe 所在目录降到 Low，
编译出的 exe 会以 Low 运行，**写不进 `%APPDATA%`**（doctor 报 `目录不可写 (os error 5)`）。
两个方向都会坏一个，所以**不要靠改标签解决**，用完全权限（非受限）的 shell 构建/运行。

## 使用这一套 AI 时的约定

新增插件走 `cargo xtask new-plugin`，不要手写注册表。
插件不得使用全局可变状态；配置与事件通过 `PluginCtx` 注入；界面由 `config_schema` 生成，不写前端代码。
危险动作必须实现 `preview()`，文件删除一律走回收站。

### xtask 生成失败后的清理

`new-plugin` 在四步中的任意一步失败，都会留下半成品（目录已建、`registry.rs` 已插入一行），
重跑时报"目录已存在"。手动清理：

```powershell
Remove-Item crates\plugins\<id> -Recurse -Force
# 再删掉 registry.rs 里的 plugins.push(<id>::plugin()); 那一行
```

`xtask` 匹配 `[dependencies]` 时用 `insert_after_line`（对 CRLF 不敏感）。
曾因 `contains("[dependencies]\n")` 在 CRLF 文件上永远失败，报"找不到 [dependencies]"。
