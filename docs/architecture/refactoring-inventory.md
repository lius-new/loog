# 重构盘点（阶段 0）

采集日期：2026-12-04。loog 基于提交 `6f64bd2`，lgui 基于 `fc13ae3`。行数和函数长度是近似值：函数长度用临时脚本按花括号匹配统计（不含 `vendor/`），不是圈复杂度。

## 1. 模块地图（任务 0.3）

### loog（下表已统计部分约 25 万行 Rust，不含 vendor）

| 区域 | 行数 | 备注 |
|---|---|---|
| `src/app` | 124,932 | 最大的区域，占一半；含大量 `*_tests.rs` |
| `src/ui` | 61,174 | |
| `src/infrastructure` | 28,629 | |
| `src/domain` | 10,171 | |
| `src/features`、`src/model` | 未单独统计 | 之前的重构（R2/R5/R6）把部分状态迁到 `features/*` |
| `crates/editor-core` | 15,535 | |
| `crates/extension-host` | 5,136 | |
| `crates/workspace-api` | 2,049 | |
| `crates/extension-api` | 1,571 | |
| `crates/text-core` | 936 | |

已有的依赖方向门槛：`node scripts/architecture/check.mjs`（策略在 `scripts/architecture/policy.json`），当前通过：649 个源文件，22 个 root、37 个 editor、16 个 workspace 自有字段，0 个遗留例外文件。它是词法检查，不解析 Rust 类型和宏。

### lgui（约 5.8 万行）

| crate | 行数 |
|---|---|
| `lgui-core` | 32,436 |
| `lgui-widgets` | 6,942 |
| `lgui-platform-winit` | 5,756 |
| `lgui-render-skia` | 4,523 |
| `lgui-router` | 2,655 |
| `lgui-assets` | 1,759 |
| `lgui-platform-win32` | 1,439 |
| `lgui-store` | 1,064 |
| `lgui-services` | 947 |
| `lgui-diagnostics` | 442 |
| `lgui-render-api` | 391 |

lgui 没有任何超过 1500 行的源文件；它的问题在函数长度（见 §4）。

## 2. COMPAT 与临时物（任务 0.4）

### COMPAT 标记（loog 共 37 处，lgui 为 0；各组数量为近似值）

按“稳定原因”归类，后续清债阶段按组处理，不逐个孤立删除：

| 原因组 | 处数 | 位置概要 |
|---|---|---|
| `legacy-ui-mount` | 5 | `ui/statusbar.rs`、`ui/extension_widgets.rs`、`features/extensions/ui.rs`、`app/extensions/ui.rs`、`wit/loog-extension/world.wit` |
| `base-extension-world` | 3 | `wit/loog-extension/world.wit`、`wit/loog-extension/deps/ui/world.wit` |
| `preview-protocol-v1` | 3 | `infrastructure/extensions/preview.rs`、`features/extensions/preview.rs`、`features/extensions/manifest.rs` |
| `document-command-default` | 2 | `features/extensions/manifest.rs`、`app/extensions/mod.rs` |
| `native-*`（语言服务/符号/大纲/保存/供应商/定位等） | 约 12 | `app/language_ui/*`、`app/extensions/*`、`app/outline_view.rs` |
| `local-*`（本地会话/布局/文档/信任文件） | 约 7 | `domain/workspace_session.rs`、`app/workspace_session.rs`、`domain/document.rs`、`features/extensions/trust.rs` |
| 其他 | 约 4 | 终端 bash/键位、单实例协议、git 环境索引、打包引擎范围、ANSI 主题 |

其中与扩展 ABI 绑定的（`legacy-ui-mount`、`base-extension-world`、`preview-protocol-v1`）受宪法 C3 约束：要删就要同步 `loog-extensions` 并写迁移方式。与本地存盘格式绑定的（`local-*`）受 C2 约束：删除前必须确认没有用户还持有旧格式的文件。

### 临时物与遗留文档

- `.tmp/`：被 `.gitignore` 忽略，不入库，但占用 **3.1 GB**，内含旧的 `Loom-titlebar-*.exe/.pdb`、临时脚本，以及 `appdata-loog-backup-20261119/`（疑似你的数据备份，**不要未经你同意删除**）。
- `Cargo.toml` 的 `exclude` 里有 `.tmp/lgui`：指向上述临时目录，是清债项。
- `.cargo/config.toml`：本机专用，已被 `.git/info/exclude` 排除，保持不提交；`config.toml.off` 是它的关闭副本。
- `scripts/baseline/fixtures/startup-probe.rs`、`scripts/package/windows/launch-probe.rs`：是测试夹具，不是遗留探针，保留。
- lgui 根目录的 `BLUR_DESIGN_DRAFT.md`、`MEMORY_GOVERNANCE_PLAN.md`：草稿/计划文档，清债阶段决定归档或删除。
- 源码里没有发现 `memprobe`、计数分配器等探针残留。

## 3. loog 对 lgui 的使用（任务 0.5）

- loog 以 git 依赖 `https://github.com/lius-new/lgui.git` 引入 lgui，本机用 `.cargo/config.toml` 的 `[patch]` 指向 `../lgui`。
- 693 个 loog 源文件中有 244 个直接引用 `lgui::`（约 35%）。
- 引用的模块分布（出现次数）：`lgui::core` 320、`lgui::prelude` 209、`lgui::session` 160、`lgui::render_skia` 133、`lgui::application` 104、`lgui::backend` 94、`lgui::window` 87、`lgui::services` 49、`lgui::assets` 49、`lgui::icons` 30、`lgui::text` 18，另有少量顶层类型（`RenderResources`、`WidgetValue`、`ApplicationHandle` 等）。
- 值得在边界阶段重点看的信号：`lgui::render_skia`（133 次）和 `lgui::backend`（94 次）说明应用层直接接触渲染和平台后端，这类使用最可能是越界的；`lgui::core` 320 次说明核心内部类型暴露得较多，哪些该公开需要逐个判断。
- 此处只统计了引用，尚未判断每处是否越界；判断属于阶段 1。

## 4. 超限文件与函数（任务 0.6）

按宪法 §4 的上限（文件 ≤ 1500 行，函数 ≤ 100 行）。

### 文件

loog 有 **29 个**文件超过 1500 行（7 个超过 3000 行），lgui 为 0。前 12 名：

| 行数 | 文件 |
|---|---|
| 6680 | `src/app/extensions/tests.rs` |
| 5720 | `src/app/editor_view_tests.rs` |
| 4542 | `src/app/git_view_tests.rs` |
| 4483 | `src/app/extensions/mod.rs` |
| 3433 | `src/ui/git/panel.rs` |
| 3173 | `src/app/git.rs` |
| 3164 | `src/infrastructure/git/backend.rs` |
| 2963 | `src/ui/editor/view.rs` |
| 2751 | `src/app/terminal_view_tests.rs` |
| 2622 | `src/domain/workspace.rs` |
| 2480 | `src/app/shell.rs` |
| 2328 | `src/app/diff_view.rs` |

其余 17 个在 1524–2284 行之间，完整列表可用 `git ls-files '*.rs' | xargs wc -l` 复现。

### 函数

| 仓库 | 函数总数 | >100 行 | >200 行 | 非测试 >100 行 |
|---|---|---|---|---|
| loog | 10,168 | 356 | 99 | 286 |
| lgui | 3,165 | 41 | 11 | 37 |

最长的非测试函数：

| 行数 | 位置 |
|---|---|
| 2310 | loog `src/app/shell.rs:43` `render_app` |
| 1132 | loog `src/ui/editor/view.rs:77` `render` |
| 1076 | loog `src/app/extensions/host/resource_acceptance.rs:748` `native_language` |
| 699 | loog `src/ui/markdown/reader.rs:221` `render_in` |
| 567 | loog `src/app/extensions/host.rs:151` `apply_one` |
| 473 | lgui `crates/lgui-widgets/src/widgets/text_input.rs:515` `from` |
| 463 | loog `src/ui/terminal/view.rs:1173` `render_tab_strip` |
| 315 | lgui `crates/lgui-core/src/core/scene/render/projection.rs:4` `project_command` |
| 312 | lgui `crates/lgui-core/src/runtime/host/commit.rs:36` `commit_projection` |

`render_app` 单个函数 2310 行，是全项目最突出的单点，也与之前内存/缩放性能工作所在的热点路径重合。

**圈复杂度**尚未测量：这里没有可用的复杂度工具。可行做法是对被改动的 crate 启用 `clippy::cognitive_complexity`（阈值写进 `clippy.toml`）。这需要跑 clippy，在宪法允许的 G2 范围内，由你决定何时执行。

## 5. 性能基线现状（任务 0.1、0.2）

现有工具：

- `scripts/baseline/run.mjs`：性能组 `language-service`、`editor`、`ui`、`file`、`search`、`terminal`，每组先预热再采 N 个样本，报告中位数和范围。
- `src/app/bench.rs`：debug 构建的缩放测量驱动，由环境变量 `LOOG_BENCH_COMMIT` 触发，会真实打开窗口。
- `scripts/baseline/startup-smoke.mjs`：启动与正常关闭检查，要先做 release 构建。

**与现有约束的冲突**（需要你决定）：

1. 现有性能组的测试入口是 `cargo test --release`，而你此前要求只做 debug 测量、不做 release 构建。
2. 空窗口内存、冷启动耗时、缩放耗时必须真正启动 Loog 窗口才能测，而你此前要求不要启动或操作应用做检查。

> 2026-12-05 注：本文是阶段 0 的采集快照，数字已过期。当前：超 1500 行文件 0 个；圈复杂度已用 clippy `cognitive_complexity`（阈值 15，非测试代码）度量并清零，见 refactoring-progress.md 6.3。
