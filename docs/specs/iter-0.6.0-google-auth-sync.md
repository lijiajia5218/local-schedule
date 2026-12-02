# iter-0.6.0 技术规格说明书：Google 账号登录与 Google 云盘自动同步

> **迭代编号**：`iter-0.6.0`（目标发版：`v0.6.0`）
> **迭代分支**：`iter-0.6.0`（基于 `main` / `v0.5.1` `3cfab80`）
> **适用平台**：macOS + Windows 桌面客户端（Tauri 2 + Vue 3 + TypeScript + Pinia + SQLite）
> **文档状态**：In Progress（OAuth 凭据已就绪，按 M1–M5 推进开发中）

---

## 1. 迭代概览与目标（Overview & Goals）

### 1.1 迭代背景与痛点

截至 `v0.5.1`，**本地日程（LocalSchedule）** 已具备多周流式周视图、单日精读日视图、纯文档化编辑、拖拽排序、备忘 `@时间` 与自动圆点列表、桌面提醒及系统托盘常驻能力，并完成了宽屏布局与排版细节优化。但当前全部数据仅存储在单机本地 `data.sqlite` 中，用户在多台电脑（如公司 Mac + 家中 Windows 台式机）之间切换使用时：

- 日程、周重点与备忘无法自动保持一致；
- 仅能依赖手动导出/导入 JSON 备份迁移，操作繁琐且极易产生版本遗漏或互相覆盖；
- 换机或重装系统后存在数据孤岛风险。

### 1.2 核心目标

1. **支持 Google 账号安全登录**：桌面客户端通过符合 RFC 8252 的系统浏览器 OAuth 2.0 + PKCE（S256）+ Loopback 回调流程完成 Google 账号验证，并将凭证安全存入操作系统钥匙串/凭据管理器。
2. **基于 Google Drive 实现跨端自动同步**：利用用户个人 Google Drive 的应用专属隐藏空间（`appDataFolder`）存储结构化日程同步快照，实现启动同步、变更防抖推送、后台定时拉取、窗口唤醒同步与手动一键同步。
3. **保持 Local-First 纯本地优先体验**：不引入自建业务后端、不强制登录；未登录或离线状态下全部本地功能与读写体验与 `v0.5.1` 完全一致。
4. **可预期的冲突解决与零静默丢失**：基于记录级 LWW（Last-Write-Wins, UTC）+ 墓碑表（`sync_tombstone`）+ Drive 乐观并发控制实现跨端删除传播与确定性合并，并在高风险操作前自动保留本地安全快照。

### 1.3 非目标（Non-Goals）

为控制迭代边界与复杂度，本迭代明确**不涵盖**以下能力：

- **不自建后端服务器或账号体系**：不维护中心化用户数据库、中转代理服务器或同步服务端。
- **不强制用户登录**：用户可永久在纯离线本地模式下使用，登录入口为可选增强能力。
- **不直接对接 Google Calendar API**：本迭代使用 Google Drive `appDataFolder` 同步应用自身的周重点、日待办与日备忘数据模型，不双向读写 Google 日历事件。
- **不支持多账号同时在线或团队共享协作**：同一时间客户端仅绑定一个活跃 Google 账号；不做多人实时协同编辑（CRDT/OT）。
- **不开放用户可见 Drive 普通文件夹文件编辑**：数据存入 `appDataFolder` 隐藏专属空间，防止用户在网盘根目录误删或误改 JSON 导致同步损坏。
- **浏览器预览模式不承载真实 OAuth/云盘同步**：`npm run dev` 下非 Tauri 浏览器预览模式仍使用 `localStorage` 模拟本地数据，仅提供状态说明与占位提示。

### 1.4 设计原则

1. **Local-First（本地优先）**：所有 UI 读写仍直接落盘本地 SQLite，同步引擎在后台异步工作，网络抖动绝不阻塞日程编辑与提醒调度。
2. **Zero-Backend Privacy（零后端隐私保护）**：客户端直接与 Google OAuth / Drive API 通信，应用仅申请 `drive.appdata` 与基础身份信息，无法读取或修改用户 Google Drive 中的任何其他文档与照片。
3. **Minimal Privilege（最小权限）**：不申请 `drive.file` 或 `drive` 全盘权限。
4. **Eventual Consistency（跨端最终一致）**：macOS 与 Windows 端使用同一套标准化 UTC 时间戳与确定性合并函数，任意顺序同步收敛至一致状态。

---

## 2. 用户场景与交互流程（User Flows & UX Spec）

### 2.1 核心用户场景

#### 场景 A：首次登录并触发首次同步

用户点击顶栏「登录同步」或「设置 → 账号与 Google 云盘同步 → 使用 Google 账号登录」：

1. 客户端在本地开启临时回环监听并拉起系统默认浏览器进入 Google 授权页。
2. 授权成功后浏览器展示中文完成提示页并自动引导用户回到客户端（客户端主动唤起主窗口聚焦）。
3. 客户端立即检查该 Google 账号对应的 `appDataFolder` 中是否存在同步文件：
   - **分支 1：本地无业务数据（或仅空白库）且云端已有快照** -> 自动直接从云端拉取并写入本地 SQLite，刷新界面并轻提示「已从 Google 云盘同步 N 条日程记录」。
   - **分支 2：本地有业务数据且云端无快照** -> 自动将本地数据首次上传至 Google 云盘，轻提示「已将本地日程备份至 Google 云盘」。
   - **分支 3：本地与云端均存在非空业务数据** -> 弹出 **首次同步策略确认弹窗（`FirstSyncModal.vue`）**，展示本地与云端记录概览（周重点数、日待办数、日备忘数、云端最近更新时间），提供三种策略：
     1. **智能合并（推荐）**：按记录级 LWW 自动合并两端所有不冲突内容，保留较新修改。
     2. **以云端覆盖本地**：清空本地日程数据并以云端快照替换（本地数据将先自动备份至 `<data_dir>/backups/`）。
     3. **以本地覆盖云端**：以当前本地数据覆盖云端快照并写入新修订版本。
   - **安全保障**：无论选择哪种策略，执行首次同步写库前均自动生成一份本地安全备份 `pre-sync-<timestamp>.json`。

#### 场景 B：日常跨端自动同步

- **启动同步**：应用冷启动后延迟 `3s`（避免阻塞首屏与提醒初始化）自动执行一次静默 Pull + Merge + Push。
- **编辑防抖推送**：用户在周视图或日视图新增、编辑、勾选完成、拖拽排序或删除条目并落盘后，同步引擎启动 `4s` 防抖计时器；若连续编辑则重置计时器，停止操作 `4s` 后自动合并推送。
- **后台定时拉取**：即使窗口关闭最小化到系统托盘（`close_to_tray = true`），后台仍每 `300s`（5 分钟，可在设置中调整）轮询一次远端变化，发现远端有更新则静默拉取并写入 SQLite，同时触发本地备忘提醒重算与前端刷新。
- **窗口聚焦拉取**：用户从其他设备切换回本客户端（窗口重新获得焦点 / 从托盘恢复显示）且距离上次同步超过 `30s` 时，自动执行一次增量检查。
- **手动立即同步**：用户可在顶栏账号同步弹出面板、设置弹窗或系统托盘右键菜单点击「立即同步」，触发前先落盘待提交的 5 秒撤销删除队列（`flushPendingDeletes()`）。
- **退出前刷盘**：若存在尚未上传的本地变更（`local_change_seq > last_synced_seq`），触发退出流程时尽力执行一次最长 `3s` 超时的同步刷盘，超时不阻止应用退出，待下次启动继续同步。

#### 场景 C：离线编辑与弱网恢复

- 当设备断网或 Google API 不可达时：
  - 所有日程增删改查照常写入本地 SQLite，`local_change_seq` 持续递增。
  - 顶栏同步胶囊切换为离线态（「离线 · 待同步」或仅显示离线图标提示），不弹出干扰式错误模态框。
  - 网络恢复后（下次防抖、窗口聚焦或定时轮询触发时），自动合并本地离线期间的全部变更与云端最新状态，同步完成后恢复「已同步」状态。

#### 场景 D：登录态失效与重新验证

- 若用户主动在 Google 账号安全中心撤销了应用授权，或长时间未使用导致 Refresh Token 失效（Google 返回 `invalid_grant`）：
  - 本地数据与离线编辑能力**完全保留不受影响**；
  - 顶栏状态胶囊切换为琥珀色警告态「需要重新登录」，弹出一次非阻断 Toast 提示；
  - 点击「重新登录 Google」完成重授权后，若登录为同一账号（`sub` 匹配），直接续传本地积累的离线变更。

#### 场景 E：退出登录与切换账号

- **退出登录**：用户在弹出面板或设置中点击「退出登录」，确认后：
  - 尽力调用 Google Token 撤销接口（失败不阻断）；
  - 清除系统钥匙串中的固定凭据条目（`google_oauth_credentials`）与本地 `sync_state` 中的当前账号绑定字段（`account_sub` / `account_email` / `account_name` / `account_avatar_url`）及远端同步游标（`remote_file_id` / `remote_md5` / `remote_modified_time` / `remote_version` / `remote_revision`），**保留 `last_synced_account_sub`** 直到下一次登录账号确认首次同步；
  - **保留当前本地 SQLite 中的全部日程数据**，客户端平滑回退至纯本地未登录状态。
- **切换账号安全校验**：若用户登出后再次登录**另一个 Google 账号（`new_sub != last_synced_account_sub`）**，且本地存在日程数据，前端明确提示「检测到切换至新 Google 账号，是否将当前本地日程并入新账号或先清理本地数据」，防止不同账号数据意外混串。

### 2.2 界面入口与视觉规范（遵循 Nordic Warm Paper 风格）

沿用 `src/styles/tokens.css` 语义色彩（雾霭灰蓝 `#4B637D`、鼠尾草绿 `#4F8A6E`、暖琥珀 `#C48A3A`、纸感表面 `#FAF9F6`）：

1. **顶栏状态胶囊（`src/components/AppTopBar.vue`）**
   - 放置在 `action-group` 内「导出」「设置」左侧，采用紧凑圆角胶囊设计，适配 `v0.5.1` 的 `AppTopBar.vue` 布局与 `1440×860`（最小 `1024×660`）窗口宽度，不影响周/日切换与导航宽度：
     - **未登录**：浅描边胶囊「登录同步」（云朵/用户图标），点击直接弹出 `AccountSyncPopover.vue`（或一键发起登录）。
     - **登录中**：胶囊显示转圈状态「授权中…」及取消入口。
     - **已登录 · 已同步**：显示 Google 头像缩略圆标（加载失败降级为首字母圆标）+ 鼠尾草绿小圆点。
     - **已登录 · 同步中**：旋转同步图标 +「同步中」。
     - **已登录 · 离线 / 待同步**：灰蓝/暖琥珀提示点 +「待同步」或「离线」。
     - **已登录 · 授权过期 / 异常**：暖琥珀感叹徽标 +「重连」。
2. **账号与同步弹出面板（`src/components/AccountSyncPopover.vue`）**
   - 点击顶栏账号胶囊展开（样式对齐 `AppTopBar.vue` 现有的 `.syntax-popover`）：
     - 未登录态：简明说明「登录后将通过个人 Google 云盘加密专属空间自动同步多端日程」，提供主按钮「使用 Google 账号登录」。
     - 已登录态：显示账号头像、昵称、邮箱、当前状态文案、最近同步时间（如 `刚刚` / `3 分钟前`）、本机设备名；操作区提供「立即同步」「同步设置」「退出登录」。
3. **设置弹窗扩展（`src/components/SettingsModal.vue`）**
   - 在现有「运行模式横幅」下方、「备忘提醒与窗口行为」上方新增「账号与 Google 云盘同步」卡片（`.sync-card`，风格与 `.reminder-card`、`.update-card` 统一）：
     - 账号绑定信息与登录/重连/退出按钮；
     - 开关：「开启自动同步」（默认开启）；
     - 同步间隔选择（1 分钟 / 5 分钟默认 / 15 分钟）；
     - 状态详情：云端文件状态、上次同步时间、本地待同步变更数、错误详情（如有）；
     - 操作按钮：「立即同步」「查看本地同步前备份目录」（调用专用白名单命令 `open_sync_backups_dir` 打开 `<data_dir>/backups/`）。
   - **运行模式横幅动态适配**：
     - 桌面端未登录：`桌面本地 SQLite 模式`
     - 桌面端已登录：`桌面本地 SQLite + Google 云盘同步`
     - 浏览器预览模式：`浏览器预览模式（LocalStorage 持久化，登录同步仅桌面端可用）`
4. **系统托盘菜单扩展（`src-tauri/src/lib.rs`）**
   - 在托盘右键菜单中（`show` 之后、`check_update` 之前）新增 `sync_now` 菜单项（「立即同步」）：
     - 已登录时可用，点击触发一次后台同步，完成后按需更新状态事件；未登录时点击则显示主窗口并打开设置/登录引导。

### 2.3 浏览器预览模式降级策略

当 `isTauriRuntime()` 为 `false`（即 `npm run dev` 在浏览器中预览调试）时：

- `syncApi` 提供受控降级实现：`getSyncStatus()` 返回 `supported: false` 的未登录态；
- 设置弹窗与弹出面板明确提示「Google 账号登录与云盘自动同步仅桌面客户端可用」，不报错、不阻塞本地 `localStorage` 预览体验。

---

## 3. Google 账号认证技术方案（Google OAuth 2.0 + PKCE）

### 3.1 协议选型

桌面原生客户端严禁使用内嵌 WebView 拦截 Google 登录页（Google 已禁止 Embedded WebView 进行 OAuth 登录）。本迭代严格遵循 **RFC 8252（OAuth 2.0 for Native Apps）**：

- **授权流程**：Authorization Code Flow + **PKCE（Proof Key for Code Exchange, `code_challenge_method=S256`）**
- **回调方式**：Loopback IP Interface Redirection，临时监听 `http://127.0.0.1:<ephemeral_port>/oauth/callback`（端口绑定 `127.0.0.1:0`，由操作系统分配空闲端口，避免端口冲突）
- **浏览器调起**：通过 `tauri-plugin-opener` 调用系统默认浏览器打开 Google 授权 URL

### 3.2 OAuth Endpoints 与最小权限 Scopes

- **授权端点**：`https://accounts.google.com/o/oauth2/v2/auth`
- **令牌交换与刷新端点**：`https://oauth2.googleapis.com/token`
- **用户信息端点**：`https://openidconnect.googleapis.com/v1/userinfo`
- **令牌撤销端点**：`https://oauth2.googleapis.com/revoke`
- **申请 Scopes（空格分隔）**：
  1. `openid`
  2. `email`
  3. `profile`
  4. `https://www.googleapis.com/auth/drive.appdata`

> **权限说明**：`drive.appdata` 仅允许读写本应用在 Google Drive 隐藏区域 `appDataFolder` 创建的数据，应用完全无权列举、读取或修改用户个人网盘中的任何文件。

授权请求核心参数：
- `response_type=code`
- `client_id=<GOOGLE_OAUTH_CLIENT_ID>`
- `redirect_uri=http://127.0.0.1:<port>/oauth/callback`
- `scope=openid email profile https://www.googleapis.com/auth/drive.appdata`
- `code_challenge=<base64url(sha256(code_verifier))>`
- `code_challenge_method=S256`
- `state=<random-32-byte-base64url>`
- `access_type=offline`（确保获取 `refresh_token`）
- `prompt=consent select_account`（支持用户明确选择账号并保证返回 `refresh_token`）

### 3.3 完整认证时序图

```mermaid
sequenceDiagram
    actor User as "用户"
    participant UI as "Vue 前端 (syncStore)"
    participant Rust as "Rust 后端 (google_auth)"
    participant Keyring as "OS 钥匙串 (Keychain / CredMgr)"
    participant Browser as "系统默认浏览器"
    participant Google as "Google OAuth / UserInfo"

    User->>UI: "点击「使用 Google 账号登录」"
    UI->>Rust: "invoke('start_google_login')"
    Rust->>Rust: "生成 code_verifier, code_challenge(S256) 与 state"
    Rust->>Rust: "绑定 127.0.0.1:0 临时 HTTP 回调服务"
    Rust->>Browser: "通过 opener 打开 Google 授权 URL"
    Rust-->>UI: "进入 authenticating 状态"

    User->>Browser: "选择 Google 账号并同意授权"
    Browser->>Google: "提交授权确认"
    Google-->>Browser: "302 重定向至 http://127.0.0.1:port/oauth/callback?code=...&state=..."
    Browser->>Rust: "GET /oauth/callback"
    Rust->>Rust: "校验 state 匹配并提取 code，关闭临时监听"
    Rust-->>Browser: "返回中文授权成功 HTML 页（提示可关闭标签页）"

    Rust->>Google: "POST /token (code + code_verifier + client_id + client_secret)"
    Google-->>Rust: "返回 access_token, expires_in, refresh_token, id_token"
    Rust->>Google: "GET /userinfo (Bearer access_token)"
    Google-->>Rust: "返回 sub, email, name, picture"

    Rust->>Keyring: "安全写入 refresh_token (service=com.localschedule.app)"
    Rust->>Rust: "内存缓存 access_token，SQLite 写入账号公开资料"
    Rust->>Rust: "前置并聚焦主窗口 (show_main_window)"
    Rust-->>UI: "emit('auth-state-changed') 通知账号就绪"
    UI->>Rust: "触发首次同步检查与策略执行"
```

### 3.4 认证异常处理

| 异常情形 | 触发条件 | 处理策略 |
| --- | --- | --- |
| 用户拒绝授权 | 回调参数含 `error=access_denied` | 返回浏览器友好中文页，关闭监听，前端恢复 `signed_out` 并轻提示「已取消 Google 账号登录」 |
| 回调参数伪造/不匹配 | `state` 不一致或缺少 `code` | 拒绝交换 Token，返回 400 错误页并记错误状态 |
| 登录超时 | 启动浏览器后 `180s` 未收到回调 | 自动关闭临时 HTTP Listener，状态回退至 `signed_out`，提示「登录超时，请重试」 |
| 用户主动取消 | 登录中点击前端「取消」 | 调用 `cancel_google_login` 触发 CancellationToken 关闭监听，清理临时 PKCE 状态 |
| 本地回环端口绑定失败 | 极端系统防火墙限制 | 捕获绑定错误并提示「无法启动本地授权回调服务，请检查防火墙设置」 |
| 网络不可达 / 无法访问 Google | Token 交换超时或 TLS 失败 | 回退未登录态并给出明确的中文网络连通性提示 |

### 3.5 凭证安全存储与生命周期管理

1. **禁止明文落盘敏感凭证**：
   - `refresh_token` **绝不写入** `data.sqlite`、配置文件或 JSON 导出备份中。
   - 使用 Rust `keyring` crate 将同一账号凭据整合为单一 JSON 结构体 `{ "sub": "...", "refreshToken": "..." }`，存入系统原生凭据库的**固定单一条目**：
     - **macOS**：Keychain Services（`service = "com.localschedule.app"`，`account = "google_oauth_credentials"`）
     - **Windows**：Windows Credential Manager（通用凭据，`target = "com.localschedule.app" / "google_oauth_credentials"`）
   - 使用固定单一条目可避免切换账号后遗留陈旧 `sub` 凭据，并把 macOS 钥匙串首次访问授权弹窗降至最低。
   - 若极少数精简版系统环境缺少钥匙串服务，不降级明文保存，明确报错提示系统凭据服务不可用。
2. **Access Token 生命周期**：
   - `access_token` 与 `expires_at` 仅保存在 Rust 进程内存锁中。
   - 任何 Drive API 请求前检查剩余有效期；若不足 `300s`（5 分钟），或遇到 HTTP `401 Unauthorized`，通过单飞刷新锁使用 `refresh_token` 向 `/token` 换取新 `access_token`（若响应包含新的 `refresh_token` 则同步更新 Keychain）。
3. **Refresh Token 失效处理**：
   - 当刷新接口返回 HTTP `400` 且错误码为 `invalid_grant` 时，判定授权已被撤销或过期：删除 Keychain 中的失效凭据条目，保留本地 SQLite 数据，将同步状态置为 `auth_expired` 并通知前端。
4. **退出登录清理**：
   - 调用 `logout_google()`：尽力向 `https://oauth2.googleapis.com/revoke?token=<refresh_token>` 发送撤销请求（网络失败时忽略但继续本地清理），随后删除 Keychain 固定凭据条目、清空内存 Token，并重置 SQLite `sync_state` 的当前账号绑定字段（`account_sub` 等）、远端游标与状态（置为 `signed_out`），但**保留 `last_synced_account_sub`** 用于后续切换账号冲突检测。

### 3.6 OAuth Client 配置与密钥注入

Google Cloud Console 需创建类型为 **桌面应用（Desktop app）** 的 OAuth 2.0 客户端 ID：

- 根据 Google 官方规范，Desktop app 类型的客户端可安全在客户端应用中使用 PKCE；`client_secret` 虽在 Google 桌面端 OAuth 模型中属于非机密凭证，但仍不应硬编码明文提交至公开 Git 仓库。
- **配置注入方式**：
  1. **构建期环境变量（Rust `option_env!`）**：
     - `GOOGLE_OAUTH_CLIENT_ID`
     - `GOOGLE_OAUTH_CLIENT_SECRET`（Desktop app 换取 Token 时 Google 仍要求提交）
  2. **CI/CD 发布流水线（`.github/workflows/release.yml`）**：在 `publish-tauri` 任务环境变量中从 GitHub Repository Secrets 注入上述两个变量，覆盖 macOS 与 Windows 双端打包。
  3. **本地开发调试**：支持开发者通过环境变量或 gitignored 的 `.env.local` / `src-tauri/.oauth.local.json`（需加入 `.gitignore`）提供测试凭据；若未配置凭据，登录按钮调用时返回明确提示「当前构建未配置 Google OAuth 客户端凭据」。

---

## 4. Google Drive 存储结构与并发控制（Drive `appDataFolder` Protocol）

### 4.1 远端文件布局

全部同步数据存储在用户个人 Google Drive 的 `appDataFolder` 空间下，采用单快照文件设计以减少 API 往返次数、降低限流概率并简化原子更新：

- **文件位置**：`spaces = "appDataFolder"`，`parents = ["appDataFolder"]`
- **固定文件名**：`local-schedule-sync-v1.json`
- **MIME Type**：`application/json; charset=utf-8`
- **文件自定义属性（`appProperties`）**：
  - `app`: `"com.localschedule.app"`
  - `formatVersion`: `"1"`
  - `schemaVersion`: `"4"`
  - `revision`: `"<monotonic-integer-string>"`
  - `deviceId`: `"<last-writer-device-uuid>"`

> 选择单文件快照的考量：对于个人日程数据规模（通常数千至数万条，JSON 体积在数十 KB 至几 MB 之间），全量结构化快照配合 Drive gzip 传输压缩，单次读写耗时通常在数百毫秒内，且天然保证跨周、跨实体引用与墓碑集合的事务一致性。

### 4.2 云端快照 JSON 协议格式（`SyncSnapshotV1`）

```json
{
  "formatVersion": 1,
  "schemaVersion": 4,
  "revision": 42,
  "exportedAt": "2026-12-01T10:15:30.123Z",
  "deviceId": "8f1d4e8a-7b3c-4f2d-9e1a-1234567890ab",
  "deviceName": "MacBook Pro",
  "weeklyFocus": [
    {
      "id": "uuid",
      "weekStart": "2026-11-30",
      "title": "完成跨端同步方案评审",
      "targetText": "周三",
      "statusNote": "进行中",
      "isDone": false,
      "sortOrder": 0,
      "createdAt": "2026-12-01T01:00:00Z",
      "updatedAt": "2026-12-01T09:30:00Z"
    }
  ],
  "dailyTask": [
    {
      "id": "uuid",
      "taskDate": "2026-12-01",
      "startTime": "09:00",
      "endTime": "10:00",
      "title": "需求对齐会",
      "isDone": true,
      "sortOrder": 0,
      "createdAt": "2026-12-01T00:50:00Z",
      "updatedAt": "2026-12-01T02:00:00Z"
    }
  ],
  "dailyMemo": [
    {
      "id": "uuid",
      "memoDate": "2026-12-01",
      "content": "记得确认测试账号",
      "reminderTime": "14:30",
      "sortOrder": 0,
      "createdAt": "2026-12-01T03:00:00Z",
      "updatedAt": "2026-12-01T03:00:00Z"
    }
  ],
  "tombstones": [
    {
      "entityType": "task",
      "entityId": "deleted-uuid",
      "deletedAt": "2026-12-01T08:00:00Z"
    }
  ],
  "syncedSettings": {
    "reminderLeadMinutes": 10,
    "reminderLeadUpdatedAt": "2026-12-01T01:00:00Z"
  }
}
```

> **向后兼容原则**：若未来版本读到更高 `formatVersion`，客户端应拒绝盲目覆盖并提示「当前客户端版本过低，请先升级后同步」；若读到同 `formatVersion` 下含未知扩展字段，反序列化应忽略未知字段而非失败。

### 4.3 Google Drive REST API v3 调用与乐观并发控制

涉及的核心接口：

1. **查找快照文件**：
   `GET https://www.googleapis.com/drive/v3/files`
   - 参数：`spaces=appDataFolder`, `q=name='local-schedule-sync-v1.json' and trashed=false`, `fields=files(id,name,modifiedTime,md5Checksum,version,size,appProperties)`, `orderBy=modifiedTime desc`
   - **异常重复文件自愈**：若极少数情况下因历史并发首次创建产生了多个同名文件，选取 `revision` 最大（或 `modifiedTime` 最新）者作为主文件，读取全部候选内容合并后保留主文件并删除多余副本。
2. **读取文件元数据（轻量变更探测）**：
   `GET https://www.googleapis.com/drive/v3/files/{fileId}?fields=id,modifiedTime,md5Checksum,version,appProperties`
   - 若远端 `md5Checksum` 与本地记录的 `last_synced_md5` 一致且本地无待推送变更（`local_change_seq == last_synced_seq`），直接跳过下载与合并，**零带宽开销**结束本次同步。
3. **下载快照正文**：
   `GET https://www.googleapis.com/drive/v3/files/{fileId}?alt=media`
4. **首次创建快照**：
   `POST https://www.googleapis.com/upload/drive/v3/files?uploadType=multipart&fields=id,modifiedTime,md5Checksum,version,appProperties`
5. **更新已有快照（上传前元数据复核与冲突重试）**：
   - 说明：Google Drive REST API v3 的 `PATCH /upload/drive/v3/files/{fileId}` 并不提供标准的 `If-Match` / HTTP `412` 强 CAS 校验语义，因此不得将 `If-Match` 或 `412` 作为唯一并发检测手段，具体流程约定如下：
     1. 拉取本轮基线元数据（`version`、`md5Checksum`）与快照正文，完成确定性合并；
     2. 在发起 `PATCH` 上传前立即再次读取远端文件元数据（Re-check），核对 `version` 与 `md5Checksum` 是否仍与本轮拉取合并时的基线一致（将竞争窗口缩至最小）；
     3. 若检测到远端 `version` 或 `md5Checksum` 已变化（或兼容处理服务端偶发返回的 HTTP `412`），说明在合并与上传窗口期间另一台设备刚完成写入：立即中止本次上传 -> 重新下载最新远端快照 -> 重新执行 `merge_snapshots` -> 递增 `revision` 后重试上传，最多重试 `3` 次（退避 `1s / 2s / 4s`），尽量避免后写静默覆盖先写。

### 4.4 本地同步安全备份

在以下高风险写操作执行前，后端自动导出当前完整本地 SQLite 数据至 `<data_dir>/backups/`：

- 首次登录执行「以云端覆盖本地」或「智能合并」前；
- 检测到远端变化且本轮即将应用超过 0 条远端覆盖/删除操作前（当且仅当本地数据将被变更时触发，空操作不产生冗余文件）。

备份文件命名：`pre-sync-YYYYMMDD-HHMMSS.json`，按时间倒序**滚动保留最近 5 份**，自动清理更早的同步前置备份，避免磁盘占用膨胀。

---

## 5. 数据库 Schema 迁移（v3 → v4）与数据模型变更

当前 `src-tauri/src/data_store.rs` 中 `CURRENT_SCHEMA_VERSION = 3`。本迭代将其升级至 **`CURRENT_SCHEMA_VERSION = 4`**，在 `run_migrations()` 中编写 `if version < 4` 的幂等增量迁移逻辑，并同步补齐新建空白库（`existing_version.is_none()`）的 v4 建表与初始化逻辑，确保 `v0.5.1` 及更早版本升级后历史数据零丢失。

### 5.1 新增数据表设计

#### 1. `sync_tombstone`（同步墓碑表 — 随云端快照同步）

用于解决物理删除在离线多端场景下的「数据复活」问题：

```sql
CREATE TABLE IF NOT EXISTS sync_tombstone (
    entity_type TEXT NOT NULL, -- 'focus' | 'task' | 'memo'
    entity_id   TEXT NOT NULL,
    deleted_at  TEXT NOT NULL, -- RFC3339 UTC 时间戳
    PRIMARY KEY (entity_type, entity_id)
);
CREATE INDEX IF NOT EXISTS idx_sync_tombstone_deleted_at
    ON sync_tombstone(deleted_at);
```

- **删除写入**：`delete_focus` / `delete_task` / `delete_memo` 在事务中执行 `DELETE FROM <table_name>` 的同时，向 `sync_tombstone` 插入或更新 `(entity_type, entity_id, now_utc)`，并递增 `local_change_seq`。
- **撤销/复用清理**：当同一 `id` 通过 `upsert_*` 重新插入（例如用户后续可能恢复同 ID 记录，或覆盖式导入复用 ID）时，删除对应的 `sync_tombstone` 记录。
- **墓碑过期回收（TTL = 90 天）**：在合并上传新快照时，若某个墓碑的 `deleted_at` 已早于当前 UTC 时间 `90` 天，且最近所有已同步窗口已远超该周期，可随快照清理该过期墓碑以防文件无限增长（同时保留安全底线：若本地长期离线重连，已有本地数据不受影响）。

#### 2. `sync_state`（单机同步状态表 — 仅本地保留，不同步）

采用单行键值表或结构化单行表（`id = 1`）：

```sql
CREATE TABLE IF NOT EXISTS sync_state (
    id                      INTEGER PRIMARY KEY CHECK (id = 1),
    device_id               TEXT NOT NULL,
    account_sub             TEXT,
    last_synced_account_sub TEXT, -- 退出登录时保留，用于检测切换至另一 Google 账号时的串扰风险
    account_email           TEXT,
    account_name            TEXT,
    account_avatar_url      TEXT,
    auto_sync_enabled       INTEGER NOT NULL DEFAULT 1,
    sync_interval_secs      INTEGER NOT NULL DEFAULT 300,
    remote_file_id          TEXT,
    remote_md5              TEXT,
    remote_modified_time    TEXT,
    remote_version          TEXT,
    remote_revision         INTEGER NOT NULL DEFAULT 0,
    local_change_seq        INTEGER NOT NULL DEFAULT 0,
    last_synced_seq         INTEGER NOT NULL DEFAULT 0,
    last_sync_at            TEXT,
    last_sync_status        TEXT NOT NULL DEFAULT 'signed_out',
    last_sync_error         TEXT,
    reminder_lead_updated_at TEXT
);
```

- 迁移 `version < 4` 及全新建库（`existing_version.is_none()`）时均自动插入 `id = 1` 默认行，生成持久化随机 UUID v4 作为 `device_id`。
- 若迁移时本地已有任意业务记录（`weekly_focus` / `daily_task` / `daily_memo` 总数 > 0），初始 `local_change_seq = 1`、`last_synced_seq = 0`，确保首次登录后能感知到本地存在未同步内容。

### 5.2 同步数据 vs 本地专属数据边界矩阵

| 数据项 | 存储表 / 位置 | 是否参与云端同步 | 说明 |
| --- | --- | --- | --- |
| 周重点待办 | `weekly_focus` | **是** | 含 `id`, `week_start`, `title`, `target_text`, `status_note`, `is_done`, `sort_order`, `created_at`, `updated_at` |
| 日待办 | `daily_task` | **是** | 含 `id`, `task_date`, `start_time`, `end_time`, `title`, `is_done`, `sort_order`, `created_at`, `updated_at` |
| 日备忘 | `daily_memo` | **是** | 含 `id`, `memo_date`, `content`, `reminder_time`, `sort_order`, `created_at`, `updated_at` |
| 删除墓碑 | `sync_tombstone` | **是** | 含 `entity_type`, `entity_id`, `deleted_at` |
| 提前提醒分钟数 | `settings.reminder_lead_minutes` | **是** | 配合 `reminder_lead_updated_at` 参与 LWW 合并 |
| 本地数据目录 | `settings.data_dir` & `data_dir.txt` | **否（本地专属）** | macOS 与 Windows 路径结构不同，绝不跨端同步 |
| 关闭最小化到托盘 | `settings.close_to_tray` | **否（本地专属）** | 属于单端桌面窗口行为偏好 |
| 提醒已触发去重表 | `memo_reminder_fired` | **否（本地专属）** | 各端独立调度系统通知；远端同步拉取新备忘或修改提醒时间时，同步清理对应 `memo_id` 的去重记录以便新端正常按时提醒 |
| OAuth Refresh/Access Token | OS Keychain / Credential Manager | **否（本地专属）** | 绝不落盘至 SQLite 或导出文件 |
| 同步游标与设备 ID | `sync_state` | **否（本地专属）** | 仅用于本机与 Drive 的增量对账 |

### 5.3 现有 `DataStore` 方法关键适配点

经审查现行 `src-tauri/src/data_store.rs` 代码，以下实现必须在 `iter-0.6.0` 中同步调整：

1. **修复 `run_migrations()` 现行 v3 版本号跃迁与新建库一致性**：
   - 现行 `if version < 3` 分支结尾直接将 `schema_version` 更新为 `CURRENT_SCHEMA_VERSION` 且未更新局部变量 `version = 3`；升级 `CURRENT_SCHEMA_VERSION = 4` 时，**必须**先将 `if version < 3` 收尾修正为 `UPDATE schema_version SET version = 3` 并设置 `version = 3;`，再紧接执行 `if version < 4` 迁移，避免 v1/v2 老库直接跳过 v4 建表；
   - 同时，全新建库分支（`existing_version.is_none()`）也必须同步创建 `sync_tombstone` 与 `sync_state` 并初始化 `id = 1` 默认行。
2. **所有业务写操作自动标记变更序号**：
   - `upsert_focus`、`delete_focus`、`upsert_task`、`delete_task`、`upsert_memo`、`delete_memo`、`reorder_items`、`update_app_settings`（当 `reminder_lead_minutes` 变化时）及 `restore_all` 成功后，在同一 SQLite 事务内执行 `UPDATE sync_state SET local_change_seq = local_change_seq + 1 WHERE id = 1`。
3. **`delete_*` 方法签名与事务原子化**：
   - 现行 `delete_focus`、`delete_task`、`delete_memo` 接收 `&self`，无法使用 `self.conn.transaction()`。`iter-0.6.0` 需将其签名统一改为 `&mut self`（与 `reorder_items` / `restore_all` 一致），确保「物理删除业务记录 + 插入/更新 `sync_tombstone` + 递增 `local_change_seq`」在同一 SQLite 事务内原子提交。
4. **修复 `upsert_task` 兄弟节点顺序重排未更新 `updated_at` 的隐患**：
   - 现行 `data_store.rs` 中，新建待办插入中间位置时会批量调整同日其他待办的 `sort_order`（`UPDATE daily_task SET sort_order = ?1 WHERE id = ?2`），但未更新这些兄弟记录的 `updated_at`。`iter-0.6.0` 中必须同时更新 `updated_at = now`，否则顺序变更无法通过 LWW 同步到另一台设备。（注：`reorder_items` 已在 `v0.5.0` 中更新了 `updated_at`，保持该行为即可。）
5. **收口 `restore_all`（JSON 备份恢复）与云端同步的协同规则**：
   - 在单一 SQLite 事务内执行：清空 3 张业务表前，先将「当前存在但不在新备份中的旧记录 ID」写入 `sync_tombstone`（`deleted_at = now_utc`），并对新备份中恢复的记录清理同 ID 墓碑；
   - 若当前已绑定同步账号（`account_sub` 非空），前端在恢复前弹出明确确认「JSON 恢复将覆盖本地数据，并在下次同步时以恢复结果更新 Google 云端」；用户确认后，`restore_all` 将全部恢复条目的 `updated_at` 统一刷新为 `now_utc` 并递增 `local_change_seq`，确保后续正常同步按最新时间戳覆盖云端而不被远端旧记录反向覆写。
6. **`BackupPayload` 兼容扩展**：
   - 本地导出 JSON 备份仍保持兼容 `v0.5.x` 的 `BackupPayload` 结构（`weeklyFocus`, `dailyTask`, `dailyMemo`），`restore_all` 对无 `tombstones` 字段的旧版备份文件保持 100% 兼容。

---

## 6. 冲突解决与合并算法（Deterministic Merge Engine）

合并逻辑抽离为纯函数、无 I/O 的 Rust 模块 `src-tauri/src/sync_merge.rs`，确保易于进行完备的属性/边界单元测试，并在 macOS 与 Windows 上输出完全一致的结果。

### 6.1 时间戳标准

- 所有业务表的 `created_at`、`updated_at` 与墓碑的 `deleted_at` 统一使用 **RFC3339 UTC**（如 `2026-12-01T10:15:30.123456Z`）。
- 比较时间戳时**严禁使用字符串字典序直接比较**（因为不同语言/毫秒位数可能存在差异，如 `.5Z` vs `.123Z` 或 `+00:00` vs `Z`），必须使用 `chrono::DateTime::parse_from_rfc3339` 解析为 `DateTime<Utc>` 后比较纳秒/微秒时间戳。
- 若某条异常历史数据时间戳解析失败，降级视为 UNIX Epoch（`1970-01-01T00:00:00Z`）。

### 6.2 实体级 LWW + Tombstone 合并真值表

对于任意 `(entity_type, entity_id)`，设本地记录为 $L$（或本地墓碑 $T_L$），远端记录为 $R$（或远端墓碑 $T_R$），合并函数 `merge_entity` 按下表裁决：

| 场景编号 | 本地状态 | 远端状态 | 裁决规则 | 结果说明 |
| --- | --- | --- | --- | --- |
| **Case 1** | 存在 $L$ | 无记录、无墓碑 | 保留 $L$ | 本地新增未上传记录，需 Push 到远端 |
| **Case 2** | 无记录、无墓碑 | 存在 $R$ | 采纳 $R$ | 远端新增记录，写入本地 SQLite |
| **Case 3** | 存在 $L$ | 存在 $R$ | 比较 $L.\text{updatedAt}$ 与 $R.\text{updatedAt}$ | 取时间较晚者；若完全相等，采用确定性 Tie-Breaker（见 6.3） |
| **Case 4** | 存在 $L$ | 存在墓碑 $T_R$ | 比较 $L.\text{updatedAt}$ 与 $T_R.\text{deletedAt}$ | 若 $T_R.\text{deletedAt} \ge L.\text{updatedAt}$，删除本地 $L$ 并保留墓碑 $T_R$；若 $L.\text{updatedAt} > T_R.\text{deletedAt}$（删后又改/重建），保留 $L$ 并消除墓碑 |
| **Case 5** | 存在墓碑 $T_L$ | 存在 $R$ | 比较 $T_L.\text{deletedAt}$ 与 $R.\text{updatedAt}$ | 与 Case 4 对称：若 $T_L.\text{deletedAt} \ge R.\text{updatedAt}$，保留墓碑 $T_L$（压制远端旧记录）；否则采纳 $R$ 并移除墓碑 |
| **Case 6** | 存在墓碑 $T_L$ | 存在墓碑 $T_R$ | 保留 $\max(T_L.\text{deletedAt}, T_R.\text{deletedAt})$ | 两端均已删除，保留最新删除时间 |

### 6.3 确定性 Tie-Breaker（时间戳完全一致时）

若双端同一条记录的 `updated_at` 精确到纳秒完全一致且内容存在微小差异，为保证交换律（`merge(A, B) == merge(B, A)`）与幂等性（`merge(A, A) == A`），不得依赖「谁是本地谁优先」的非对称规则，而应按序列化规范 JSON 字符串的字典序或 SHA-256 哈希大小选取胜出方，保证双端收敛结果 100% 一致。

### 6.4 全局设置的合并规则

- `reminderLeadMinutes`：比较 `reminderLeadUpdatedAt`（UTC 时间戳），取较晚者；若仅一端存在则取有值端。
- 本地专属设置（`dataDir`、`closeToTray`）不参与任何合并，始终保持本机值。

### 6.5 与前端编辑态及 5 秒撤销删除队列的协同

1. **5 秒撤销队列（`scheduleStore.ts` -> `pendingDeletes`）**：
   - 用户点击清空或删除条目时，先进入前端 `5000ms` 的 `pendingDeletes` 暂存队列（此时本地 SQLite 尚未删除）。
   - 自动防抖同步不会立即冲刷正在撤销倒计时中的条目；当用户点击「立即同步」时，前端先调用 `flushPendingDeletes()` 使待删除项落盘并生成 `sync_tombstone`，再发起同步请求。
2. **远端变更回刷 UI（`sync-data-updated`）**：
   - 当同步引擎拉取并应用了远端变更（`appliedRemoteChanges > 0`）后：
     - 清理被更新/删除备忘对应的 `memo_reminder_fired` 记录（确保新提醒时间能在当前端准时触发）；
     - 向前端发送 `sync-data-updated` 事件；
     - 前端 `scheduleStore` 收到事件后重新加载 `visibleWeekStarts`（及当前 `DayView` 数据）。
   - **行内编辑保护**：若用户此刻正处于某条待办/备忘/周重点的双击编辑态（`document.activeElement` 为行内输入框或组件标记 `isEditingInline`），前端暂缓刷新该列表区域，在失焦/提交后再应用远端最新快照，防止光标跳动或打字内容被覆盖。

---

## 7. 自动同步调度与状态机（Auto-Sync Scheduler & State Machine）

### 7.1 同步状态机

```mermaid
stateDiagram-v2
    [*] --> signed_out: "未配置账号"
    [*] --> idle: "启动检测到已绑定账号"

    signed_out --> authenticating: "用户发起 Google 登录"
    authenticating --> idle: "OAuth 成功并获取凭证"
    authenticating --> signed_out: "用户取消或授权超时"

    idle --> syncing: "触发同步 (启动/防抖/定时/聚焦/手动)"
    synced --> syncing: "再次触发同步"
    offline --> syncing: "定时重试或手动同步"
    error --> syncing: "退避重试或手动同步"

    syncing --> synced: "对齐完成 (无未决本地变更)"
    syncing --> idle: "本轮期间产生新变更，待下一轮防抖"
    syncing --> offline: "网络不可达 / DNS / 超时"
    syncing --> auth_expired: "Refresh Token 失效 (invalid_grant)"
    syncing --> error: "API 异常 / 冲突重试耗尽"

    auth_expired --> authenticating: "用户点击重新登录"
    auth_expired --> signed_out: "用户退出登录"
    idle --> signed_out: "用户退出登录"
    synced --> signed_out: "用户退出登录"
    offline --> signed_out: "用户退出登录"
    error --> signed_out: "用户退出登录"
```

### 7.2 触发时机与节流防抖参数

| 触发源 | 参数 / 策略 | 说明 |
| --- | --- | --- |
| 应用启动自动同步 | 延迟 `3s` | 避开应用冷启动与 SQLite 初始化峰值 |
| 本地数据写入防抖 | 防抖 `4s` | 每次调用写命令重置计时器，连续输入仅触发一次同步 |
| 后台定时轮询 | 默认间隔 `300s`（可选 `60s` / `300s` / `900s`） | 托盘后台常驻期间持续运行 |
| 主窗口获焦唤醒 | 节流 `30s` | 窗口 `Focused(true)` 或从托盘 `show_main_window` 时，若距上次同步 `>= 30s` 则触发 |
| 手动触发 | 无防抖（保留单飞锁） | 顶栏弹出面板、设置页、托盘菜单「立即同步」 |
| 应用退出刷盘 | 最长等待 `3s` | 仅当 `local_change_seq > last_synced_seq` 时阻塞等待最多 3 秒刷盘；`lib.rs` 需统一托盘 `"quit"` 与系统退出（`RunEvent::ExitRequested` / `Cmd+Q`）的优雅退出协调器 |

### 7.3 并发控制（Single-Flight）与退避策略

- **单飞互斥锁**：`SyncEngine` 内部维护 `is_syncing: AtomicBool` 与 `pending_resync: AtomicBool`。若同步正在进行中再次收到触发信号（如编辑了新内容），不并发发起第二个同步任务，而是置 `pending_resync = true`，当前同步结束后立即检查该标记并衔接下一轮。
- **失败指数退避**：
  - 遇到网络错误、HTTP `429`（Rate Limit）或 `5xx` 时，自动进入退避队列：`10s -> 30s -> 120s -> 300s`；
  - 若期间用户执行了手动「立即同步」，则重置退避计数器并立即尝试；
  - 若连续同步成功，则退避计数清零。

---

## 8. 代码模块与接口契约设计（Architecture & API Contracts）

### 8.1 Rust 后端依赖与模块划分（`src-tauri/`）

#### 新增 Cargo 依赖（`src-tauri/Cargo.toml`）

| Crate | 用途 | 选型考量 |
| --- | --- | --- |
| `reqwest`（启用 `json`, `rustls-tls`，禁用默认 OpenSSL） | Google OAuth 与 Drive REST API 调用 | `rustls-tls` 避免 Windows/macOS 跨平台 OpenSSL 动态库链接问题 |
| `keyring` | macOS Keychain & Windows Credential Manager | 跨平台系统级安全凭据存储标准方案 |
| `tauri-plugin-opener` | 拉起系统默认浏览器进行 OAuth 授权 | Tauri 2 官方插件（同时需在 `capabilities/default.json` 授权 `opener:default`） |
| `sha2` + `base64` + `rand` | 生成 PKCE `code_verifier` 与 `S256` `code_challenge`、`state` | 纯 Rust 实现，无外部依赖 |
| `url` | 安全构造 OAuth 查询参数与解析回调 Query | 防止手工拼接 URL 编码错误 |

#### 新增 Rust 模块（`src-tauri/src/`）

- `google_auth.rs`：
  - PKCE 参数生成、Loopback 临时 HTTP 服务器（含 180s 超时与手动取消信号）、浏览器授权页中文回执 HTML、Token 交换/刷新/撤销、`userinfo` 拉取、`keyring` 读写封装。
- `google_drive.rs`：
  - 基于 `reqwest` 的 Drive v3 `appDataFolder` 客户端封装（查询元数据、多文件去重自愈、下载正文、Multipart 创建、乐观并发校验更新、401 自动触发 Token 刷新重试一次、网络错误分类识别）。
- `sync_merge.rs`：
  - 纯函数合并引擎：`merge_snapshots(local, remote)`、时间戳 UTC 解析、LWW + Tombstone 仲裁、Tie-Breaker、变更统计（`applied_remote_count` / `need_push`）。
- `sync_engine.rs`：
  - 后台调度线程、单飞锁、防抖队列、定时轮询、退出前刷盘协调、`pre-sync` 安全备份生成与滚动清理、向前端发射状态/数据变更事件。
- `lib.rs` 现有生命周期改造：
  - 现行托盘菜单 `"quit"` 直接调用 `app.exit(0)`。`iter-0.6.0` 需将托盘 `"quit"` 与窗口/系统退出（`RunEvent::ExitRequested` / `Cmd+Q`）统一接入优雅退出协调器：若 `local_change_seq > last_synced_seq`，先阻塞/异步等待 `sync_engine.flush_before_exit(Duration::from_secs(3))` 后再退出，防止未刷盘前进程被直接终止。

#### 权限清单更新（`src-tauri/capabilities/default.json`）

- 新增 `"opener:default"`，允许客户端安全拉起系统浏览器访问 Google 授权页。
- 说明：`opener:default` 默认权限不授权前端直接打开任意本地文件夹路径，因此设置页「查看本地同步前备份目录」必须通过后端专用白名单命令 `open_sync_backups_dir` 在 Rust 侧校验并打开 `<data_dir>/backups/`。

### 8.2 新增 Tauri Commands 契约

在 `src-tauri/src/commands.rs` 与 `lib.rs` 注册以下异步/同步命令：

| Command 名称 | 入参 | 返回值 | 说明 |
| --- | --- | --- | --- |
| `get_sync_status` | 无 | `SyncStatusSnapshot` | 获取当前登录账号资料、同步状态、上次同步时间、待同步变更数、自动同步配置 |
| `start_google_login` | 无 | `SyncStatusSnapshot` | **必须为 `async fn`**：启动 OAuth PKCE 登录流程（阻塞等待至完成或取消/超时）；等待浏览器回调（最长 180s）与交换 Token/拉取 UserInfo 期间**严禁持有 `Mutex<DataStore>` 锁**，仅在最后写入账号资料时短暂加锁 |
| `cancel_google_login` | 无 | `()` | 取消正在进行中的浏览器登录等待 |
| `logout_google` | 无 | `SyncStatusSnapshot` | 撤销并清理本地凭证与远端游标，保留本地业务数据与 `last_synced_account_sub` |
| `check_remote_sync_probe` | 无 | `FirstSyncProbeResult` | 登录后探测本地与云端是否存在数据及冲突情况（用于决定是否弹窗确认） |
| `execute_first_sync` | `strategy: 'merge' \| 'prefer_remote' \| 'prefer_local'` | `SyncResultSummary` | 按用户选择的首次策略生成本地备份并完成首次同步 |
| `trigger_sync_now` | 无 | `SyncResultSummary` | 立即执行一次同步（受单飞锁保护） |
| `update_sync_settings` | `auto_sync_enabled: bool, sync_interval_secs: i64` | `SyncStatusSnapshot` | 更新自动同步开关与后台轮询间隔 |
| `notify_window_focused` | 无 | `()` | 前端/系统通知窗口获焦，由引擎按 30s 节流判断是否触发同步 |
| `open_sync_backups_dir` | 无 | `()` | 创建（若不存在）并调用系统文件管理器打开 `<data_dir>/backups/` 同步前置备份目录 |

### 8.3 Tauri Events 事件契约

| Event 名称 | Payload 类型 | 触发时机 |
| --- | --- | --- |
| `sync-status-changed` | `SyncStatusSnapshot` | 同步状态切换、登录/登出、同步进度与错误更新时 |
| `sync-data-updated` | `{ appliedRemoteCount: number, syncedAt: string }` | 本轮拉取并向 SQLite 写入了远端变更时，前端据此刷新周/日视图 |
| `auth-state-changed` | `SyncStatusSnapshot` | OAuth 登录完成或 Token 被判定 `auth_expired` 时 |
| `tray-sync-now` | `()` | 用户点击系统托盘「立即同步」菜单项时 |

### 8.4 前端模块设计与改造点（`src/`）

#### 新增文件

- `src/types/sync.ts`：定义 `SyncStateKind`、`GoogleAccountProfile`、`SyncStatusSnapshot`、`FirstSyncProbeResult`、`FirstSyncStrategy`、`SyncResultSummary`。
- `src/services/syncApi.ts`：封装 Tauri `invoke` 与事件监听，并在非 Tauri 浏览器预览模式提供受控降级实现。
- `src/stores/syncStore.ts`（Pinia Store）：管理登录态、同步状态、`firstSyncProbe` 弹窗开关、登录/登出/首次同步/立即同步动作，并与 `scheduleStore` 协同（执行 `triggerSyncNow` 前先 `scheduleStore.flushPendingDeletes()`；监听 `sync-data-updated` 刷新周视图并考虑编辑态保护）。
- `src/components/AccountSyncPopover.vue`：顶栏账号胶囊弹出菜单。
- `src/components/FirstSyncModal.vue`：首次登录双端均有数据时的同步策略确认弹窗。

#### 现有文件改造点

- `src/components/AppTopBar.vue`：引入 `syncStore`，在 `action-group` 渲染账号与同步状态胶囊及 `AccountSyncPopover`。
- `src/components/SettingsModal.vue`：增加「账号与 Google 云盘同步」设置卡片与动态运行模式横幅文案。
- `src/App.vue`：初始化 `syncStore.init()`、监听 Tauri `sync-status-changed` / `sync-data-updated` / `tray-sync-now`、监听 `window` 的 `focus` 事件并节流通知后端、挂载 `FirstSyncModal`。
- `src/stores/scheduleStore.ts`：导出 `flushPendingDeletes` 与全局编辑态标记（如 `activeInlineEditCount`），支持收到远端更新时在非编辑态下热刷新可见周数据，并优化本地提示文案。

---

## 9. 风险点、边界场景与应对策略（Risks & Edge Cases）

| 风险 / 边界场景 | 影响与成因 | 应对策略 |
| --- | --- | --- |
| **Google OAuth 应用审核与测试用户限制** | Google Cloud Console 中处于「Testing（测试中）」状态的应用仅限 100 名测试白名单用户，且 `refresh_token` 会在 **7 天后自动过期** | 开发期添加测试白名单用户用于双端验证；正式对外发布 `v0.6.0` 前需将 OAuth 同意屏幕提交 Google Verification（`drive.appdata` 属敏感/受限范围外或需基础品牌与隐私政策页验证，可先核实最新 Google OAuth Verification 要求，确保发布态 `refresh_token` 长期有效） |
| **国内网络与系统代理环境** | 部分用户处于受限网络环境或依赖本地 HTTP/SOCKS 系统代理访问 `googleapis.com` | `reqwest` 启用系统代理自动探测（macOS SystemConfiguration / Windows WinHTTP/ENV 代理变量）；严格设置连接超时（`10s`）与请求超时（`30s`），失败归类为 `offline` 且不干扰本地使用 |
| **多端系统时钟偏差** | 若某台电脑系统时间明显快于或慢于标准时间，LWW 可能出现误判 | 所有时间戳以 UTC 存储；远端请求响应头包含 Google 标准 `Date` 头，可在日志或校验中感知显著时钟偏移（如 > 5 分钟时轻提示用户校准系统时间） |
| **切换本地数据目录（`update_data_dir`）** | `SettingsModal` 支持将 `data.sqlite` 搬迁至新目录，若恰逢后台同步写入数据库可能引发锁竞争或文件占用 | `update_data_dir` 执行文件搬迁前必须先获取 `SyncEngine` 单飞锁并暂停后台同步；搬迁完成且重新打开数据库连接后再恢复同步调度 |
| **切换 Google 账号数据串扰** | 用户登出账号 A 后直接登录账号 B，若直接执行合并会导致账号 A 的本地日程混入账号 B 云盘 | `sync_state.last_synced_account_sub` 在退出登录时保留，直到新账号确认首次同步后更新；当 `new_sub != last_synced_account_sub` 且本地存在数据时，强制在 `FirstSyncModal` 明确警示并让用户选择「合并」或「清空本地后拉取新账号」 |
| **macOS 钥匙串首次读取/写入授权弹窗** | 签名变更或开发构建下 macOS 可能弹出 Keychain 访问授权提示 | Release 构建通过稳定的应用 Bundle ID（`com.localschedule.app`）及统一签名减少重复弹窗；将同一账号的凭证整合为单一 JSON 结构体存入 Keychain 的固定单一条目（`google_oauth_credentials`）中，把系统提示次数降到最低 |
| **大批量数据或 JSON 恢复后覆盖** | 用户在 A 端使用 JSON 恢复覆盖了 500 条历史数据，若旧记录时间戳比 B 端更老，普通 LWW 会被 B 端覆盖回来 | 按 5.3 节第 5 点定死规则执行：前端确认后，`restore_all` 在同事务内为被替换旧记录写入墓碑、为全部恢复条目刷新 `updated_at = now_utc` 并递增 `local_change_seq`，确保下次同步直接以恢复结果更新云端 |

---

## 10. 测试策略、验收标准与开发里程碑（Testing, Acceptance & Milestones）

### 10.1 自动化测试矩阵

#### Rust 单元测试（`cargo test`）

1. **`sync_merge.rs` 合并引擎测试**：
   - 覆盖 6.2 节全部 6 种合并真值表用例（新增、更新、双端冲突、本地删 vs 远端改、远端删 vs 本地改、双端删）；
   - 验证合并函数的**交换律**（`merge(A, B) == merge(B, A)`）与**幂等性**（`merge(A, A) == A`）；
   - 验证 UTC 不同写法（`Z` vs `+00:00` vs 毫秒精度）正确解析；
   - 验证 `reminderLeadMinutes` 的合并与本地专属设置隔离。
2. **`data_store.rs` v3 → v4 迁移与墓碑测试**：
   - 验证全新空白库初始化（`existing_version.is_none()`）直接生成 v4 全量表结构与 `sync_state` 默认行；
   - 构造真实 `v1/v2` 与 `v3` schema SQLite 测试库，执行迁移至 `v4`，验证 `v3` 不会跳过 `v4` 迁移，历史 `weekly_focus`、`daily_task`、`daily_memo`、`settings`、`memo_reminder_fired` 完整保留且 `sync_state` 初始化正确；
   - 验证 `delete_*` 在单事务内原子删除记录、写入 `sync_tombstone` 并递增 `local_change_seq`；
   - 验证 `upsert_task` 插入中间排序导致兄弟节点 `sort_order` 改变时，兄弟节点 `updated_at` 同步更新；
   - 验证 `restore_all` 正确为被移除的旧记录生成墓碑，并在已绑定账号时刷新恢复记录 `updated_at`；
   - 验证墓碑超过 90 天过期清理逻辑。
3. **`google_auth.rs` & `google_drive.rs` Mock 测试**：
   - PKCE `S256` 编码符合 RFC 7636 标准测试向量；
   - Loopback 回调 `state` 校验成功/失败、超时取消、错误响应解析；
   - Drive API 并发冲突重试（模拟连续两次上传前元数据 `version`/`md5Checksum` 变更，以及服务端返回 HTTP `412` 时，第三次重合并成功）。

#### 前端单元测试（`npm run typecheck` & `npm test`）

1. `syncStore.ts` 状态流转测试（Mock `syncApi`）：
   - 登录中 / 已登录 / 离线 / 授权过期状态映射；
   - 触发手动同步前必定先调用 `flushPendingDeletes()`；
   - `sync-data-updated` 事件到达时，若不在行内编辑态立即刷新视图，若在行内编辑态则延迟刷新；
   - 浏览器非 Tauri 环境降级行为验证。

### 10.2 双端人工 E2E 验收标准

| 验收项 | 预期结果 | 覆盖平台 |
| --- | --- | --- |
| **OAuth 浏览器登录** | 点击登录打开系统默认浏览器，完成 Google 授权后自动返回应用窗口并显示头像与邮箱 | macOS + Windows |
| **首次同步分流** | 空本地拉取云端、空云端上传本地、双端非空弹出 `FirstSyncModal` 且合并前自动生成 `pre-sync-*.json` | macOS + Windows |
| **多端增删改与排序同步** | A 端新增待办、修改备忘 `@时间`、勾选完成、拖拽排序、删除记录；B 端自动或点击立即同步后界面与排序 100% 一致，且被删除条目不会复活 | macOS ↔ Windows |
| **离线编辑与恢复同步** | 断网状态下正常编辑周重点与日待办，顶栏显示离线待同步；恢复网络后自动合并推送至云端，无数据丢失 | macOS + Windows |
| **托盘后台同步与提醒** | 最小化到托盘后，A 端新增一条含 `@未来时间` 的备忘；B 端后台轮询拉取后，到点能正常弹出桌面通知 | macOS + Windows |
| **Token 持久化与失效恢复** | 重启客户端免重新登录；在 Google 安全设置撤销授权后客户端提示重新登录且保留全部本地记录 | macOS + Windows |
| **退出登录与数据目录搬迁** | 退出登录后本地日程完好保留；修改本地数据目录时与同步锁无冲突，新目录可继续正常同步 | macOS + Windows |

### 10.3 开发里程碑拆解

- **M1：数据库 Schema v4 迁移与合并引擎**
  - 完成 `data_store.rs` v3 → v4 升级、墓碑机制、`upsert_task` 兄弟时间戳修复、`restore_all` 墓碑适配，以及 `sync_merge.rs` 合并引擎与完备单元测试。
- **M2：Google OAuth 2.0 + PKCE 与系统凭据存储**
  - 完成 `google_auth.rs`、`keyring` 集成、`tauri-plugin-opener` 权限配置与登录/登出/Token 刷新联调。
- **M3：Google Drive `appDataFolder` 客户端与自动同步调度**
  - 完成 `google_drive.rs`（含乐观并发重试与重复文件自愈）与 `sync_engine.rs`（单飞锁、防抖、定时轮询、窗口聚焦同步、退出刷盘、`pre-sync` 安全备份）。
- **M4：前端 UI 与 Pinia 状态集成**
  - 完成 `sync.ts`、`syncApi.ts`、`syncStore.ts`、`AccountSyncPopover.vue`、`FirstSyncModal.vue` 及 `AppTopBar.vue`、`SettingsModal.vue`、`App.vue`、托盘菜单改造。
- **M5：CI 密钥配置、版本升级与跨端联调验收**
  - 更新 `.github/workflows/release.yml` 注入 OAuth 构建环境变量、升级版本号至 `0.6.0`、完善 `README.md` 与双端 E2E 测试验证。

### 10.4 进入开发前待确认事项

> [!NOTE]
> **当前挂起说明（Pending, 2026-12-01）**：因 Google Cloud 账号两步验证（2FA）暂时无法通过，无法登录控制台创建 OAuth Client ID/Secret，本规格书已先合入 `main` 分支归档。后续在任意设备恢复 Google Cloud 控制台访问并完成第 1 项凭据配置后，可随时切回或新建分支按 M1–M5 继续推进研发。

1. **Google Cloud OAuth 凭据**：需在 Google Cloud Console 创建项目并申请桌面应用类型 OAuth Client ID / Client Secret，以及配置 GitHub Actions Repository Secrets（`GOOGLE_OAUTH_CLIENT_ID`、`GOOGLE_OAUTH_CLIENT_SECRET`）。
2. **OAuth 同意屏幕发布策略**：确认初期是否先面向白名单测试用户验证，或在 `v0.6.0` 发布前同步推进 Google OAuth 应用验证审核（含隐私政策页面 URL 与应用演示说明）。
3. **高级网络选项评估**：当前按「自动跟随系统代理」设计；如后续发现特定用户需客户端内独立配置 HTTP 代理地址，可作为独立配置项评估增补。
