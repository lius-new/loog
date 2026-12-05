# 重构进度台账

依据：[重构宪法](refactoring-constitution.md)。每次工作开始先读本文，结束时更新本文。

状态：`待办` / `进行中` / `完成` / `阻塞`。任务完成 = 代码改完 + 验收门槛通过 + 本表更新 + 已提交。

## 总览

| 阶段 | 内容 | 状态 | 完成度 | 阶段 G2 |
|---|---|---|---|---|
| 0 基线 | 性能内存基线、热点剖析、模块地图、COMPAT 与探针盘点、跨 lgui/loog 使用点盘点 | 完成 | 6/6 | 已跑（仅工具自测，无 Rust 改动） | 未跑 |
| 1 边界 | lgui 公开 API 梳理，loog 使用收敛，依赖方向检查入 CI | 完成 | 10/10（步骤 D 并入阶段 2） | 已跑 |
| 2 lgui 内部 | render-api → core → render-skia/platform → widgets → services/router/store | 待办 | 0/0 | 未跑 |
| 3 loog 底层 | text-core、editor-core、workspace-api、domain | 待办 | 0/0 | 未跑 |
| 4 loog 应用层 | git 相关、extensions、shell、diff_view、editor/view 及各测试文件 | 待办 | 0/0 | 未跑 |
| 5 清债 | COMPAT、探针、临时文件、脚本冗余 | 待办 | 0/0 | 未跑 |
| 6 收尾 | 全量验证、性能复测与专项优化、文档、发布演练 | 待办 | 0/0 | 未跑 |

后续阶段的任务在其前一阶段结束、清单经你确认后展开，避免凭空列出过期的任务。

## 阶段 0 任务

| # | 任务 | 状态 | 提交 | 验证/产出 |
|---|---|---|---|---|
| 0.1 | 固定测量口径并取性能与内存基线（debug，每项 1–3 次），写入基线文档 | 完成 | | [refactoring-baseline.md](refactoring-baseline.md) §1；语言服务组条目陈旧未取得 |
| 0.2 | 热点剖析，回填宪法 §5.1 的目标值 | 完成（目标值待你确认后写入宪法） | | baseline §3、§4 |
| 0.3 | 模块地图：两个仓库的 crate、模块、依赖方向、体量 | 完成 | | [refactoring-inventory.md](refactoring-inventory.md) §1 |
| 0.4 | 盘点全部 `COMPAT(...)` 标记与临时探针/原型代码 | 完成 | | inventory §2 |
| 0.5 | 盘点 loog 对 lgui 的所有使用点，标出越界使用 | 完成（统计引用，越界判断归阶段 1） | | inventory §3 |
| 0.6 | 巨型文件与高复杂度函数清单（按宪法 §4 上限） | 完成（圈复杂度待工具） | | inventory §4 |

## 阶段 1 任务

设计与依据见 [lgui-boundary.md](lgui-boundary.md)。

| # | 任务 | 状态 | 提交 | 验证/产出 |
|---|---|---|---|---|
| 1.1 | 梳理 lgui 公开面 | 完成 | | boundary §1 |
| 1.2 | 判断 loog 对 render_skia/backend 的使用 | 完成 | | boundary §2：生产代码干净，越界在测试脚手架 |
| 1.3 | 判断 lgui::core 暴露 | 完成 | | boundary §3 |
| 1.4 | 设计收敛方案 | 完成 | | boundary §4（步骤 A–E） |
| 1.5 | 步骤 A：把 93 处文字环境样板收敛为一个测试助手 | 完成 | 见下方日志 | 编译通过；聚焦测试 46 通过 |
| 1.6 | 步骤 B：收敛 SkiaSoftwareSurface 的约 38 处使用 | 完成 | 见日志 | 全部改用 `ui::test_support::TestSurface`；编译与聚焦测试通过 |
| 1.7 | 步骤 C：lgui 提供公开的无窗口测试支持接口，loog 同批改用 | 部分完成 | lgui `e6aebe3`；loog 见日志 | 已加 `lgui::testing::install_skia_text_environment`，loog 已改用并把 lgui 钉到 `e6aebe3`。`TextRasterization` 的生产使用待决（见阻塞与待决） |
| 1.8 | 步骤 D：收紧 lgui 公开面 | 并入阶段 2 | | 你选了方案 3（按可见性收紧）：门面不变；阶段 2 重构 lgui-core 时逐项把内部项改为 `pub(crate)` 或 `#[doc(hidden)]`，并让 `UiSession` 提供公开的输入注入方法，取代 `dispatch_runtime_output`（约 150 处测试调用）。见阶段 2 任务 |
| 1.9 | 步骤 E：lgui 公开面与依赖方向检查；loog 检查禁用 doc(hidden) 项 | loog 侧完成 | 见日志 | 架构检查新增“`lgui::backend` 是隐藏接口”规则，登记 1 个例外（`app/explorer_view.rs` 的 `session_memory_usage`）；检查自测 68 通过。lgui 侧检查待步骤 D 之后设计 |
| 1.10 | 阶段 1 的 G2 | 完成（含 1 项已登记的已知失败） | 见日志 | loog：全量测试 2617 通过 0 失败，clippy 零告警，fmt 干净，架构检查与脚本自测（111）通过。lgui：400 通过 1 失败，失败项 `portable_skia_contains_no_window_system_adapter_code` 是早就存在的真实问题，已列为阶段 2 首项 |

## 阻塞与待决

- **推送顺序：** loog 的 `Cargo.toml` 现在钉着 lgui `e6aebe3`，该提交只在本机。要让别人和 CI 能构建 loog，必须先推送 lgui，再推送 loog。推送需要你同意。
- **`TextRasterization`（生产越界）：** loog 的 `ui/markdown/native.rs` 直接用 `lgui::render_skia::TextRasterization`。loog 本身也直接依赖 skia-safe，所以 `render_skia` 可能本来就是有意公开的集成点，不一定要隐藏。这影响步骤 D 的取舍，见下。
- **步骤 D（去掉整包 glob 重导出）需要你选方案**，见最终汇报。


## 日志

- 2026-12-04：台账建立，宪法 v1.2。
- 2026-12-04：完成 0.3–0.6，产出 refactoring-inventory.md；0.1/0.2 因测量口径冲突阻塞。
- 2026-12-04：测量口径定为“仅 debug、不启动应用”（宪法 v1.3）；0.1/0.2 完成，基线见 refactoring-baseline.md。发现 `scripts/baseline/cases.mjs` 的 `language-service` 条目陈旧（测试已不存在），列入阶段 5。
- 2026-12-04：阶段 1 步骤 A、B 完成（loog 测试对 lgui 低层接口的依赖收敛到 `ui/test_support.rs` 一处）。生产代码里唯一剩下的低层使用是 `ui/markdown/native.rs` 的 `lgui::render_skia::TextRasterization`（2 处），归入步骤 C/D。
- 2026-12-04：步骤 A、B 最初把助手放在 `app::test_support`，导致 ui 测试依赖 app，架构检查失败（我提交前漏跑检查）。已改放 `ui::test_support` 修复；此后每次提交前都先跑 `node scripts/architecture/check.mjs`，失败不提交。
- 2026-12-04：步骤 C（部分）：lgui `e6aebe3` 新增 `lgui::testing`；loog 的测试助手改用它，并把 lgui 钉到该提交。
- 2026-12-04：步骤 E（loog 侧）：架构检查禁止未登记地使用隐藏的 `lgui::backend`。
- 2026-12-04：步骤 D 采用方案 3，并入阶段 2。
- 2026-12-04：阶段 1 G2。loog 测试 2617 通过；顺带修复 3 处早就存在的 clippy 问题和 7 个文件的 fmt 差异（各自单独提交）。lgui 的 `portable_skia_contains_no_window_system_adapter_code` 仍失败：render-skia 里的 `system_rasterization` 直接调用 Win32 的 `SystemParametersInfoW`，属于平台适配代码，应移到平台层并通过注入提供。这是阶段 2 的第一个任务。
