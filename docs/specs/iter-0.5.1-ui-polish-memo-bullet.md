# iter-0.5.1 技术规格说明书：界面展示尺寸扩展、文本视觉层次升级与备忘符号自动转换

> **迭代编号**：`iter-0.5.1`（目标发版：`v0.5.1`）
> **迭代分支**：`iter-0.5.1`（基于 `main` `6ecebc4` / `v0.5.0` 代码基线）
> **适用平台**：macOS + Windows 桌面客户端及浏览器预览端（Tauri 2 + Vue 3 + TypeScript）
> **文档状态**：Implemented（已完成编码与本地自动化验证）

---

## 1. 迭代概览与目标（Overview & Scope）

### 1.1 迭代背景

在 `v0.5.0` 完成备忘定时提醒、系统托盘与 Nordic Warm Paper 主题后，实际日常桌面使用中暴露出三类体验打磨需求：

1. **展示空间与单列宽度偏紧**：当前默认窗口为 `1280×820`、周流容器最大宽度 `1400px`、5 天模式每列均分无保底宽，常规中文待办与备忘极易在 2–3 行间频繁折行，视觉密度偏局促。
2. **条目文本设计感不足**：当前待办、备忘与周重点的字号（`11.5px`–`12.5px`）、字重对比、前缀装饰及微容器质感偏平铺朴素，三类条目在周卡片中缺少明确的层次张力。
3. **备忘符号录入连贯性不足**：用户习惯以 `- ` 开头输入列表项，而展示端当前混用 `-`（周视图 `DayMemosCell.vue`）与 `•`（日视图 `DayView.vue`），缺少统一且优雅的中点 `·` 符号及实时自动转换体验。

### 1.2 核心目标

1. **适度放大客户端展示尺寸与列宽**：扩大默认/最小窗口尺寸、周视图/日视图内容容器上限与网格保底列宽，并同步微调基础字号与顶栏控件比例。
2. **升级待办、备忘、周重点排版设计**：通过字号字重阶梯、柔和细边微卡片、语义强调色条/胶囊与光学对齐圆点，在保留 Nordic Warm Paper 温润纸感的同时建立清晰、高级的阅读层次。
3. **备忘输入 `- ` 自动转换为 `· `**：用户在行首输入 `- `（或全角 `－ `）时实时无感转换为中点 `· `，并统一周视图/日视图显示、双击编辑与语法提示示例。

### 1.3 兼容性与非目标（Non-Goals）

- **不涉及 SQLite 数据库 Schema 变更**：`CURRENT_SCHEMA_VERSION` 保持为 `3`（不改动 `data.sqlite` 表结构与 Rust 仓储逻辑），确保与挂起中的 `iter-0.6.0`（Google 账号与云盘同步）完全解耦。
- **不改变 Markdown 导出语法**：`src/core/markdownExport.ts` 导出的结构化周报仍保留标准 Markdown `- ` 无序列表格式，确保外部编辑器兼容。
- **不破坏现有交互机制**：严格保留双击原地单行编辑、指针拖拽排序（`useDragReorder`）、5 秒撤销删除队列（`pendingDeletes`）及静音校验原则（仅在提交非法格式时报错）。

---

## 2. 需求一：适度放大客户端展示尺寸与扩展列宽（UI Scale & Column Width）

### 2.1 窗口默认尺寸与最小约束（`src-tauri/tauri.conf.json`）

| 参数 | `v0.5.0` 现值 | `v0.5.1` 目标值 | 设计考量 |
| --- | --- | --- | --- |
| `app.windows[0].width` | `1280` | **`1440`** | 适配 14" MacBook（1512pt）与 Windows 1080p 125% 缩放（1536px 逻辑宽），默认即拥有宽裕 5 列展示空间 |
| `app.windows[0].height` | `820` | **`860`** | 纵向多展示约 1–2 条日程内容，同时在 900px 级逻辑高度屏幕中仍可完整居中显示而不被任务栏遮挡 |
| `app.windows[0].minWidth` | `960` | **`1024`** | 保障顶栏导航与周块标题在窄窗下不拥挤换行 |
| `app.windows[0].minHeight` | `640` | **`660`** | 保持紧凑安全底线 |

### 2.2 周视图与日视图容器尺寸（`WeekView.vue` & `DayView.vue`）

| 区域 / 选择器 | `v0.5.0` 现值 | `v0.5.1` 目标值 | 目的说明 |
| --- | --- | --- | --- |
| `WeekView.vue` `.week-stream-scroll` padding | `16px 20px 36px` | **`18px 16px 40px`** | 适度收紧左右外留白（每侧省出 4px，共 +8px），把空间优先让渡给周网格列宽 |
| `WeekView.vue` `.week-stream` `max-width` | `1400px` | **`1680px`** | 在 1440px+ 外接显示器与大屏下继续扩展列宽，避免两侧出现大片无效灰白 |
| `WeekView.vue` `.week-stream` `gap` | `18px` | **`20px`** | 匹配更舒展的周块卡片体量 |
| `DayView.vue` `.day-view` `max-width` | `860px` | **`960px`** | 日视图精读卡片同步适度加宽，容纳更长单行待办与备忘 |

### 2.3 周历网格列宽与行高（`src/components/WeekBlock.vue`）

当前 `WeekBlock.vue` 中 5 天折叠态仅设 `min-width: 600px`，窄屏下每列可被压缩至 ~110px（仅容纳 4–5 个汉字）。`v0.5.1` 调整如下：

- **5 天折叠态（`.week-calendar-grid.is-weekend-collapsed`）**：
  - `grid-template-columns: repeat(5, minmax(210px, 1fr)) 32px;`
  - `min-width: 1082px;`（`5 × 210 + 32`）
  - 周末竖条 `.weekend-rail` 宽度从 `30px` 微增至 `32px`。
- **7 天展开态（`.week-calendar-grid`）**：
  - `grid-template-columns: repeat(7, minmax(175px, 1fr));`
  - `min-width: 1225px;`（`7 × 175`）
  - 当窗口小于上述最小宽度（例如 `1024px`）时，依赖 `.week-grid-scroll` 的 `overflow-x: auto` 平滑横向滚动，而非把每列挤压成超窄竖条。
- **网格行高与单元格留白**：
  - `grid-template-rows: auto minmax(98px, auto) minmax(60px, auto);`（原 `minmax(84px, auto) minmax(50px, auto)`）
  - `.day-header` padding：`8px 12px`（原 `7px 10px`）
  - `.tasks-cell` padding：`10px 10px 8px`（原 `8px 8px 7px`），`gap: 5px`
  - `.memo-cell` padding：`9px 10px 10px`（原 `7px 8px 8px`），`gap: 4px`

#### 不同视口宽度下的单列实得像素对比（5 天折叠态，扣除容器左右 padding 32px 与周末条 32px）

| 视口宽度 | `v0.5.0` 单列约宽 | `v0.5.1` 单列实得宽度 | 增幅 |
| --- | --- | --- | --- |
| `1280px`（旧默认宽） | `~242px` | `~243px`（可撑满不滚动） | +1px |
| `1440px`（新默认宽） | `~274px` | **`~275px`**（较旧默认窗口 `242px` 多 +33px/列） | **+13.6%** |
| `1680px`（高分屏） | `~266px`（被 1400px 锁死） | **`~317px`** | **+19.2%** |
| `1920px`（全高清/外接屏） | `~266px`（被 1400px 锁死） | **`~324px`**（受 `max-width: 1680px` 约束） | **+21.8%** |

### 2.4 全局界面基准与控件适度缩放

| 模块 | 元素 / 令牌 | `v0.5.0` 现值 | `v0.5.1` 目标值 |
| --- | --- | --- | --- |
| `tokens.css` | `--topbar-height` | `52px` | **`56px`** |
| `base.css` | `body` `font-size` | `13px` | **`13.5px`** |
| `base.css` | `.btn` `height` / `font-size` / `padding` | `28px` / `12.5px` / `0 10px` | **`30px` / `13px` / `0 11px`** |
| `base.css` | `.check-box` 尺寸 | `15px × 15px` | **`16px × 16px`**（表内微调为 `15px × 15px`） |
| `AppTopBar.vue` | `.brand-title` / `.period-label` | `14px` / `12.5px` | **`15px` / `13px`** |
| `WeekBlock.vue` | `.week-range` / `.day-number` | `13px` / `13px` | **`14px` / `14px`** |
| `WeekBlock.vue` | `.day-number.is-today-num` | `22px × 22px` (`12px`) | **`24px × 24px` (`12.5px`)** |

---

## 3. 需求二：待办、备忘、周重点的文本与视觉排版升级（Typography & Visual Hierarchy）

### 3.1 设计思路

当前周视图与日视图中的三条核心信息（周重点、日待办、日备忘）字号接近（`11.5px–12.5px`）、行内容器几乎全透明无边界，远观容易融成一片灰黑纯文本。本迭代在保持 **Nordic Warm Paper** 克制美学的前提下，建立三层鲜明视觉性格：

1. **周重点（战略层 · 最高权重）**：暖象牙微渐变置顶条 + 稳重加粗标题 + 精致胶囊标签（目标时间 & 状态备注）。
2. **日待办（执行层 · 结构化卡片）**：独立微浮雕白底细框卡片 + 左侧雾霭灰蓝语义色条（完成态转为鼠尾草绿淡底）+ 清晰等宽时间胶囊与高对比主墨色标题。
3. **日备忘（记录层 · 纸面轻量手记）**：无框轻盈纸面排布 + 光学对齐的雾霭灰蓝中点 `·` + 舒适行高与温润正文字色，和上方的卡片化待办形成明确区隔。

### 3.2 新增与微调设计令牌（`src/styles/tokens.css`）

```css
/* 强化文本墨色阶梯 */
--text-ink: #191e24;          /* 周重点与待办主标题（比原 #1f242b 更利落清晰） */
--text-memo: #3f4754;         /* 备忘正文（比原 #555e6b 更易读、不发灰） */

/* 卡片与重点条精细边界 */
--bg-focus-strip: linear-gradient(180deg, #fbfaf7 0%, #f7f5f0 100%);
--border-task-card: rgba(31, 36, 43, 0.07);
--shadow-task-card: 0 1px 2px rgba(28, 32, 38, 0.035);
```

### 3.3 日待办排版升级（`DayTasksCell.vue` & `DayView.vue`）

#### 周视图日待办（`DayTasksCell.vue`）
- **微卡片容器（`.task-card`）**：
  - 默认态：`background: var(--bg-surface); border: 1px solid var(--border-task-card); border-left: 2.5px solid var(--accent-border); border-radius: var(--radius-sm); padding: 6px 8px; box-shadow: var(--shadow-task-card);`
  - 悬停态：`border-color: var(--accent-border); border-left-color: var(--accent); background: #fcfcfd;`（今日列悬停保持微蓝底高亮）。
  - 完成态（`.task-card.is-done`）：`background: var(--success-soft); border-color: var(--success-border); border-left-color: var(--success); opacity: 0.86;`（卡片本身呈现柔和鼠尾草绿已完成氛围，不再只是文字划掉）。
- **时间段徽标（`.task-time`）**：
  - 字号从 `10.5px` 提升至 **`11px`**，`font-weight: 600`，增加 `border: 1px solid rgba(74, 100, 130, 0.14)` 与 `padding: 1.5px 6px`，`margin-bottom: 3px`。
- **任务标题（`.task-title`）**：
  - 字号从 `12px` 提升至 **`13px`**，`font-weight: 500`，`line-height: 1.48`，`letter-spacing: -0.005em`，色值 `var(--text-ink)`。
- **空白输入占位（`.blank-affordance`）**：提示 `【】9-10｜`，字号 `12px`。

#### 日视图日待办（`DayView.vue`）
- `.day-task-row` 增加轻微卡片描边与左侧 `3px` 语义色条（完成态同步鼠尾草绿柔底）。
- `.time-badge` 保持胶囊样式，字号微调至 `12.5px` / `font-weight: 600`。
- `.task-name` 字号从 `13.5px` 提升至 **`14.5px`**，`font-weight: 500`，`line-height: 1.5`。

### 3.4 日备忘排版升级（`DayMemosCell.vue` & `DayView.vue`）

- **统一圆点符号 `·`（U+00B7）**：
  - `DayMemosCell.vue` 将列表项前缀 `<span class="memo-dot">-</span>` 替换为 **`·`**；
  - `DayView.vue` 将列表项前缀 `<span class="bullet">•</span>` 替换为 **`·`**；
  - `.memo-dot` / `.bullet` 样式：使用 `color: var(--accent); font-weight: 700; font-size: 16px;`（日视图 `18px`），配合光学居中对齐首行文本中轴，形成简洁的杂志手记风格。
- **周视图日备忘（`DayMemosCell.vue`）**：
  - `.memo-row` 字号从 `11.5px` 提升至 **`12.5px`**，`line-height: 1.54`，色值 **`var(--text-memo)`**，`padding: 4px 7px`，`gap: 6px`。
  - `.memo-reminder-badge` 高度 `16px → 18px`，字号 `10px → 10.5px`，更清晰易读。
- **日视图日备忘（`DayView.vue`）**：
  - `.memo-content` 字号从 `13px` 提升至 **`14px`**，`line-height: 1.58`，色值 **`var(--text-memo)`**。
  - `.memo-reminder-badge` 高度 `20px → 22px`，字号 `11px → 11.5px`。

### 3.5 周重点排版升级（`WeeklyFocusPanel.vue`）

- **区域视觉锚定（`.focus-strip`）**：
  - 背景由纯平铺 `--bg-surface-subtle` 升级为 `var(--bg-focus-strip)`，`padding: 11px 16px`。
  - `.focus-label` 升级为带浅描边与柔和底色的微型标识组（`font-size: 12px; font-weight: 600;`）。
- **条目样式（`.focus-row`）**：
  - 行高与留白微增（`min-height: 28px; padding: 4px 8px; border-radius: var(--radius-sm);`），悬停呈现微白浮起卡片感。
  - **主标题（`.focus-name`）**：字号从 `12.5px / 500` 升级至 **`13.5px / 600`**，`line-height: 1.45`，色值 `var(--text-ink)`，成为周卡片内视觉权重最高的标题文字。
  - **目标时间胶囊（`.target-chip`）**：高度 `18px → 20px`，字号 `11px → 11.5px`，`padding: 0 8px`，保持雾霭灰蓝轻描边胶囊风格。
  - **状态备注胶囊（`.status-note`）**：高度 `18px → 20px`，字号 `11px → 11.5px`，`padding: 0 8px`，前置 `6px` 暖琥珀状态圆点（CSS `::before` 伪元素实现，无需额外 DOM），已完成态下状态点与胶囊转为灰绿/柔灰退隐。

### 3.6 三类条目样式前后对照总表

| 视图 | 条目类型 | 维度 | `v0.5.0` 现值 | `v0.5.1` 目标值 |
| --- | --- | --- | --- | --- |
| 周视图 | **周重点** | 标题字号 / 字重 | `12.5px` / `500` | **`13.5px` / `600`** |
| 周视图 | **周重点** | 目标 & 状态胶囊 | 高 `18px`，`11px` | **高 `20px`，`11.5px`，状态带圆点** |
| 周视图 | **日待办** | 容器外观 | 透明无边框 | **白底微框卡片 + 左侧 `2.5px` 语义色条 + 完成后绿底** |
| 周视图 | **日待办** | 标题 / 时间字号 | `12px (400)` / `10.5px (500)` | **`13px (500)` / `11px (600)`** |
| 周视图 | **日备忘** | 符号 / 正文字号 | `-` / `11.5px` (`#555e6b`) | **`·` (灰蓝光学对齐) / `12.5px` (`#3f4754`)** |
| 日视图 | **日待办** | 标题 / 时间字号 | `13.5px` / `12px` | **`14.5px (500)` / `12.5px (600)`** |
| 日视图 | **日备忘** | 符号 / 正文字号 | `•` / `13px` | **`·` / `14px`** |

---

## 4. 需求三：备忘输入 `- ` 自动转换为 `· `（Auto Bullet Conversion）

### 4.1 精确交互行为规则

1. **触发条件**：
   - 在任何支持备忘录入/编辑的文本框中，当行首（允许存在前导空白）为半角连字符 `-` 或全角连字符 `－` 后紧跟一个半角空格 ` `（或全角空格 `　`）时，自动将连字符替换为中点 **`·`（U+00B7）**，保留空格及之后的全部文本。
   - 示例：
     - 空输入框内键入 `-` -> 保持 `-`（允许用户继续输入或修改）；紧接着敲入空格 ` ` -> 立即变为 `· `，光标位于 `· ` 之后。
     - 若用户在文本最前面补前缀（如已有 `明天带证件`，光标移至开头键入 `- `）-> 立即变为 `· 明天带证件`，光标准确停留在 `· ` 与 `明` 之间（即紧随被转换空格之后）。
     - 若从剪贴板粘贴 `- 采购清单 @18:00` -> 自动规范化为 `· 采购清单 @18:00`。
2. **IME 中文输入法安全**：
   - 当浏览器处于输入法组合态（`InputEvent.isComposing === true` 或 `compositionstart` 至 `compositionend` 之间）时，**绝不中途改写 `input.value`**，避免打断中文拼音/五笔候选框；待 `compositionend` 触发后统一执行一次检查与转换。
3. **不误伤正文中途的 `-`**：
   - 仅匹配**行首**（`^\s*[-－][ \u3000]`）；文本中间出现 `- `（例如 `· 跟进 GPT-4o - 明日确认` 或 `【】9-10｜周会 - 对齐`）**绝不转换**。
4. **预填默认值与格式化输出**：
   - 点击备忘区空白处新增时，自动预填 **`· `**（替代原 `- `）；连续回车新增下一条时同样自动预填 `· `。
   - 双击已有备忘进入原地编辑时，`formatDailyMemoLine` 输出 **`· 内容`**（或 `· 内容 @HH:MM`）。
   - 如果用户在编辑态清空前缀后手动重新键入 `- `，依然触发自动转换为 `· `。

### 4.2 核心解析函数调整（`src/core/timeParser.ts`）

1. **新增纯函数 `normalizeMemoBulletInput`**：

```ts
export interface NormalizeMemoBulletResult {
  value: string;
  changed: boolean;
}

const LEADING_HYPHEN_SPACE_REGEX = /^(\s*)[-－]([ \u3000])/;

/**
 * Converts a leading `- ` / `－ ` into `· ` while preserving trailing content.
 * Does not touch `-` that appears mid-line (e.g. `foo - bar`).
 */
export function normalizeMemoBulletInput(raw: string): NormalizeMemoBulletResult {
  const match = raw.match(LEADING_HYPHEN_SPACE_REGEX);
  if (!match) {
    return { value: raw, changed: false };
  }
  const space = match[2] === '\u3000' ? ' ' : match[2];
  const value = `${match[1]}·${space}${raw.slice(match[0].length)}`;
  return { value, changed: value !== raw };
}
```

2. **统一识别前缀正则**：
   - `MEMO_PREFIX_REGEX` 由 `/^\s*[-－]\s*/` 扩展为 **`/^\s*[-－·•]\s*/`**，向后兼容历史 `-`、`－`、`·`、`•` 全部前缀输入与粘贴。
   - `BARE_PREFIX_REGEX` 由 `/^(?:【\s*[xX√✓]?\s*】|\[\s*[xX√✓]?\s*\]|[-－])$/` 扩展为 **`/^(?:【\s*[xX√✓]?\s*】|\[\s*[xX√✓]?\s*\]|[-－·•])$/`**，确保：
     - 仅含 `· `（无正文）直接失焦或按 `Esc` 时静默收起；
     - 编辑已有备忘时将内容删至只剩 `· ` 后按 `Enter`，判定为 `blank` 并触发删除进 5 秒撤销队列。
3. **更新 `formatDailyMemoLine`**：
   - 返回 ``memo.reminderTime ? `· ${memo.content} @${memo.reminderTime}` : `· ${memo.content}` ``。
   - 保持 `resolveEditedMemo(draft, originalDraft)` 的未修改跳过逻辑正常生效（旧备忘未改动时直接返回 `unchanged`，不会误激活历史文本中的 `@time`）。

### 4.3 光标保持与组件接入规范

封装轻量辅助函数（例如放在 `src/core/timeParser.ts` 或局部 composable `applyMemoBulletConversion(inputEl, setter)`）：

- 在 `@input` 中若 `!isComposing`（可通过 `e.isComposing` + `isComposingRef` 双重判断，兼容 WebKit/WebView2）：
  1. 读取转换前 `selectionStart` 与 `selectionEnd`；
  2. 调用 `normalizeMemoBulletInput(raw)`；
  3. 若 `changed === true`，将转换后的值写回对应 `ref` 与 `el.value`，并在 `nextTick()`（若长度因全角空格等微调则按偏移差补偿，`-` 转 `·` 为 1:1 字符长度替换）调用 `el.setSelectionRange(start, end)` 恢复光标位置。
- 接入覆盖以下全部 4 处入口：
  1. **`DayMemosCell.vue`**：快捷新增框（预填 `· `、placeholder `· 备忘内容`、blank-affordance `· `）与双击编辑框。
  2. **`DayView.vue`**：日备忘卡片快捷新增框（预填 `· `、placeholder `· 备忘内容`、ghost-entry `· 备忘`）与双击编辑框。
  3. **`DayTasksCell.vue`**：用户点击待办区空白处预填 `【】`，若清空后改输入 `- ` 记一条备忘，同样触发自动转为 `· ` 并交由 `classifyQuickLine` 识别为备忘保存。
  4. **`AppTopBar.vue`**：语法帮助浮层 `.syntax-popover` 中备忘示例更新为 `<code>· 开会 @9:00</code>`，补充说明「输入 `- ` 自动转为 `· `，@时间可选」。

---

## 5. 涉及文件清单、测试策略与验收标准（Files, Testing & QA）

### 5.1 变更文件清单

| 文件路径 | 变更内容摘要 |
| --- | --- |
| `src-tauri/tauri.conf.json` | 窗口默认尺寸升至 `1440×860`、最小尺寸升至 `1024×660`；版本号升至 `0.5.1` |
| `package.json` & `src-tauri/Cargo.toml` | 版本号同步更新为 `0.5.1`（供发版与更新检查使用） |
| `src/styles/tokens.css` | 新增 `--text-ink`、`--text-memo`、`--bg-focus-strip`、`--border-task-card`、`--shadow-task-card`；`--topbar-height` 升至 `56px` |
| `src/styles/base.css` | 全局基准字号升至 `13.5px`，微调 `.btn`、`.field-input`、`.check-box` 尺寸 |
| `src/components/AppTopBar.vue` | 顶栏标题/时间标签字号微升，语法提示浮层更新为 `· 开会 @9:00` 及 `- ` 自动转换提示 |
| `src/components/WeekView.vue` | `.week-stream` `max-width` 扩至 `1680px`，收紧两侧外 padding 释放列宽 |
| `src/components/WeekBlock.vue` | 5 天/7 天网格定义与 `min-width` 扩展、行高与单元格留白增宽、周标题与日期数字字号微升 |
| `src/components/WeeklyFocusPanel.vue` | 重点条背景渐变、主标题 `13.5px/600`、目标与状态胶囊质感升级 |
| `src/components/DayTasksCell.vue` | 待办卡片微浮雕边框与左侧语义色条、完成态柔绿卡片、`13px` 标题与 `11px` 时间胶囊；快捷输入同步支持 `- ` → `· ` |
| `src/components/DayMemosCell.vue` | 备忘符号改为 `·`、字号升至 `12.5px` 与 `--text-memo`、预填 `· ` 及输入 `- ` 自动转换 |
| `src/components/DayView.vue` | 日视图宽度扩至 `960px`、待办与备忘文本视觉升级、圆点统一为 `·`、预填 `· ` 及输入 `- ` 自动转换 |
| `src/core/timeParser.ts` | 新增 `normalizeMemoBulletInput`；`MEMO_PREFIX_REGEX` / `BARE_PREFIX_REGEX` / `formatDailyMemoLine` 支持 `·` |
| `src/core/__tests__/timeParser.test.ts` | 增补 `normalizeMemoBulletInput`、`·` 前缀解析/格式化/判空/编辑跳过等单测 |
| `src/core/__tests__/markdownExport.test.ts` | 验证备忘数据导出仍保持标准 Markdown `- ` 格式（无回归） |
| `README.md` | 更新 `v0.5.1` 视觉与备忘 `- ` 自动转换 `· ` 说明 |

### 5.2 自动化验证

1. **类型检查**：`npm run typecheck`（`vue-tsc --noEmit`）零报错。
2. **单元测试**：`npm test`（Vitest）全量通过，重点覆盖 `timeParser.test.ts` 新增测试用例：
   - `normalizeMemoBulletInput('- 测试')` → `{ value: '· 测试', changed: true }`
   - `normalizeMemoBulletInput('－ 全角')` → `{ value: '· 全角', changed: true }`
   - `normalizeMemoBulletInput('  - 带缩进')` → `{ value: '  · 带缩进', changed: true }`
   - `normalizeMemoBulletInput('-未加空格')` → `{ value: '-未加空格', changed: false }`
   - `normalizeMemoBulletInput('· A - B')` → `{ value: '· A - B', changed: false }`
   - `classifyQuickLine('· 备忘 @14:30')`、`isBlankOrBarePrefix('· ')`、`formatDailyMemoLine`、`resolveEditedMemo` 全通过。
3. **前端生产构建**：`npm run build` 成功产出 `dist/`。
4. **Rust 编译与单测（如有 Rust 工具链环境）**：`cargo test`（确保 `tauri.conf.json` 合法且无回归）。

### 5.3 人工视觉与交互验收清单

| 验收项 | 检查要点 |
| --- | --- |
| **窗口与列宽体验** | 在 `1440×860` 默认窗口下，5 天模式每列宽敞舒展、常规 10–14 字中文待办基本不折行；7 天模式下在 `1024px` 窄窗自动出现横向滚动条而不挤碎布局 |
| **三类文本视觉区分** | 一眼可辨「周重点（最醒目） > 日待办（微卡片 + 时间胶囊） > 日备忘（纸面 `·` 手记）」三层排版节奏；完成态待办与重点呈现和谐鼠尾草绿质感 |
| **备忘 `- ` 自动转换** | 清空预填或新建备忘时敲击 `-` 后再敲空格，`- ` 立即变为 `· ` 且光标位于空格后；粘贴 `- 内容` 同样转换；中文拼音输入法打字过程中不乱跳字符 |
| **编辑与删除回归** | 双击已有备忘显示 `· 原文`；直接失焦不重复保存；清空内容只留 `· ` 后回车触发删除并可 5 秒内撤销；拖拽排序落点指示线与位置准确 |
| **导出与提醒回归** | 导出周报 Markdown 仍为标准 `- ` 列表；含 `@时间` 的备忘提醒徽标正常展示并可触发桌面提醒 |
