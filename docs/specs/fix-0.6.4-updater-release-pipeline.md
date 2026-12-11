# fix-0.6.4 故障复盘与修复归档说明书：应用自动更新失败（404 误报网络错误）与发布原子化改造

> **迭代/修复编号**：`fix-0.6.4`（目标发版：`v0.6.4`）
> **开发分支**：`fix/v0.6.4-updater`（基于 `main` `3e6d81a` / `v0.6.3` 基线）
> **适用范围**：GitHub Actions 自动发布流水线 + 跨端桌面客户端（macOS + Windows，Tauri 2 + Vue 3 + TypeScript）
> **文档状态**：Released & Verified（已完成 `v0.6.4` 发布与线上更新端点验证）

---

## 1. 故障现象与影响范围（Incident Summary）

- **用户侧现象**：已安装桌面端（`v0.5.0`–`v0.6.2` 及 Windows `v0.6.3`）点击「设置 → 软件版本与更新 → 检查更新」或通过托盘菜单触发检查更新时，界面统一报错：**“检查更新失败，请检查网络后重试”**，导致所有桌面客户端无法自动发现或升级到新版本。
- **线上实际表现**：对 [tauri.conf.json](../../src-tauri/tauri.conf.json) 中配置的唯一更新端点 `https://github.com/lijiajia5218/local-schedule/releases/latest/download/latest.json` 发起请求时：
  1. GitHub 返回 `302 Found`，重定向至 `https://github.com/lijiajia5218/local-schedule/releases/download/v0.6.3/latest.json`。
  2. 该目标地址返回 **`404 Not Found`**。

---

## 2. 根因分析（Root Cause Analysis）

本次故障由「**发布流水线非原子化**」与「**前端错误捕获失真**」两层原因叠加触发：

### 2.1 发布流水线非原子化导致 `latest` 指向残缺 Release

在 `v0.6.3` 发版工作流（GitHub Actions Run `48580520678`）中，旧版 `.github/workflows/release.yml` 存在以下结构性缺陷：

1. **`releaseDraft: false` 提前公开半成品**：`publish-tauri` 矩阵（`windows-latest` 与 `macos-latest`）配置了 `releaseDraft: false`。`windows-latest` 构建完成后（`2026-12-10T15:33:56Z`）立即创建并公开了非 Draft 的 `v0.6.3` Release（此时仅包含 `_0.6.3_x64-setup.exe` 与 `.sig`，`includeUpdaterJson: false`）。
2. **另一端取消后 manifest 跳过生成**：`publish-tauri (macos-latest, --bundles app,dmg)` 在排队约 15 分钟后变为 `cancelled`（`steps: []`）。由于 `publish-updater-manifest` 依赖 `needs: publish-tauri`，该 Job 被标记为 `skipped`，`scripts/generate-latest-json.mjs` 未运行，`latest.json` 从未上传。
3. **全局更新通道阻断**：因为 `v0.6.3` 已是非 Draft 正式版，GitHub `/releases/latest` 永久指向了缺少 `latest.json` 的 `v0.6.3`（且在正常版本如 `v0.6.2` 发布期间，Windows 完成至 `latest.json` 上传之间同样存在约 8 分钟的 404 空窗期）。

### 2.2 前端将 Tauri 字符串异常统一吞为“网络失败”

在 `src/stores/updaterStore.ts` 中，`checkForUpdates()` 与 `downloadAndInstallUpdate()` 的异常处理原本为：

```ts
errorMessage.value = err instanceof Error ? err.message : '检查更新失败，请检查网络后重试';
```

而 `@tauri-apps/plugin-updater` 底层通过 `@tauri-apps/api/core` 的 `invoke('plugin:updater|check', ...)` 调用 Rust 端命令。在 Tauri v2 中，Rust 命令返回错误时 `invoke` reject 的是序列化后的**字符串**（非 `Error` 实例），`err instanceof Error` 恒为 `false`，导致真实的 `404 Not Found` / 清单解析失败信息被丢弃，用户界面误报为网络问题。

---

## 3. 修复方案（Solution Design）

### 3.1 发布流水线原子化改造（`.github/workflows/release.yml`）

将发布拆分为严格的三阶段流水线，确保 `latest.json` 就绪前绝不公开 Release：

1. **`create-draft`（前置单点建稿）**：
   - 从 `package.json` 读取 `version` 生成 `TAG="v${version}"`，若由 tag 触发则校验 `github.ref_name === TAG`，防止标签与版本号错位。
   - 查询是否已有对应 `tag_name` 的 Release；若无则通过 GitHub REST API 创建 **Draft Release**（`draft=true`），并输出 `release_id`、`tag_name`、`version`。避免双端矩阵并行直接创建 Draft 产生重复草稿竞态。
2. **`publish-tauri`（矩阵构建上传至同一 Draft）**：
   - `macos-latest` 与 `windows-latest` 均传入 `releaseId: ${{ needs.create-draft.outputs.release_id }}` 与 `releaseDraft: true`，将各自安装包及 `.sig` 签名文件上传到同一个 Draft Release。
   - 若任一平台失败或取消，Release 保持 Draft 状态，不会污染线上 `/releases/latest`。
3. **`publish-updater-manifest`（生成、校验、发布与线上探活）**：
   - 运行 `node scripts/generate-latest-json.mjs --tag "$TAG" --release-id "$RELEASE_ID" --out latest.json`。
   - 先上传 `latest.json` 至 Draft Release（若已存在同名资产则先删除再上传）。
   - 通过 `PATCH /repos/{repo}/releases/{release_id}` 原子切换 `draft=false`、`make_latest=true`。
   - 公开后立即请求 `https://github.com/<repo>/releases/latest/download/latest.json` 并校验返回 JSON 的 `version` 与当前发布版本一致。

### 3.2 更新清单生成脚本加固（`scripts/generate-latest-json.mjs`）

1. 新增 `--release-id` 参数与 `repos/{repo}/releases/{releaseId}` 查询逻辑，支持直接读取 Draft Release 元数据（规避 GitHub REST 按 tag 查询 Draft 返回 404 的问题）。
2. 改用 `gh api -H "Accept: application/octet-stream" repos/{repo}/releases/assets/{assetId}` 直接读取 `.sig` 签名内容，消除 `gh release download` 在 Draft 阶段对 tag 解析的依赖。
3. 导出纯函数 `buildCanonicalAssetUrl` 与 `buildUpdaterManifest`，统一按规范地址 `https://github.com/<repo>/releases/download/<tag>/<assetName>` 写入 `latest.json`，彻底避免 Draft 阶段资产对象的 `untagged-*` 临时 URL 泄露进更新清单。

### 3.3 客户端错误提取与诊断增强（`src/stores/updaterStore.ts`、`src/components/SettingsModal.vue`）

1. 在 `src/stores/updaterStore.ts` 新增并导出 `formatUpdaterError(err, phase)`：
   - 兼容 `Error` 实例、Tauri `string` 拒绝值及含 `message` / `error` / `reason` 字段的对象。
   - 针对 `404 / not found / valid release json / deserialize`、`signature / pubkey / minisign`、`timeout / timed out` 等错误给出明确的中文分类提示并保留原始错误详情，不再一刀切提示网络失败。
2. 在 `src/components/SettingsModal.vue` 为 `.update-status.err` 增加 `overflow-wrap: anywhere`，防止包含 URL 的错误详情撑破设置弹窗布局。

---

## 4. 变更文件清单与版本基线

- **发布流水线与脚本**：
  - `.github/workflows/release.yml`
  - `scripts/generate-latest-json.mjs`
  - `src/core/updaterManifest.js`、`src/core/updaterManifest.d.ts`
- **前端更新状态与弹窗样式**：
  - `src/stores/updaterStore.ts`
  - `src/components/SettingsModal.vue`
- **单元测试**：
  - `src/stores/__tests__/updaterStore.test.ts`
  - `src/core/__tests__/generateLatestJson.test.ts`
- **版本号统一升级至 `0.6.4`**：
  - `package.json`、`package-lock.json`
  - `src-tauri/Cargo.toml`、`src-tauri/Cargo.lock`、`src-tauri/tauri.conf.json`
  - `src/stores/updaterStore.ts`、`README.md`
- **归档文档**：
  - `docs/specs/fix-0.6.4-updater-release-pipeline.md`

---

## 5. 验证记录（Verification）

1. **前端类型检查、全量单测与构建**：
   - `npm run typecheck` 通过。
   - `npm test` 通过（8 个测试文件共 42 个用例全部通过，含新增 `updaterStore.test.ts` 6 个用例与 `generateLatestJson.test.ts` 3 个用例）。
   - `npm run build` 通过。
2. **Rust 后端说明**：
   - 本次未修改 `.rs` 业务逻辑文件（仅升级 `Cargo.toml` / `Cargo.lock` 版本号至 `0.6.4`）；当前本地 Windows 环境未安装 MSVC `link.exe`，故本地未执行 `cargo test`，由 GitHub Actions `windows-latest` 与 `macos-latest` 发版构建验证。
3. **线上发布端到端验证（`v0.6.4` 已完成）**：
   - 已合并至 `main`（`2e7f5ff`）并推送标签 `v0.6.4`，GitHub Actions Run `48725339810` 全部成功：
     - `create-draft`：7s 通过
     - `publish-tauri (macos-latest, --bundles app,dmg)`：7m17s 通过
     - `publish-tauri (windows-latest, --bundles nsis)`：10m32s 通过
     - `publish-updater-manifest`：15s 通过（上传 `latest.json` 后原子取消 Draft 并设为 Latest）
   - 实测 `https://github.com/lijiajia5218/local-schedule/releases/latest/download/latest.json` 重定向至 `v0.6.4/latest.json` 并返回 `HTTP 200 OK`，`version` 为 `"0.6.4"`，`darwin-aarch64` 与 `windows-x86_64` 签名与下载地址均有效。
   - 升级后如遇云盘同步提示 `HTTP 403 ACCESS_TOKEN_SCOPE_INSUFFICIENT`，属 Google OAuth 细粒度授权页面未勾选 `drive.appdata` 云盘权限所致，退出重登并勾选该权限即可。
