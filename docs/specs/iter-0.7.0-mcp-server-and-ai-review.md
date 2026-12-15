# iter-0.7.0 技术规格说明书：本地 MCP Server 与跨周 AI 复盘

> **迭代编号**：`iter-0.7.0`（目标发版：`v0.7.0`）
> **迭代分支**：`iter-0.7.0`（基于 `main` / `v0.6.2` `16fa69d`）
> **适用平台**：macOS + Windows 桌面客户端（Tauri 2 + Vue 3 + TypeScript + Pinia + SQLite）
> **文档状态**：Draft（待评审确认后进入开发实现）

---

## 1. 迭代概览与核心定位（Overview & Goals）

### 1.1 背景与价值跃升逻辑

截至 `v0.6.2`，**本地日程（LocalSchedule）** 已完成多周流式周视图、单日日视图、纯文档化编辑、备忘 `@时间` 桌面提醒、系统托盘常驻、双端最优字体以及基于 Google Drive `appDataFolder` 的跨端自动同步。

但作为一款纯手动录入的个人手账工具，当前存在两项限制其价值上限的短板：

1. **信息孤岛**：用户在外部 AI 工具（Claude Desktop、Cursor、Antigravity 等）中讨论方案、拆分任务或回顾进展后，仍需手动切回应用逐条抄录日程，外部 AI 也无法感知用户本周重点与已有日程空隙。
2. **历史数据沉底**：跨越多周沉淀在 `data.sqlite` 中的周重点、待办完成态与备忘流水仅用于静态回看和单周 Markdown 导出，缺少跨周期的提炼、复盘与目标达成归因。

### 1.2 核心目标

1. **本地 MCP Server（MCP 优先）**：将本地 `data.sqlite` 暴露为标准 Model Context Protocol（stdio JSON-RPC 2.0）服务，使外部 AI 客户端能够检索历史日程、计算每日空闲时段、避让冲突写入待办与 `@时间` 备忘，并自动联动桌面端刷新与 Google Drive 跨端同步。
2. **端内「跨周 AI 复盘」**：在现有「导出与备份」弹窗中扩展多周期 AI 复盘能力，结合周重点完成率、日待办执行情况与备忘流水生成结构化周报/月报，支持复制与导出 Markdown。
3. **零自建后端的 BYOK / 本地模型体系**：支持用户在设置中配置兼容 OpenAI / Anthropic / Gemini 接口的 API Key（系统钥匙串/凭据管理器安全存储）或本机 Ollama 服务，延续 Local-First 隐私原则。
4. **守护现有极简纸感体验**：主界面保持 Nordic Warm Paper 极简三周视图与静音行内编辑不变，不增加常驻聊天侧栏，不破坏 `v0.6.2` 的 SQLite 同步乐观锁与墓碑防丢失机制。

### 1.3 非目标（Non-Goals）

为确保 `v0.7.0` 聚焦交付，以下能力明确拆出或延后：

- **不包含系统级全局快捕浮窗与截图多模态识别**：规划至 `iter-0.8.0` 实施（但本迭代的 MCP 写入接口与冲突检测逻辑将为其做好底层复用准备）。
- **不包含周初未完成项自动弹窗顺延 UI**：本迭代先在 MCP 层提供 `get_unfinished_items` 检索工具，客户端交互提示留待 `iter-0.8.0`。
- **不自建后端或云端 AI 代理**：不引入中心化账号、Token 计费服务端或中转 API。
- **不开放网络端口监听或远程 MCP**：MCP 服务仅以本地 `stdio` 进程方式运行，绝不暴露公网 HTTP/SSE 端口。
- **不修改 `SyncSnapshotV1` 云盘同步业务表结构**：保持 `CURRENT_SCHEMA_VERSION = 4` 与既有三表模型（`weekly_focus`、`daily_task`、`daily_memo`），AI 配置与 API Key 仅保留在本机。

---

## 2. 总体架构与并发一致设计（Architecture & Concurrency）

### 2.1 整体架构图

```text
┌─────────────────────────────┐         stdio (JSON-RPC 2.0)         ┌──────────────────────────────┐
│ 外部 AI 客户端               │ ◄──────────────────────────────────► │ local-schedule-mcp           │
│ (Claude / Cursor / AGY)     │                                      │ (同仓 Rust 独立可执行文件)     │
└─────────────────────────────┘                                      └──────────────┬───────────────┘
                                                                                    │ SQLite (WAL + busy_timeout)
                                                                                    │ 写入自动 bump local_change_seq
                                                                                    ▼
┌─────────────────────────────┐   1.5s 轻量 seq 探测 / Tauri Command  ┌──────────────────────────────┐
│ LocalSchedule 桌面端 (Tauri) │ ◄──────────────────────────────────► │ data.sqlite (Local-First)    │
│ - Vue 3 UI + AI 复盘弹窗     │                                      │ - weekly_focus / daily_task  │
│ - SyncEngine (Google Drive) │ ────── 4s 防抖推送 / 乐观锁保护 ─────► │ - daily_memo / sync_tombstone│
│ - Reminder Scheduler        │                                      └──────────────────────────────┘
│ - ai_client.rs (reqwest)    │ ────── HTTPS / localhost ────────────► OpenAI / Anthropic / Ollama
└─────────────────────────────┘
```

### 2.2 核心技术关键点：MCP 进程与常驻桌面端的协同

由于桌面端支持 `close_to_tray` 后台常驻（见 `src-tauri/src/lib.rs`），`local-schedule-mcp` 极可能与 GUI 进程同时访问同一份 `data.sqlite`。必须同时解决**数据库锁冲突**与**状态实时联动**两个问题：

1. **SQLite WAL 模式与忙等待**
   - 在 `DataStore::open_at_dir`（`src-tauri/src/data_store.rs`）初始化数据库连接时统一执行：
     - `PRAGMA journal_mode = WAL;`
     - `PRAGMA synchronous = NORMAL;`
     - `PRAGMA busy_timeout = 5000;`
   - 保证桌面端读写、提醒调度线程与外部 MCP 进程并发访问时不会触发 `SQLITE_BUSY` 报错。

2. **数据目录定位共享**
   - `local-schedule-mcp` 复用 `data_store.rs` 中的 `config_pointer_path()`（`com.localschedule.app/data_dir.txt`）与 `default_data_dir()`（`~/Documents/本地日程`），确保用户在设置中自定义迁移数据目录后，MCP Server 仍能自动定位最新 `data.sqlite`。

3. **桌面端热刷新与自动云同步联动**
   - MCP 进程写入数据时，必须走 `DataStore` 现有事务方法并调用 `bump_local_change_seq_tx`（删除操作写入 `sync_tombstone`）。
   - 桌面端后台（`src-tauri/src/lib.rs` / `sync_engine.rs`）新增轻量级外部变更观察器：每 `1.5s` 检查一次 `sync_state.local_change_seq`（仅一次主键单行查询，当与内存记录的本进程最近 seq 不一致且大于上次已知值时）：
     1. 向前端 emit `sync-data-updated` 事件（`useScheduleStore().reloadVisibleData()` 遵循既有 `isEditingInline()` 保护，不打断用户当前行内编辑）。
     2. 调用 `sync_engine.notify_local_change()`，在 4 秒防抖后自动将 MCP 写入的内容同步到 Google Drive，并触发提醒调度器在下一轮轮询（15s 内）纳入新备忘提醒。

4. **双端随包分发（零外部运行时依赖）**
   - 在 `src-tauri/Cargo.toml` 中新增 binary target：`[[bin]] name = "local-schedule-mcp"`（入口 `src-tauri/src/bin/local_schedule_mcp.rs`），复用 `local_schedule_lib` 中的 `core_schedule` 与 `data_store`。
   - 配置 `src-tauri/tauri.conf.json` 的 `bundle.externalBin` 或构建产物拷贝，使 `local-schedule-mcp` 随 macOS `.app/Contents/MacOS/` 与 Windows 安装目录一并发布，用户无需额外安装 Node.js 或 Python。
   - **体积极限控制**：`local-schedule-mcp` 不链接 `tauri` WebView 与前端资源，仅依赖 `rusqlite`、`serde`、`chrono`、`uuid`、`dirs`，增量体积可控在数 MB 以内；同时确保前端 `vite.config.ts` 的 macOS 字体裁剪逻辑不受影响。

---

## 3. 本地 MCP Server 协议与工具规范（MCP Spec）

### 3.1 协议能力范围

- **协议版本**：MCP 2024-11-05 / JSON-RPC 2.0 over `stdio`（按行分隔 JSON，日志输出严格走 `stderr`，严禁污染 `stdout`）。
- **支持方法**：`initialize`、`notifications/initialized`、`ping`、`tools/list`、`tools/call`。

### 3.2 MCP Tools 清单

所有工具参数与返回值使用 `camelCase` JSON，日期统一 `YYYY-MM-DD`，时间统一 `HH:MM`。

#### 只读查询类

| 工具名 | 核心参数 | 返回内容与用途 |
| :--- | :--- | :--- |
| `get_schedule_range` | `startDate`, `endDate`（最多跨度 62 天） | 返回区间内全部 `weeklyFocus`、`dailyTasks`、`dailyMemos`、统计摘要，以及每日 08:00–22:00 之间的 `freeSlots`（可用空闲时段列表），用于外部 AI 避冲突排程。 |
| `search_schedule` | `query`, `startDate?`, `endDate?`, `limit?`（默认 30，上限 100） | 在 `weekly_focus`（标题/目标/备注）、`daily_task`（标题）与 `daily_memo`（正文）中执行 `LIKE` 关键词检索，按日期倒序返回匹配条目。 |
| `get_unfinished_items` | `beforeDate?`（默认今天）, `daysBack?`（默认 30）, `includeFocus?`, `includeTasks?` | 汇总指定日期之前尚未完成的周重点与日待办，供外部 AI 协助用户做每周清理与重新安排。 |

#### 写入变更类

| 工具名 | 核心参数 | 校验规则与副作用 |
| :--- | :--- | :--- |
| `upsert_weekly_focus` | `id?`, `weekStart`（自动归一化至周一）, `title`, `targetText?`, `statusNote?`, `isDone?` | 校验标题非空；自动递增 `sort_order` 与 `local_change_seq`。 |
| `upsert_daily_task` | `id?`, `taskDate`, `startTime`, `endTime`, `title`, `isDone?`, `allowOverlap?` | 复用 `core_schedule` 时间校验（`startTime < endTime`）；若 `allowOverlap != true` 且与同日未完成任务时间重叠，**拒绝写入并返回冲突任务列表**，引导 AI 改用 `freeSlots` 或显式确认。 |
| `upsert_daily_memo` | `id?`, `memoDate`, `content`, `reminderTime?` | 若提供 `reminderTime`，规范化为 `HH:MM`；若 `content` 末尾含 `@时间` 且未显式传 `reminderTime`，可按前端同等规则提取或保持原文一致。 |
| `toggle_item_done` | `entityType`（`"focus"` \| `"task"`）, `id`, `isDone` | 更新完成状态与 `updated_at`，写入 `local_change_seq`。 |
| `delete_item` | `entityType`（`"focus"` \| `"task"` \| `"memo"`）, `id` | 执行既有删除逻辑：删除业务行并写入 `sync_tombstone`（确保删除会同步到另一台设备），同时清理同日兄弟排序和去重提醒记录。 |

### 3.3 安全边界

- **禁止暴露高危系统接口**：MCP Server 不提供 `update_data_dir`、`restore_json_backup`、Google OAuth Token 读取、Google Drive 同步操作或 AI API Key 读取工具。
- **单次写入上限**：每次 Tool 调用仅操作单条实体，防止异常 Prompt 误操作清空全库。

---

## 4. 跨周 AI 复盘与 BYOK 模型接入规范（AI Review & BYOK）

### 4.1 零后端 AI 配置与凭据安全

1. **支持协议预设（Preset）**
   - `openai`：OpenAI 官方兼容格式（默认 `https://api.openai.com/v1`，默认模型建议 `gpt-4o-mini` 等）
   - `deepseek` / `custom_openai`：任意 OpenAI Chat Completions 兼容接口（覆盖 DeepSeek、Qwen、Gemini OpenAI 兼容端点、企业内部网关等）
   - `anthropic`：Anthropic Messages API（`/v1/messages`）
   - `ollama`：本机离线推理（默认 `http://127.0.0.1:11434/v1`，免 API Key）
2. **存储策略**
   - **非敏感配置**：存入 SQLite 本地 `settings` KV 表（前缀 `ai_`：`ai_provider`、`ai_base_url`、`ai_model`、`ai_custom_prompt`），**不加入 `SyncSnapshotV1`**，确保公司与家中两台电脑可独立选择不同模型（如公司用云端 API、家里用本地 Ollama）。
   - **API Key**：通过 `keyring` 存入系统钥匙串 / Windows 凭据管理器（service: `com.localschedule.app`, account: `ai_provider_api_key`），**绝不写入 SQLite 或任何配置文件**，也不向前端下发明文 Key（前端仅接收 `hasApiKey: boolean` 与脱敏尾号提示）。
3. **Rust 侧统一调用（`src-tauri/src/ai_client.rs`）**
   - 由 Rust 后端使用 `reqwest` 发起模型请求（超时 60s），彻底规避 WebView 跨域（CORS）限制与前端内存暴露 Key 的风险。

### 4.2 新增 Tauri Commands

- `get_ai_settings() -> AiSettingsSnapshot`（返回预设、Base URL、Model、是否已配置 Key、脱敏预览）。
- `save_ai_settings(input: SaveAiSettingsInput) -> AiSettingsSnapshot`（若 `apiKey` 为 `None` 则保留现有 Key；若传空字符串 `""` 则清除 Key）。
- `test_ai_connection() -> AiConnectionTestResult`（发送极简探活请求验证端点、模型名与鉴权）。
- `generate_ai_review(input: GenerateAiReviewInput) -> AiReviewResult`（输入 `startDate`, `endDate`, `style`: `"weekly"` | `"monthly"` | `"retrospective"`, `extraFocus?`）。

### 4.3 端内「跨周 AI 复盘」工作流与 UI 设计

#### 1. 导出与复盘弹窗升级（`src/components/ExportModal.vue`）
保留现有 `本周 Markdown` 与 `JSON 备份与恢复` 两个 Tab 完整功能与交互不变，新增第三个 Tab：**「AI 复盘」**：
- **时间范围选择**：快捷胶囊「本周」「近两周」「本月」「上月」+ 自定义起止日期。
- **复盘风格**：标准周报（汇报向）/ 深度复盘（个人反思向）。
- **确定性统计前置条**：在调用 AI 前即时展示本地聚合指标（周重点完成 `X/Y`、日待办完成 `A/B`、备忘沉淀 `N` 条），数据真实可核验。
- **Prompt 约束与防幻觉**：后端构造结构化事实上下文喂给模型，明确要求仅基于真实记录总结，禁止虚构未出现的会议或成果；输出固定 Markdown 四段式结构：
  1. 周期核心成果与执行概览
  2. 周重点目标达成对照与卡点分析
  3. 关键备忘与遗留待办梳理
  4. 下阶段聚焦建议
- **结果区操作**：支持实时查看生成的 Markdown、一键「复制 Markdown」、一键「保存为 `.md` 文件」（写入既有 `exports_dir`）。
- **未配置降级**：若未配置模型或 API Key，展示温和空状态卡片，点击「前往配置 AI 模型」直接打开 `SettingsModal` 并定位到 AI 设置区块；不影响纯本地导出使用。

#### 2. 设置弹窗增量设计（`src/components/SettingsModal.vue`）
沿用既有 Nordic Warm Paper 卡片与 `tokens.css` 整数阶梯规范，新增两个分组卡片：
1. **AI 模型设置（BYOK / 本地 Ollama）**：
   - 服务商预设下拉、Base URL 输入框、Model 输入框、API Key 密码框（已配置时显示占位符与「清除」按钮）、「测试连接」与「保存配置」按钮。
2. **本地 MCP 开放接口**：
   - 状态指示（`local-schedule-mcp` 可执行文件路径检测结果）。
   - 客户端配置一键复制：提供面向 Claude Desktop / Cursor / Antigravity 的标准 `mcpServers` JSON 片段（自动填充当前系统实际的二进制绝对路径），支持「一键复制配置」。
   - 简要说明文本：明确提示 MCP 仅在本机以标准输入输出方式运行，所有写入均受本地校验与云端自动同步保护。

---

## 5. 变更文件规划（Planned Files）

### 5.1 Rust 后端（`src-tauri/`）
- `src-tauri/Cargo.toml`：声明 `[[bin]] name = "local-schedule-mcp"`；确认依赖范围精简。
- `src-tauri/src/core_schedule.rs`：补充空闲时段计算 `compute_free_slots`、跨周查询与未完成项汇总结构、AI 配置/复盘 DTO。
- `src-tauri/src/data_store.rs`：开启 SQLite `WAL` + `busy_timeout`；新增 `query_schedule_range`、`search_schedule`、`query_unfinished_items`、`get_local_change_seq` 以及 `ai_*` settings 读写方法。
- `src-tauri/src/ai_client.rs`（新增）：`keyring` Key 读写、OpenAI 兼容 & Anthropic HTTP 请求封装、复盘 Prompt 组装与响应解析。
- `src-tauri/src/mcp_server.rs`（新增）：JSON-RPC 2.0 `stdio` 协议分发与 8 个 MCP Tools 参数校验和执行逻辑。
- `src-tauri/src/bin/local_schedule_mcp.rs`（新增）：独立 MCP 可执行入口。
- `src-tauri/src/commands.rs` & `src-tauri/src/lib.rs`：注册 AI 配置/复盘 Commands，启动外部 `local_change_seq` 轻量轮询同步与 UI 刷新桥接。
- `src-tauri/tauri.conf.json` & `.github/workflows/release.yml`：确保 macOS 与 Windows 发布产物包含 `local-schedule-mcp` 二进制。

### 5.2 前端（`src/`）
- `src/types/ai.ts`（新增） & `src/services/aiApi.ts`（新增）：AI 与 MCP 信息接口封装（含浏览器预览模式友好降级）。
- `src/stores/aiStore.ts`（新增）：管理 AI 设置、连接测试状态、复盘生成结果与 MCP 配置片段。
- `src/components/ExportModal.vue`：新增「AI 复盘」Tab 与结果预览/复制/导出。
- `src/components/SettingsModal.vue`：新增「AI 模型设置」与「本地 MCP 开放接口」配置卡片。

---

## 6. 里程碑与验证标准（Milestones & QA）

### 6.1 分阶段里程碑

- **M1：并发基座与本地 MCP Server**
  - 完成 SQLite WAL 改造与桌面端外部写入热刷新联动；完成 `local-schedule-mcp` 与全部 8 个 MCP Tools；通过 MCP Inspector / 真实客户端（Cursor / Antigravity / Claude Desktop）联调验证读写、冲突拦截与 Google Drive 同步触发。
- **M2：BYOK 安全配置与跨周 AI 复盘**
  - 完成 `keyring` Key 管理、`ai_client.rs`（覆盖 OpenAI 兼容 + Anthropic + Ollama）及 `ExportModal` / `SettingsModal` 界面联调。
- **M3：双端打包与回归验收**
  - 完成 macOS（确认零额外字体回归且包含 `local-schedule-mcp`）与 Windows x64 构建验证，全量前后端单测通过。

### 6.2 验收标准

1. **Rust 自动化测试**：`cargo test --manifest-path src-tauri/Cargo.toml --locked` 全量通过，重点覆盖：
   - `compute_free_slots` 边界与跨时段合并单测；
   - `upsert_daily_task` 冲突拦截与 `allowOverlap` 放行单测；
   - `DataStore` WAL 模式下双连接并发读写测试与 `local_change_seq` 联动验证；
   - MCP JSON-RPC `initialize` / `tools/list` / `tools/call` 协议回环测试；
   - `ai_client` 请求构造与错误映射测试（mock HTTP，不依赖外网 Key）。
2. **前端验证**：`npm run typecheck`、`npm test`、`npm run build` 全部通过（且 macOS 产物中 `.woff2` 保持为 0）。
3. **端到端实测**：
   - 在桌面端后台常驻状态下，通过外部 AI 客户端调用 MCP 写入一条带 `@时间` 的备忘与一条待办，主界面在 2 秒内自动刷新显示，4 秒后自动同步至 Google Drive，且到点正常弹出系统通知。
   - 使用本地 Ollama 或云端 API Key 生成本周与近两周 AI 复盘，内容准确引用本地数据并成功导出 Markdown。
