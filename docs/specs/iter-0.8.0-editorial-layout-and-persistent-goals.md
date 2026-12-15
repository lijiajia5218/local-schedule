# iter-0.8.0 技术规格说明书：暖纸手账空间重构、弹性焦点列与跨周目标生命周期管理

> **迭代编号**：`iter-0.8.0`（目标发版：`v0.8.0`）
> **适用平台**：macOS + Windows 桌面客户端（Tauri 2 + Vue 3 + TypeScript + Pinia + SQLite）
> **前置基线**：`v0.6.3`（兼容 `iter-0.7.0` MCP 与 AI 复盘底座）
> **文档状态**：Draft（基于已确认的 60fps 暖纸手账交互原型定稿）

---

## 1. 迭代概览与核心定位（Overview & Goals）

### 1.1 背景与核心痛点

截至 `v0.6.3`，**本地日程（LocalSchedule）** 已形成鲜明的 **Nordic Warm Paper** 视觉气质与静音行内编辑手感，但在长期高频使用中暴露出三处结构性体验瓶颈：

1. **日程容器与目标周期的断层**：现有 `WeeklyFocus` 被绑定在单个自然周内，且仅有 `0/1` 完成态。诸如“精读三篇论文”“旧 PC 迁移 PVE”等跨周目标若本周未完，用户只能每周机械抄写到下一周，既丢掉了持续时间感知，也缺乏「暂搁 / 放弃 / 归档」的体面收口。
2. **顶部多层横条割裂视觉**：顶栏 + 周头 + 周重点条多层纵向堆叠，压缩了正文日程的纵向呼吸空间。
3. **等宽五列网格下的注意力平权**：传统 1:1:1:1:1 等宽布局把“今天”与过去/未来的普通日期挤在同样狭窄的列宽里，高频查看与编辑当日待办时显得局促，迫使用户频繁在周视图与日视图间跳转。

### 1.2 核心目标

1. **双区暖纸手账空间重构**：取消厚重顶栏，改用**左侧实体手账书脊（Editorial Spine）+ 右侧纯粹暖纸画布**的现代桌面结构，延续 `#F5F3EE` 暖纸底色与雾霭蓝 / 鼠尾草绿 / 暖琥珀低饱和三色体系。
2. **跨周目标常驻与完整生命周期管理**：在左侧书脊中以竖排手账卡片常驻展示跨周目标，支持可选量化进度环（`current/total` 点环 `+1`）、原地手风琴展开微调，以及 `active / paused / done / dropped` 四态生命周期与右侧滑出归档抽屉。
3. **60fps 弹性焦点列周流（Elastic Focus Columns）**：打破等宽网格，当前焦点日（本周默认聚焦今天）丝滑展宽为 `2.35×` 主纸页，点击任意日期列以原生 `flex-grow` 弹性过渡切换焦点；同步引入全天 `08:00–22:00` 时间密度微光轨与今日实时时间线。
4. **顺手的跨天拖拽改期与底部悬浮快捕岛**：支持直接将待办卡片跨日期列拖拽改期；底部悬浮极简快捕岛（`/` 快捷键直达）智能路由待办、`@时间` 备忘与跨周目标录入。

### 1.3 非目标（Non-Goals）

为严格守护极简纸感与零心智负担，以下能力明确不做：

- **不做重型 OKR / 多级项目树 / 子任务嵌套**：跨周目标保持单层扁平结构，不引入目标拆分树或复杂看板。
- **不强制绑定 `daily_task` 外键与时间预算校验**：跨周目标与每日日程保持松耦合，避免每次记日程都要手动选分类或填估时。
- **不引入复杂 RRULE 周期重复表单**：保持纯文本静音录入习惯。
- **不改变 Local-First 零后端原则**：所有新数据仍落盘本地 `data.sqlite`，通过既有 Google Drive `appDataFolder` 同步协议跨端对账。

---

## 2. 信息架构与交互动效规范（IA & Motion Design）

### 2.1 双区空间结构：左侧手账书脊 + 右侧暖纸画布

| 区域 | 展开宽度 / 尺寸 | 核心内容 | 收折与动效规范 |
| :--- | :--- | :--- | :--- |
| **左侧手账书脊** (`EditorialSpine`) | `288px`（收折态 `58px`） | 顶部撕页式日期大字报（衬线日号 + 月份周几）→ 中段「跨周目标」竖排卡片组 + 归档入口 → 底部「下周 / 本周 / 上周」快速锚点 + Google 云同步状态 + 导出/设置快捷按钮 | **双层常驻 DOM 交叉淡入**：展开层与极窄图标轨层同时挂载，`width: 288px ↔ 58px`（`0.4s cubic-bezier(0.22, 1, 0.36, 1)`）配合 `opacity` 与 `translateX` 交叉过渡，严禁切换时销毁重建 DOM。 |
| **右侧暖纸画布** (`CanvasZone`) | `flex: 1` 自适应（内容最大宽 `1420px`） | 顶部极轻工具提示条（`5天 / 7天` 切换）→ 多周弹性焦点流 → 底部居中悬浮快捕岛 | 无厚重顶栏，保持 100% 纸面沉浸感；保留点击单日详情入口以兼容现有 `DayView` 精读场景。 |

### 2.2 跨周目标常驻与生命周期管理

1. **卡片视觉与常驻提醒**
   - 每张目标卡采用纯白微浮雕纸卡（`border-radius: 12px`），左置 `24×24px` SVG 环形进度按钮，右侧为标题 + 单行铅笔轻注元数据（`1/3 · 12/22前 · 第2周`），取消杂乱的多色嵌套小药丸。
   - **静默时间提醒**：自动根据 `started_at` 计算持续天数/周数（`<7天` 显示 `N天`，`>=7天` 显示 `第N周`，超过 3 周以温润琥珀色轻提示），无弹窗打扰。
2. **快捷推进与原地手风琴展开**
   - **点左侧进度环**：若开启计数（如 `1/3`），单点直接 `+1` 并原地驱动 SVG `stroke-dashoffset` 与底部 `3px` 进度条丝滑过渡（进 5 秒撤销提示）；推进至满格（或非计数目标点环）则播放鼠尾草绿淡出动效并流转为 `done`。
   - **点卡片主体**：使用 CSS `grid-template-rows: 0fr ↔ 1fr`（`0.34s cubic-bezier(0.22, 1, 0.36, 1)`）原地展开轻量控制区：包含备注行内编辑、进度步进器（`−` / `+` 或「开启 0/3 进度环」）及「暂搁 / 完成 / 放弃」三态动作。
3. **四态生命周期与右侧归档抽屉（`GoalArchiveDrawer`）**
   - 状态枚举：`active`（进行中，常驻左侧）｜`paused`（暂搁，释放顶部注意力）｜`done`（已完成）｜`dropped`（主动放弃，保留历史）。
   - 所有状态切换均记录 `closed_at`（恢复为 `active` 时置空）并接入现有 5 秒 `UndoToast` 撤销队列。
   - 归档抽屉采用右侧滑出面板（`max-width: 400px`，双向滑入/滑出 `transform: translateX(100% ↔ 0)`），按「暂搁 / 已完成 / 已放弃」分 Tab 展示起止日期与历时天数，支持一键**恢复进行中**或永久删除。
4. **纯文本快捷录入语法**
   - 沿用现有文档化习惯，零表单录入：
     - 最简：`旧 PC 迁移 PVE`
     - 带进度与预期节点：`精读三篇论文 0/3 @12/25`（自动解析 `currentStep = 0`, `totalSteps = 3`, `targetText = "12/25"`）

### 2.3 60fps 弹性焦点列周流（Elastic Focus Columns）

1. **弹性伸缩布局**
   - 每周的日期列采用 `display: flex`（而非 `grid-template-columns`），常规日期列 `flex: 1 1 0%`，当前焦点日列叠加 `.is-focused { flex-grow: 2.35; }`，配合 `transition: flex-grow 0.44s cubic-bezier(0.22, 1, 0.36, 1)`。
   - 顶部聚焦指示线采用 GPU 合成属性 `transform: scaleX(0 → 1)`；今日焦点列内嵌实时时间线（`现在 · HH:MM`），以 `grid-template-rows: 0fr ↔ 1fr` 随焦点切换平滑展开/收起。
   - **交互规则**：每周独立维护当前焦点日（本周默认聚焦今天，其他周默认聚焦周一或最近有记录日）；点击任意非焦点日期列空白处或列头，原地切换 `.is-focused` 类名触发 60fps 变形，**绝不触发周列表 DOM 重建**。
2. **全天时间密度微光轨（Ambient Day Rhythm Strip）**
   - 每个日期列头下方嵌入 `4px` 高水平微光轨，映射 `08:00–22:00`（840 分钟区间）：根据当日 `DailyTask` 的 `startTime` / `endTime` 渲染对应位置与宽度的雾霭蓝色段（已完成任务原地切换为鼠尾草绿色），一眼感知全周忙闲分布。

### 2.4 跨天拖拽改期与底部悬浮快捕岛

1. **跨天拖拽改期**
   - 在周视图内支持将任意 `DailyTask` 卡片拖入同周或跨周的其他日期列；悬停目标列呈现柔和雾霭蓝内描边，释放后更新 `task_date` 并自动将该目标日期设为焦点日，同时推入 5 秒 `UndoToast`（支持一键撤销回原日期与原排序）。
2. **底部悬浮快捕岛（`QuickCaptureIsland`）**
   - 悬浮于右侧画布底部居中（毛玻璃暖纸胶囊，最大宽 `560px`），在非输入状态下按 `/`（或 `Cmd/Ctrl + J`）即刻聚焦。
   - 实时识别输入前缀并动态切换左侧意图徽标：
     - `目标：...` / `目标:...` → 录入为**跨周目标**（自动展开左侧书脊展示）；
     - `· ...` / `- ...` / `－...` → 录入为当前焦点日的**日备忘**（完整复用 `@时间` 提醒解析）；
     - 其余（如 `15-16｜评审方案` 或纯标题）→ 录入为当前焦点日的**日待办**（完整复用 `parseShorthandLine` 时间解析与排序）。

---

## 3. 数据模型与同步 Schema 演进（SQLite & Sync v5）

### 3.1 SQLite Schema v5 增量迁移

`CURRENT_SCHEMA_VERSION` 由 `4` 升级至 `5`，在 `DataStore::migrate` 中幂等建表，**不改动现有 `weekly_focus`、`daily_task`、`daily_memo` 表结构**：

```sql
CREATE TABLE IF NOT EXISTS persistent_goal (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL,
  current_step INTEGER,
  total_steps INTEGER,
  target_text TEXT,
  note TEXT NOT NULL DEFAULT '',
  status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'paused', 'done', 'dropped')),
  sort_order INTEGER NOT NULL DEFAULT 0,
  started_at TEXT NOT NULL,
  closed_at TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_persistent_goal_status_order
  ON persistent_goal(status, sort_order);
```

### 3.2 跨端同步与向后兼容（`SyncSnapshotV1`）

1. **快照扩展**：在 `SyncSnapshotV1` JSON 载荷中新增可选字段 `persistentGoals: Vec<PersistentGoal>`，使用 `#[serde(default)]` 反序列化——旧版（v0.6.x / v0.7.x）备份或云端快照缺少该字段时自动视为空数组，零破坏升级。
2. **删除墓碑与 LWW 合并**：`sync_tombstone.entity_type` 新增 `'goal'` 取值；`sync_merge.rs` 对 `persistentGoals` 复用既有确定性 UTC `updated_at` LWW 合并引擎；任意目标增删改与状态流转均递增 `local_change_seq` 并触发 4 秒防抖云盘推送。
3. **与 `v0.7.0` MCP / AI 复盘协同**：`export_service.rs` 与后续 AI 复盘可选附带当前 `active` 跨周目标摘要；`local-schedule-mcp` 可平滑扩展 `list_persistent_goals` / `upsert_persistent_goal` 工具。

---

## 4. 前后端代码变更规划（Planned Files）

### 4.1 前端（`src/`）

- `src/styles/tokens.css`：补充暖纸书脊渐变变量（`--bg-spine-top/bot`）、衬线日期字体栈（`--font-serif`）与物理缓动曲线令牌（`--ease-fluid`、`--ease-bounce`）。
- `src/types/schedule.ts` & `src/types/sync.ts`：新增 `GoalStatus`、`PersistentGoal`、`UpsertPersistentGoalInput` 类型，扩展 `BackupPayload` 与 `PendingDeleteItem`（支持目标状态变更/跨天改期撤销）。
- `src/core/goalParser.ts`（新增）：跨周目标纯文本解析器（提取 `title`、`currentStep/totalSteps`、`targetText`）与底部快捕岛意图路由函数，配套 Vitest 单测。
- `src/services/scheduleApi.ts`：新增跨周目标 CRUD / 状态流转 / 排序与 `moveTaskToDate` 接口（含浏览器 `localStorage` 预览实现）。
- `src/stores/goalStore.ts`（新增）：管理跨周目标列表、书脊收折状态（持久化至 `localStorage`）、手风琴展开 ID、归档抽屉状态与乐观更新。
- `src/components/EditorialSpine.vue`（新增）：双层常驻 DOM 左侧手账书脊（日期大字报、目标卡区、周锚点、云同步/导出/设置入口）。
- `src/components/PersistentGoalCard.vue`（新增）：单张跨周目标卡（SVG 进度环、`0fr ↔ 1fr` 原地手风琴、步进器与生命周期操作）。
- `src/components/GoalArchiveDrawer.vue`（新增）：右侧双向滑出归档抽屉。
- `src/components/QuickCaptureIsland.vue`（新增）：底部毛玻璃悬浮快捕岛（支持 `/` 快捷键与实时意图徽标）。
- `src/components/WeekBlock.vue` / `src/components/WeekView.vue` / `src/App.vue`：重构为「左侧书脊 + 右侧弹性焦点列画布」布局，移除原 `AppTopBar` 纵向占用，在日列头嵌入 `08:00–22:00` 时间密度微光轨并支持跨天拖拽改期。

#### 关键性能与丝滑度工程红线

1. **禁止焦点切换与边栏收折时重建子树**：`WeekBlock` 的日期列必须使用稳定的 `:key="day.date"`，焦点切换仅变更 `.is-focused` class，严禁通过 `v-if` 销毁重建列 DOM。
2. **合成层友好属性**：书脊收折使用双层常驻 DOM + `opacity` / `transform`；手风琴与实时时间线使用 `grid-template-rows: 0fr ↔ 1fr`；弹性列使用 `flex-grow`（`will-change: flex-grow`），保障 macOS WebKit 与 Windows WebView2 均稳定 60fps。
3. **行内编辑保护**：点击聚焦列时若当前正处于 `isEditingInline()` 状态，不打断光标与 IME 输入法组合态。

### 4.2 Rust 后端（`src-tauri/src/`）

- `src-tauri/src/core_schedule.rs`：定义 `PersistentGoal`、`GoalStatus`、请求 DTO 与进度边界校验（`0 <= current_step <= total_steps`）。
- `src-tauri/src/data_store.rs`：实现 Schema v4 → v5 迁移，新增 `list_persistent_goals`、`upsert_persistent_goal`、`transition_goal_status`、`reorder_persistent_goals`、`delete_persistent_goal`、`move_task_to_date` 事务方法（均维护 `local_change_seq` 与 `sync_tombstone`）。
- `src-tauri/src/sync_merge.rs` & `src-tauri/src/sync_engine.rs`：将 `persistent_goal` 纳入 `SyncSnapshotV1` 打包、LWW 合并、回写与本地 `pre-sync-*.json` 备份。
- `src-tauri/src/commands.rs` & `src-tauri/src/lib.rs`：注册上述 6 个 Tauri Commands。
- `src-tauri/src/export_service.rs`：Markdown 导出可选顶部附加「当前进行中跨周目标」小节；JSON 备份与恢复纳入 `persistentGoals`。

---

## 5. 里程碑与验收标准（Milestones & QA）

### 5.1 分阶段里程碑

- **M1：SQLite v5 数据底座与云盘同步兼容**
  - 完成 `persistent_goal` 建表迁移、6 个 Tauri Commands、`SyncSnapshotV1` 向后兼容合并及 `cargo test` 全量单测。
- **M2：左侧手账书脊与跨周目标全生命周期**
  - 完成 `EditorialSpine`、`PersistentGoalCard`、`GoalArchiveDrawer` 与 `goalStore`，验收双层交叉收折、SVG 进度环原地推进、手风琴展开及 5 秒撤销闭环。
- **M3：弹性焦点列、时间密度轨、跨天拖拽与快捕岛**
  - 完成 `WeekBlock` 弹性 `flex-grow` 重构、日列时间密度微光轨、待办跨天拖拽改期（含撤销）与 `QuickCaptureIsland` 三路智能路由。
- **M4：双端性能、字体与回归验收**
  - 验证 macOS（零 `.woff2` 字体回归）与 Windows 构建产物、旧版 v4 数据库自动升级与旧版云端快照无缝同步。

### 5.2 验收标准

1. **后端自动化测试**：`cargo test --manifest-path src-tauri/Cargo.toml --locked` 全量通过，覆盖 v4 → v5 迁移、`transition_goal_status` 时间戳与撤销、跨端 LWW 合并（含 `goal` 墓碑）及 `move_task_to_date` 排序重算。
2. **前端自动化测试**：`npm run typecheck`、`npm test`、`npm run build` 全量通过，新增 `goalParser` 与 `goalStore` 单元测试。
3. **交互流畅度与端到端实测**：
   - 在 macOS WebKit 与 Windows WebView2 中连续点击切换周一至周五焦点列、反复收折左侧书脊、连续点按进度环 `+1`，全程无白屏闪烁、无跳变卡顿；
   - 拖拽周二待办至周三后 4 秒内自动触发 Google Drive 同步，撤销后准确回退至周二；
   - 使用旧版 v0.6.3 导出的 JSON 备份执行恢复，原有周重点/待办/备忘完整无损，跨周目标平稳初始化为空。
