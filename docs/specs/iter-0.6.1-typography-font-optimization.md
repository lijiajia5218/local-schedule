# iter-0.6.1 技术规格说明书：客户端最佳单字体体系、紧凑整数阶梯与双端排版优化

> **迭代编号**：`iter-0.6.1`（目标发版：`v0.6.1`）
> **迭代分支**：`iter-0.6.1`（基于 `main` `d47b449` / `v0.6.0` 代码基线）
> **适用平台**：macOS + Windows 桌面客户端（Tauri 2 + Vue 3 + TypeScript）
> **文档状态**：Implemented（已完成与 `v0.6.0` 的兼容整合及本地自动化验证）

---

## 1. 迭代定位与设计原则（Overview & Design Philosophy）

本迭代回归桌面工具「**展现即最佳**」的产品原则：**不引入任何字体、字号或背景自定义设置项**，而是由工程侧完成审慎权衡与精细调校，出厂即交付一套克制、锐利、跨端和谐的唯一最佳实践：

1. **唯一现代无衬线字体体系**：不使用宋体与文楷，也完全淘汰观感陈旧的微软雅黑默认呈现；针对 macOS 与 Windows 渲染内核差异，采用**双端各自最优**的单一字体栈与平滑策略。
2. **唯一紧凑整数化字号阶梯**：契合效率工具紧凑视图调性（不采用大字号），全站清零 `.5px` 非整数字号，收敛至 `11 / 12 / 13 / 14 / 15 / 16 / 20px` 纯整数阶梯（含 `v0.6.0` 新增的同步弹出面板与首次同步弹窗）。
3. **唯一暖纸米白配色（Nordic Warm Paper）**：延续既有高接受度的纸感配色体系，仅修正启动瞬时底色与文字墨色对比细节。
4. **100% 离线与零 Schema 变更**：严禁外网 CDN，保持 `v0.6.0` 的 `CURRENT_SCHEMA_VERSION = 4` 与全部 Google 登录/云盘同步功能完整无损。

---

## 2. 现行排版问题诊断（Root Cause Summary）

经全面审查 `v0.5.1` 及 `v0.6.0` 的样式代码（`tokens.css`、`base.css` 及全部 12 个 `.vue` 组件），当前字体观感欠佳及「重点加粗文字尤其粗糙」由以下 6 点直接导致：

1. **Windows 字体栈断层与“700 粗体断崖”**：Windows 上跳过 Apple 字体直接落入 `'Microsoft YaHei'`，而微软雅黑仅内建 `400` 与 `700` 两个静态字重；周重点（`600`）与顶栏品牌（`650`）全部向上吸附至笨重发闷的 `700 Bold`，而 `500` / `550` 向下塌缩为 `400`。
2. **遍布全站的 `.5px` 小数字号**：存在大量 `13.5px`、`12.5px`、`11.5px`、`10.5px`、`14.5px`，导致汉字在 Windows 100%/125% DPI 及非 Retina 屏下发生次像素提示失真、笔画发虚。
3. **中文负 `letter-spacing` 挤压**：`-0.015em`（`.brand-title`、`.day-title`）、`-0.012em`（`.week-range`）、`-0.01em`（`.focus-name`）、`-0.005em`（`.task-title`）压缩汉字间隙，叠加加粗后笔画粘连。
4. **非标字重与重字重滥用**：使用 `550`（周重点胶囊）、`650`（品牌标题、`AccountSyncPopover`、`FirstSyncModal`）及 `700`（日视图标题、弹窗标题、头像兜底字），导致字体映射失真或过重。
5. **缺失 `font-synthesis-weight: none`**：`Consolas` / `SF Mono` 等在遇到 `600` 时易被浏览器强行拉伸合成“伪粗体”。
6. **冷启动底色不匹配**：`index.html` 中 `body` 内联 `background-color: #f6f8fb` 与画布 `--bg-canvas: #f6f5f1` 不一致，加载瞬间有轻微色差闪烁。

---

## 3. 双端各自最优字体方案（Platform-Optimal Font Stack）

启动时在 `<html>` 上标记 `data-platform="macos" | "windows"`，让两端各自发挥最佳水准：

### 3.1 macOS 方案（`[data-platform="macos"]`）

```css
:root[data-platform='macos'] {
  --font-sans: -apple-system, BlinkMacSystemFont, 'SF Pro Text', 'PingFang SC',
    'Hiragino Sans GB', sans-serif;
  --font-mono: 'SF Mono', ui-monospace, Menlo, monospace;
}
```

- 苹果原生 `SF Pro Text` + `PingFang SC` 拥有完整的 `400 / 500 / 600` 纤细字重与官方校准的中英文基线，零额外包体与启动加载开销，保留 `-webkit-font-smoothing: antialiased; -moz-osx-font-smoothing: grayscale;`。

### 3.2 Windows 方案（`[data-platform="windows"]`）

```css
:root {
  --font-sans: 'Inter Variable', 'Noto Sans SC Variable', 'Segoe UI',
    'Microsoft YaHei UI', sans-serif;
  --font-mono: 'Cascadia Mono', 'JetBrains Mono', 'Consolas', ui-monospace, monospace;
}
```

- **西文与数字由 `Inter Variable` 承载**（`@fontsource-variable/inter`，SIL OFL 1.1），**中文由 `Noto Sans SC Variable`（思源黑体可变版）承载**（`@fontsource-variable/noto-sans-sc`，SIL OFL 1.1），提供真连续 `400 / 500 / 600` 字重彻底取代微软雅黑 `700` 粗黑断崖。
- 仅在 `src/main.ts` 判断 `dataset.platform !== 'macos'` 时按需加载本地离线 WOFF2 Unicode Range 分片（100% 离线零外网请求）。
- Windows 上不套用 macOS 专用的 `antialiased` 变细，保留 DirectWrite 原生清晰笔划。

---

## 4. 唯一紧凑整数化字号阶梯与克制字重体系（Type Scale & Weight System）

### 4.1 全局字号、字重 Tokens 与渲染护栏

- **纯整数字号阶梯（`src/styles/tokens.css`）**：`--text-xs: 11px`、`--text-sm: 12px`、`--text-base: 13px`、`--text-md: 14px`、`--text-lg: 15px`、`--text-xl: 16px`、`--text-2xl: 20px`。
- **三档克制字重**：`--weight-regular: 400`、`--weight-medium: 500`、`--weight-semibold: 600`。
- **渲染护栏（`src/styles/base.css`）**：全局启用 `font-synthesis-weight: none; text-rendering: optimizeLegibility;`；全站清除中文负 `letter-spacing`。

### 4.2 核心及同步组件统一调校清单

- **周重点**（`WeeklyFocusPanel.vue`）：`.focus-name` 改为 `14px / 500 / letter-spacing: 0.005em` + `--text-ink`（`#181d23`）；胶囊标签改为 `11px / 500`。
- **周待办 & 周备忘**（`DayTasksCell.vue`、`DayMemosCell.vue`）：正文统一 `13px / 400`（备忘采用 `--text-memo: #464f5d`），时间与提醒胶囊统一 `11px / 500`。
- **日视图**（`DayView.vue`）：`.day-title` 为 `20px / 600 / 0.005em`，`.task-name` 为 `15px / 500`，`.memo-content` 为 `14px / 400`，`.time-badge` 为 `12px / 500`。
- **顶栏 & 周标题**（`AppTopBar.vue`、`WeekBlock.vue`、`WeekView.vue`）：`.brand-title` 为 `15px / 600`，`.week-range` 为 `14px / 500`，`.sync-avatar-fallback` 为 `11px / 600`。
- **弹窗 & 提示**（`AccountSyncPopover.vue`、`FirstSyncModal.vue`、`SettingsModal.vue`、`ExportModal.vue`、`UndoToast.vue`）：弹窗标题统一 `16px / 600`，清零 `13.5px` / `12.5px` / `11.5px` / `10.5px` 及 `650` / `700`。

---

## 5. 变更文件清单与验证标准（Files & QA）

### 5.1 变更文件清单

- 字体与构建配置：`package.json`、`package-lock.json`、`src-tauri/tauri.conf.json`、`src-tauri/Cargo.toml`、`src-tauri/Cargo.lock`、`src/stores/updaterStore.ts`（统一版本至 `0.6.1`）。
- 入口与全局样式：`index.html`、`src/main.ts`、`src/styles/tokens.css`、`src/styles/base.css`。
- 全量 UI 组件：12 个 `.vue` 组件（`AppTopBar.vue`、`AccountSyncPopover.vue`、`FirstSyncModal.vue`、`DayMemosCell.vue`、`DayTasksCell.vue`、`DayView.vue`、`ExportModal.vue`、`SettingsModal.vue`、`UndoToast.vue`、`WeekBlock.vue`、`WeekView.vue`、`WeeklyFocusPanel.vue`）。
- 文档：`README.md`、`docs/specs/iter-0.6.1-typography-font-optimization.md`。

### 5.2 验证标准

1. **静态 CSS 规范扫描**：`src/styles/*.css` 与全部 12 个 `src/components/*.vue` 中 **0 处** `.5px` 字号、**0 处** `font-weight: 550/650/700`、**0 处**负 `letter-spacing`。
2. **全量前端检查**：`npm run typecheck`、`npm test`（含 `syncStore.test.ts`）与 `npm run build`（`dist/` 零外网字体 CDN 请求）全部通过。
3. **Rust 后端检查**：`cargo test --manifest-path src-tauri/Cargo.toml --locked`（含 `v0.6.0` 全部 sync & auth 单测）全通过。
