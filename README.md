# 本地日程 · LocalSchedule

轻量级本地日程管理桌面客户端（支持 **macOS + Windows**），基于 **Tauri 2 + Vue 3 + TypeScript + Pinia + SQLite (`rusqlite`)** 构建。坚持 Local-First 本地优先存储，同时支持可选的 Google 账号登录与个人 Google Drive 云盘自动同步。

## 核心特性（v0.9.0）

- **持续集成（v0.9.0）**：分支推送和 PR 自动检查版本、前端、Rust、MCP 与同步回归。手动运行 CI 时可选择双端无签名编译。

- **并发与稳定性（v0.8.3）**
  - 桌面端通过 SQLite `data_version` 识别其他连接的提交。MCP 写入后，即使桌面端在下次轮询前也保存了数据，界面仍会刷新。
  - MCP 新增、编辑和跨天改期在同一写事务内校验时段并保存，保留 `allowOverlap` 和冲突时的空闲时段建议。
  - Google Drive 写入先创建独立快照，再复核和清理旧文件。并发上传可能暂时产生多个同名文件，下一次同步会发现并合并它们。建议所有设备都升级，旧版客户端仍可能原地覆盖文件。

- **数据安全修复（v0.8.2）**
  - 在同一 SQLite 读事务中导出所有日程、设置、删除记录和变更序号，避免把导出期间的 MCP 新写入误标为已同步。
  - 首次同步探测只读取云端文件。清理重复快照时，所有副本必须成功读取、合并并上传，删除前还会复核副本版本。
  - 修改数据目录时，请选择空目录的绝对路径。客户端会复制数据库、导出文件和备份，验证新库后再切换配置。原目录会保留迁移时的副本，此后的修改只写入新目录。手动指定了 MCP 的 `--data-dir` 时，请同步修改该路径。

- **本地 MCP 开放接口（v0.8.0）**：
  - **Workspace 拆分与 Sidecar 自动打包**：将 SQLite 数据仓储与同步核心抽离为共享 `crates/schedule-core`，新增独立 `crates/local-schedule-mcp` 二进制并由 `scripts/build-mcp-sidecar.mjs` 随桌面端自动打包为 Sidecar（macOS / Windows）。
  - **标准 MCP (`stdio`) 协议与 12 个日程工具**：兼容协议版本 `2025-03-26` / `2024-11-05`，暴露日程区间与 `08:00–22:00` 空闲时段（`freeSlots`）查询、关键词检索、未完成汇总、跨周目标列表，以及周重点/日待办/日备忘/跨周目标的读写与局部更新、跨天改期、完成切换和带墓碑保护的删除；排程默认开启时段防冲突校验。
  - **SQLite WAL 并发与外部变更实时感知**：数据库启用 `WAL` 模式与 `busy_timeout=5000`，桌面端每 1.5 秒检查 `PRAGMA data_version`，Agent 写入后界面自动刷新并触发 Google 云盘同步；目录迁移使用 SQLite 在线备份并与 MCP 写入互斥。
  - **一键接入本地 Agent**：在「设置 → 本地 MCP 开放接口」中可实时检测 Sidecar 状态并一键复制标准 `mcpServers` 配置 JSON，直接接入 Claude Desktop、Cursor、Codex、Claude Code 等本地 Agent。
- **暖纸手账空间重构、跨周目标与弹性焦点流（v0.7.0）**：
  - **双区暖纸手账空间（`EditorialSpine`）**：取消传统顶部通栏，改为左侧可收折手账书脊（撕页式今日日期牌、跨周目标卡片组、云同步状态与导出/设置入口，双层常驻 DOM 交叉过渡）+ 右侧纯粹暖纸画布，保留周/日视图切换与 `5天 / 7天` 视图切换。
  - **跨周目标常驻与四态生命周期（`PersistentGoal`）**：支持纯文本速记（如 `精读三篇论文 0/3 @12/25`），点击卡片左侧进度环直接 `+1` 推进，点击卡片原地展开编辑标题/预期节点/备注/步数与切换「进行中 / 暂搁 / 已完成 / 已放弃」四态；右侧归档抽屉（`GoalArchiveDrawer`）支持分类查看、一键恢复与删除，状态变更接入 5 秒撤销队列，周报 Markdown 导出同步附带进行中的跨周目标。
  - **60fps 弹性焦点列周流与时间密度微光轨**：每周日期列采用 `flex-grow` 弹性过渡，当前焦点日自动展宽为 `2.35×` 主页并内嵌今日实时时间线；列头下方嵌入 `08:00–22:00` 全天时间密度微光轨，直观映射各日待办占用与完成分布。
  - **跨天拖拽改期与底部悬浮快捕岛（`QuickCaptureIsland`）**：支持将日待办卡片跨日期列直接拖拽改期；底部悬浮快捕岛支持 `/` 或 `Cmd/Ctrl + J` 快捷聚焦，自动识别 `目标：...`（跨周目标）、`· ...` / `- ...`（日备忘，含 `@时间` 提醒）与时间段/纯标题（日待办）并录入当前焦点日。
  - **SQLite Schema v5 与向后兼容跨端同步**：本地数据库升级至 Schema v5（`persistent_goal` 表与 `'goal'` 墓碑记录），`SyncSnapshotV1` 新增 `persistentGoals` 字段并兼容旧版快照。
- **自动更新发布原子化与客户端错误诊断修复（v0.6.4）**：
  - 修复 GitHub Actions 发版流水线（`.github/workflows/release.yml`）因 `releaseDraft: false` 导致单端先行曝光且缺少 `latest.json` 时阻断全部旧版本更新的问题：改为先创建 Draft Release 汇聚双端产物，再生成并上传 `latest.json`，最后原子切换为正式版。
  - 更新清单生成器（`scripts/generate-latest-json.mjs`）改用 Release ID 与资产 API 拉取 `.sig` 并生成规范 Tag 下载 URL，彻底规避 Draft 阶段的 `untagged-*` 链接问题。
  - 修复前端更新器（`src/stores/updaterStore.ts`）对 Tauri 字符串异常的吞错问题，准确区分并展示远端清单不可用（404）、签名校验失败与网络超时原因。
- **Google OAuth 登录稳定性与状态判定修复（v0.6.3）**：
  - 换取令牌后优先从随响应返回的 `id_token` 解析账号信息并落盘 `refresh_token`，避免 `openidconnect.googleapis.com/v1/userinfo` 网络异常直接阻断登录或重登。
  - 修复登录/重登遇到网络异常或取消时被误判为「授权已过期（`auth_expired`）」的问题，并展开 `reqwest` 底层网络错误链以明确诊断连接根因。
- **macOS 安装包裁剪与跨端同步防覆盖修复（v0.6.2）**：
  - 构建期在 macOS 目标下自动排除 Windows 专用离线字体分片（`@fontsource-variable/*`），macOS 客户端零额外字体包体；Windows 端保持离线可变字体完整打包。
  - 跨设备同步写入本地前在数据库事务内校验 `local_change_seq` 乐观锁，若同步网络请求期间有新保存的备忘或日程则回滚并重合并重试，防止被旧合并快照覆盖。
- **双端最佳字体与紧凑整数排版（v0.6.1）**：
  - 遵循「展现即最佳」原则，针对系统渲染引擎差异采用双端各自最优方案：macOS 原生 `SF Pro Text` + `PingFang SC` + `SF Mono`；Windows 按需离线打包 `Inter Variable` + `Noto Sans SC Variable`（思源黑体可变版，彻底替代微软雅黑 `700` 粗黑断崖）+ `Cascadia Mono`。
  - 全站清零 `.5px` 非整数字号与中文负字距，启用 `font-synthesis-weight: none` 禁用伪粗体，周重点标题以 `14px / Medium 500` 清秀呈现，待办、备忘与时间胶囊层次分明。
- **Google 账号登录与 Google 云盘自动同步（v0.6.0）**：
  - **可选登录与零后端隐私**：遵循 RFC 8252 系统浏览器 OAuth 2.0 + PKCE（S256）+ Loopback 回调登录，凭据安全存入系统钥匙串 / Windows 凭据管理器（`keyring`）；仅申请最小权限 `drive.appdata`，数据保存在个人 Google Drive 隐藏空间 `appDataFolder`（`local-schedule-sync-v1.json`），不访问任何其他网盘文件。
  - **全自动跨端对账与防误删**：基于数据库 Schema v4 + 删除墓碑（`sync_tombstone`）+ 确定性 UTC LWW 合并引擎，支持启动 3 秒静默同步、编辑停顿 4 秒防抖推送、后台定时轮询、窗口聚焦唤醒与退出 3 秒刷盘；本地变更写入前自动生成最多保留 5 份的 `pre-sync-*.json` 安全备份。
  - **首次冲突策略与托盘协同**：双端均有数据时弹出首次同步策略弹窗（智能合并 / 覆盖本地 / 覆盖云端），托盘右键菜单支持一键「立即同步」；断网或未登录时纯本地能力完全不受影响。
- **宽裕展示尺寸与三层设计感排版（v0.5.1）**：
  - 默认窗口扩展至 `1440×860`、周流容器扩展至 `1680px` 并强化 5 天/7 天网格保底列宽，减少日常折行。
  - **周重点 / 日待办 / 日备忘**建立鲜明视觉层次：周重点采用暖象牙置顶条与带状态点胶囊，日待办采用微浮雕细边卡片与左侧语义色条（完成态转为鼠尾草绿柔底），日备忘统一以灰蓝中点 `·` 呈现轻量纸面手记质感。
  - 备忘输入支持 **`- ` 自动转换为 `· `**（兼容全角 `－ ` 与历史 `-` / `•` 符号，IME 中文输入安全）。
- **备忘 `@时间` 定时提醒与系统桌面通知**：
  - 备忘支持 `· 开会@9:00`、`- 评审 @14.30` 等 `@时间` 语法设置提醒（自动忽略 `@人名` / `@邮箱` 等非时间内容），并以时间徽标展示；待办和备忘均支持在桌面端通过系统原生横幅通知提醒（已完成的待办自动跳过）。
  - 在「设置 → 提醒与托盘」中可自定义提前提醒分钟数（准点 / 5 / 10 / 15 / 30 分钟快捷预设或 0–1440 分钟自定义）并发送测试通知。
- **系统托盘与后台常驻**：
  - 桌面端支持系统托盘 / 菜单栏图标常驻，支持「关闭窗口时最小化到托盘」，关闭主窗口后仍在后台轮询触发定时提醒，并可通过托盘菜单快速显示窗口或退出应用。
- **Nordic Warm Paper 浅色界面与精致品牌图标**：
  - 采用温润纸感浅色系（`#F6F5F1` 画布 + 纯白浮起卡片 + 雾霭灰蓝、鼠尾草绿与暖琥珀低饱和三色语义搭配），顶栏毛玻璃分段控件与周/日完成度微型进度条。
  - 全套跨平台应用图标遵循 macOS HIG Squircle 安全区与 Windows 多尺寸图层规范（`16–256px` `.ico` / `.icns`）。
- **多周流式周视图（未来周在上、过去周在下）**：
  - 默认展示下周、本周、上周共 3 周（未来周硬上限为 1 周，启动即聚焦本周），支持向底部加载更早历史周。
  - **周末折叠与自适应展宽**：默认聚焦周一至周五，列宽更充裕；最右侧保留竖向「周末」窄提示条（带周末记录数徽标），支持点击单独展开某一周或顶栏一键切换 `5天 / 7天`（周末当天自动展开本周）。
  - 待办区与备忘区水平虚线横跨全部可见列严格对齐。
- **单日精读日视图**：点击任意日期列头下钻至日视图，查看当日任务完成进度，文档化编辑日程与备忘。
- **纯文档化交互、拖拽排序与绿色完成态**：
  - **点击空白处自动预填**：待办与周重点自动预填 `【】`，备忘自动预填 `· `（输入 `- ` 亦会自动转为 `· `）；未输入内容直接失焦或 `Esc` 静默收起。
  - **严格双击原地单行编辑**：双击任意待办、备忘或周重点直接原地变为单行文本，`Enter` / 失焦保存，`Esc` 还原，清空后按 `Enter` 删除并进 5 秒撤销队列。
  - **完成态与鼠标拖拽排序**：待办与周重点支持点击复选框或悬停完成按钮标记完成（鼠尾草绿填充勾选 + 文字时间删除线置灰），支持指针拖拽调整周重点、待办与备忘顺序并持久化至 SQLite。
  - **提交时再校验与点分时间**：输入过程完全静音（无实时爆红与预览跳动），仅在提交非法格式时轻提示，统一语法支持：
    - **日待办**：`【】9-10｜周会`、`【x】10:30-11:30|评审`、`10.30-11.45｜沟通`（支持半角 `|` / 全角 `｜`、`：` / `.` / `－`），按起始时间自动排序。
    - **日备忘**：`· 会议纪要与跟进` 或 `· 会议提醒@14:30`（支持 `· ` / `- ` / `－ ` 开头，输入 `- ` 自动转为 `· `，可选 `@时间` 设置提醒）。
    - **周重点**：`【】任务名 @目标时间 - 状态备注`（也支持 `（时间）` 与 `//备注`）。
- **本地存储、导出与跨端自动更新**：
  - SQLite 单文件存储（macOS 默认 `~/Documents/本地日程/data.sqlite`，Windows 默认 `%USERPROFILE%\Documents\本地日程\data.sqlite`），支持修改数据目录并自动搬迁。
  - 支持导出结构化周报形态的 Markdown 文档、全量 JSON 备份以及覆盖式 JSON 恢复。
  - 内置 `tauri-plugin-updater` 自动检查与原地更新（支持 macOS 与 Windows NSIS 客户端），推送 `v*` 标签由 GitHub Actions 自动双端编译发布。

## 目录结构

```text
.
├── .github/workflows/  # GitHub Actions 自动构建与 Release 发布工作流
├── crates/             # Rust Workspace 共享核心（schedule-core）与本地 MCP 服务（local-schedule-mcp）
├── scripts/            # MCP Sidecar 构建脚本（build-mcp-sidecar.mjs）与 macOS 本地升级脚本（upgrade-mac.sh）
├── src/                # Vue 3 + TypeScript + Pinia 前端源码
│   ├── core/           # 日期计算、时间/备忘与跨周目标语法解析、Markdown 导出及单元测试
│   ├── services/       # Tauri 命令调用与浏览器 LocalStorage 预览适配层
│   ├── stores/         # Pinia 多周与跨周目标状态管理、同步/更新状态及集成测试
│   ├── composables/    # 指针拖拽排序等前端交互组合式函数
│   ├── components/     # 左侧手账书脊、跨周目标与归档抽屉、悬浮快捕岛、周/日视图与弹窗
│   └── styles/         # 设计令牌与基础样式
├── src-tauri/          # Tauri 2.x Rust 后端（命令层、托盘/提醒、云盘同步、自动更新与 Sidecar 集成）
├── docs/               # 设计文档与迭代规格说明（含 docs/specs/）
└── temp/               # 本地测试报告与临时文档目录（不纳入 Git 追踪）
```

## 快速开始

### 1. 浏览器界面预览

```bash
npm install
npm run dev
```

访问 `http://localhost:1420` 即可完整预览与交互（自动使用 `localStorage` 持久化并预置示例数据）。

### 2. 类型检查、单元测试与前端构建

```bash
npm run typecheck
npm test
npm run build
```

Rust 工作区测试需要先准备 MCP 可执行文件，部分模拟服务测试需要本机回环端口。

```bash
node scripts/check-versions.mjs
npm run build:mcp
node scripts/test-mcp-stdio.mjs
cargo test --workspace --locked
```

#### 持续集成与发布

[CI](.github/workflows/ci.yml) 使用只读权限，不需要 Google 凭据或签名密钥。分支推送和 PR 会并行执行以下检查，同一事件和分支的新提交会取消旧任务。

- Linux 运行版本检查、前端测试、类型检查、生产构建、核心 Rust 测试及 MCP 独立进程测试。后者在 `temp/` 中创建临时库，退出时清理。
- Windows 运行整个 Rust 工作区测试，覆盖桌面同步、OAuth 模拟服务和 SQLite 迁移。Clippy 检查项目代码，普通警告不阻塞。Rustfmt 暂时只报告历史格式差异。
- 在 Actions → CI → Run workflow 勾选 `desktop`，会增加 macOS 测试，并在两端执行 `tauri build --no-bundle`。日常 CI 不上传安装包。
- 可在主分支规则中将 `CI required` 设为必需检查。任一必跑任务失败、取消或跳过时，汇总检查不会通过。工作流本身不会修改仓库保护设置。
- [发版工作流](.github/workflows/release.yml) 独立处理版本标签，创建草稿前校验版本，两端重复执行测试及 MCP 进程验证，完成签名、打包与更新清单发布。

### 3. macOS 桌面应用运行与本地升级（需 Rust 工具链）

如需在本地开发调试 Google 登录与云盘同步，可在项目根目录创建 gitignored 的 `.env.local` 或 `src-tauri/.oauth.local.json` 配置桌面端 OAuth 凭据（`GOOGLE_OAUTH_CLIENT_ID` / `GOOGLE_OAUTH_CLIENT_SECRET`）。

```bash
npm run tauri dev
npm run tauri build
npm run upgrade:mac   # 编译并原地覆盖 /Applications/本地日程.app
```

### 4. Windows x64 构建与自动发布

- 本地调试构建：需安装 Rust MSVC 工具链、Visual Studio C++ Build Tools 与 WebView2，执行 `npm run build:windows` 生成简体中文 `currentUser` 模式 NSIS 安装包。
- 自动发版：在 GitHub 仓库 Secrets 中配置 `GOOGLE_OAUTH_CLIENT_ID`、`GOOGLE_OAUTH_CLIENT_SECRET` 与 `TAURI_SIGNING_PRIVATE_KEY` 后，推送 `v*` 标签（如 `git tag v0.8.0 && git push origin v0.8.0`）触发 `.github/workflows/release.yml` 并行打包 macOS 与 Windows 产物及签名清单 `latest.json`。
