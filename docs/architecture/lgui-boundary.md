# lgui 与 loog 的边界（阶段 1）

依据：[重构宪法](refactoring-constitution.md)。采集于 2026-12-04，loog 固定使用 lgui 提交 `fc13ae3`，本机用 `.cargo/config.toml` 指向 `../lgui`。

## 1. lgui 公开面现状（任务 1.1）

| crate | `pub` 声明数 | glob 重导出 | `#[doc(hidden)]` |
|---|---|---|---|
| lgui-core | 1461 | 9 | 27 |
| lgui-widgets | 222 | 5 | 0 |
| lgui-router | 105 | 5 | 0 |
| lgui-services | 89 | 0 | 7 |
| lgui-assets | 76 | 0 | 10 |
| lgui-store | 60 | 3 | 0 |
| lgui-render-skia | 47 | 0 | 0 |
| lgui-platform-win32 | 43 | 0 | 4 |
| lgui-diagnostics | 36 | 0 | 2 |
| lgui-render-api | 30 | 1 | 1 |
| lgui-platform-winit | 12 | 0 | 0 |

根 crate `lgui/src/lib.rs` 是门面，它的做法决定了公开面：

- `pub use lgui_core::*;`、`pub use lgui_router::*;`、`pub use lgui_store::*;`、`pub use lgui_widgets::widgets::*;` 都是整包重导出。也就是说，lgui-core 里每一个 `pub` 项（约 1461 个）自动成为 `lgui::` 的公开 API，没有人为筛选。
- `pub use lgui_render_skia as render_skia;` 把整个 Skia 渲染 crate 原样暴露。
- `prelude` 另外手写了一份重复的重导出清单，与顶层导出并存。
- `lgui::backend` 模块被标为 `#[doc(hidden)]`，即“不属于公开契约”。

结论：lgui 目前没有一个被刻意设计的边界。“公开”等于“写了 `pub`”。

## 2. loog 的越界使用（任务 1.2）

之前统计的 `lgui::render_skia` 133 次、`lgui::backend` 94 次，实际拆开后是：

| 项 | 次数 | 性质 |
|---|---|---|
| `lgui::backend::install_text_environment` + `lgui::render_skia::skia_text_system_handle` | 各 93 | **全部在测试代码里**，每次是同一段 4 行样板 |
| `lgui::render_skia::SkiaSoftwareSurface` | 约 38 | 测试里做无窗口渲染 |
| `lgui::render_skia::TextRasterization` | 2 | **生产代码**（`ui/markdown/native.rs`，为透明瓦片选择灰度栅格化策略）；是目前唯一的生产越界，需要 lgui 提供公开的文字栅格化策略接口（步骤 C） |
| `lgui::backend::session_memory_usage` | 1 | 测试（`app/explorer_view.rs`） |

要点：

1. **loog 的生产代码基本不直接依赖 Skia 渲染或后端接口。** 应用入口只用 `lgui::{WinitApplication, WinitWindowIcon, WinitWindowOptions}` 和 `GraphicsPreference`，边界在生产路径上比预想的干净。
2. **越界集中在测试脚手架**，并且依赖的是被 lgui 标为 `#[doc(hidden)]` 的 `lgui::backend`。这违反了“只通过公开 API 使用 lgui”的原则。
3. 样板重复 93 处，让 lgui 的任何调整都要改 93 个地方。

## 3. lgui::core 的暴露（任务 1.3）

loog 对 lgui 顶层的引用主要是：`UiSession`（160）、`WindowId`（86）、`AppView`（62）、`ApplicationContext`（42）、`Clipboard` 相关（约 40）、`TextLayoutRequest` 等文字布局类型（约 15）。这些都是应用开发的正常接口，应该保留为公开。

值得单独审视的：

- `dispatch_runtime_output`（约 150 处调用、30 个文件，核对过全部位于测试代码内）：名字表明是运行时内部分发函数，loog 用它在测试里注入输入事件。更合适的做法是由 `UiSession` 提供公开的输入注入方法。
- `lgui::core::{group, clip, described, described_with_events, context_provider, component}`：构建视图的底层函数，需要判断是否属于面向应用的稳定接口。
- `lgui::renderer::{FrameInfo, FrameReason, MemoryPressure}`：测试里手动驱动渲染帧。

## 4. 收敛设计（任务 1.4）

原则：先在 loog 一侧把越界集中到一处（不改 lgui，风险最低），再让 lgui 提供正式的公开替代，最后收紧 lgui 的公开面。

| 步骤 | 内容 | 影响 | 状态 |
|---|---|---|---|
| A | loog 增加 `ui::test_support::install_text_environment`，把 93 处样板收敛为一个函数 | 仅 loog 测试代码，行为不变 | **已完成** |
| B | 对 `SkiaSoftwareSurface` 的 38 处使用同样收敛为一个测试别名 `ui::test_support::TestSurface` | 仅 loog 测试代码 | **已完成** |
| C | lgui 增加公开、有文档的“无窗口测试支持”接口，不再要求使用 `#[doc(hidden)]` 项 | lgui 纯新增 API；loog 同批改用 | **文字环境部分已完成**（lgui `e6aebe3` 的 `lgui::testing::install_skia_text_environment`）。输入注入（`dispatch_runtime_output`，约 150 处测试调用）尚未处理 |
| D | lgui 门面去掉整包 glob 重导出，改为显式清单；`render_skia` 不再整体暴露 | lgui 破坏性变更，升 minor 版本并写迁移说明；loog 同批适配 | 待办 |
| E | 为 lgui 增加依赖方向与公开面检查（对照 loog 的 `scripts/architecture/check.mjs`），并把 loog 的同类检查扩展到“禁止使用 `#[doc(hidden)]` 项” | CI | 待办 |

步骤 C、D 会破坏兼容或新增公开接口，按宪法 C7 必须在同一批变更里让两个仓库都能编译，并写迁移说明。D 的清单需要逐项判断，我会在做之前给出“保留/移除”清单供你确认（停止条件 2）。
