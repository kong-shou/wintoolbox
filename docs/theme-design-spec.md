# WinToolbox 主题设计规范 · 晨露工坊（leafy-mist）

> 适用版本：双轴主题 `data-skin="classic | leafy-mist"` × `data-theme="light | dark"`（另有 `data-bg="on | off"`）。  
> 事实来源：`toolbox/renderer/src/styles/tokens.css`、`motion.css`、`global.css`、`toolbox/renderer/src/App.css`、`toolbox/renderer/src/components/Feedback.css` 与 `components/ui/*.css`。颜色、圆角、阴影、动效令牌以 `tokens.css` 为唯一事实来源；本文若与源码不一致，以源码为准并回修本文。  
> 审计口径：WCAG 2.1 AA（1.4.3 文本对比度、1.4.11 非文本对比度）；所有数值由 Python 按相对亮度公式实算，不含估算。  
> 参考视觉：团队提供的浅色「晨露叶雾」与深色「月夜叶雾」参考图（仅作设计参考，不随仓库分发）；验收记录采用「实测、可复现、先给结论」的风格。

## 0. 结论摘要

1. **主路径全部达标**：leafy-mist 浅/深两套主题下，`text-primary / text-secondary / text-tertiary` 对 `bg-app / bg-card / bg-surface-variant` 共 18 组、7 个语义文字色（`accent-ink / accent-gold-ink / danger-ink / warning-ink / info-ink / success-ink / mist-blue-ink`）对三种表面共 42 组、实心主按钮、导航选中态与经典主题的正文/次要文字，**全部 ≥ 4.5:1**。
2. **发现 2 个 leafy 浅色主卡令牌级不达标 + 1 个共享组件浅色危险按钮不达标**，均集中在「浅色 hero 渐变最亮端」与「浅色柔珊瑚实心填充」：
   - `--hero-ink-soft` 对 `--hero-from`：**3.99:1**（小字要求 4.5）——仅可作大字（≥18px 常规或 ≥14px 粗体，3.0 通过）；小字改用 `--hero-ink`，或把浅色 `--hero-ink-soft` 的 α 提到 ≥0.94。
   - `--hero-ink` 落在浅色主卡胶囊 (`--hero-pill-bg` rgba(255,255,255,.14) 叠加在 `--hero-from` 上)：**3.84:1**（小字要求 4.5）——浅色胶囊底改为深翡翠半透明（如 `rgba(18, 90, 67, .35)` → 5.88），或压深 `--hero-from`。
   - `Feedback.css` 的 `.ui-dialog-btn.is-primary.is-danger` 浅色分支：白字落在 `--danger` #D96868 上仅 **3.43:1**（12.5px）——浅色文字改为深墨色（如 `#2a0f0f` → 5.22）或把实心底压深到 `#b34a4a`（白字 5.26）。
3. **另有控件级/经典继承的待决项**（焦点光晕、浅色 Switch 关闭态、控件描边、经典 `text-tertiary`），见 §3.6 与 §3.7；这些不改变「主路径通过」的结论，但建议排期处理。本文**只审计、不改令牌**。
4. 最低安全余量仅 0.14（浅色 `text-tertiary` 对 `bg-surface-variant` 4.64；深色 4.71；浅色 `text-secondary` 对 `bg-surface-variant` 4.74）：这三组不要叠加半透明蒙层、降低不透明度或继续压小字号。

---

## 1. 参考图提取

### 1.1 参考图事实

| 项 | 浅色参考 `01-light-dashboard.png` | 深色参考 `02-dark-dashboard.png` |
| --- | --- | --- |
| 画布 | 1080 × 2400 px，竖屏手机（约 2.4–2.6× 密度） | 同左 |
| 骨架 | 状态栏 → 品牌行 → 大标题 + 一句副标题 → 深翡翠主卡 → 「快捷操作」2×2 卡片 → 权限健康度卡 → 底部胶囊 Tab + 手势条 | 同左 |
| 气质关键词 | 雾面奶白、晨露薄荷、深翡翠主卡、暖金点睛、轻细线、大圆角、留白从容 | 松林夜色、压深翡翠、低饱和雾蓝、暖金月晕、边界靠 1px 描边而非重阴影 |

### 1.2 实测取色与令牌映射

以下为对两张 1080×2400 原图解码后的像素采样/区域众数（非目测），并与 `tokens.css` 对照。可以看到令牌几乎是对参考图色卡的逐项提炼：

| 角色 | 浅色参考实测 | 浅色令牌 | 深色参考实测 | 深色令牌 |
| --- | --- | --- | --- | --- |
| 页面底色 | `#EEF8F2`（大面积众数） | `--bg-app: #eef8f2` | `#14221C`（大面积众数） | `--bg-app: #14221c` |
| 卡片 / 底部导航底 | `#FAFDFB`（全图第一众数） | `--bg-card / --bg-sidebar: #fafdfb` | `#1C2F27`（全图第一众数） | `--bg-card / --bg-sidebar: #1c2f27` |
| 卡片描边 | `#CFE5D8`（边缘 3px 扫描） | `--border: #cfe5d8` | `#314E41`（边缘扫描） | `--border: #314e41` |
| 次容器 / 图标块 | `#D4F2E2`（薄荷图标块）；暖杏 `#FBF0CF` | `--accent-soft: #ddf2e7`、`--bg-surface-variant: #e1f0e7`、`--warning-soft / --accent-gold-soft: #fbf1d9`、`--peach: #fbefd8` | 薄荷/暖金块 `#234B3A`、`#473B1E`（全图众数） | 半透明 `rgba(116,214,170,.14)`、`rgba(234,201,117,.14)` 叠加在卡片上的效果 |
| 主卡渐变 | 中心带 `#228661 → #3DA37B`，标题侧约 `#1F7D58`；右侧插画区出现 `#73CFA7` 光晕与 `#F6DC92` 暖金 | `--hero-from: #1f7d58` → `--hero-to: #125a43`（桌面取更稳的深翡翠，亮绿只做 `--hero-glow: #55bd94`） | 中心带 `#1E4537 → #2A5B48`，右下 `#275843` | `--hero-from: #2a5b48` → `--hero-to: #1b3b30`（`--hero-glow: #4b8f77`） |
| 品牌主色（装饰） | 主卡与叶形约 `#268F68` / 图标块上的翠绿 | 浅色 `--accent: #289b6c`（装饰/图标/边），文字压深为 `--accent-ink: #176a4c` | 薄荷亮部约 `#74D6AA` 级别 | `--accent: #74d6aa`、`--accent-ink: #8adfba` |
| 暖金（点缀） | 开关圆钮/角标高光 `#F0D890`、`#E8C888`，边线约 `#D4B786`（≈金 46% 叠卡片） | `--accent-gold: #d4a244`、`--accent-gold-ink: #7e5a16`、`--accent-gold-border: rgba(212,162,68,.46)`、`--hero-dot: #f3d486` | `#F0D088`、`#E8C870`，边线约 `#8D8352` | `--accent-gold: #eac975`、`--accent-gold-ink: #f0d58f`、`--hero-dot: #eac975` |
| 柔珊瑚错误 | 错误态截图中文字 `#782828` 落在柔粉底上 | `--danger: #d96868`、`--danger-ink: #a84343`、`--danger-soft: #fce8e8` | 深色用亮珊瑚 `--danger: #f29999` / `--danger-ink: #f6b0b0` 与 12% 柔底 | 同左 |
| 雾蓝信息 | 下拉下载图标约 `#4880A0`、`#70A0B8` | `--info: #4b8db3`、`--info-ink: #2e617f`、`--info-soft: #e6f1f8`、`--mist-blue: #dceaf4` | `#88C0D8` | `--info: #8fc4e2`、`--info-ink: #a5d3ec`、`--mist-blue: #203744` |
| 主文字 / 次文字 | 大标题与卡片标题 `#1A2B23`（众数） | `--text-primary: #1a2b23`、`--text-secondary: #526e60`、`--text-tertiary: #566f61` | `#E4F2EB`（众数） | `--text-primary: #e4f2eb`、`--text-secondary: #96b5a5`、`--text-tertiary: #8aa99a` |

> 参考图内出现的高饱和绿（如主卡右下 `#3DA37B`、光晕 `#73CFA7`）属于渐变与插画高光，不直接做文字底色；桌面令牌把主卡整体压深，保证浅字对比度（见 §3.4）。

### 1.3 材质、圆角、留白、字阶气质

- **材质**：哑光雾面（奶白/松林夜色）叠加极轻的径向光与叶脉纹；没有玻璃高光或霓虹发光。阴影几乎不可见，层级主要靠「底色明度差 + 1px 同色系描边 + 大圆角」建立。桌面在开启壁纸时才启用霜面（`lm-glass` + `backdrop-filter`），默认保持实底。
- **圆角**：手机端卡片/主卡约合 24–28dp 的大圆角观感，胶囊控件全圆。桌面令牌折中为：窗口/卡片/浮层 `20px`，控件 `12px`，胶囊 `999px`；浮岛侧栏 `24px`，导航项与滑块 `14px`。
- **留白**：手机页边距约 4.4% 画宽（≈48px），主卡内边距宽裕、块间距大。桌面受 1080×720 与 880×560 限制，改用「模块间距 12–16、卡片内边距 16–24、页面标题区 4/16」的紧凑节奏，整体仍保持「每个模块有呼吸、不堆重边框」。
- **字阶气质**：手机标题粗、紧字距（约 -0.02em），正文中等字重，说明文字小一号、行高舒展，语气温和克制（「正沿着叶脉轻轻流动」式短句）。桌面继承：页标题 24/700/-0.025em，主卡标题 24–26/700，卡片标题 13–14/650，正文 13/1.6，说明 11.5–12.5/1.6，数字使用等宽数字（`font-variant-numeric: tabular-nums`）。
- **点睛比例**：暖金只出现在 2–3 处（开关圆钮、角标/徽章、主卡状态点或插画花心），面积不超过单屏 5%；实心翡翠只给主按钮与主卡，其余用浅薄荷底 + 深翠字。

### 1.4 桌面转译原则（采用视觉语言，不照抄竖屏布局）

| 手机参考 | 桌面不做 | 桌面做法 |
| --- | --- | --- |
| 底部胶囊 Tab + 手势条 | 不做底部导航、不做手势条、不模拟手机状态栏 | 顶部 58px 标题栏（品牌四叶草 + 名称）+ 196px 悬浮胶囊侧栏（`lm` 浮岛，24px 圆角 + `--shadow-float`） |
| 单列纵向大卡 | 不把主卡做成整屏宽度的大 hero、不保留 2×2 大块纵向堆叠 | 主卡固定在上方（高约 196–220px，左文右插画），下方 4 列 Bento 快捷卡；内容宽 < 760px 时自动退化 2×2 |
| 手机 2×2 快捷卡 | 不在桌面用 4 行 2 列占满首屏 | 4 列一行，卡片高 118–132px，点击区域 ≥ 整卡 |
| 手机大号标题（约 30–36px 视觉） | 不在 1080×720 桌面放 32px+ 的标题挤压内容 | 页标题 24px，主卡标题 24–26px，卡片主值 22–24px |
| 手机 48px 外边距 | 不在 832px 内容区用大留白浪费信息密度 | 内容区公式化留白（见 §4.4），模块间距 10–16px，卡片内边距 16–24px |
| 全屏 Toast/Snackbar 贴底 | 不加底部 Snackbar | 右上角 Toast 队列（距顶 62px、距右 22px，`--shadow-pop`，最多 3 条） |

---

## 2. 设计令牌全表

### 2.1 作用域与使用规则

1. **双轴 + 壁纸轴**：`html[data-skin="leafy-mist"]` 定义浅色与结构令牌；`html[data-skin="leafy-mist"][data-theme="dark"]` 只覆盖颜色/阴影；`html[data-bg="on"][data-skin="leafy-mist"]` 派生半透明表面。`system` 明暗由 JS 解析后落到 `data-theme`，组件不要自行判断系统偏好。
2. **classic 冻结**：`classic` 的色值、圆角、密度、JSX 结构与旧 CSS 规则保持原样；所有新视觉只写在 `html[data-skin="leafy-mist"]` 或 `lm-*` 类作用域下。
3. **颜色只用令牌**：业务页面与组件 CSS 不写十六进制/`rgb()` 字面量；例外仅限外壳装饰（`App.css` 的径向光晕、四叶草主题色、导航胶囊渐变等已经在 leafy 作用域内固化的高光），且必须有注释、不得承载文字对比度。共享组件中已有的字面量（如 `#ffffff` 圆钮、`rgba` 高光）不在此列重复扩展。
4. **浅色下四个「不要」**：不要用 `--accent` 直接当小字（3.42:1）；不要在 `--accent` / `--accent-solid` 以外的亮绿上放白字；不要把 `--accent-gold` / `--danger` / `--info` 直接当正文色；不要在主卡亮端（`--hero-from` 一侧）用 `--hero-ink-soft` 排小字（3.99:1，见 §3.4）。
5. **透明度文字**：只允许令牌已定义的 `--hero-ink-soft`（α .84 / .80）与 `--hero-pill-bg`；其他文字不要用 `opacity` 降透明来「做次要」，次要文字用 `--text-secondary / --text-tertiary`。

### 2.2 classic 关键令牌

`:root` 为浅色默认，`[data-theme="dark"]` 覆盖。表格为「浅色 / 深色」。

| 类别 | 令牌 | 浅色 | 深色 | 说明 |
| --- | --- | --- | --- | --- |
| 圆角/尺寸 | `--radius-window` / `--radius-card` / `--radius-control` / `--radius-pop` / `--radius-pill` | 12px / 8px / 6px / 10px / 999px | 同浅色（继承） | classic 保持原密度 |
| 圆角/尺寸 | `--titlebar-h` / `--sidebar-w` | 44px / 216px | 同浅色 | 经典标题栏与侧栏 |
| 主色 | `--accent` / `--accent-hover` / `--accent-fg` | `#0c447c` / `#185fa5` / `#ffffff` | `#4a9eff` / `#6cb0ff` / `#0b1a2b` | 经典蓝 |
| 表面 | `--bg-app` / `--bg-sidebar` / `--bg-card` | `#f3f3f3` / `#ebebeb` / `#ffffff` | `#1f1f1f` / `#262626` / `#2d2d2d` | 经典中性灰阶 |
| 表面（壁纸） | `--bg-surface` / `--bg-card-floating` | `rgba(235,235,235,.8)` / `rgba(255,255,255,.92)` | `rgba(38,38,38,.8)` / `rgba(45,45,45,.92)` | 开壁纸后的半透明面 |
| 交互面 | `--bg-hover` / `--bg-active` | `rgba(0,0,0,.05)` / `rgba(12,68,124,.1)` | `rgba(255,255,255,.06)` / `rgba(74,158,255,.16)` | 悬停/激活 |
| 文字 | `--text-primary` / `--text-secondary` / `--text-tertiary` | `#1a1a1a` / `#5f5e5a` / `#8a8a85` | `#f2f2f2` / `#a8a8a3` / `#7a7a75` | 正文 / 次要 / 说明（见 §3.6 注） |
| 描边 | `--border` / `--border-strong` | `rgba(0,0,0,.09)` / `rgba(0,0,0,.18)` | `rgba(255,255,255,.08)` / `rgba(255,255,255,.16)` | 1px 分隔 / 控件边 |
| 状态 | `--danger` / `--success` / `--warning` | `#c42b1c` / `#0f7b3f` / `#9d5d00` | `#ff6b5e` / `#4ade80` / `#fbbf24` | 经典语义色 |
| 阴影 | `--shadow-window` / `--shadow-float` / `--shadow-pop` | `0 8px 32px rgba(0,0,0,.18)` / `0 10px 28px rgba(0,0,0,.16)` / `0 16px 40px rgba(0,0,0,.24)` | `0 8px 32px rgba(0,0,0,.5)` / `0 12px 32px rgba(0,0,0,.42)` / `0 18px 44px rgba(0,0,0,.5)` | `--shadow-card` / `--shadow-card-hover` 为 `none` |
| 兼容别名 | `--accent-ink` / `--accent-solid` / `--accent-solid-hover` | `= --accent` / `= --accent` / `= --accent-hover` | 同左 | 共享组件在 classic 下继续用原强调色 |
| 兼容别名 | `--accent-soft` / `--accent-softer` | `color-mix(in srgb, var(--accent) 12%, transparent)` / `7%` | 同左 | 在 `:root` 中定义，随 `--accent` 自动变化 |
| 兼容别名 | `--accent-gold` / `--accent-gold-ink` / `--accent-gold-soft` | `= --warning`(`#9d5d00`) / `= --warning` / `rgba(157,93,0,.1)` | 同左（`--warning` 随深色） | classic 不做暖金，映射回 warning |
| 兼容别名 | `--bg-elevated` / `--danger-ink` / `--warning-ink` / `--info-ink` | `= --bg-card` / `= --danger` / `= --warning` / `= --accent` | 同左 | 缺省语义映射 |
| 其他 | `--focus-ring` / `--scrollbar` | `0 0 0 2px var(--bg-active)` / `= --border-strong` | 同左 | `--bg-input` / `--bg-surface-variant` 在 classic 未定义，共享组件回退到 `--bg-app` |

### 2.3 leafy-mist 全部语义令牌

#### 2.3.1 结构、圆角、主色与暖金

| 令牌 | 浅色（晨露叶雾） | 深色（月夜叶雾） | 用途 |
| --- | --- | --- | --- |
| `--radius-window` / `--radius-card` / `--radius-pop` | `20px` | 继承浅色 | 窗口外壳、卡片、弹层/菜单/Toast 容器 |
| `--radius-control` | `12px` | 继承浅色 | 按钮、输入框、分段控件、下拉、编辑器块 |
| `--radius-pill` | `999px` | 继承浅色 | 状态胶囊、标签、分段控件外轨、Switch |
| `--titlebar-h` / `--sidebar-w` | `58px` / `196px` | 继承浅色 | 顶部标题栏 / 浮岛侧栏宽度 |
| `--accent` | `#289b6c` | `#74d6aa` | 装饰性主色：图标、边线、叶形、滚动条 hover、`focus-visible` 实线 |
| `--accent-hover` | `#1f8560` | `#8fe3be` | 装饰性主色的 hover（不可作浅色小字底） |
| `--accent-fg` | `#ffffff` | `#10231b` | 实心主色（`--accent-solid`）上的文字/图标 |
| `--accent-ink` | `#176a4c` | `#8adfba` | 强调**文字**：导航选中、分段选中、链接、图标强调 |
| `--accent-solid` | `#1b7652` | `#74d6aa` | 实心主按钮底、绿色分段滑块、Switch 开态轨道 |
| `--accent-solid-hover` | `#176a4a` | `#8be4be` | 实心主按钮 hover |
| `--accent-soft` | `#ddf2e7` | `rgba(116,214,170,.14)` | 选中胶囊底、图标块底、Toast 图标底（半透明在深色下叠卡片） |
| `--accent-softer` | `#eaf7f0` | `rgba(116,214,170,.08)` | 更轻的强调底（侧栏底部卡片渐变、hover 辅底） |
| `--accent-glow` | `rgba(40,155,108,.2)` | `rgba(116,214,170,.2)` | Switch 开态外发光、按钮光晕 |
| `--accent-gold` | `#d4a244` | `#eac975` | 暖金填充：开关圆钮、角标底、主卡状态点（装饰/图形） |
| `--accent-gold-soft` | `#fbf1d9` | `rgba(234,201,117,.14)` | 暖金徽章/提示底 |
| `--accent-gold-ink` | `#7e5a16` | `#f0d58f` | 暖金**文字**与暖金线条图标 |
| `--accent-gold-border` | `rgba(212,162,68,.46)` | `rgba(234,201,117,.36)` | 待处理卡片/警示卡描边 |

#### 2.3.2 表面、文字、描边与状态色

| 令牌 | 浅色 | 深色 | 用途 |
| --- | --- | --- | --- |
| `--bg-app` | `#eef8f2` | `#14221c` | 窗口/内容主背景 |
| `--bg-sidebar` | `#fafdfb` | `#1c2f27` | 侧栏（leafy 浮岛直接使用 `--bg-card`；开壁纸时用 `--bg-surface`） |
| `--bg-card` | `#fafdfb` | `#1c2f27` | 卡片、浮岛侧栏、列表容器；开壁纸时被 `App.css` 替换为 `--bg-card-floating` |
| `--bg-elevated` | `#ffffff` | `#223a30` | 浮于卡片之上的元素：Toast、确认框、分段滑块（浅）、下拉菜单 |
| `--bg-surface-variant` | `#e1f0e7` | `#243b31` | 次级容器：分段轨道、开关关闭轨道、输入组/工具条底、表头 |
| `--bg-surface` | `#fafdfb` | `#1c2f27` | 标题栏/侧栏表面；开壁纸时变半透明 |
| `--bg-card-floating` | `rgba(250,253,251,.84)` | `rgba(28,47,39,.84)` | 开壁纸后的卡片霜面底（`data-bg="on"` 时等于 `--bg-card`） |
| `--bg-hover` | `rgba(40,155,108,.075)` | `rgba(116,214,170,.085)` | 行/图标按钮悬停底 |
| `--bg-active` | `rgba(40,155,108,.12)` | `rgba(116,214,170,.14)` | 按下/激活底、兼容别名 `--accent-soft` 观感 |
| `--bg-input` | `#f2f9f5` | `#182920` | 输入框、文本域、选择器、代码块底 |
| `--text-primary` | `#1a2b23` | `#e4f2eb` | 标题、正文、关键数值 |
| `--text-secondary` | `#526e60` | `#96b5a5` | 次要文字、副标题、未选中导航/分段 |
| `--text-tertiary` | `#566f61` | `#8aa99a` | 说明文字、占位、元信息、关闭图标（仅短标签/说明） |
| `--border` | `#cfe5d8` | `#314e41` | 1px 分隔线、卡片描边、输入静态描边 |
| `--border-strong` | `#b3d4c2` | `#426556` | 行内按钮描边、次要按钮边界、滚动条基色 |
| `--danger` | `#d96868` | `#f29999` | 柔珊瑚：错误填充/边/图形；**不可直接作浅色实心按钮白字底**（见 §3.3） |
| `--danger-ink` | `#a84343` | `#f6b0b0` | 错误文字、危险图标 |
| `--danger-soft` | `#fce8e8` | `rgba(242,153,153,.12)` | 错误提示条/危险图标块底 |
| `--success` | `#1f7d58` | `#74d6aa` | 成功图形/状态点 |
| `--success-ink` | `#176a4c` | `#8adfba` | 成功文字/勾图标（浅色与 `--accent-ink` 同值） |
| `--warning` | `#d4a244` | `#eac975` | 警告图形/填充（同暖金） |
| `--warning-ink` | `#7e5a16` | `#f0d58f` | 警告文字 |
| `--warning-soft` | `#fbf1d9` | `rgba(234,201,117,.12)` | 警告提示条底 |
| `--info` | `#4b8db3` | `#8fc4e2` | 信息图形/填充 |
| `--info-ink` | `#2e617f` | `#a5d3ec` | 信息文字/图标 |
| `--info-soft` | `#e6f1f8` | `rgba(143,196,226,.12)` | 信息提示条底 |
| `--mint` | `#ddf2e7` | `#243b31` | 薄荷色块（分类图标块底） |
| `--mist-blue` | `#dceaf4` | `#203744` | 雾蓝色块（report/media 类图标底） |
| `--mist-blue-ink` | `#2f6687` | `#a5d3ec` | 雾蓝底上的文字/图标 |
| `--peach` | `#fbefd8` | `#3a3122` | 暖杏色块（input/other 类图标底） |

#### 2.3.3 Hero 主状态卡、阴影、焦点与滚动条

| 令牌 | 浅色 | 深色 | 用途 |
| --- | --- | --- | --- |
| `--hero-from` | `#1f7d58` | `#2a5b48` | 主卡渐变**最亮端**（对比度审计最不利底） |
| `--hero-to` | `#125a43` | `#1b3b30` | 主卡渐变较暗端 |
| `--hero-glow` | `#55bd94` | `#4b8f77` | 主卡光晕/主题柔光 washes、插画氛围 |
| `--hero-ink` | `#f7fffb` | `#f0fbf5` | 主卡标题、胶囊文字、关键数值 |
| `--hero-ink-soft` | `rgba(240,255,248,.84)` | `rgba(230,247,238,.8)` | 主卡次要文字（**仅大字**；小字见 §3.4） |
| `--hero-pill-bg` | `rgba(255,255,255,.14)` | `rgba(255,255,255,.08)` | 主卡内胶囊底（浅色需修复，见 §3.7 F2） |
| `--hero-pill-border` | `rgba(255,255,255,.24)` | `rgba(255,255,255,.16)` | 主卡内胶囊边 |
| `--hero-dot` | `#f3d486` | `#eac975` | 主卡状态圆点/暖金强调（图形，3:1） |
| `--hero-shadow` | `0 18px 36px -18px rgba(18,94,68,.55)` | `0 18px 38px -18px rgba(0,0,0,.55)` | 主卡底部投影 |
| `--shadow-window` | `0 18px 48px rgba(24,65,48,.16)` | `0 18px 50px rgba(0,0,0,.46)` | 应用窗口投影（无边框窗口由宿主绘制） |
| `--shadow-card` | `0 1px 2px rgba(24,65,48,.03), 0 10px 24px -18px rgba(24,65,48,.22)` | `0 1px 2px rgba(0,0,0,.2), 0 12px 24px -18px rgba(0,0,0,.55)` | 卡片静止（几乎不可见，只托底） |
| `--shadow-card-hover` | `0 4px 12px rgba(24,65,48,.06), 0 18px 32px -20px rgba(24,65,48,.28)` | `0 4px 12px rgba(0,0,0,.25), 0 18px 32px -18px rgba(0,0,0,.6)` | 卡片 hover 升一级 |
| `--shadow-float` | `0 18px 40px -14px rgba(22,72,52,.2), 0 2px 6px rgba(22,72,52,.05)` | `0 18px 40px -14px rgba(0,0,0,.52), 0 2px 6px rgba(0,0,0,.28)` | 浮岛侧栏、路径/窗口选择器、悬浮面板 |
| `--shadow-pop` | `0 22px 52px -14px rgba(18,56,41,.28), 0 4px 14px rgba(18,56,41,.1)` | `0 22px 55px -14px rgba(0,0,0,.65), 0 4px 14px rgba(0,0,0,.35)` | Toast、Confirm、右键菜单、下拉 |
| `--focus-ring` | `0 0 0 3px rgba(40,155,108,.22)` | `0 0 0 3px rgba(116,214,170,.2)` | 柔和聚焦光晕（**不能作为唯一焦点指示**，见 §3.7 F4） |
| `--scrollbar` | `#b7d8c6` | `#3a5c4c` | 滚动条滑块基色（hover 变 `--accent`） |
| `--btn-shadow` | `0 8px 18px -10px rgba(24,101,74,.6)` | `0 8px 18px -10px rgba(0,0,0,.55)` | 实心主按钮投影 |

#### 2.3.4 壁纸模式派生值（`html[data-bg="on"]`）与动效令牌

| 令牌 | 浅色 + 壁纸 | 深色 + 壁纸 | 说明 |
| --- | --- | --- | --- |
| `--bg-surface` | `rgba(238,248,242,.78)` | `rgba(20,34,28,.78)` | 标题栏/侧栏半透明底；`App.css` 给侧栏加 `blur(20px) saturate(1.08)` |
| `--bg-card-floating` | `rgba(250,253,251,.84)` | `rgba(28,47,39,.84)` | 卡片霜面底；带 `.lm-glass` 的卡片加 `blur(18px) saturate(1.08)` |
| `--bg-sidebar` | `rgba(238,248,242,.78)` | `rgba(20,34,28,.78)` | 同 `--bg-surface` |
| `--bg-card` | 等于上面的 `--bg-card-floating` | 同左 | 由 `App.css` 的 `html[data-bg="on"] { --bg-card: var(--bg-card-floating); }` 统一替换 |

> 壁纸开启后卡片底为 84% 半透明，实际对比度取决于用户壁纸；审计值以不透明卡片底为准。应用应保留遮罩/模糊与透明度控制，文案侧不把「开壁纸后的对比度」宣传为 AA 保证。

动效令牌（`:root`，双皮肤共用，leafy 不覆盖）：

| 令牌 | 值 | 含义 |
| --- | --- | --- |
| `--ease-out` | `cubic-bezier(0.22, 1, 0.36, 1)` | 默认进入/位移/折叠曲线：快起慢收 |
| `--ease-spring` | `cubic-bezier(0.34, 1.56, 0.64, 1)` | 弹性曲线：分段滑块、开关圆钮、导航胶囊、按压缩放回弹、徽章弹出 |
| `--ease-soft` | `cubic-bezier(0.4, 0, 0.2, 1)` | 柔和曲线：颜色/主题过渡、退场淡出、柔光扩散 |
| `--dur-fast` | `140ms` | 按压、即时颜色/图标反馈 |
| `--dur-base` | `210ms` | 常规进入/悬停级联、通用过渡基线 |
| `--dur-slow` | `360ms` | 位移较大的弹性运动、折叠区基线 |

---

## 3. WCAG 对比度审计

### 3.1 方法与口径

- **标准与阈值**：WCAG 2.1 AA。文本对比度（1.4.3）：小字（< 18pt≈24px 常规，或 < 14pt≈18.66px 粗体）≥ **4.5:1**；大字（≥ 18pt 常规或 ≥ 14pt 粗体）≥ **3.0:1**。非文本对比度（1.4.11）：图形对象、控件边界与状态、焦点指示 ≥ **3.0:1**。本规范从严：除显式标注「图形」的项目外，所有 UI 文字（含 24–26px 主卡标题）都按 4.5:1 自检。
- **公式**：sRGB 8-bit 通道归一化到 0–1，线性化 `c ≤ 0.04045 ? c/12.92 : ((c+0.055)/1.055)^2.4`，相对亮度 `L = 0.2126R + 0.7152G + 0.0722B`，对比度 `CR = (L_hi + 0.05) / (L_lo + 0.05)`。顺序无关。
- **半透明处理**：带 alpha 的前景/背景先在 sRGB 空间与下方已知不透明底色做 `over` 合成（`fg·α + bg·(1−α)`），再用合成色计算亮度。本文涉及的半透明：`--hero-ink-soft`（浅 α .84 / 深 α .80）、`--hero-pill-bg`（白 α .14 / .08）、`--accent-soft` 等深色 soft 底（α .12–.14，按叠在 `--bg-card` 或 `--bg-elevated` 上计）、导航 `nav-pill` 渐变（取两个端点分别叠在 `--bg-card` 上，报告最不利端）。
- **渐变**：主卡渐变取 `--hero-from`（`#1f7d58`，亮度更高）为最不利底，同时报告 `--hero-to` 端。文字实际位置若跨过渐变中段，以最亮端结果为准。
- **审计范围**：`tokens.css` 的令牌值；共享组件（`Segmented.css`、`Switch.css`、`Feedback.css`、`EmptyState.css`）与外壳（`App.css`、`global.css`）中直接消费令牌的可见状态。

复核脚本（Python 3.11 标准库，无第三方依赖）：

```python
def _lin(c: float) -> float:
    c /= 255.0
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4

def luminance(rgb):
    r, g, b = rgb
    return 0.2126 * _lin(r) + 0.7152 * _lin(g) + 0.0722 * _lin(b)

def contrast(a, b) -> float:
    la, lb = luminance(a), luminance(b)
    hi, lo = max(la, lb), min(la, lb)
    return (hi + 0.05) / (lo + 0.05)

def hex_rgb(h: str):
    h = h.lstrip("#")
    return tuple(int(h[i:i + 2], 16) for i in (0, 2, 4))

def over(fg_rgb, alpha: float, bg_rgb):
    return tuple(f * alpha + b * (1 - alpha) for f, b in zip(fg_rgb, bg_rgb))

# 例：contrast(hex_rgb("176a4c"), hex_rgb("eef8f2")) == 6.04
# 例：hero_soft = over((240, 255, 248), 0.84, hex_rgb("1f7d58"))
#     contrast(hero_soft, hex_rgb("1f7d58")) == 3.99
```

### 3.2 基础文字（leafy-mist）

要求：4.5:1（全部为小字/正文）。✓ = 通过，✗ = 不通过。

| 前景 | 背景 | 浅色实测 | 浅色结论 | 深色实测 | 深色结论 | 要求 |
| --- | --- | ---: | --- | ---: | --- | ---: |
| `text-primary` | `bg-app` | 13.68 | ✓ | 14.27 | ✓ | 4.5 |
| `text-primary` | `bg-card` | 14.51 | ✓ | 12.25 | ✓ | 4.5 |
| `text-primary` | `bg-surface-variant` | 12.60 | ✓ | 10.43 | ✓ | 4.5 |
| `text-secondary` | `bg-app` | 5.15 | ✓ | 7.41 | ✓ | 4.5 |
| `text-secondary` | `bg-card` | 5.46 | ✓ | 6.36 | ✓ | 4.5 |
| `text-secondary` | `bg-surface-variant` | 4.74 | ✓（余量 0.24） | 5.42 | ✓ | 4.5 |
| `text-tertiary` | `bg-app` | 5.03 | ✓ | 6.45 | ✓ | 4.5 |
| `text-tertiary` | `bg-card` | 5.34 | ✓ | 5.54 | ✓ | 4.5 |
| `text-tertiary` | `bg-surface-variant` | 4.64 | ✓（余量 0.14） | 4.71 | ✓（余量 0.21） | 4.5 |

补充（同为 4.5 小字口径，全部 ✓）：`text-secondary` / `text-tertiary` 对 `bg-elevated`（弹层/Toast）浅 5.59 / 5.47，深 5.51 / 4.79；对 `bg-input` 浅 5.23 / 5.11，深 6.86 / 5.97；`text-primary` 对 `bg-input` 浅 13.90，深 13.22。

**使用结论**：浅色 `bg-surface-variant` 上的 `text-tertiary`（4.64）与 `text-secondary`（4.74）、深色 `bg-surface-variant` 上的 `text-tertiary`（4.71）是本组最薄的三处余量，仅用于短说明/元信息，不要承载长段落或叠加额外透明层；禁用态可用 `opacity: .55`（WCAG 对禁用控件豁免），但禁用态文字不得成为唯一的功能说明。

### 3.3 语义文字色与实心按钮

**语义文字**：7 个语义文字令牌 × 3 种表面 × 2 套明暗 = 42 组，全部按 4.5:1。单元格为「浅色实测 ✓ / 深色实测 ✓」。

| 前景令牌（浅 / 深） | 对 `bg-app` | 对 `bg-card` | 对 `bg-surface-variant` | 要求 |
| --- | --- | --- | --- | ---: |
| `accent-ink`（`#176a4c` / `#8adfba`） | 6.04 ✓ / 10.46 ✓ | 6.40 ✓ / 8.98 ✓ | 5.56 ✓ / 7.65 ✓ | 4.5 |
| `accent-gold-ink`（`#7e5a16` / `#f0d58f`） | 5.76 ✓ / 11.46 ✓ | 6.10 ✓ / 9.84 ✓ | 5.30 ✓ / 8.38 ✓ | 4.5 |
| `danger-ink`（`#a84343` / `#f6b0b0`） | 5.45 ✓ / 9.22 ✓ | 5.78 ✓ / 7.91 ✓ | 5.02 ✓ / 6.74 ✓ | 4.5 |
| `warning-ink`（`#7e5a16` / `#f0d58f`） | 5.76 ✓ / 11.46 ✓ | 6.10 ✓ / 9.84 ✓ | 5.30 ✓ / 8.38 ✓ | 4.5 |
| `info-ink`（`#2e617f` / `#a5d3ec`） | 6.18 ✓ / 10.29 ✓ | 6.55 ✓ / 8.84 ✓ | 5.69 ✓ / 7.52 ✓ | 4.5 |
| `success-ink`（`#176a4c` / `#8adfba`） | 6.04 ✓ / 10.46 ✓ | 6.40 ✓ / 8.98 ✓ | 5.56 ✓ / 7.65 ✓ | 4.5 |
| `mist-blue-ink`（`#2f6687` / `#a5d3ec`） | 5.74 ✓ / 10.29 ✓ | 6.08 ✓ / 8.84 ✓ | 5.29 ✓ / 7.52 ✓ | 4.5 |

最低值：浅色 `danger-ink` 对 `bg-surface-variant` **5.02**；深色 `danger-ink` 对 `bg-surface-variant` **6.74**。全部通过。

**实心填充、徽章与软底**（要求 4.5:1，除非注明图形）：

| 组合 | 浅色实测 | 深色实测 | 结论 |
| --- | ---: | ---: | --- |
| `accent-fg` on `accent-solid`（实心主按钮/绿色分段选中） | 5.59 ✓ | 9.34 ✓ | 通过 |
| `accent-fg` on `accent-solid-hover`（主按钮 hover） | 6.57 ✓ | 10.90 ✓ | 通过 |
| `accent-fg` on 原始 `--accent`（**禁用组合**，仅列作反例） | **3.50 ✗** | 9.34 ✓ | 浅色不得用 `--accent` 做实心文字底；实心一律 `--accent-solid` |
| 导航角标：`#3b2a0b` / `#2b1f08` on `--accent-gold` | 5.95 ✓ | 10.07 ✓ | 通过（`App.css` 导航角标既有用法） |
| `accent-ink` on `accent-soft`（选中胶囊/图标块） | 5.60 ✓ | 6.55 ✓（叠 `bg-card`）/ 7.68 ✓（叠 `bg-app`） | 通过 |
| `accent-ink` on `accent-softer` / `bg-elevated`（Segmented 选中） | 5.95 ✓ / 6.56 ✓ | — / 7.78 ✓ | 通过（深色 Segmented 滑块底为 `bg-surface-variant`，见下） |
| `accent-gold-ink` on `accent-gold-soft`（暖金徽章/Toast 警告） | 5.56 ✓ | 6.21 ✓（叠 `bg-elevated`） | 通过 |
| `danger-ink` on `danger-soft`（错误条/Toast 错误） | 5.03 ✓ | 5.56 ✓（叠 `bg-elevated`） | 通过 |
| `info-ink` on `info-soft` | 5.84 ✓ | 5.96 ✓（叠 `bg-elevated`） | 通过 |
| `success-ink` on `accent-soft`（成功 Toast 图标） | 5.60 ✓ | 5.72 ✓（叠 `bg-elevated`） | 通过 |
| `warning-ink` on `warning-soft` | 5.56 ✓ | 6.50 ✓（叠 `bg-elevated`） | 通过 |
| Segmented 未选中：`text-secondary` on `bg-surface-variant` 轨道 | 4.74 ✓ | 5.42 ✓ | 通过（余量偏薄，见 §3.2 注） |
| Segmented 选中：`accent-ink` on `bg-elevated`（浅）/ `bg-surface-variant`（深） | 6.56 ✓ | 7.65 ✓ | 通过 |
| 浅色危险实心按钮：`#fff` on `--danger #d96868`（`Feedback.css`） | **3.43 ✗** | — | **不通过**，见 §3.7 F3 |
| 深色危险实心按钮：`#2e1111` on `--danger #f29999`（`Feedback.css`） | — | 8.13 ✓ | 通过 |

> **硬规则**：`--accent`、`--accent-gold`、`--danger`、`--warning`、`--info` 只做填充/描边/图形；凡文字一律改用对应的 `*-ink` 或 `--accent-fg`（且 `--accent-fg` 只能叠在 `--accent-solid` 上，浅色不能叠在 `--accent` 上）。实心柔珊瑚按钮在浅色下不得放白字。

### 3.4 Hero 主状态卡

要求：`hero-ink` / `hero-ink-soft` 小字 4.5:1（大标题 ≥ 24px 常规可按 3.0，但实测按 4.5 自检）；`hero-dot` 为图形/状态点 3.0:1。最不利底色为 `--hero-from`。

| 前景 | 背景 | 浅色：`hero-from`（最亮端） | 浅色：`hero-to`（暗端） | 深色：`hero-from`（最亮端） | 深色：`hero-to`（暗端） | 要求 |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| `hero-ink`（`#f7fffb` / `#f0fbf5`） | 主卡渐变底 | 5.00 ✓ | 8.04 ✓ | 7.37 ✓ | 11.56 ✓ | 4.5 |
| `hero-ink-soft`（合成色：浅 `#cfeade` / 深 `#c0d8cd`） | 主卡渐变底 | **3.99 ✗** | 6.14 ✓ | 5.18 ✓ | 7.68 ✓ | 4.5 |
| `hero-ink` | 主卡胶囊底（`hero-pill-bg` 叠渐变） | **3.84 ✗**（胶囊底合成 `#3e8f6f`） | 5.63 ✓（`#33715d`） | 5.99 ✓（`#3b6857`） | 9.07 ✓（`#2d4b41`） | 4.5 |
| `hero-dot`（`#f3d486` / `#eac975`） | 主卡渐变底 | 3.53 ✓ | 5.67 ✓ | 4.88 ✓ | 7.64 ✓ | 3.0（图形） |

**解读**：

- 浅色主卡只有最亮端 `--hero-from #1f7d58` 出现两处小字不达标：`hero-ink-soft`（3.99）与「白 14% 胶囊上的 `hero-ink`」（3.84）；到渐变中段/暗端（`--hero-to` 一侧）分别升至 6.14 / 5.63，均通过。因为主卡常用布局是「左文右图、左上亮」，文字与胶囊恰好落在最亮端，必须按最亮端的结果治理。
- 深色主卡的 `hero-from #2a5b48` 已足够深：`hero-ink-soft` 5.18、胶囊 5.99、`hero-dot` 4.88，全部通过。
- `hero-dot` 作为图形在浅色最亮端 3.53、深色 4.88，达到 3.0:1；不要把它降透明度。

### 3.5 导航选中态与近似色

导航选中态为 `accent-ink` 落在 `nav-pill` 渐变胶囊上（`App.css`：浅色 `linear-gradient(135deg, rgba(221,242,231,.96), rgba(206,236,221,.88))`，深色 `linear-gradient(135deg, rgba(116,214,170,.18), rgba(116,214,170,.08))`，底为 `--bg-card`）。把两端分别叠在卡片底上计算：

| 组合 | 背景合成色 | 实测 | 要求 | 结论 |
| --- | --- | ---: | ---: | --- |
| 浅色 `accent-ink #176a4c` on 渐变最佳端（浅端） | `#def2e8` | 5.63 ✓ | 4.5 | 通过 |
| 浅色 `accent-ink #176a4c` on 渐变最不利端（深端） | `#d3eee1` | 5.34 ✓ | 4.5 | 通过 |
| 深色 `accent-ink #8adfba` on 渐变最佳端（18% 端） | `#2c4d3f` | 5.96 ✓ | 4.5 | 通过 |
| 深色 `accent-ink #8adfba` on 渐变最不利端（8% 端） | `#233c31` | 7.54 ✓ | 4.5 | 通过 |
| 浅色 `accent-ink` on `accent-soft #ddf2e7`（选中胶囊近似色） | `#ddf2e7` | 5.60 ✓ | 4.5 | 通过 |
| 深色 `accent-ink` on `accent-soft` 叠 `bg-app #14221c`（最不利） | `#213b30` | 7.68 ✓ | 4.5 | 通过 |
| 导航未选中 `text-secondary` on `bg-card` | `#fafdfb` / `#1c2f27` | 5.46 ✓ / 6.36 ✓ | 4.5 | 通过 |

### 3.6 classic 主题

classic 必须保持原样。以下为实测结果，列出全部「正文/次要字」与「继承的说明文字」：

| 组合 | classic 浅实测 | classic 深实测 | 要求 | 结论 |
| --- | ---: | ---: | ---: | --- |
| `text-primary` on `bg-app` | 15.68 ✓ | 14.72 ✓ | 4.5 | 通过 |
| `text-primary` on `bg-card` | 17.40 ✓ | 12.30 ✓ | 4.5 | 通过 |
| `text-secondary` on `bg-app` | 5.85 ✓ | 6.90 ✓ | 4.5 | 通过 |
| `text-secondary` on `bg-card` | 6.49 ✓ | 5.77 ✓ | 4.5 | 通过 |
| `text-primary` on `bg-sidebar`（补充） | 14.60 ✓ | 13.52 ✓ | 4.5 | 通过 |
| `text-secondary` on `bg-sidebar`（补充） | 5.44 ✓ | 6.34 ✓ | 4.5 | 通过 |
| 经典实心按钮 `accent-fg` on `accent` | 9.84 ✓ | 6.37 ✓ | 4.5 | 通过 |
| 经典实心按钮 hover `accent-fg` on `accent-hover` | 6.52 ✓ | 7.76 ✓ | 4.5 | 通过 |
| 经典 `danger` 文字 `#c42b1c` / `#ff6b5e` on `bg-app` | 5.10 ✓ | 5.90 ✓ | 4.5 | 通过 |
| 经典 `danger` 文字 on `bg-card` | 5.66 ✓ | 4.93 ✓ | 4.5 | 通过 |
| 继承：`text-tertiary` on `bg-app` | 3.13 ✗ | 3.82 ✗ | 4.5 | **不通过（继承项，见 F5）** |
| 继承：`text-tertiary` on `bg-card` | 3.47 ✗ | 3.19 ✗ | 4.5 | **不通过（继承项，见 F5）** |
| 继承：`text-tertiary` on `bg-sidebar` | 2.91 ✗ | 3.51 ✗ | 4.5 | **不通过（继承项，见 F5）** |

**结论**：classic 的正文（primary）与次要文字（secondary）全部 ≥ 5.44:1，实心按钮、危险/成功/警告语义色在 `bg-app / bg-card` 上均达标；`text-tertiary` 作为小字在浅/深两套下均不足 4.5（最低 2.91），属于历史遗留，按「classic 保持原样」的约束本次不动。**新页面/新组件不要依赖 classic 的 tertiary 承载关键信息**；若未来单独解冻 classic，建议浅色 tertiary 压深到约 `#666661`（对 app/sidebar/card 5.20 / 4.84 / 5.77），深色提亮到约 `#9a9a95`（5.83 / 5.35 / 4.87），届时需另行回归。

### 3.7 延伸审计：图形、控件边界与焦点（非文本 3.0:1）

任务指定的令牌对已全部覆盖于 §3.2–§3.6。以下为共享组件 CSS 与外壳中实际消费令牌的图形/控件项，按 1.4.11 的 3.0:1 审计，供组件所有者决策：

| 项目 | 浅色实测 | 深色实测 | 要求 | 结论与说明 |
| --- | ---: | ---: | ---: | --- |
| 装饰主色 `--accent` 作为图标/边线，对 `bg-card` | 3.42 ✓ | 8.04 ✓ | 3.0 | 通过（也解释了为何浅色 `--accent` 只可做图形；作小字仅 3.42 < 4.5） |
| 装饰主色 `--accent` 对 `bg-app` | 3.23 ✓ | 9.36 ✓ | 3.0 | 通过 |
| 全局 `:focus-visible` 实线 `outline: 2px solid var(--accent)`（`global.css`），对 `bg-card` / `bg-app` | 3.42 / 3.23 ✓ | 8.04 / 9.36 ✓ | 3.0 | 通过 |
| `--focus-ring` 光晕（`0 0 0 3px rgba(40,155,108,.22)` / `rgba(116,214,170,.2)`）合成后对 `bg-card` | 1.28 ✗ | 1.58 ✗ | 3.0 | **不通过**：`outline: none` 只留光晕的组件（Segmented 项、Switch、对话框按钮等）焦点不可辨，见 F4 |
| `--border` 对 `bg-card` | 1.29 | 1.55 | 3.0 | 仅作装饰分隔；不能作为控件唯一识别边界 |
| `--border-strong` 对 `bg-card` | 1.56 ✗ | 2.17 ✗ | 3.0 | **不通过**：行内按钮/输入静态边框对比不足，见 F7 |
| `bg-input` 对 `bg-card` | 1.04 | 1.08 | 3.0 | 输入区与卡片几乎同色，须依赖 label + 焦点实线 + 内阴影/描边，见 F7 |
| `bg-surface-variant` 对 `bg-card`（分段轨道/开关轨道） | 1.15 | 1.17 | — | 轨道边界本身低对比，但由内部滑块/圆钮承担识别（见下） |
| Switch 关闭态：圆钮对轨道（浅 `#fff` / `#e1f0e7`；深 `#b9d3c5` / `#243b31`） | 1.18 ✗ | 7.56 ✓ | 3.0 | **浅色不通过**，见 F6；深色通过 |
| Switch 开/关轨道互相对比（浅 `#1b7652` vs `#e1f0e7`；深 `#74d6aa` vs `#243b31`） | 4.74 ✓ | 6.84 ✓ | 3.0 | 通过：开/关状态可由轨道色区分 |
| Switch 开态：轨道对卡片 | 5.45 ✓ | 8.04 ✓ | 3.0 | 通过 |
| Switch 开态：暖金圆钮对轨道（`#d4a244` on `#1b7652`；`#eac975` on `#74d6aa`） | 2.41 ✗ | 1.10 ✗ | 3.0 | **不通过**：圆钮轮廓与轨道混合，靠投影与位移辅助；建议加 1px 深色内描边或改用高对比圆钮，见 F6 |
| 危险实心按钮（`Feedback.css`）：白字 on `--danger`（浅）/ `#2e1111` on `--danger`（深） | 3.43 ✗ | 8.13 ✓ | 4.5 | 见 F3 |

### 3.8 不达标项清单与修复建议（不改 `tokens.css`）

下表为需要 lead / 对应文件所有者决策的完整清单，按影响排序。所有建议值为实算结果，供采纳时参考。

| 编号 | 位置 / 组合 | 实测 | 要求 | 影响 | 修复建议（任选其一，不需改 `tokens.css` 的项优先） |
| --- | --- | ---: | ---: | --- | --- |
| **F1** | leafy 浅色：`--hero-ink-soft`（α .84）在 `--hero-from #1f7d58` 上 | **3.99** | 4.5（小字） | 主卡副标题/说明若用小字且落在亮端则略不足；大字（≥18px 常规或 ≥14px 粗体）可按 3.0 通过 | ① 使用约束：浅色主卡内 ≤14px 的次要文字改用 `--hero-ink`（5.00 ✓）；`--hero-ink-soft` 只排 ≥18px 大字。② 若保留小字用法：浅色 `--hero-ink-soft` 的 α 提到 **≥0.94**（0.94 → 4.56 ✓，建议 0.96 → 4.68 留余量）；深色 α .80 已 5.18 ✓ 不动。③ 或把浅色 `--hero-from` 压深到 `#1a7050`（对 soft .84 → 4.66 ✓，对 `hero-ink` → 5.94 ✓），与参考图观感做取舍，优先 ①+②。 |
| **F2** | leafy 浅色：`--hero-ink` 在 `--hero-pill-bg`（白 α .14）叠 `--hero-from` 的胶囊上，合成底 `#3e8f6f` | **3.84** | 4.5（胶囊文字 11.5–12px） | 主卡左上状态胶囊/信息胶囊小字不足；暗端 5.63 ✓，深色 5.99 ✓ | ① 浅色 `--hero-pill-bg` 改为深翡翠半透明（取 `--hero-to` 同色）：`rgba(18, 90, 67, .35)` → 胶囊底 `#1a7151`，对比 **5.88 ✓**（α .25 也有 5.61 ✓）；② 或 `--hero-from` 压深到 `#176b4c`（白 14% 胶囊 → 4.67 ✓；`#186e4e` 仅 4.51 贴线）；③ 仅把胶囊移到暗端不可靠（窄窗换行/布局变化会回到亮端），不建议作为唯一方案；④ 把文字改纯白 `#fff` 仅 3.90，不能解决。 |
| **F3** | `Feedback.css` `.ui-dialog-btn.is-primary.is-danger` 浅色：`#fff` on `--danger #d96868`（12.5px） | **3.43** | 4.5 | 浅色确认框的危险主按钮文字不足；深色 8.13 ✓ | ① 浅色文字改为深墨色（如 `#2a0f0f` → **5.22 ✓**），与深色分支 `#2e1111` 的做法对称；或② 浅色危险实心底改用压深珊瑚 `#b34a4a`（白字 **5.26 ✓**；`#a84343` → 5.92 ✓）。同时排查页面里所有 `background: var(--danger); color: #fff` 的浅色用法，统一改为上述之一；`--danger-ink`（#a84343）+ 白字同样 5.92 ✓，可作实心危险按钮底。 |
| **F4** | 焦点光晕：`--focus-ring` 作为唯一焦点指示（`outline: none` 于 `.ui-dialog-btn`、`.ui-seg-item`、`.ui-switch` 等） | 光晕合成对卡片 1.28（浅）/ 1.58（深） | 3.0（焦点指示） | 键盘用户难以判断焦点位置 | 这些组件补一条 2px 实色 `var(--accent)` 外描边（3.42 / 3.23 浅，8.04 / 9.36 深，均 ≥3.0），可保留 `--focus-ring` 作外层光晕叠加；全局 `:focus-visible` 已是实线，勿在共享组件里用 `outline: none` 抹掉后只留光晕。 |
| **F5** | classic 继承：`text-tertiary` 作为小字（顺序：app / card / sidebar） | 浅 3.13 / 3.47 / 2.91；深 3.82 / 3.19 / 3.51 | 4.5 | classic 页面的说明类小字；按「classic 保持原样」本次冻结 | 本次不改；新 leafy 工作不受影响（leafy tertiary 全部 ≥4.64）。若未来解冻 classic：浅色压深到约 `#666661`（同序 5.20 / 5.77 / 4.84），深色提亮到约 `#9a9a95`（同序 5.83 / 4.87 / 5.35），改后需回归 classic 全页截图。在新代码里不要把 tertiary 用作关键信息的唯一载体。 |
| **F6** | 共享 `Switch.css`：浅色关闭态圆钮对轨道（`#fff` on `#e1f0e7`）；开态暖金圆钮对轨道（浅 `#d4a244` on `#1b7652`，深 `#eac975` on `#74d6aa`） | 关：1.18（浅）/ 7.56（深）；开：2.41（浅）/ 1.10（深） | 3.0（控件与状态边界） | 浅色关闭态几乎只剩投影；开态圆钮与亮轨道相融（轨道与卡片对比 5.45 / 8.04 ✓，开关状态仍可辨） | 最小改动：浅色关闭态圆钮改用 `--text-secondary #526e60`（对 `#e1f0e7` 4.74 ✓），或轨道加深到对卡片 ≥3.0；开态圆钮加 1px 深色内描边/加深投影（或浅色保留暖金但轨道改回 `--accent-solid` 深底，圆钮已有 2.41，补高光边即可）；深色开态圆钮建议改用 `--accent-fg #10231b`（对 `#74d6aa` 9.34 ✓）或加 `--hero-to` 描边。需共享组件所有者决策，不在本次范围。 |
| **F7** | 控件边界：`--border` / `--border-strong` 对卡片、`bg-input` 对卡片、`bg-surface-variant` 对卡片 | border 1.29/1.55；border-strong 1.56/2.17；bg-input 1.04/1.08；surface-variant 1.15/1.17 | 3.0（控件识别边界） | 仅靠细边/浅底无法识别输入框和次要按钮边界 | 不要求改令牌（属于该设计语言的低对比特征）；补偿：所有输入/按钮必须有可见文字 label 或图标 + `title/aria-label`，聚焦时显示 2px 实线 `var(--accent)`，不要用 `border: none` 再叠加低对比底。若做 WCAG 严格认证再单独提升静态边界对比。 |

> 上述 F1、F2 为 **leafy 浅色令牌级**不达标，F3 为 **共享组件浅色**不达标，F4/F6/F7 为**控件图形级**建议项，F5 为 **classic 继承项**。除 F1–F3 外不影响主路径文本 AA 结论。修复 F1–F3 后，leafy 两套主题 + classic 正文/次要文字的文本对比度审计将全部通过。

---

## 4. 字阶、间距、圆角、阴影与布局规范

### 4.1 字阶

字体沿用 `global.css`：正文 `"Segoe UI Variable Text", "Segoe UI", "Microsoft YaHei UI", system-ui, sans-serif`；等宽 `"Cascadia Mono", Consolas, monospace`；不引外链字体，桌面基准 `body { font-size: 13px }`。

| 层级 | 字号 / 行高 | 字重 / 字距 | 颜色 | 用途 |
| --- | --- | --- | --- | --- |
| 页面标题 H1 | 24px / 1.28 | 700 / -0.025em | `text-primary` | `.page-title`（leafy 下） |
| 主卡大标题 | 24–26px / 1.3 | 700 / -0.02em | `hero-ink` | 首页主状态卡主句 |
| 卡片主值 | 22–24px / 1.25 | 700 / -0.01em，`tabular-nums` | `text-primary` | Bento 快捷卡主值、计数 |
| 卡片标题 | 14px / 1.4 | 650–700 / 0 | `text-primary` | 区块卡片标题、弹窗标题 15px/650 |
| 小节标题 | 13–13.5px / 1.45 | 600–650 / 0 | `text-primary` | 卡片内小节、空状态标题 13.5/600 |
| 正文 | 13px / 1.6 | 400–500 / 0 | `text-primary` | 主要内容、表单值 |
| 次要正文/副标题 | 12.5px / 1.6 | 400–500 / 0 | `text-secondary` | `.page-subtitle`、主卡副标题（浅色亮端改用 `hero-ink`，见 F1） |
| 说明/元信息 | 11.5–12px / 1.55–1.65 | 400–500 / 0 | `text-tertiary`（长说明优先 `text-secondary`） | 卡片说明、时间戳、空状态 hint（12/1.65，max-width 340px） |
| 标签/胶囊/控件 | 11.5–12.5px / 1.2 | 500–600 / 0 | 按语义（`text-secondary`、`accent-ink` 或 `accent-fg`） | Segmented（12/500，sm 11.5）、按钮 12.5–13/600、标签胶囊 11.5/600 |
| 微标签 | 10.5–11px / 1.2 | 650–750 / 0.02–0.04em | 高对比令牌（如 `text-primary/secondary`、角标深墨） | 仅限短标签/眉题/角标，如导航角标 10.5/750、品牌 kicker 11.5/500/0.04em；不得承载长文或关键唯一信息 |
| 等宽 | 12px / 1.6 | 400 / 0 | `text-primary` 或 `text-secondary` | 日志消息、路径、ID、代码/输出（`--font-mono` 对应 stack） |

- 字重只用 400 / 500 / 600 / 650 / 700 / 750 这几档；Windows 下 650 会映射到可用字重，不存在时回退 600/700，不要用 `font-weight: 800+` 伪造。
- 中文段落行高 ≥ 1.6，英文/数字混排 ≥ 1.55；单行说明宽度建议 ≤ 44 个汉字（约 580–600px），空状态 hint ≤ 340px，确认框宽 ≤ 400px。
- 数字状态（插件数、日志条数、时间、大小、版本号）统一 `font-variant-numeric: tabular-nums`，避免轮询刷新时跳动。
- 所有 ≥ 4.5:1 的结论均按 `<18px` 小字口径成立；不要以「标题够大」为由给浅色小字使用不达标色。

### 4.2 间距尺度

基础步进 `2 / 4 / 6 / 8 / 10 / 12 / 14 / 16 / 18 / 20 / 24 / 28 / 32`（px）。常用语义：

| 场景 | 间距 |
| --- | --- |
| 图标与文字 | 6–8px（按钮内 6，导航 10，胶囊 5–6） |
| 行内元素/按钮组 | 6–8px（确认框操作区 8） |
| 面板/卡片之间 | 10–14px（日志工具面板与列表 10–12；Bento 网格 12–14；设置卡片堆叠 14–16） |
| 卡片内边距 | 标准 16–20px；主卡 22–24px；紧凑列表行 8–12px；编辑器 16–18px |
| 区块标题与内容 | 10–14px（`.card-head` 下边距 12–14；页标题与副标题 5–6；页头整体下边距 16） |
| 内容区外围 | 顶部标题栏 58px；左侧 12px、右侧 16px、底部 16px；侧栏与内容间距 18px；内容右下留 6px/20px |
| Toast/弹层内边距 | Toast 9px 10px 9px 11px；确认框 20px；浮层面板 16–18px |

### 4.3 圆角与阴影层级

**圆角**：

| 元素 | classic | leafy-mist | 备注 |
| --- | --- | --- | --- |
| 窗口外壳 | 12px | 20px | 透明无边框窗口，`body` 透明才能露出圆角 |
| 卡片 / 列表容器 / 主卡 / 浮层 | 8px / 6px / 10px（pop） | 20px（`--radius-card`、`--radius-pop`） | 大容器一律 20 |
| 按钮 / 输入 / 分段控件 / 编辑器块 | 6px | 12px（`--radius-control`） | 含空状态主按钮 12、对话框按钮 12 |
| 胶囊 / 标签 / Switch / 分段外轨 | 999px | 999px | 可切换项或状态标签 |
| 浮岛侧栏 | —（经典为直角侧栏） | 24px | 独立圆角浮岛，内边距 12/10/11 |
| 导航项 / 导航选中胶囊 | 6px / — | 14px | 选中胶囊跟随 `--ease-spring` 位移 |
| Toast / 图标块 / 弹窗图标 | 10px / — | Toast 14px，图标块 13–14px，弹窗图标 13px | 图标块 38–40px 见方 |
| 嵌套规则 | — | 内层圆角 ≤ 外层 − 内边距；不在 20px 卡片内放 24px 的块；列表行圆角 12–14px | 圆角只增层级感，不靠阴影堆叠 |

**阴影层级**（`leafy` 数值见 §2.3.3；classic 卡片无阴影）：

| 层级 | 令牌 | 使用对象 | 规则 |
| --- | --- | --- | --- |
| L0 平面 | 无 / `--border` | 页面底、表格行、日志行、输入框 | 只靠底色与 1px 描边分层 |
| L1 卡片静止 | `--shadow-card` | 普通卡片、列表容器（`.lm-glass`） | 极轻托底，不抢描边 |
| L2 卡片悬停 | `--shadow-card-hover` | 可交互卡片 hover（伴随 `translateY(-2px)` 与描边提亮） | 只升一级，不同时放大 |
| L3 悬浮 | `--shadow-float` | 浮岛侧栏、选择器面板、悬浮编辑条、`--hero-shadow` 属主卡专属 L3 | 同屏 ≤ 2 处 |
| L4 弹出 | `--shadow-pop` | Toast、Confirm、右键菜单、下拉 | 仅浮层；不用于静态卡片 |
| 按钮 | `--btn-shadow` | 实心主按钮 | 只给主按钮；次按钮不加投影 |

深色用纯黑 alpha，浅色用深绿调有色 alpha；禁止一行里同时叠 `shadow-card-hover` + `shadow-float`；列表行（日志、插件行）禁止常驻阴影过渡。

### 4.4 桌面布局与密度

**窗口与外壳**（目标窗口 `1080×720`，最小 `880×560`；以下为 leafy-mist）：

```text
┌───────────────────────────────────────────────────────────┐  ← 外壳 20px 圆角、1px --border
│ 标题栏 58px：🌿 WinToolbox · 晨露工坊（品牌 14.5/700）   ─ □ × │     （右侧窗口按钮 34×30，圆角 10）
├───────────┬───────────────────────────────────────────────┤
│ 浮岛侧栏   │ 内容区（.content，padding 0 6px 20px 0；       │
│ 196px     │         右侧滚动条槽稳定）                    │
│ 圆角 24   │  ┌─ page-head（margin 4px 0 16px）─────────┐  │
│ padding   │  │ H1 24px + 副标题 12.5px                 │  │
│ 12 10 11  │  └──────────────────────────────────────────┘  │
│ 导航项44px│  ┌─ 主卡（≈196–220 高，左文右图 300×170）───┐  │
│ 间距 6px  │  └──────────────────────────────────────────┘  │
│ 底部微风卡 │  4 列 Bento 卡（gap 12–14）→ 内容宽 <760 时 2×2 │
└───────────┴───────────────────────────────────────────────┘
```

- 宽度公式：`内容宽 = 窗口宽 − 12（左） − 196（侧栏） − 18（gap） − 16（右） − 6（内容右内边距）`。1080 → **832px**；880 → **632px**（`scrollbar-gutter: stable` 另预留约 9px 滚动条槽，设计按 632/832 不溢出）。
- 高度：`.content` 盒高 `= 窗口高 − 58（标题栏） − 16（底部内边距）`，720 → **646px**，560 → **486px**；其中底部内边距 20px 计入滚动区，故可视内容高约 626px / 466px。超出纵向滚动，`.content` 是唯一纵向滚动容器，页面内部避免再叠整页滚动条。
- 侧栏：宽 196px，浮岛 24px 圆角、`--shadow-float`、内边距 12px 10px 11px，导航项高 44px、圆角 14px、图标 20px + 标签 13px、项间距 6px；底部「微风卡」圆角 16px。侧栏不随内容滚动；`data-bg="on"` 时侧栏用 `--bg-surface` + `blur(20px)`。
- classic 外壳保持 44px 标题栏 / 216px 侧栏 / 内容 `padding: 24px 28px`（1080 → 808px，880 → 608px），不受上述 leafy 数值影响。
- 溢出防护：所有网格/弹性子项写 `min-width: 0`；网格列用 `minmax(0, 1fr)`；工具栏 `flex-wrap: wrap`；长路径/日志消息 `overflow-wrap: anywhere`（日志）或 `text-overflow: ellipsis` + `title`（单行）；任何窗口尺寸下不出现横向滚动条（`.content` 与页面根 `scrollWidth ≤ clientWidth`）。

**各页面密度规范（leafy）**：

| 页面/区域 | 布局 | 关键尺寸 |
| --- | --- | --- |
| 首页 · 主卡 | 左右两栏（左自适应，右插画 `max-width: 300px`；窄于 ~700px 时插画缩到 200–220 或下移） | 高 196–220px；内边距 22–24px；圆角 20px；标题 24–26px；状态胶囊高 28–30px、内边距 0 12px；信息胶囊高 26–28px、gap 6–8px |
| 首页 · Bento 快捷卡 | 4 列等宽 → 内容 < 760px 时 2×2 | 列间距 12–14px；卡片内边距 16–18px；最小高 118–132px；图标块 40×40 圆角 13px；主值 22–24px；卡片总高不超过首屏 1/2 |
| 首页 · 健康度卡 | 单卡折叠 | 内边距 18–20px；头部行高 ≥ 48px；展开项每行 padding 10–12px 0，gap 10–12px；分隔线 1px `--border` |
| 插件页 | 左列表 + 右详情两栏；左列 `clamp(220px, 32%, 292px)`，在 632px 宽时可收窄到约 210px；列间距 14–16px | 列表行高 56–60px、内边距 10–12px、圆角 12–14px、行距 6–8px；图标块 36×36 圆角 12px；详情内边距 18–20px；分段控件在详情顶部；动作清单行高 ≥ 44px |
| 计划页 | 顶部工具条 + 任务卡片列表；编辑态原地展开 | 工具条高 44–48px；任务卡内边距 14–16px、圆角 20px、卡间距 10–12px；左侧图标块 40×40；右侧操作/开关 gap 8–10px；窄窗（<700px）操作按钮换行到第二行；编辑器内边距 16–18px、字段间距 12–14px |
| 日志页 | 顶部工具面板 + 全高日志列表 | 工具面板内边距 12–14px、行间距 10、面板与列表间距 10–12px；列表高 `calc(100vh - 190px)`、`min-height: 320px`；行最小高 30px、内边距 6px 10px、消息等宽 12/1.55–1.6；表头高 28–30px；空/加载态用 `EmptyState compact`（插画 124px） |
| 设置页 | 纵排卡片流（最多 2 列并排的 skin 选择卡） | 卡片内边距 18–20px、圆角 20px、卡间距 14–16px；设置行最小高 44–48px；左右标签列在 < 700px 时上下堆叠；swatch 28–32px；滑块行高 36–40px；窄窗不溢出 |

**响应式断点（按内容区宽度而非视口）**：

| 内容区宽度 | 行为 |
| --- | --- |
| ≥ 832px（1080 窗口） | 4 列 Bento；插件/计划双栏完整展开 |
| 760–831px | Bento 4 列可保持，卡片内边距取下限；工具条不换行 |
| 632–759px（880 窗口） | Bento 2×2；插件左列收窄到 ~210px 或采用上下布局；设置行改纵向；多按钮工具条 `flex-wrap` |
| < 632px（超出最小窗口保证） | 不承诺；仍不得横向溢出（可裁剪/滚动） |

### 4.5 可点击区域与焦点

- 标准按钮高 32–36px（leafy 主按钮 34px、行内按钮 32px、空状态按钮 34px），内边距 0 14–16px；紧凑胶囊/筛选 chip 高 26–30px，内边距 0 10–12px；图标按钮最小 30×30px（侧栏/工具栏），独立关闭按钮 32×32px；导航项 44px 高；Switch 44×25px（含 `aria-label`）。
- 相邻可点击元素间距 ≥ 6px；桌面指针场景目标下不小于 28×28px，主操作不小于 32×32px（WCAG 2.5.8 最低 24×24px，本规范取更严）。
- 键盘焦点：`html[data-skin="leafy-mist"]` 全局 `:focus-visible` 为 2px 实线 `var(--accent)` + `outline-offset: 2px`；组件内若移除 outline，必须保留同等可见的实色焦点指示（见 F4）。焦点顺序与 DOM 顺序一致；图标按钮给 `aria-label` 与 `title`；Switch 的 `label` 必填；分段控件用规范 `ariaLabel`。

---

## 5. 动效系统规范

### 5.1 曲线与时长

| 令牌 | 值 | 适用 | 禁止 |
| --- | --- | --- | --- |
| `--ease-out` | `cubic-bezier(0.22, 1, 0.36, 1)` | 进入、位移、页面切换、折叠展开、卡片 hover 上浮、新项滑入 | 不退场（退场用 `--ease-soft`） |
| `--ease-spring` | `cubic-bezier(0.34, 1.56, 0.64, 1)` | 分段滑块/导航胶囊/开关圆钮、按压缩放回弹、徽章与勾选弹出 | 大范围布局位移（过冲会裁剪/溢出） |
| `--ease-soft` | `cubic-bezier(0.4, 0, 0.2, 1)` | 颜色/主题/描边/阴影过渡、退场、柔光扩散 | 快速弹性交互 |
| `linear` | — | 仅 `Spinner` 旋转（`lm-spin 720ms linear infinite`）、shimmer 扫光 | 其余任何过渡 |

时长（`--dur-fast 140ms` / `--dur-base 210ms` / `--dur-slow 360ms` 为基线；具体组件值如下）：

| 场景 | 时长 | 曲线 |
| --- | --- | --- |
| 按压/即时反馈（`:active`、图标颜色） | 120–140ms | `--ease-out` |
| hover 颜色/描边/图标微弹 | 150–180ms（图标弹 340ms） | `ease` / `--ease-spring` |
| 折叠区展开/收起 | 320ms（透明度 240ms） | `--ease-out` |
| 分段滑块 / 开关圆钮 / 导航胶囊 | 380ms / 360ms / 420ms（高度 260ms） | `--ease-spring` / `--ease-out` |
| 页面切换 | 260ms | `--ease-out` |
| 卡片入场 / 面板进入（fade-up、pop-in） | 220–260ms（pop-in 240ms） | `--ease-out` |
| 退场（Toast、确认框、菜单、覆盖层） | 140–180ms（Toast 180、Confirm 170） | `--ease-soft` |
| 主题柔光（`lm-ripple`） | 420ms | `--ease-soft` |
| 首屏交错（stagger） | 每项 40–45ms，总时长（延迟 + 动画）≤ 350ms，最多 6–8 项 | `--ease-out` |
| 日志新行 / 新列表项 | 200–240ms | `--ease-out` |
| 运行状态光环、拖放呼吸 | 1.6–2.0s 无限循环 | `ease-in-out` |
| 环境漂浮（主插画/空状态插画） | 5–7s（`lm-float` 5.6s 默认） | `ease-in-out` |

**预算**：交互反馈 100ms 内开始；微交互 140–180ms；进入 210–260ms；一屏交错与首屏渲染完成 ≤ 350ms（真实数据先到先显示，不等动画）；退场比进入短约 25–30%。240ms 以上只留给弹性位移、页面切换、折叠这类结构性运动。

### 5.2 关键帧（`motion.css` 已提供，页面可直接用）

| 关键帧 | 效果 | 主要用途 |
| --- | --- | --- |
| `lm-fade-in` | opacity 0→1 | 遮罩、拖放覆盖层底色 |
| `lm-fade-up` | opacity + translateY(8px→0) | 卡片/面板入场、首屏 stagger |
| `lm-pop-in` | scale .94→1.015→1 + translateY(6px→0) + opacity | Toast、确认框、菜单、徽章弹出 |
| `lm-pop-out` | scale 1→.94 + translateY(4px) + opacity→0 | Toast/确认框/菜单退场 |
| `lm-spin` | rotate 360° | Spinner（720ms linear） |
| `lm-halo` | scale .8→2.1 + opacity .65→0 | 运行中圆点光环 |
| `lm-float` | translateY 0↔-5px | 首页插画、空状态插画呼吸浮动 |
| `lm-breathe` | opacity .6↔1 + scale .98↔1.015 | 拖放覆盖层、柔和警示块 |
| `lm-icon-pop` | scale 1→1.16 + rotate -4°→1 | 导航/图标 hover 微弹 |
| `lm-badge-pop` | scale .4→1.14→1 + opacity | 角标数字变化（用 `key` 触发重挂载） |
| `lm-log-in` | translateX(-6px→0) + opacity | 仅新增日志行的滑入 |
| `lm-ripple` | scale .86→1.12 + opacity 0→.55→0 | 主题切换柔光（`.theme-wash::before`） |
| `lm-check-in` | scale .5→1.1→1 + rotate -18°→0 + opacity | 保存/刷新按钮成功微勾 |
| `lm-shimmer` | translateX(-120%→220%) | 加载骨架扫光（不用于滚动列表行） |

页面自定义关键帧必须加 `lm-` 前缀，只动 `transform` / `opacity` / 颜色类属性。

### 5.3 组件动效矩阵

| 场景 | 触发 / 对象 | 动效（属性 → 终值） | 曲线与时长 | 约束与无障碍 |
| --- | --- | --- | --- | --- |
| **hover** | 可交互卡片（首页 Bento、任务卡、插件行） | `translateY(-2px)`（行级 `-1px` 或仅提亮）+ 描边变亮（`border-color`）+ 可选 `--shadow-card-hover` | `--ease-out` 160–180ms（阴影 180–220ms） | 不改尺寸/外边距；同一列表只给悬停项加阴影；触屏无 hover 依赖 |
| **hover** | 按钮 / 图标按钮 / 导航项 / 行 | 背景 `--bg-hover`、前景 `--text-primary`；主按钮 `translateY(-1px)` + `--accent-solid-hover`；导航图标 `lm-icon-pop` | 150–180ms `ease`/`--ease-out`；图标弹 340ms `--ease-spring` | 只动颜色/transform；行内不对每行挂无限动画 |
| **press** | 卡片 / 按钮 / 导航项 / 窗口按钮 | `transform: scale(.985)`（按钮 `.97`、窗口按钮 `.92`） | 按下 100–140ms `--ease-out`；松开回弹 160–220ms `--ease-spring` | 不回弹宽高；禁用态不缩放 |
| **focus** | 键盘聚焦所有交互元素 | 2px 实线 `outline: var(--accent)`、offset 2px；可叠加 `--focus-ring` 光晕 | 立即出现（不做延迟淡入） | 禁止只留光晕；`aria-expanded/controls`、`aria-label` 与可见焦点同步 |
| **loading** | 提交/保存/刷新/重试/加载区 | 按钮内 `Spinner` 替换图标（按钮宽度不跳变），文案保持不变或变为进行时；区域加载用骨架/柔光或 `Spinner` 居中；禁用重复触发 | `lm-spin 720ms linear infinite` | 不依赖动画结束来恢复可操作（用 Promise/定时器）；`aria-busy`、`disabled` 状态明确；完成即卸载 Spinner |
| **success** | 保存/复制/重新检查/重试成功 | 图标切为 check 并播放 `lm-check-in`（约 320–360ms `--ease-spring`），随后恢复；同时发 `toast(..., "success")` | `lm-check-in` 320–360ms；恢复 1.2–1.6s 定时器 | 定时器存 ref 并在卸载/再次触发时清理；不单靠颜色传达成功（图标 + 文案 + Toast） |
| **enter** | 页面切换、卡片/面板首次出现 | 页面：`lm-page-forward`（`translate3d(16px,4px,0)`→0）或 `lm-page-back`（`-14px`）260ms；卡片：`lm-fade-up`（8px→0）220–260ms；弹层/Toast：`lm-pop-in` 240ms | `--ease-out`（页面 260ms，卡片 220–260ms）；`transform-origin` 指向触发源（Toast 右上、菜单左上/右上） | 只播一次；轮询/重渲染不重播；列表项使用稳定 ID 作为 `key`；不阻塞首屏真实数据 |
| **exit** | Toast、Confirm、右键菜单、局部下拉、拖放覆盖层 | `lm-pop-out`（scale .94 + translateY 4px + opacity→0）或 `lm-fade-out`；容器保留到动画结束再卸载；同时 `pointer-events: none` | 140–180ms `--ease-soft`（Toast 180、Confirm 170、菜单 140–160） | 退出期间不可再触发；用 `onAnimationEnd` + 兜底定时器（180–200ms），卸载时清理；`prefers-reduced-motion` 下直接卸载仍要正确 |
| **stagger** | 首屏卡片、快捷卡、列表初次载入 | 子项依次 `lm-fade-up`，延迟 `i × 40–45ms`（CSS `animation-delay` 或内联 `--i`），上限 6 项，其余无延迟 | `--ease-out` 220–260ms | 总时长（最大延迟 + 时长）≤ 350ms；重新排序/轮询不重播；日志长列表、插件长列表禁用 stagger；减少动态时全部同时显示 |
| **spring** | 分段滑块、开关圆钮、导航胶囊、按压回弹、角标/勾选弹出 | `translate3d` 位移（分段 `calc(var(--seg-index)*100%)`；开关 19px；导航胶囊按项 `offsetTop/height` 设 style）、`lm-badge-pop`、`lm-check-in` | 分段 380ms `--ease-spring`（背景 200ms）；开关 360ms；导航胶囊 420ms（高度 260ms `--ease-out`）；角标 320ms；勾选 320–360ms | `will-change: transform` 仅限这几个高频元素；不弹性动画宽高/布局；`reduced-motion` 下瞬时到位 |
| **collapse** | 环境健康度、折叠卡、原地展开的插件/计划编辑器 | 共享 `Collapse`：`grid-template-rows: 0fr→1fr` + `opacity 0→1`；内容 `visibility` 延迟切换；箭头 `rotate(90deg)` 或 `rotate(180deg)` 220ms | 行 320ms `--ease-out`；透明度 240ms `ease`；箭头 220ms | 只用 `Collapse` 做折叠（grid rows），不用 `height` 动画或 JS 逐帧改高度；`aria-expanded`/`aria-controls`；折叠中不挂新定时器 |
| **日志新项** | 日志页 live 增量、新追加的列表行 | 仅新增行：`lm-log-in`（`translateX(-6px)→0` + opacity 0→1）；已有行不动；新行 `key` 稳定 | 200–240ms `--ease-out` | 不因轮询重播已有行；行数 > 50 时不加 stagger；贴底逻辑与动画解耦；历史/筛选切换整表淡入一次即可 |
| **主题柔光** | 切换 `data-theme` 或 `data-skin` | `.theme-wash::before` 径向渐变（`--hero-glow` / `--accent`）`lm-ripple`：scale .86→1.12 + opacity 0→.55→0；同时 `background-color/border-color/color` 220ms `--ease-soft` 过渡 | 柔光 420ms `--ease-soft`；颜色 220ms | 节点 `pointer-events: none; z-index: 7`，`aria-hidden`，动画结束移除；只动 transform/opacity；不做整页截图交叉淡入、不延迟实际换肤 |
| **环境微动** | 首页主插画（`hero-dawn/moon`）、空状态插画、运行中状态点、拖放覆盖层 | 插画：`lm-float`（±5px，5–7s `ease-in-out infinite`）；运行点：`lm-halo` 扩散光环（1.6–2s）；拖放层：`lm-breathe`（scale .98↔1.015，opacity .6↔1）+ 虚线边；主卡角标叶脉静态 | 无限循环 `ease-in-out` | 同屏无限动画 ≤ 3–4 处，且只限主插画、当前空状态、少量状态点；滚动列表行/卡片网格不挂无限动画；`reduced-motion` 下全部停止 |
| **Toast** | `useFeedback().toast(message, tone)` | 右上角列（top 62 / right 22，gap 8，max-width min(360px, 100vw−44px)）；进入 `lm-pop-in` 240ms；`is-leaving` 时 `lm-pop-out` 180ms 后移除；最多同时 3 条 | 进入 240ms `--ease-out`；停留 3000ms；退场 180ms `--ease-soft` | `pointer-events: none` 容器 + 条目 `auto`；手动关闭立即移除并清定时器；组件卸载清空全部 timers 并 resolve 挂起确认；文案短、tone 语义化，不只靠颜色 |
| **Confirm** | `await confirm({...})` | 遮罩 `lm-fade-in` 170ms + `backdrop-filter: blur(4px)`；对话框 `lm-pop-in` 240ms；关闭 `is-leaving`：对话框 `lm-pop-out` 170ms、遮罩 `lm-fade-out` 170ms 后卸载并 resolve；打开时焦点移入取消/确认按钮并圈定，Esc 取消，关闭后焦点归还触发元素 | 进入 240ms / 遮罩 170ms / 退场 170ms | 等待退场定时器期间防重复提交；卸载时清 `dialogTimer`；危险操作按钮用 `danger` 且符合 §3.3/F3；焦点 trap 必须实现 |
| **菜单** | 插件行右键菜单、其它局部弹出菜单 | 定位后 `lm-pop-in` 180–220ms（`transform-origin` 对齐鼠标/按钮）；关闭 `lm-pop-out` 140–160ms 后再卸载；菜单项 hover 底色 140ms；按 Esc/点击外部/滚动/窗口失焦关闭 | 进入 200ms `--ease-soft` 或 `--ease-out`；退场 150ms `--ease-soft` | `role="menu"`/`menuitem`、方向键/Enter/Esc、焦点归还；`position: fixed` 并做视口边界翻转；打开期间监听器在关闭与卸载时移除 |
| **拖放** | 插件页 `onDragDropEvent` 覆盖层 | 入场 `lm-fade-in` 160–180ms + 虚线边呼吸 `lm-breathe` 1.6s + 图标 `translateY(-4px)`；退场淡出 160–180ms；真正松手下发后立即进入处理态（Spinner），不等待退场动画 | 入场 180ms `--ease-out`；呼吸 1.6s `ease-in-out`；退场 180ms `--ease-soft` | 拖放状态由 Tauri 事件驱动，退场动画不得阻塞业务；覆盖层 `pointer-events: none`；定时器清理；`reduced-motion` 下静态高亮 |
| **reduced-motion** | `prefers-reduced-motion: reduce` | `motion.css` 全局把所有 `animation-duration/transition-duration` 压到 `0.01ms`（`iteration-count: 1`），`scroll-behavior: auto`；`Spinner` 停转并显示静态圆环（`opacity .55`）；无限微动停止 | 0ms（功能瞬时到位） | 不依赖动画结束维持功能：加载/成功/Toast/Confirm 的状态用 JS 定时器按原时长切换并正常卸载；stagger 取消；主题柔光可跳过；保留非运动反馈（颜色、图标、文案） |

### 5.4 性能守卫

1. **只动合成层与绘制属性**：优先 `transform`、`opacity`；颜色类（`background-color`、`border-color`、`color`、`fill`、`stroke`）可动；`box-shadow` 仅用于卡片 hover 与按钮/弹窗，不用于长列表行；**禁止**动画 `width/height/top/left/right/margin/padding/font-size` 或任何触发重排的属性；折叠只走 `Collapse` 的 `grid-template-rows` 机制；不写 JS 逐帧改布局（rAF 仅限指针驱动位移等合成层场景）。
2. **`will-change` 收敛**：只允许出现在少量高频元素上——分段滑块、开关圆钮、导航选中胶囊、首页主插画、空状态插画、主题柔光伪元素；不要给每个列表行、每张卡片、每个按钮加 `will-change`，也不要在动画结束后长期保留无谓的 `will-change`（静态无限动画节点除外）。不新建合成层爆炸：不给大量元素同时 `translateZ(0)`。
3. **`backdrop-filter` 层级**：默认实底零模糊；`data-bg="on"` 时只允许在卡片级（`.lm-glass`：`blur(18px) saturate(1.08)`）与浮岛侧栏（`blur(20px) saturate(1.08)`）使用；确认框遮罩可 `blur(4px)`。**禁止**嵌套模糊层（模糊卡片内再放模糊浮层）、禁止给 `.content` 滚动容器或日志列表/插件列表整体加模糊、禁止在滚动列表行上加 `backdrop-filter`。壁纸模式下每屏带模糊的节点 ≤ 6–8 个；浮层（Toast/Confirm/菜单）保持不透明 `--bg-elevated`，不再叠加模糊。
4. **常驻动画预算**：同屏无限 `animation` 仅限主插画/空状态插画的 `lm-float`、运行状态点的 `lm-halo`、拖放覆盖层的 `lm-breathe`、加载中的 `Spinner`；数量建议 ≤ 3–4 处。列表行、Bento 卡片、工具栏、表单字段不挂无限动画；长列表不启用 stagger。
5. **滚动与绘制**：列表行不做 `box-shadow` 过渡，不触发大面积重绘；固定尺寸的图标块/插画/表头可用 `contain: layout paint` 或固定宽高减少回流；图片插画给定 `width/height` 或 `aspect-ratio` 防布局抖动；`scrollbar-gutter: stable` 稳定内容宽度。检测滚动是否掉帧，优先修 `will-change`/阴影/模糊，不额外加动画库。
6. **清理与生命周期**：组件卸载时清理所有 `setTimeout` / `setInterval` / `requestAnimationFrame` / `ResizeObserver` / `requestAnimationFrame` 轮询 / `window` 与 `document` 事件监听 / Tauri `listen` 取消函数；异步回调沿用 `alive`/`stop` 模式，不在已卸载组件上 `setState`；退场定时器（Toast 180 + 20、Confirm 170）与复制成功恢复（1.6s）、重新检查成功勾、防抖写入（200ms）等全部存 ref 并清理；主题柔光与 `lm-*` 一次性动画节点在 `animationend` 后移除（同时保留兜底 timer）。
7. **依赖与降级**：不引入动画库或新依赖；只用 CSS transition/animation + 共享关键帧；`prefers-reduced-motion` 下不损失信息与功能；系统窗口失焦时可暂停高成本环境微动（可选，不强制）。

---

## 6. 视觉检查清单与验收口径

### 6.1 令牌与主题

- [ ] 新样式全部位于 `html[data-skin="leafy-mist"]` 或 `lm-*` 类作用域内；`classic` 的旧 JSX 与旧 CSS 规则零改动、视觉零回归。
- [ ] 业务 CSS 无新增颜色字面量；文字/按钮/底/描边全部来自 `tokens.css` 语义令牌（`--accent-ink / --accent-solid / --accent-fg / --*-ink / hero-*`）。
- [ ] 四种组合（classic/leafy × light/dark）逐页冒烟；`data-bg="on"` 下侧栏/卡片霜面显示正常、无嵌套模糊、正文仍可读。
- [ ] 浅色下没有白字落在 `--accent`、`--accent-gold`、`--danger`、`--warning`、`--info` 上；没有 `--accent` 直接当小字。
- [ ] 主卡只使用 `hero-*` 令牌；深色主卡保持压深，不大面积铺 `#74d6aa`。
- [ ] 暖金只作少量点缀（角标/开关圆钮/主卡圆点/插画花心）；错误使用 `danger` 系，警告使用 `warning` 系，信息使用 `info` 系。

### 6.2 无障碍

- [ ] §3.2–§3.5 的 leafy 实测组合全部 ≥ 4.5（除 F1/F2 修复前按使用约束执行）；classic 正文与次要文字 ≥ 4.5。
- [ ] F1 已按约束执行或已由令牌所有者修复（浅色主卡小字不使用 `--hero-ink-soft`，或 α ≥ .94）；F2 浅色主卡胶囊对比 ≥ 4.5；F3 浅色危险按钮修复（文字/底色见 §3.8）。
- [ ] 所有图标按钮有 `aria-label` + `title`；Switch 必传 `label`；Segmented 传 `ariaLabel`；折叠头有 `aria-expanded` 与 `aria-controls`；右键菜单支持 Esc/方向键/焦点归还。
- [ ] 键盘 Tab 遍历所有交互控件，焦点指示为 2px 实线 `--accent`（不依赖低对比光晕）；打开/关闭 Confirm 后焦点正确移入/归还；Confirm 打开时背景不可聚焦（焦点圈定）。
- [ ] 信息不只用颜色表达：状态同时有文字/图标/胶囊形状；错误提示带图标与说明文字；Toast 文案可独立理解。
- [ ] `prefers-reduced-motion: reduce` 下：无无限动画、无位移动画、Spinner 静态显示；加载/成功/Toast/Confirm 流程与普通模式一致，无卡死、无残留节点。
- [ ] 文本缩放 125%/150% 或窗口最小时，文字不截断关键信息、不横向溢出（可滚动/换行）。

### 6.3 布局与视觉

- [ ] 1080×720 与 880×560 两个尺寸下：`.content` 与页面根 `scrollWidth ≤ clientWidth`，无横向滚动；1080 内容宽约 832px、880 约 632px，符合设计。
- [ ] 内容宽 < 760px 时首页 Bento 变 2×2；插件/计划/设置/日志在 632px 下不溢出、按钮换行、长路径省略并可 `title` 查看完整。
- [ ] 720 与 560 高度下：日志列表最小高 320px 且内部滚动合理，页面无「卡片被压扁/双滚动条」；超出纵向滚动只出现在 `.content`。
- [ ] 卡片圆角 20、控件圆角 12、胶囊 999；阴影层级不越级（静态卡片不用 `--shadow-pop`）；列表行无重阴影。
- [ ] 字阶与字重符合 §4.1；数字/时间/条数使用 `tabular-nums`；中文标点/单位排版统一；无开发期文案（如「配置界面由 config_schema 生成……」），文案中文、短、温和克制。
- [ ] 空状态使用共享 `EmptyState` 的对应 `art`；无占位假数据，数字/状态全部来自真实 IPC。

### 6.4 动效与性能

- [ ] 逐项核对 §5.3 矩阵：hover、press、focus、loading、success、enter、exit、stagger、spring、collapse、日志新项、主题柔光、环境微动、Toast、Confirm、菜单、拖放、reduced-motion 均已覆盖到所在页面涉及的场景。
- [ ] 首屏 stagger 总时长 ≤ 350ms；退场动画保留节点到结束再卸载；轮询刷新不重播已有项动画；日志只有新行播放 `lm-log-in`。
- [ ] 无 `width/height/top/left/margin` 动画（`Collapse` 的 grid rows 除外）；列表行无 `box-shadow` 过渡、无无限动画；`will-change` 仅用于白名单高频元素；`backdrop-filter` 只在壁纸模式的卡片级与侧栏，不嵌套、不进滚动列表。
- [ ] Chrome DevTools / WebView2 性能录制：页面切换、打开右键菜单、展开折叠、滚动日志列表、切换主题 5 个场景无明显长帧（目标 60fps，单帧 ≤ 16.7ms 的合成/绘制，主线程无 > 50ms 长任务由动画引起）；无内存增长/定时器泄漏（切页 20 次后定时器数量回落）。
- [ ] 运行 `npx tsc --noEmit` 通过（仅核查本人文件引入的错误）；`npm run build`/截图/运行版验证由集成负责人执行。
- [ ] 验收记录写清日期、环境、实测数据、通过/未通过项与未验证边界，不写「应该没问题」；不提交个人路径、用户名、个人插件名或本机绝对路径。

### 6.5 验收记录模板（可直接粘贴到 PR / 验收单）

```markdown
## 主题验收记录 · <日期>
- 范围：<页面/组件清单>
- 环境：Windows / WebView2 <版本> / 窗口 1080×720、880×560 / classic × leafy × light × dark
- 对比度：<引用本文审计表版本；新增/修改颜色是否重算>
- 布局：<两尺寸 scrollWidth 实测、Bento 断点、日志最小高>
- 动效：<逐项勾选 §5.3 场景；DevTools 录制文件或关键帧耗时>
- 无障碍：<键盘遍历、焦点可见、Esc/焦点归还、reduced-motion 实测>
- 已知未通过/豁免：<F 编号或「无」>
- 未验证边界：<例如仅模拟器验证、未做真机触控等>
```

---

## 附录 A：令牌与审计速查

| 速查项 | 结论 |
| --- | --- |
| 主按钮（leafy） | `--accent-solid` + `--accent-fg`；浅 5.59 ✓ / 深 9.34 ✓ |
| 强调文字（leafy） | `--accent-ink`；最低 5.56（浅，on `bg-surface-variant`）/ 7.65（深） |
| 暖金文字（leafy） | `--accent-gold-ink`；最低 5.30（浅）/ 8.38（深） |
| 错误文字（leafy） | `--danger-ink`；最低 5.02（浅）/ 6.74（深） |
| 警告 / 信息文字（leafy） | `--warning-ink` 最低 5.30 / 8.38；`--info-ink` 最低 5.69 / 7.52 |
| 主卡大标题（leafy） | `--hero-ink`；浅色最亮端 5.00 ✓，深色 7.37 ✓ |
| 主卡次要小字（leafy） | 浅色亮端禁用 `--hero-ink-soft`（3.99 ✗）→ 用 `--hero-ink` 或 α ≥ .94；深色 5.18 ✓ |
| 主卡胶囊（leafy） | 浅色亮端白 14% 胶囊禁用（3.84 ✗）→ 深翡翠半透明底 5.88 ✓；深色 5.99 ✓ |
| 导航选中（leafy） | `--accent-ink` on `nav-pill`：浅 ≥ 5.34 ✓；深 ≥ 5.96 ✓ |
| classic 正文/次要 | 全部 ≥ 5.44 ✓；tertiary 小字继承不达标（F5，冻结） |
| 最薄余量 | 浅 `text-tertiary` on `bg-surface-variant` 4.64（+0.14）；深同组合 4.71（+0.21） |
| 待修复项 | F1、F2（leafy 浅色令牌）、F3（共享 Feedback 浅色危险按钮）；F4/F6/F7 控件图形建议；F5 classic 继承 |

## 附录 B：审计数据生成说明

- 计算环境：Python 3.11（仅标准库）；两张参考图解码后按 1080×2400 原图坐标采样/统计区域众数（不做有损缩放）。
- 本文章节顺序：§1 参考提取 → §2 令牌全表 → §3 对比度审计 → §4 字阶/间距/圆角/阴影/布局 → §5 动效与性能 → §6 检查清单。修改 `tokens.css` 任一颜色/透明度/圆角后，应重跑 §3.1 脚本并更新 §3 的实测值与 §0 摘要。
- 本文只记录规范与审计结论，不包含任何个人路径、用户名或第三方插件名；代码路径均相对 `toolbox/` 仓库根。

---

## 附录 C：验收前修复记录（lead 实施，2026-12-19）

本附录记录 §3 / §0 审计发现在本轮最终交付前的实际处理；正文的「审计时数值」保留，便于追溯。

| 编号 | 处理 | 修复后实测 | 结果 |
| --- | --- | ---: | --- |
| F1 主卡次要字 | 浅色 `--hero-ink-soft` α `.84 → .96`；深色 `.80 → .94` | 浅色亮端 4.68；深色亮端 6.44 | 通过 AA |
| F2 主卡胶囊 | 浅色 `--hero-pill-bg` 改为深翡翠半透明 `rgba(12,66,48,.40)`；深色 `rgba(8,28,22,.36)` | 浅色亮端 6.87；深色亮端 10.21 | 通过 AA |
| F3 共享危险主按钮 | `Feedback.css` 的 `.ui-dialog-btn.is-primary.is-danger` 由白字改为深墨 `#2A0F0F` | 5.22 | 通过 AA |
| F4 键盘焦点 | Segmented / Switch / 对话框按钮 / Toast 关闭按钮的 `:focus-visible` 改为 `2px solid var(--accent)` 实线轮廓 | 图形 ≥3:1 | 已补足 |
| F6 共享 Switch | 开启态新增 `--switch-track-on`（浅 `#155C45` / 深 `#245B47`）与 `--switch-knob-on`（`#F0D58F`）；浅色关态圆钮由白改为 `--text-secondary` | 开态圆钮 5.52（浅）/ 5.49（深）；关态浅 4.74 | 通过图形 3:1 |
| F5 classic 继承项 | 为遵守 classic 视觉 100% 不变，未改动 classic `--text-tertiary` | — | 继承豁免 |
| F7 静态描边 | 保持 1px 细边美学；控件靠可见 label、错误文案与 2px 焦点实线补足，不单独提高边框对比度 | — | 设计取舍 |

**壁纸可读性补充（实现阶段新增）**

- 壁纸开启（`data-bg="on"`）时，直接落在壁纸上的 `.page-head`、`.lm-home-head`、`.lm-sc-hint`、`.lm-log-meta` 加 84% 雾面卡片底（`--bg-card-floating` + 14px 模糊），保证浅色高亮壁纸下 `--text-secondary` 小字仍 ≥4.5:1（对测试壁纸合成值 ≥4.63）。
- 壁纸开启时侧栏非选中项、标题栏品牌与窗口控件由 `--text-secondary` 提升为 `--text-primary`（对最不利浅色合成底 10.11:1），避免 78% 雾面透出深色壁纸时跌到 3.8:1；选中项保持 `--accent-ink` + 胶囊底。
- 无壁纸时右上角使用 `leaf-corner.svg` 淡叶脉角标纹理（深色自动降透明度至 0.42），只作氛围不抢文字。

**空闲微动效补充（性能阶段新增）**

- 初版无限环境动画在 240Hz 屏幕上使空闲单核占用达到 43.37%；最终实现 `App.tsx` 的「微动效静息门」：窗口失焦/隐藏或 3 秒无输入后，仅暂停无限装饰动画，有限入场、Spinner、Toast、Confirm、拖放/按键捕获反馈照常播放；重测空闲 10 秒为 0.31%（无壁纸）/ 0.00%（壁纸）单核，详见 [theme-performance-report.md](theme-performance-report.md)。
