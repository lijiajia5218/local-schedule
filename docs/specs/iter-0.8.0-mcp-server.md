# iter-0.8.0 技术规格说明书：支持 Agent 通过本地 MCP 访问本地日程

> **迭代编号**：`iter-0.8.0`（目标发版：`v0.8.0`）
> **前置基线**：`v0.7.0`（SQLite Schema v5，含周重点、日待办、日备忘、跨周目标与 Google Drive 自动同步）
> **适用平台**：macOS + Windows 桌面客户端（Tauri 2 + Vue 3 + TypeScript + Pinia + SQLite）
> **文档状态**：Ready for Implementation（已完成代码基线核对与阻塞风险拦截评审）

---

## 1. 迭代概览与核心定位（Overview & Goals）

### 1.1 背景与核心问题

截至 `v0.7.0`，**本地日程（LocalSchedule）** 已完成暖纸手账空间重构、弹性焦点列、跨周目标生命周期管理、备忘 `@时间` 桌面提醒以及 Google Drive `appDataFolder` 跨端自动同步。

但在日常 AI 协同工作流中，日程数据仍处于**本地信息孤岛**状态：

- 用户在外部 Agent / AI 客户端（Claude Desktop、Cursor、Antigravity、Claude Code、Codex CLI 等）中拆解任务、做周复盘或安排会议时，Agent 无法读取本地日程的空隙、未完成待办与跨周目标进度；
- Agent 产出的行动项仍需用户手动切回桌面端逐条抄录，割裂了工作流闭环。

本迭代将不再在客户端内部重复造轮子（不内置 AI 聊天、不内置模型 Key 管理），而是通过标准 **Model Context Protocol（MCP）** 将本地 `data.sqlite` 开放为本机工具服务，让用户偏好的任意 Agent 都能安全、精准、实时地读写本地日程。

### 1.2 核心目标

1. **独立零依赖的本地 MCP Server（`local-schedule-mcp`）**：通过 Cargo Workspace 拆分纯 Rust 核心与独立 MCP 二进制（零 Tauri/WebView 依赖，体积 ~3–5MB），经由 Tauri `externalBin` 随 macOS 与 Windows 安装包及增量更新包一同分发，无需 Node.js / Python 运行时。
2. **完整覆盖 `v0.7.0` 四类业务实体**：面向 Agent 暴露 `weekly_focus`（周重点）、`daily_task`（日待办）、`daily_memo`（日备忘）与 `persistent_goal`（跨周目标）的查询、检索、空闲时段计算、防冲突写入、改期、进度推进与墓碑删除能力。
3. **桌面端热刷新与云同步无缝联动**：通过 SQLite `WAL` 模式、MCP 按次短连接与区分本进程/外部进程的 `known_local_seq` 变更观测，实现 Agent 写入后桌面端在 2 秒内热刷新（周视图 + 跨周目标书脊）、4 秒内自动触发 Google Drive 跨端同步，新增 `@时间` 备忘自动纳入提醒调度。
4. **零摩擦客户端接入体验**：在现有「设置」弹窗中新增「本地 MCP 开放接口」卡片，自动探测当前系统 `local-schedule-mcp` 绝对路径，提供一键复制的标准 `mcpServers` JSON 配置与 macOS 权限指引。

### 1.3 非目标（Non-Goals）

为保持产品极简、Local-First 隐私边界与清晰迭代范围，以下能力明确不做（原搁置 `0.7.0` 草案中的端内 AI 复盘与 BYOK 方案正式废弃）：

- **不做端内 AI 复盘 / AI 聊天面板 / BYOK 模型接入**：不引入 `ai_client.rs`、不接入 OpenAI / Anthropic / Ollama HTTP 客户端、不在系统钥匙串存储外部模型 API Key、不在 `ExportModal` 新增 AI 复盘 Tab；所有 AI 推理与复盘能力交由外部 Agent 通过 MCP 完成。
- **不开放网络端口监听或远程 HTTP/SSE MCP**：MCP 仅通过本机 `stdio` 子进程通信，绝不监听 TCP 端口，避免局域网/公网未授权访问风险。
- **不升级 SQLite Schema 版本**：直接复用 `v0.7.0` 的 `CURRENT_SCHEMA_VERSION = 5` 与既有 `SyncSnapshotV1` 协议，无需数据迁移。
- **不暴露高危系统运维能力**：不通过 MCP 暴露数据目录切换、全量 JSON 备份恢复、Google OAuth Token 或手动同步控制接口。

---

## 2. 总体架构与并发一致设计（Architecture & Concurrency）

### 2.1 整体架构图与 Cargo Workspace 解耦

```text
┌─────────────────────────────┐         stdio (JSON-RPC 2.0)         ┌──────────────────────────────┐
│ 外部 Agent / MCP 客户端      │ ◄──────────────────────────────────► │ local-schedule-mcp (Sidecar) │
│ Claude / Cursor / AGY / CLI │                                      │ crates/local-schedule-mcp    │
└─────────────────────────────┘                                      │ (按次短连接，零 Tauri 依赖)   │
                                                                     └──────────────┬───────────────┘
                                                                                    │ SQLite (WAL + busy_timeout)
                                                                                    │ 复用 crates/schedule-core
                                                                                    │ 写入自动 bump local_change_seq
                                                                                    ▼
┌─────────────────────────────┐   1.5s 轻量 seq 探测 / Tauri Event   ┌──────────────────────────────┐
│ LocalSchedule 桌面端 (Tauri) │ ◄──────────────────────────────────► │ data.sqlite (Schema v5)      │
│ - Vue 3 UI (周视图 + 跨周目标)│                                      │ - weekly_focus / daily_task  │
│ - SyncEngine (Google Drive) │ ────── 4s 防抖推送 / 乐观锁保护 ─────► │ - daily_memo / persistent_goal│
│ - Reminder Scheduler (15s)  │                                      │ - sync_tombstone / sync_state│
└─────────────────────────────┘                                      └──────────────────────────────┘
```

**Cargo Workspace 结构（消除 Tauri 2 `externalBin` 编译死锁）**：
- 若将 `local-schedule-mcp` 放在 `src-tauri` 同一个 crate 下并在 `tauri.conf.json` 配置 `externalBin`，`tauri_build::build()` 会在编译期强校验 `src-tauri/binaries/local-schedule-mcp-<triple>` 已存在，导致干净环境下 `cargo build` / `cargo test` 死锁。
- 因此采用 3-member Cargo Workspace（根 `Cargo.toml` 声明 `[workspace]`）：
  1. `crates/schedule-core`：纯 Rust 核心库，承接 `core_schedule`、`data_store` 与 `mcp_server`（仅依赖 `rusqlite`、`serde`、`serde_json`、`chrono`、`uuid`、`dirs`，零 Tauri / WebView / `reqwest` 依赖）。
  2. `crates/local-schedule-mcp`：独立 CLI/stdio 二进制 crate，依赖 `schedule-core`，编译完全不经过 `tauri-build`，产物精简至 ~3–5MB。
  3. `src-tauri`：Tauri 桌面壳，依赖 `schedule-core` 并在 `tauri.conf.json` 通过 `bundle.externalBin` 打包 sidecar。

### 2.2 多进程并发、短连接与桌面端实时联动

由于桌面端支持 `close_to_tray` 后台常驻（`src-tauri/src/lib.rs`），`local-schedule-mcp` 极可能与 GUI 进程及提醒线程同时访问同一份 `data.sqlite`。本迭代从以下五层保证零锁冲突、零搬迁阻塞与状态实时一致：

1. **SQLite WAL 模式、忙等待与目录搬迁安全**
   - 在 `DataStore::open_at_dir` 建立连接时统一执行：
     - `PRAGMA journal_mode = WAL;`
     - `PRAGMA synchronous = NORMAL;`
     - `PRAGMA busy_timeout = 5000;`
   - 确保桌面端读写、15 秒提醒轮询与外部 MCP 进程并发访问时平滑排队，避免 `SQLITE_BUSY`。
   - **WAL 目录搬迁保护**：`DataStore::update_data_dir` 在关闭旧连接前必须先执行 `PRAGMA wal_checkpoint(TRUNCATE);` 将 WAL 日志刷回主库并清理残留 `-wal`/`-shm` 文件（若仍有外部进程瞬时占用导致 checkpoint 受阻，则中止搬迁并返回清晰提示，绝不硬搬导致数据丢失）。

2. **MCP 按次短连接与动态目录解析（防止长驻锁库与切目录分裂）**
   - 外部 Agent 客户端通常将 `local-schedule-mcp` 作为长驻 `stdio` 子进程运行。为彻底避免 Windows 文件锁死（阻断 `update_data_dir`）以及桌面端切换目录后 MCP 仍写向旧库，`local-schedule-mcp` **不长持 SQLite 连接**。
   - 每次收到 `tools/call` 时：动态解析 `--data-dir` / `LOCAL_SCHEDULE_DATA_DIR` / `config_pointer_path()`（`<config_dir>/com.localschedule.app/data_dir.txt`）→ 缺省回退 `default_data_dir()`（`<document_dir>/本地日程`）→ 打开 `DataStore` → 执行单次操作 → 立即 `drop` 释放连接。本地打开耗时 `<1ms`，且用户切换数据目录后**无需重启 Agent 客户端**即可无缝切库。

3. **macOS TCC 隐私目录权限拦截与清晰排障**
   - 默认数据目录 `~/Documents/本地日程` 受 macOS TCC 隐私保护；当外部 Agent 客户端在后台以 `stdio` 拉起 `local-schedule-mcp` 时，macOS 校验的是**父进程（Agent 客户端）**的「文稿文件夹」权限，未授权时会直接返回 `os error 1 (Operation not permitted)` / `SQLITE_CANTOPEN` 且不弹系统授权框。
   - `local-schedule-mcp` 必须专门捕获目录/数据库的权限拒绝错误，在 `isError: true` 与 `stderr` 中返回明确排障指引：提示用户在「系统设置 → 隐私与安全性 → 文件与文件夹」为对应 Agent 客户端勾选「文稿文件夹」权限，或通过设置迁移数据目录至非受限路径。

4. **桌面端热刷新、本进程去重与云盘联动**
   - MCP 进程的所有写入均走 `DataStore` 现有事务方法：自动调用 `bump_local_change_seq_tx(&tx)`，删除写入 `sync_tombstone`（`entity_type ∈ {'focus', 'task', 'memo', 'goal'}`）并清理 `memo_reminder_fired`。
   - **区分本进程写入与外部 MCP 写入**：在 `DataStore` 内维护内存水位 `known_local_seq`（初始化为当前库内 `local_change_seq`，每次本进程执行写/删/恢复/同步回写后同步刷新）。桌面端后台（`src-tauri/src/lib.rs`）每 `1.5s` 执行一次单行主键查询 `SELECT local_change_seq FROM sync_state WHERE id = 1`，**仅当 `db_seq > known_local_seq`（确认来自外部进程）时**执行联动：
     1. 将 `known_local_seq` 更新为 `db_seq`；
     2. 向前端 emit `sync-data-updated` 事件（直接复用 `syncStore.ts` 既有的 `handleRemoteDataUpdated`，自动刷新 `scheduleStore.reloadVisibleData()` 与 `goalStore.loadGoals()`，并延续 `isEditingInline()` 保护，不打断用户行内编辑与 IME 输入）；
     3. 调用 `sync_engine.notify_local_change()`，在 4 秒防抖后自动将 Agent 写入同步至 Google Drive；
     4. 新增或修改了 `reminderTime` 的日备忘将在下一轮 15 秒提醒轮询中被自动拾取。

5. **统一跨平台 Sidecar 构建与双端打包**
   - 新增跨平台脚本 `scripts/build-mcp-sidecar.mjs`：动态解析 `rustc -vV` 的 `host` triple（或接收 `--target <triple>`），执行 `cargo build -p local-schedule-mcp --release` 并将产物拷贝至 `src-tauri/binaries/local-schedule-mcp-<triple>[.exe]`；同时将 `src-tauri/binaries/*` 写入 `.gitignore`。
   - 在 `src-tauri/tauri.conf.json` 配置 `bundle.externalBin: ["binaries/local-schedule-mcp"]`，并将 `node scripts/build-mcp-sidecar.mjs` 串联至构建前置步骤（覆盖 `tauri build`、`.github/workflows/release.yml`、`scripts/upgrade-mac.sh` 与 `package.json` `build:windows`），确保 macOS `本地日程.app/Contents/MacOS/local-schedule-mcp`、Windows NSIS 安装包及 `updater` 增量包全自动包含最新 sidecar（同时严格保持 macOS 前端产物零 `.woff2` 字体回归）。

---

## 3. MCP 协议与工具规范（MCP Protocol & Tools）

### 3.1 传输层与协议范围

- **协议标准与版本协商**：JSON-RPC 2.0 over `stdio`（每条消息为单行 JSON，以 `\n` 分隔）；`initialize` 兼容协商 `2025-03-26` 与 `2024-11-05`（客户端请求支持版本则回显，否则回退 `2024-11-05`），并在 `instructions` 字段中简明声明本地日期格式、空闲时段排程与冲突规则。
- **流隔离硬性约束**：`stdout` 仅输出合法 JSON-RPC 响应，所有启动诊断、错误与调试日志严格写入 `stderr`。
- **支持方法**：
  - `initialize`（返回 `protocolVersion`、`serverInfo: { name: "local-schedule-mcp", version: "0.8.0" }`、`capabilities: { tools: {} }` 与 `instructions`）
  - `notifications/initialized`
  - `ping`
  - `tools/list`
  - `tools/call`
- **返回格式约定**：所有工具成功时返回 `content: [{ type: "text", text: "<JSON string>" }]`（结构化 JSON 文本，便于 Agent 精确解析）；所有只读工具统一附带本机时间锚点 `{ localToday, localNow, currentWeekStart }` 以避免 Agent 幻觉日期；业务校验失败（如时间重叠、参数非法、ID 不存在、权限不足）返回 `isError: true` 及清晰的可操作错误说明。

### 3.2 MCP Tools 清单（共 12 个）

所有参数与返回字段统一使用 `camelCase` JSON；日期格式 `YYYY-MM-DD`，时间格式 `HH:MM`。

#### 一、只读查询类（4 个）

| 工具名 | 核心参数 | 返回内容与用途 |
| :--- | :--- | :--- |
| `get_schedule_range` | `startDate`, `endDate`（最大跨度 62 天）, `includeActiveGoals?`（默认 `true`） | 返回本机时间锚点、区间内全部 `weeklyFocus`、`dailyTasks`、`dailyMemos`、可选的当前 `active` `persistentGoals`、汇总统计（完成数/总数），以及每日 `08:00–22:00` 的 `freeSlots`（可用空闲时段列表），支撑 Agent 避冲突排程与周期复盘。 |
| `search_schedule` | `query`（非空）, `startDate?`, `endDate?`, `includeGoals?`（默认 `true`）, `limit?`（默认 30，上限 100） | 在 `weekly_focus`（标题/目标/备注）、`daily_task`（标题）、`daily_memo`（正文）及 `persistent_goal`（标题/目标/备注）中执行大小写不敏感检索，按时间倒序返回匹配项与本机时间锚点。 |
| `get_unfinished_items` | `beforeDate?`（默认今天）, `daysBack?`（默认 30，上限 180）, `includeFocus?`（默认 `true`）, `includeTasks?`（默认 `true`）, `includeGoals?`（默认 `true`） | 汇总截止指定日期前尚未完成的周重点、日待办，以及仍处于 `active` / `paused` 状态的跨周目标，附带本机时间锚点，供 Agent 协助做周初顺延、清理与优先级重排。 |
| `list_persistent_goals` | `status?`（`"active"` \| `"paused"` \| `"done"` \| `"dropped"`，省略则返回全量） | 按 `sortOrder` 返回跨周目标列表（含 `currentStep`、`totalSteps`、`targetText`、`note`、`startedAt`、`closedAt`）及本机时间锚点，支撑 Agent 查询或回顾长期目标。 |

#### 二、写入变更类（8 个）

| 工具名 | 核心参数 | 校验规则与副作用 |
| :--- | :--- | :--- |
| `upsert_weekly_focus` | `id?`, `weekStart`（自动归一化至周一）, `title`, `targetText?`, `statusNote?`, `isDone?` | 标题非空；新增时自动追加 `sortOrder`，递增 `local_change_seq`。 |
| `upsert_daily_task` | `id?`, `taskDate`, `startTime`, `endTime`, `title`, `isDone?`, `allowOverlap?`（默认 `false`） | 复用 `core_schedule` 校验 `startTime < endTime`；若 `allowOverlap != true`，检查同日其他未完成待办（**编辑时必须排除自身 `id`**），存在时间重叠则**拒绝写入并在错误体中返回冲突任务列表与当日 `freeSlots`**，引导 Agent 避让或向用户确认后重试。 |
| `move_daily_task` | `id`, `targetDate`, `allowOverlap?`（默认 `false`） | 校验目标日期与冲突（规则同 `upsert_daily_task`，排除自身 `id`）；通过后复用 `DataStore::move_task_to_date` 改期，自动重算目标日 `sortOrder` 并递增 `local_change_seq`。 |
| `upsert_daily_memo` | `id?`, `memoDate`, `content`, `reminderTime?` | 规范化 `reminderTime` 为 `HH:MM`；若未显式传入 `reminderTime` 且 `content` 末尾包含 `@HH:MM`（或 `@H点` 等既有语法），按与前端 `timeParser.ts` 一致的规则提取提醒时间并**同步剥离正文末尾的 `@时间` 后缀**（防止桌面端重复拼接展示）；变更日期或提醒时间时自动清理 `memo_reminder_fired`。 |
| `upsert_persistent_goal` | `id?`, `title`, `currentStep?`, `totalSteps?`, `targetText?`, `note?`, `status?` | 复用 `core_schedule` 进度边界校验（`0 <= currentStep <= totalSteps`）；支持 Agent 创建跨周目标、推进步数或补充备注。 |
| `transition_goal_status` | `id`, `status`（`"active"` \| `"paused"` \| `"done"` \| `"dropped"`） | 复用 `DataStore::transition_goal_status`，自动维护 `closedAt`（进入终态写入当前 UTC 时间，恢复 `active` 置空）。 |
| `toggle_item_done` | `entityType`（`"focus"` \| `"task"`）, `id`, `isDone` | 先校验目标记录存在，再更新完成状态与 `updatedAt` 并递增 `local_change_seq`。 |
| `delete_item` | `entityType`（`"focus"` \| `"task"` \| `"memo"` \| `"goal"`）, `id` | **先校验目标 ID 存在**（不存在返回 `isError: true`，避免幻觉 ID 污染墓碑表），再走既有删除事务：删除业务行、写入 `sync_tombstone`（保障跨端删除一致）、清理 `memo_reminder_fired`。 |

### 3.3 空闲时段（`freeSlots`）计算规则

在 `crates/schedule-core/src/core_schedule.rs` 中新增确定性纯函数 `compute_free_slots(tasks, window_start = "08:00", window_end = "22:00")`：

- 仅纳入当日**未完成**（`is_done == false`）的 `daily_task` 区间作为占用时段；
- 对占用区间按 `startTime` 排序并合并重叠/相邻区间，裁剪至 `[08:00, 22:00]`；
- 求补集并过滤短于 `15` 分钟的碎片空隙，返回 `[{ startTime, endTime, durationMinutes }]`。

### 3.4 安全与权限边界

1. **仅限本机 `stdio`**：不绑定端口，权限边界与当前操作系统登录用户一致。
2. **最小权限工具集**：禁止暴露 `update_data_dir`、`restore_json_backup`、Google OAuth Token 读取、Google Drive 同步控制命令。
3. **单实体写入护栏**：每次 `tools/call` 仅操作单条实体，不存在批量清空或批量删除工具，降低 Prompt 注入或误操作风险。
4. **默认防冲突**：`upsert_daily_task` 与 `move_daily_task` 默认 `allowOverlap = false`，防止 Agent 无意覆盖已有安排。

---

## 4. 客户端最小化 UI 接入（Settings UI）

本迭代不改动主画布与弹窗结构，仅在现有 `src/components/SettingsModal.vue` 中沿用 Nordic Warm Paper 卡片样式新增一个分组：**「本地 MCP 开放接口」**。

### 4.1 后端只读命令

新增一个轻量 Tauri Command：`get_mcp_config_info() -> McpConfigInfo`：

```ts
export interface McpConfigInfo {
  binaryPath: string;      // 自动解析当前运行应用同目录的 local-schedule-mcp(.exe) 绝对路径
  binaryExists: boolean;   // 探测二进制是否就绪（开发态或打包态提示）
  dataDir: string;         // 当前生效的 data.sqlite 所在目录
  configSnippet: string;   // 由 serde_json::to_string_pretty 生成的标准 mcpServers JSON（严禁手拼，确保 Windows 路径正确转义）
}
```

生成的标准配置片段示例（按当前操作系统自动填充实际路径）：

```json
{
  "mcpServers": {
    "local-schedule": {
      "command": "/Applications/本地日程.app/Contents/MacOS/local-schedule-mcp"
    }
  }
}
```

### 4.2 设置页交互

- **状态条**：展示 `local-schedule-mcp` 就绪状态与当前连接的本地数据目录路径。
- **一键复制配置**：展示可只读预览的 `mcpServers` JSON 代码块与「一键复制配置」按钮（适配 Claude Desktop、Cursor、Antigravity、Claude Code、Codex CLI 等）。
- **安全与权限说明**：简短提示 MCP 仅在本机以标准输入输出方式运行，不开放网络端口，所有写入自动受冲突校验与 Google Drive 跨端同步保护；并在 macOS 下提示若数据位于「文稿」目录，需在系统设置中授予对应 Agent 客户端「文稿文件夹」访问权限。

---

## 5. 变更文件规划（Planned Files）

### 5.1 Rust Workspace 与构建脚本

- `Cargo.toml`（根目录新增 Workspace 配置）：声明 `members = ["crates/schedule-core", "crates/local-schedule-mcp", "src-tauri"]`。
- `crates/schedule-core/`（新增纯 Rust 核心 crate）：
  - 迁入 `core_schedule.rs` 与 `data_store.rs`；
  - `core_schedule.rs`：新增 `FreeSlot`、`compute_free_slots`、跨周查询/搜索/未完成项 DTO 及提醒 `@时间` 后端辅助解析与剥离函数；
  - `data_store.rs`：开启 `WAL` + `NORMAL` + `busy_timeout = 5000`；改造 `update_data_dir` 执行 `PRAGMA wal_checkpoint(TRUNCATE);`；维护 `known_local_seq` 内存水位；新增 `query_schedule_range`、`search_schedule`、`query_unfinished_items`、`poll_external_change_seq` 及记录存在性校验；
  - `mcp_server.rs`（新增）：JSON-RPC 2.0 `stdio` 协议分发器（支持 `2025-03-26` / `2024-11-05` 协商与 `instructions`）、按次短连接调用封装、macOS TCC 权限错误提示与 12 个 MCP Tools 实现。
- `crates/local-schedule-mcp/`（新增独立二进制 crate）：解析 `--data-dir` / `LOCAL_SCHEDULE_DATA_DIR`，运行 `stdio` 事件循环。
- `src-tauri/`：
  - `Cargo.toml`：依赖 `schedule-core`（移除重复源码）；
  - `src/commands.rs` & `src/lib.rs`：注册 `get_mcp_config_info` Command（使用 `serde_json::to_string_pretty` 生成 `configSnippet`），启动 `1.5s` 轻量 `poll_external_change_seq` 外部写入观察器，联动 `sync-data-updated` 与 `sync_engine.notify_local_change()`；
  - `tauri.conf.json`：配置 `bundle.externalBin: ["binaries/local-schedule-mcp"]` 并在 `beforeBuildCommand` 中串联 sidecar 构建。
- `scripts/build-mcp-sidecar.mjs`（新增）、`.gitignore`、`.github/workflows/release.yml`、`scripts/upgrade-mac.sh`、`package.json`：统一预编译并拷贝 sidecar 到 `src-tauri/binaries/local-schedule-mcp-<triple>[.exe]`，忽略 `src-tauri/binaries/*` 不入库，确保双端 CI 与本地升级脚本同步生效。

### 5.2 前端（`src/`）

- `src/types/schedule.ts` & `src/services/scheduleApi.ts`：新增 `McpConfigInfo` 类型与 `getMcpConfigInfo()` 调用（含浏览器预览模式兜底）。
- `src/components/SettingsModal.vue`：新增「本地 MCP 开放接口」配置卡片、一键复制功能与 macOS 权限提示。（`sync-data-updated` 已由 `syncStore.ts` 统一刷新 `scheduleStore` 与 `goalStore`，无需修改 `App.vue`。）

---

## 6. 里程碑与验收标准（Milestones & QA）

### 6.1 分阶段里程碑

- **M1：Cargo Workspace 拆分与并发基座**
  - 完成 `crates/schedule-core` 拆分、`DataStore` WAL + `busy_timeout` + `update_data_dir` checkpoint 改造、`compute_free_slots`、跨区间查询/检索/未完成项聚合及桌面端 `known_local_seq` 外部写入观测联动。
- **M2：MCP Server 协议与 12 工具闭环**
  - 完成 `mcp_server.rs` 与 `crates/local-schedule-mcp`（按次短连接 + TCC 权限友好报错），覆盖全部 12 个工具及单元测试；使用真实 Agent 客户端（如 Claude Desktop / Cursor / Codex CLI）完成读写、冲突拦截、跨周目标更新与改期联调。
- **M3：设置页一键配置与双端 Sidecar 打包验收**
  - 完成 `SettingsModal.vue` MCP 配置卡片与 `scripts/build-mcp-sidecar.mjs` + `externalBin` 流水线；验证 macOS `.app`（零 `.woff2` 字体回归且内含 `local-schedule-mcp`）、`upgrade-mac.sh` 与 Windows NSIS 安装包产物。

### 6.2 验收标准

1. **Rust 自动化测试**：`cargo test --workspace` 全量通过（含干净环境下先跑 `schedule-core` / `local-schedule-mcp` 测试无 `externalBin` 死锁），重点覆盖：
   - `compute_free_slots` 重叠合并、边界裁剪与 15 分钟最小空隙过滤；
   - `upsert_daily_task` / `move_daily_task` 冲突拦截（含编辑自身排除 `id`）与 `allowOverlap: true` 放行；
   - `upsert_daily_memo` 末尾 `@时间` 提取与正文剥离一致性、`delete_item` 不存在 ID 报错且不污染墓碑；
   - `DataStore` WAL 模式下双连接并发读写、`update_data_dir` checkpoint 搬迁与 `known_local_seq` 外部写入识别；
   - MCP JSON-RPC `initialize`（`2025-03-26` / `2024-11-05` 协商）/ `ping` / `tools/list` / `tools/call` 全工具协议回环测试，以及按次短连接动态切换 `data_dir` 测试。
2. **前端自动化测试**：`npm run typecheck`、`npm test`、`npm run build` 全量通过。
3. **端到端实测**：
   - 在桌面端开启或退至托盘常驻状态下，由外部 Agent 通过 MCP 写入一条带 `@时间` 的日备忘、一条日待办并推进一条跨周目标进度：主界面与左侧书脊在 2 秒内热刷新，4 秒后自动同步至 Google Drive，且 `@时间` 备忘到点正常弹出系统通知；
   - 通过 MCP 尝试写入与已有未完成待办重叠的时段，返回明确冲突提示且不污染数据库；
   - 在外部 Agent 长驻连接 `local-schedule-mcp` 期间，于桌面端设置中切换自定义数据目录：搬迁成功无锁表错误，且**不重启 Agent** 下一次工具调用即自动读写新目录中的 `data.sqlite`。
