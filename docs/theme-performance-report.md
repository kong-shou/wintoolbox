# WinToolbox 双轴主题与动效 · 性能实测报告

日期：2026-12-19  
构建：WinToolbox v0.2.0 release（`toolbox-app.exe`，含最终前端包；性能测试在版本号 bump 前用同一份功能代码的 release 构建完成）  
脚本：`scripts/theme-perf.mjs`（Chrome DevTools Protocol，驱动真实 WebView2 页面）  
配套文档：[theme-design-spec.md](theme-design-spec.md)（Token / 对比度 / 动效矩阵）、[theme-assets.md](theme-assets.md)（资产清单）

> 本报告只记录通用环境与可复现方法，不包含个人路径、用户名、私人壁纸或插件配置。

---

## 1. 测试环境与方法

| 项目 | 值 |
| --- | --- |
| 系统 | Windows 11 Pro 25H2（Build 26200） |
| 运行时 | WebView2 Runtime 159.0.4402.55（Chromium 159） |
| 窗口 | 1080×720 CSS px（最小 880×560）；`devicePixelRatio = 1.5`（截图 1620×1080） |
| 显示刷新 | 240 Hz（空闲 rAF 间隔约 4.17 ms；绝对 FPS 随刷新率缩放） |
| 前端 | React 19 + Vite 6.4.5，纯 CSS 动效；未引入 framer-motion / motion 等动画库 |
| 构建产物 | release `toolbox-app.exe`，frontendDist 内嵌 |

**驱动方式**：启动运行版时设置 `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9333 --remote-allow-origins=*`，由脚本通过 CDP 连接真实页面，用 DOM `.click()` / React 控件的真实事件完成切换，不使用静态页面或模拟组件。

**采样**：

- 帧节奏：页面内 `requestAnimationFrame` 时间戳（记录每帧 delta）；FPS = `(frames-1)/(末帧-首帧)`；掉帧分为 `> 1.5×16.67ms`（jank）、`> 2×`（severe）、`> 3×`（very severe / >50ms 帧间隔）。
- 主线程长任务：`PerformanceObserver({entryTypes:["longtask"]})` + 场景 A 的 CDP `Tracing`（`CrRendererMain` 线程 `RunTask` 时长）。
- 内存：`Performance.getMetrics()` 的 `JSHeapUsedSize`（页面 JS 堆）；场景 D 另用 PowerShell 统计 `toolbox-app.exe` 及其 WebView2 子进程树的 Working Set / Private Bytes / CPU 时间。
- 隔离测试数据：以独立 `APPDATA` 启动运行版，fixture 内含 2 个示例计划、36 条示例日志（随运行累计为 199 行）；壁纸场景使用 `backgroundOpacity=100`、`backgroundBlur=14px`、`backgroundMask=25%`、`backgroundFill=cover`，壁纸为 1800×1013 的本地测试图（非私人图片）。

---

## 2. 结果总表

| 场景 | 条件 | 采样窗口 | 平均 FPS | 平均帧耗时 | P95 / P99 | 最大帧间隔 | 掉帧(>50ms 帧间隔) | 长任务(>50ms) |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| **A** 连续热切换 | `classic ↔ leafy-mist` × `light ↔ dark`，10 轮；无壁纸 | 3.34 s / 734 帧 | **219.82** | **4.55 ms** | 8.3 / 12.4 ms | 12.7 ms | 0 | 0（Trace `RunTask` 最长 12.38 ms） |
| **B** 五页往返 | 主界面→插件→计划→日志→设置 ×3 轮，共 15 次切页；无壁纸 | 4.43 s / 1054 帧 | **237.97** | **4.20 ms** | 4.3 / 4.5 ms | 10.2 ms | 0 | 0 |
| **C** 壁纸 + 模糊 | 壁纸开、`blur 14px`、遮罩 25%；插件三标签往返 10 次、健康度折叠/展开 6 次、长日志滚动（199 行 / 最大滚动 6963px） | 9.03 s / 2151 帧 | **238.13** | **4.20 ms** | 4.3 / 4.4 ms | 37.6 ms | 0（1 帧 >33.3ms） | 0 |
| **D** 空闲 10 秒 | 晨露工坊首页静置，无输入；静息门生效后采样 10s | 10 s | — | — | — | — | — | 主线程 TaskDuration 17.8 ms（无壁纸）/ 3.3 ms（壁纸） |

**验收对照**

- 交互动画平均帧率 **≥ 55–60 FPS**：A/B/C 分别 219.82 / 237.97 / 238.13 FPS（240Hz 屏幕实测），远高于目标；60Hz 屏上以 60 FPS 为上限。
- 平均帧耗时 **≤ 16.6 ms**：A/B/C 为 4.20–4.55 ms；P95 均 ≤ 8.3 ms。
- **无连续掉帧**：A/B 为 0；C 仅 1 帧 37.6 ms（2,151 帧中 1 帧 >33.3ms，无 >50ms 帧），不构成连续掉帧。
- **无 > 50 ms 严重主线程长任务**：A/B/C 的 Long Task Observer 均为 0；A 的 CDP Trace 中 4,521 个 `RunTask` 全部 < 16 ms（最长 12.38 ms）。
- 空闲静置：环境微动效开启时若完全不处理会持续合成（见 §4 优化前后），最终通过「静息门」把 10 秒采样期 CPU 压到 **0.31% / 0.00% 单核**，0 个持续动画在跑。

---

## 3. 分场景记录

### 场景 A · 皮肤轴 × 明暗轴 10 次连续热切换

- 序列覆盖：`leafy-mist/light → classic/light → leafy-mist/dark → classic/dark` 循环，共 10 轮，**10/10 轮** `data-skin`、`data-theme` 全部在目标帧内落态。
- 双轴完整落态延迟（从点击皮肤到检查属性；包含刻意保留的 50ms 观察间隔与双 rAF 确认）：**最小 58.9 ms / 平均 66.55 ms / 最大 75.0 ms**。React 状态 → `useLayoutEffect` → `data-skin`/`data-theme`/CSS 变量在绘制前同步完成，无重启、无白屏、无布局跳变。
- 帧数据：734 帧 / 3.336 s，219.82 FPS，avg 4.55 ms，P95 8.3 ms，P99 12.4 ms，max 12.7 ms；jank(>25ms)=0、severe(>33.4ms)=0、>50ms 帧间隔=0。
- 主线程 Trace：`CrRendererMain`，4,521 个 `RunTask`，**>50ms 0 个、>16ms 0 个**，最长 12.38 ms；事件计数 `FunctionCall 9189 / EventDispatch 4198 / UpdateLayoutTree 729 / Layout 55 / Paint 6539`。
- 页面 JS 堆：4.28 MB → 4.17 MB（切换后无持续增长）；`data-bg="off"`、`ambient="quiet"`（程序化点击不触发指针事件，环境微动效保持静止，不影响有限过渡）。

### 场景 B · 主界面 / 插件 / 计划 / 日志 / 设置 快速往返

- 顺序：`plugins → schedules → logs → settings → home` ×3 轮，共 15 次切页，每次间隔约 210ms（页面入场动画 260ms，允许交叠以便压测）。
- 15/15 次导航命中预期页面（`data-nav-id` 与选中态一致），五个页面全部覆盖；List 等异步数据正常加载。
- 帧数据：1054 帧 / 4.425 s，**237.97 FPS**，avg 4.20 ms，P95 4.3 ms，P99 4.5 ms，max 10.2 ms；jank=0、severe=0、>50ms=0；Long Task=0。
- 切页动效为方向性轻滑 + 淡入（260ms `transform + opacity`），侧栏胶囊滑块用 `transform` 弹性位移，不触发内容区重排。

### 场景 C · 壁纸 + `backgroundBlur` + `backdrop-filter` 下的重交互

**实际生效的背景/合成样式（运行时读取）**

| 项 | 实测值 |
| --- | --- |
| `--bg-image` | `asset.localhost` 加载的本地测试壁纸 |
| `--bg-opacity` / `--bg-blur` / `--bg-scrim` | `1` / `14px` / `rgba(20, 34, 28, 0.25)` |
| 侧栏 `backdrop-filter` | `blur(20px) saturate(1.08)` |
| 卡片 `.lm-glass` `backdrop-filter` | `blur(18px) saturate(1.08)` |
| `data-bg` / `data-skin` / `data-theme` | `on` / `leafy-mist` / `dark` |

**压测动作（9.03 s，全部实际执行）**

- 主界面「环境健康度」折叠/展开：**6 次切换**（`Collapse` 的 `grid-template-rows 0fr↔1fr + opacity`，非直接 height 动画）。
- 插件页选中真实插件（`controller-media`），`概览 | 配置 | 日志` Segmented 切换：**10/10 次点击成功**（2 轮 × 5 次），包含 SchemaForm 渲染与切换。
- 日志页切到「历史文件」，`lm-log-scroll` 内 **199 行**日志，`scrollHeight 7308px / clientHeight 345px / maxScroll 6963px`，来回滚动 2 轮（每轮 24 步 rAF 驱动）。

**帧数据**：2151 帧 / 9.03 s，**238.13 FPS**，avg 4.20 ms，P95 4.3 ms，P99 4.4 ms，max **37.6 ms**；jank(>25ms)=1、severe(>33.4ms)=1、>50ms 帧间隔=0；Long Task=0。  
那 1 帧 37.6ms 出现在首次进入壁纸 + 空状态插画/新合成层预热阶段，随后 2,150 帧均稳定在 16.7ms 内；无 >50ms 帧间隔与长任务，不构成连续掉帧。未对这一单帧做进一步归因。

**内存**：页面 JS 堆 3.05 MB → 3.48 MB；文档数 2（打印/瞬时 DOM 之后回落），未随标签切换持续增长。

**优化措施**：

1. `backdrop-filter` 只挂载在侧栏、工具栏/卡片 `.lm-glass` 等主要表面，不嵌套在滚动列表行上；日志列表采用外层卡片 + 内部滚动区，渲染行不做模糊。
2. 壁纸开启时标题、日志元信息、计划提示等直接落在图片上的文字改为小面积雾面胶囊（84% 不透明 + 浅模糊），把「背景模糊层数」控制在一屏 ≤ 8 个主要表面。
3. 页面入场、Segmented 滑块、Switch、Toast、Confirm 等只用 `transform / opacity / 颜色`；`will-change` 只留在侧栏滑块、主卡插画、跑马灯式角标等少量元素上。

### 场景 D · 空闲静置 10 秒（环境微动效的 CPU 占用）

**优化前**（最初的无限动效版本：主卡插画 6.4s 浮沉 + 运行光点 2.4s 脉冲，无静息门）：

| 指标 | 优化前 |
| --- | ---: |
| 进程树 CPU 时间增量（10s） | 4.343 s |
| 折合单核占用 | **43.37%** |
| 主线程 TaskDuration 增量 | 61.9 ms |
| 运行中的持续动画 | 2 个（`lm-float`、`lm-halo`） |

通过 CSS 注入实验隔离确认：仅停主卡浮沉动画仍占 41.25%，仅停光点脉冲仍占 51.99%，全部停掉动画后 CPU 为 0；根因是 240Hz 屏幕下「任何无限循环的合成动画都会让 WebView2 持续出帧」，而不是 JS 定时器或主线程计算。

**优化后**（App.tsx「微动效静息门」+ motion.css 定向暂停）：

- 仅当窗口处于前台、可见且用户近 3 秒内有输入（指针/按键/滚轮/触摸）时，装饰性无限动画才播放；
- 窗口失焦、被隐藏或静置满 3 秒后，给 `<html>` 设置 `data-ambient="quiet"`，**只暂停无限装饰动画**（主卡浮沉、运行光点光环、空状态插画浮动、骨架呼吸），不暂停有限入场、Toast、Confirm、Spinner、拖放/按键捕获反馈，避免切页被按停在 0% 透明度；
- 任意指针移动/点击/按键/滚轮或重新聚焦立即恢复；`prefers-reduced-motion: reduce` 下本就由全局规则压到静态；
- 场景 D 在导航后等待 3.6 秒让静息门生效，再采样 10 秒。

| 指标 | 无壁纸 | 壁纸开启（模糊=0） |
| --- | ---: | ---: |
| 进程树 CPU 时间增量（10s） | 0.031 s | 0.000 s |
| 折合单核占用 | **0.31%** | **0.00%** |
| 主线程 TaskDuration 增量 | 17.8 ms | 3.3 ms |
| ScriptDuration 增量 | 0.9 ms | 1.6 ms |
| LayoutDuration 增量 | 0 ms | 0 ms |
| 运行中的持续动画 | 0 | 0 |
| 页面 JS 堆（后） | 3.76 MB | 4.07 MB |
| 进程树 Working Set（前→后） | 673.9 → 632.9 MB | 532.7 → 512.0 MB |

结论：静息门把空闲 CPU 从 **43.37%** 降到 **0.31% / 0.00% 单核**（降幅 >98%）；主线程 10 秒只做了 3.3–17.8ms 工作，无持续脚本/布局开销。空置时环境微动效「小憩」，一旦有真实交互立刻恢复播放，不影响「环境有呼吸感」的观感。

---

## 4. 构建包体积增量

基线取仓库干净版原有 `renderer/dist`（classic 单主题，无图片资产）；最终值取本次 release 构建的 `renderer/dist`。

| 资产 | 基线（字节） | 最终（字节） | 增量 | gzip 基线 → 最终 |
| --- | ---: | ---: | ---: | ---: |
| JS（`index-*.js`） | 308,281 | 417,772 | **+109,491（+35.5%）** | 93,318 → 119,126（+25,808） |
| CSS（`index-*.css`） | 33,976 | 183,654 | **+149,678（+440.5%）** | 5,740 → 27,740（+22,000） |
| 图片 / SVG 资产 | 0 | 4,200,543 | **+4,200,543** | 0 → 4,175,838（PNG 几乎不可压） |
| `index.html` | 399 | 399 | 0 | 284 → 283 |
| **合计** | **342,656** | **4,802,368** | **+4,459,712（≈14.0×）** | 99,342 → 4,322,987 |

**资产明细（内嵌进前端包）**

| 资产 | 尺寸 | 字节 |
| --- | --- | ---: |
| `hero-dawn.png` | 1800×1013 RGBA | 2,297,129 |
| `hero-moon.png` | 1800×1013 RGBA | 1,447,780 |
| `empty-plugins.png` | 480×336 RGBA | 141,891 |
| `empty-logs.png` | 480×336 RGBA | 146,605 |
| `empty-schedules.png` | 480×336 RGBA | 148,050 |
| `leaf-corner.svg` | 360×360 矢量 | 19,088 |

**解读**

- JS 增量约 109 KB（gzip +25.8 KB）：全部来自新页面/组件/交互逻辑，**没有新增任何运行时依赖或动画库**（`package.json` 依赖未增加）。
- CSS 增量约 150 KB（gzip +22.0 KB）：页面重绘、双主题 token、动画关键帧与响应式规则；原 classic 规则全部保留，新增 leafy 作用域规则占主要部分；gzip 后仅增加约 22 KB，网络/嵌入传输成本低。
- 图片资产占最终包体积约 **87.5%**；其中两张 AI 主视觉 3.74 MB 是绝对主项。若后续需要压缩安装包，可优先把 Hero 改为 1400×788 JPEG/WebP（目标约 250–350 KB/张），预计可回收约 3 MB；视觉与布局无需改动。当前按「高清 PNG 保留无损细节」交付，故未做有损压缩。
- 安装产物 `toolbox-app.exe` 12,814,848 → 17,048,576 字节（**+4,233,728 B，约 +4.04 MB**），与前端资产增量一致。

**运行时内存**

| 场景 | 页面 JS 堆（前→后） | 应用 + WebView2 进程树 Working Set | 备注 |
| --- | ---: | ---: | --- |
| A 热切换 | 4.28 → 4.17 MB | — | 无泄漏迹象 |
| C 壁纸重交互 | 3.05 → 3.48 MB | — | 标签/折叠/滚动后稳定 |
| D 空闲（无壁纸） | 4.22 → 3.76 MB | 673.9 → 632.9 MB | 含 WebView2 浏览器/GPU/渲染子进程 |
| D 空闲（壁纸） | 3.91 → 4.07 MB | 532.7 → 512.0 MB | 私有字节 435.4 MB |

> Working Set 包含共享 WebView2 Runtime 的浏览器、GPU、渲染、工具进程，不等同 WinToolbox 自身独占内存；页面内容 JS 堆仅 3.8–4.3 MB。多次运行间 Working Set 随 WebView2 预分配/回收波动（约 512–634 MB），无单调增长。

---

## 5. 可复现步骤

```powershell
# 1. 启动运行版，并开启 WebView2 远程调试（仅本地测试用）
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9333 --remote-allow-origins=*'
# 可用独立 APPDATA 指向一套测试 config.json / schedules.json / logs，避免动到日常配置
$releaseDir = '<RUN_DIR>'   # 运行版 toolbox-app.exe 所在目录
Start-Process -FilePath (Join-Path $releaseDir 'toolbox-app.exe') -WorkingDirectory $releaseDir

# 2. 在仓库根运行基准（输出目录可自定）
node scripts/theme-perf.mjs --port 9333 --out ..\.work\perf --scenarios A,B,C,D --trace

# 3. 场景 C/D 需先在设置页选择「晨露工坊」并开启一张本地壁纸、把「模糊」拖到 >0
#    脚本的 ensureLeafyWallpaper() 会自动勾选皮肤/深色并把模糊设为 14px；壁纸本身需提前在设置页选好。
```

- 场景 A/B/C 的断言与采样数据、完整 JSON 和 CDP Trace（`scenario-A.trace.json`）会写入 `--out` 目录。
- 空闲测试（D）的进程树 CPU/内存来自 Windows PowerShell `Get-Process` / `Win32_Process` 父子关系统计；不同机器绝对 CPU/内存会不同，但静息门逻辑与相对降幅可复现。
- 复测 `prefers-reduced-motion`：在 Windows 设置里开启「显示动画」关闭或通过 CDP `Emulation.setEmulatedMedia({features:[{name:"prefers-reduced-motion",value:"reduce"}]})`，全部过渡/动效会压缩为瞬时，功能保持可用。

---

## 6. 验收边界与已知事项

1. **单帧 37.6ms（场景 C）**：2,151 帧中 1 帧 >33.3ms，0 帧 >50ms，0 个主线程长任务；不构成连续掉帧，但作为首次进入壁纸场景的轻微预热未消除，后续复测应关注是否消失。
2. **240Hz 环境**：平均 FPS 219–238 受高刷屏影响，不能线性换算到 60Hz 设备；但平均帧耗时 4.2–4.55ms、P95 ≤8.3ms 说明每帧预算充足，60Hz 下应以 60 FPS 呈现。
3. **空闲 CPU 依赖静息门**：采样在静息门生效后 10s 进行；若用户持续移动鼠标/窗口持续处于前台且有输入，环境微动效会照常播放并按设计增加合成开销（这是「有交互时的呼吸感」，不属于空闲态）。窗口失焦或 3 秒无操作后自动停止。
4. **classic 880×560 插件页**：截图巡检发现原有 classic 插件页头部操作按钮在 880×560 横向溢出 10px（`.pp-actions`），属于改造前已存在的经典布局行为；为遵守「classic 视觉与行为 100% 不变」未改动，晨露工坊页在 880×560 全部无溢出（52 张巡检截图中 leafy 0 告警）。
5. **壁纸颜色不可控**：低遮罩（如 25%）+ 高亮壁纸时，浅色模式侧栏/卡片/标题通过 84%/78% 雾面与提升文字对比度保证 AA；若壁纸极端明亮且用户把遮罩拉到 0，仍建议提高遮罩或模糊。
6. **复制按钮**：自动化环境窗口未处于系统前台时 `navigator.clipboard` 可能拒绝，界面有明确失败提示与手动复制回退；实际前景点击应正常（沿用原有 WebView 剪贴板 API，未新增依赖）。
