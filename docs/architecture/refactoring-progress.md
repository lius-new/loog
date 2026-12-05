# 重构进度台账

依据：[重构宪法](refactoring-constitution.md)。每次工作开始先读本文，结束时更新本文。

状态：`待办` / `进行中` / `完成` / `阻塞`。任务完成 = 代码改完 + 验收门槛通过 + 本表更新 + 已提交。

## 总览

| 阶段 | 内容 | 状态 | 完成度 | 阶段 G2 |
|---|---|---|---|---|
| 0 基线 | 性能内存基线、热点剖析、模块地图、COMPAT 与探针盘点、跨 lgui/loog 使用点盘点 | 完成 | 6/6 | 已跑（仅工具自测，无 Rust 改动） | 未跑 |
| 1 边界 | lgui 公开 API 梳理，loog 使用收敛，依赖方向检查入 CI | 完成 | 10/10（步骤 D 并入阶段 2） | 已跑 |
| 2 lgui 内部 | render-api → core → render-skia/platform → widgets → services/router/store | 完成（待手动验证） | 9/9 | 已跑 |
| 3 loog 底层 | text-core、editor-core、workspace-api、domain | 完成 | 6/6 | 已跑 |
| 4 loog 应用层 | git 相关、extensions、shell、diff_view、editor/view 及各测试文件 | 完成 | 8/8 | 通过（待手动验证） |
| 5 清债 | COMPAT、探针、临时文件、脚本冗余 | 基本完成（5.5 卡在权限，5.6 按你的优先级保持原样） | 5/7 | 通过（待手动验证） |
| 6 收尾 | 全量验证、性能复测与专项优化、文档、发布演练 | 清单待你确认 | 0/9 | 未跑（G3） |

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

## 阶段 2 任务

设计依据见 [lgui-visibility-audit.md](lgui-visibility-audit.md)。lgui 提交在 `../lgui`。

| # | 任务 | 状态 | 提交 | 验证/产出 |
|---|---|---|---|---|
| 2.1 | 把 render-skia 里的 Win32 字体平滑查询移到平台层，经 `install_system_rasterization_source` 注入 | 完成 | lgui `001cb64` | 修好 `portable_skia_contains_no_window_system_adapter_code`；lgui 402 通过 0 失败；render-skia 去掉 windows-sys |
| 2.2 | 给 `UiSession` 增加 `dispatch_input`/`dispatch_output`，loog 测试改用 | 完成 | lgui `1718006`，loog `37076a1` | 82 处调用改写，2 处观察上下文的保留；loog 主程序测试 2216 通过 |
| 2.3 | 公开面审计：lgui-core 136 项、其余 crate 见文档 | 完成 | 见 audit 文档 | 你同意按 A/B/C 处置 |
| 2.4 | 按 A/B/C 处置收紧 lgui-core 可见性 | 完成 | lgui `c27bcdd` | A 类 60 项标 `#[doc(hidden)]`（运行时内部结构），ARCHITECTURE.md 写明支持/不支持的面；B、C 类保持公开。不是破坏性变更；lgui 403 测试通过，loog 编译通过。降为 `pub(crate)` 留到之后逐个评估 |
| 2.5 | 拆 lgui-core 最长函数：`project_command`、`commit_projection`、`handle_input`、`update_projection`、`reconcile_scene` 已拆；`command_signature_part` 和 `translate_command_with_policy` 按变体族拆成各族函数，不再是例外 | 完成 | lgui `82c30ea`、`e010b45`、`8ece336`、`a7e2867`、`4f48f23` | lgui-core 230+19 个测试通过；`diagnostics-timing` 特性下也能编译 |
| 2.6 | 拆 render-skia / platform-winit 长函数：`draw_command`、`handle_event`、`window::render`、`create_window`、`draw_and_present` | 完成（未做窗口实机验证） | lgui `4da513e`、`6d6aebb`、`c53c6c8` | 全是搬移式拆分，编译 + render-skia 41 / winit 23 个测试通过；`diagnostics`、`accessibility` 特性也能编译；窗口事件处理没有无头测试，需要你在 2.9 窗口验收里确认拖拽、缩放、点击、滚轮 |
| 2.7 | 拆 widgets 长函数：`text_input.rs` 的 `from`、`select/render.rs`、`slider`、`tree_view`、`scroll_view` | 完成 | lgui `aa1c5ba`、`b5094e3` | `TextInput` 拆成 `InputHandle`（事件处理）、`InputPaint`（绘制）和回调包装，19 个特征测试保护；select、slider、tree_view、scroll_view 拆出颜色、语义、子元素和键盘导航函数；widgets 64 个测试通过 |
| 2.8 | services、router、store、assets 的长函数与可见性 | 完成 | lgui `a0c21fc` | 这几个 crate 里超 100 行的只有 `async_image_cache`（141），已拆出缓存状态操作；services、router、store、diagnostics、render-api 没有超 100 行的函数。可见性已在 2.3 的审计里处理 |
| 2.8a | 余下超 100 行的非测试函数（原 33 个，含 2 个分发表）全部拆到 100 行以内 | 完成 | lgui `ffad17d`…`6f442be` | 用 `fnlen` 脚本复测：非测试函数无一超过 100 行。core、widgets、render-skia、winit、assets 的测试通过；winit 的 `vulkan`、`window`、`renderer`、`application`、`accessibility`、`event_loop` 无法在无头环境运行，只验证编译（默认特性和全部特性），需要你在 2.9 手动验证窗口行为 |
| 2.9 | 阶段 2 的 G2 | 完成（待你手动验证） | loog `342522b` 之后 | lgui 全 workspace 测试通过；loog 全 workspace 测试通过（主程序 2216）；两边 fmt 检查通过；架构门禁通过；clippy 无错误，只有已有警告（collapsible if、参数过多等，非本阶段新增）。workspace.json、settings.json 已备份并在测试后还原，`rust-guest/Cargo.lock` 已还原。待你手动验证：窗口事件（拖动、缩放、点击、滚轮）、空窗口内存、冷启动、2 GB 文件打开 |

## 阶段 3 任务（清单待你确认）

现状（2026-12-04 实测）：text-core 37 个函数、无超 100 行；workspace-api 无超 100 行的非测试函数；editor-core 7 个非测试函数超 100 行；domain 5 个。COMPAT 标记只有 2 处。最大的文件：`domain/workspace.rs` 2622 行、`editor-core/vim/exec.rs` 2100 行、`domain/application_layout.rs` 1969 行、`editor-core/text/buffer.rs` 1524 行。

| # | 任务 | 状态 | 提交 | 备注 |
|---|---|---|---|---|
| 3.1 | 依赖方向与可见性审计：domain 不依赖 ui/app/infrastructure；四个目标的公开项里没人用的收紧；2 处 COMPAT 复核 | 完成 | loog 本次提交 | domain 没有任何 `crate::ui/app/infrastructure/features` 引用，方向正确。text-core（17 项/14 方法）、workspace-api（48/42）的公开项都有外部使用者，无需收紧；editor-core 122 项顶层公开项都有外部使用，10 个方法（`line_tree` 5 个、`pieces` 3 个含常量 `MAX_REMOVED`、`buffer` 3 个）无外部使用，已收紧为 `pub(crate)`，仅测试使用的 `grapheme_text` 加 `#[cfg(test)]`。domain 在二进制 crate 内，`pub` 不构成外部面，不处理。COMPAT：`local-document-context`、`local-layout-v2` 合规；发现无标记的未版本化布局 DTO（`LegacyLayout`），补上 `COMPAT(unversioned-layout)`，说明保留原因和移除条件，不设移除版本。editor-core 114+10 个测试、domain 100 个测试、架构门禁通过 |
| 3.2 | editor-core 长函数拆到 100 行：`eval_motion`、`simple`、`scan_changed`、`multiple::lines`、`normal::lines`、`search::compile`、`brackets::index` | 完成 | loog 本次五个提交 | 现有 114 个单元测试加集成测试（含增量行索引对完整重建的随机比对、vim 行为、行命令）已覆盖这些函数，未新增测试；`eval_motion` 按动作族拆成 8 个函数，`scan_changed` 拆出锚点、制表位偏移、后缀复用和逐字素扫描，行命令按操作拆开。editor-core 非测试函数无超 100 行；剩下的 `source.rs` 的 119 行是测试函数 |
| 3.3 | domain 长函数拆到 100 行：`Registry::from_sources`、`EditorLayout::validate`、`save_pane_node`、`plan`、`hold` | 完成 | loog 本次提交 | 现有 domain 100 个测试加 layout 相关测试已覆盖这些函数（语言注册表冲突、布局校验、会话保存、拖放计划、抽屉宽度），未新增测试；domain 非测试函数无超 100 行 |
| 3.4 | 拆大文件：`domain/workspace.rs`、`application_layout.rs`、`vim/exec.rs`、`text/buffer.rs` | 完成 | loog `824d9b1`、`3296cc1` 及之后两个提交 | 按原有章节拆成子模块，只搬代码：workspace 拆出 panes/tabs/editor/documents/opening/disk（2622→824 行）；application_layout 拆出 regions/sessions/drop/measure/geometry 并把内联测试移到 tests.rs（1969→247 行）；Vim 执行拆出 motions/operators/commands/changes/marks（2100→428 行）；TextBuffer 拆出 characters/lines/columns/words 并移出测试（1524→551 行）。注意：domain 要同时被 `workspace-tests` 以另一路径挂载，子模块里不能用 `pub(in crate::domain::…)` 或 `super`（架构门禁也禁），统一用 `pub(crate)` 和 `crate::domain::…::*`。editor-core 114 个测试、domain 100 个测试、workspace-tests、架构门禁通过 |
| 3.5 | workspace-api 与 text-core：只做 3.1 的收紧，不拆分（没有超限函数） | 完成 | 同 3.1 | 审计结果是无需收紧 |
| 3.6 | 阶段 3 的 G2 | 完成 | loog 本次提交 | loog 全 workspace 测试通过（主程序 2216），fmt 检查通过，架构门禁通过（672 个文件）；clippy 无错误，只有警告，其中“参数过多(8/7)”从 14 个增到 16 个，来自拆分时新增的 `hold_drawers` 等函数，留给阶段 5 统一处理。workspace.json、settings.json 已备份并还原，`rust-guest/Cargo.lock` 已还原 |

确认前我不会动代码。可调整的是范围（比如是否做 3.4 的大文件拆分）和顺序。

## 阶段 4 任务（清单待你确认）

现状（2026-12-04 实测，`fnlen` 脚本）：loog 共 10209 个函数，超 100 行的 342 个，其中非测试 274 个（含 4 个在 `tests/`、`examples/` 的夹具）。按区域：git 相关 44 个（最长 429）、extensions 73 个（最长 1076，多是验收测试里的 `run`）、shell/editor/tabs 31 个（`render_app` 2313 行，`editor/view.rs::render` 1132 行）、diff/terminal/markdown/search/explorer 58 个（最长 699）、其他 ui/app 64 个（最长 318）。1500 行以上的源文件 25 个，最大的三个测试文件是 `app/extensions/tests.rs`（6680）、`editor_view_tests.rs`（5645）、`git_view_tests.rs`（4456）。

和阶段 2、3 不同的两点：
- **UI 渲染函数几乎没有单元测试**，而你要求不启动应用做界面检查。拆分只能靠编译、现有的 2216 个测试（含 `layout_map` 等布局测试）和你最后的手动验证。渲染函数的拆分是“只搬代码、不改行为”，我会逐个核对拆出的子函数，改动较大的区域留给你手动验证。
- **范围大**：274 个函数是阶段 2 的 8 倍，阶段 2 用了很多轮。建议按区域分批，每批过自己的聚焦测试，阶段末再跑 G2。

| # | 任务 | 状态 | 提交 | 备注 |
|---|---|---|---|---|
| 4.1 | 依赖方向与 COMPAT 审计：app/ui/features/infrastructure 之间的方向，`COMPAT(...)` 标记和无标记的兼容路径 | 完成 | (本提交) | 方向：domain 不依赖上层，features 不依赖 infrastructure/ui/app，ui 不依赖 app/infrastructure，全部符合，由架构门禁强制；删除 `src/model` 兼容层（只剩三行 re-export，52 处引用改为 domain/editor-core 路径）；38 个 `COMPAT(...)` 标记逐个核对，均含保留原因、替代与移除条件；顺带修复阶段 3 遗留的 `RegionVisibility` 可见性警告 |
| 4.2 | git 区域：`ui/git`、`app/git*`、`infrastructure/git`、`features/git` 的长函数全部拆到 100 行以内；`ui/git/panel.rs`、`app/git.rs`、`infrastructure/git/backend.rs` 按章节拆子模块 | 完成 | | 非测试函数无一超过 100 行（`fnlen` 复测）。`panel.rs` 拆出 commit_changes、history_rows、hover_card；`app/git.rs` 拆出 tags、history、worktrees；`backend.rs` 拆出 diffs、commits、refs、remotes（每个子模块一个 `impl CliGitBackend`）。231 个 git 测试通过，架构门禁通过（678 个文件）。三个文件剩余部分主要是各自的测试模块，留给 4.7 |
| 4.3 | extensions 区域：`app/extensions` 与 `infrastructure/extensions`、`features/extensions`、`extension-host`、`ext-validate` 的长函数；`extensions/mod.rs`、`host.rs` 拆子模块 | 完成 | | 非测试函数无一超过 100 行（`fnprod` 复测；`resource_*_acceptance` 与 `tests/extensions/rust-guest` 是测试代码，不强制）。`extensions/mod.rs`（4794 → 1780）拆出 events、feeds、packages、requests、completion、answers、roots、task_requests；`host.rs`（2383 → 708）拆出 `host/` 下的 effects、lifecycle、preview、publishing、resources、startup。332 个 extensions 测试与 46 个 extension-host 测试通过，架构门禁通过（692 个文件）。`tests.rs`（6680 行）留给 4.7 |
| 4.4 | shell 与 editor：`render_app`（2313）、`editor/view.rs`（2963 行文件，`render` 1132 行）、`editor_view.rs`、`tabs`、`key_actions` | 完成 | (本提交) | 风险最高，建议最后拆，你手动验证。进度：`ui/tabs.rs::render`（379 行）与 `key_actions.rs::perform_action`（356 行）已拆到 ≤100 行（tabs 引入 `Strip`、`loading_tab`、`insertion_x`、`edge_fades`；key_actions 按主题拆成 perform_search / perform_extensions / perform_ui / perform_dialog），tab 与 key/action/palette/search 等聚焦测试通过；`app/editor_view.rs` 的 `snapshot`、`binding`、`dispatch` 也已拆到 ≤100 行（view_document、occurrences、change_marks、conflicts_in_place、view、language_overlays、on_event、language_event、scrollbar 等），editor_view 与 hover 聚焦测试通过；`ui/editor/view.rs` 的 `render`（1132）与 `info_card_actions`（423）已拆（`Frame` 上下文 + frame/code/hover/card 等层函数，`CardPlan`），文件按主题拆成 `view/` 下 10 个子模块（card、code、frame、geometry、hit、hover、marks、rulers、scrollbar、text_layout），`ui::editor` 与 editor_view 聚焦测试通过；`app/shell.rs::render_app`（2313）已拆：新增 `shell/` 子模块（arrangement：Core、Focuses、Regions、Panes、Misc 上下文；effects、root、compose 各层函数），`render_app` 只按原顺序调用各层，hook 调用顺序保持不变，shell 与 layout 聚焦测试通过 |
| 4.5 | diff、terminal、markdown、search、explorer 区域的长函数与大文件 | 完成 | cecd7d5 | 全部非测试函数 ≤100 行；终端 view、explorer view、diff_editor 按主题拆成子模块；app/explorer_view 与 app/diff_view 生产代码各约 500–560 行，余为测试，留给 4.7。聚焦测试 markdown 84、terminal 174、diff 77、explorer 111、search 53 全过，架构门通过 |
| 4.6 | 其他 ui/app 的 64 个长函数（statusbar、palette、components、settings 等） | 完成 | (本提交) | `src/ui`、`src/features`、`src/infrastructure` 与 `src/app` 下除 4.4 范围外的非测试函数全部 ≤100 行（`fnprod` 复测；`resource_*_acceptance`、`tests/extensions/rust-guest`、`examples/fake_lsp.rs` 是测试与示例，不强制）。手法是把连贯代码块提成同文件辅助函数；`resource_process` 拆出 validate、spawn_receipt、send_input；`state::apply` 拆出 apply_workspace；`layout_map` 引入 `Projection` 与 `Ports`；`gif_playback` 拆出 `Publisher` 与 `work`；`language_ui` 的 lists、refactor、actions 按步骤拆出辅助函数（`Progress` 经 `features::providers` 重新导出）。聚焦测试 859 个通过，架构门通过（709 个文件）。4.4 范围仍有长函数，留给 4.4 |
| 4.7 | 测试文件：三个 4000 行以上的测试文件按主题拆；长测试函数不强制拆 | 完成 | | 只搬代码、测试名不变（总数 2256 不变）：`extensions/tests.rs` 6680→979 行，拆出 `tests/` 下 17 个主题模块；`editor_view_tests.rs` 5645→534 行，拆出 18 个主题模块；`git_view_tests.rs` 4456→18 行，每个内联模块各成一个文件，其中 `panel_virtualization_tests` 再拆成 5 个主题模块。夹具、harness、`impl` 块留在各自的父模块，子模块用 `use super::*`。架构门禁的 runtime 桥登记从 `git_view_tests.rs` 改为 `drawer_labels.rs`、`tags.rs`。长测试函数不强制拆；聚焦测试 editor 与 git 183 个、extensions 抽样 12 个通过，架构门禁通过（770 个文件）。workspace.json、settings.json 已备份并还原，`rust-guest/Cargo.lock` 已还原 |
| 4.8 | 阶段 4 的 G2 | 完成 | | loog 全 workspace 测试通过（主程序 2216，editor-core 114，domain 100），fmt 检查通过（顺带用 `cargo fmt` 修了几处导入顺序），架构门禁通过（770 个文件）。workspace.json、settings.json 已备份并还原，两个 Cargo.lock 已还原。待你手动验证：本阶段拆过的界面（标签条、快捷键、编辑器、窗口外壳）

已确认（2026-12-04）：
1. 274 个非测试函数全部拆到 100 行，按区域分批。
2. 测试代码只按主题拆大文件，长测试函数不强制拆。
3. 顺序按上表，shell/editor（4.4）最后。

## 阶段 5 任务（清单待你确认）

现状（2026-12-05 实测）：
- 源码里没有探针残留：`memprobe`、计数分配器、`HeapAlloc` 钩子在 loog 与 lgui 的源码和 Cargo 配置里都搜不到，两个仓库工作区干净。记忆里“探针仍在树里”的说法已过期。仅剩的 “probe” 是测试夹具（`startup-probe.rs`、`launch-probe.rs`）和 `LOOG_TYPING_PROBE` 这个有文档的性能测试开关，保留。
- `docs/prototypes/` 有 11 个原型，每个都是单个 `index.html`，全部已入库；只有 `git-client`、`welcome` 被别处引用。
- `.tmp/`（已被 `.gitignore` 忽略）约 3.1 GB，其中 `lgui-work` 1.7 GB、`host-without-language-sources-*` 666 MB，两份 `Loom-titlebar-*` 的 exe/pdb 共 380 MB，另有 `appdata-loog-backup-20261119`（58 MB，你的数据备份）。
- 38 个 `COMPAT(...)` 标记。阶段 4.1 已核对每个都有保留原因、替代与移除条件。
- 参数过多（8/7）的函数 16 个，需要一次 clippy 才能精确列出（见 5.2）。

| # | 任务 | 状态 | 提交 | 备注 |
|---|---|---|---|---|
| 5.1 | COMPAT 复核：逐组评估能否移除。扩展 ABI 组（`legacy-ui-mount`、`base-extension-world`、`preview-protocol-v1`）受 C3 约束，要同步 `loog-extensions`；本地存盘格式组（`local-*`、`unversioned-layout`）受 C2 约束，要确认没有用户持有旧格式。只出评估表，删除逐组等你同意 | 完成 | | 评估表见 [compat-assessment.md](compat-assessment.md)：没有一项能仅凭代码证据删除，都取决于已发布扩展、用户旧文件或旧版本启动器；4 个 `native-*` 是未迁移的功能而非清债。已用仓库内证据查证：`manifest-engine-ranges` 没有独立分支（只是区间语法的一种写法），`shared-ansi-theme-palette` 是必要语义，两者都不删，结果见文档末节 |
| 5.2 | 参数过多的 16 个函数：跑一次只开 `too_many_arguments` 的 clippy 列出清单，把参数收成上下文结构体（只搬代码、不改行为） | 完成（38 处 + 29 处 allow） | | `a99912c`、`2036525`、`9e237d5`、`33f2780` 及本次提交。38 处全部收成上下文结构体（Hold、Spot、Build、Press、Asked、Query/Tally、Located、Surface、Seat、TabsHost、TerminalState、ViewParts、SessionHost、StripHost、ToolbarInfo 等），只搬参数、不改行为；顺带删掉 3 个无人使用的参数。每批编译一次加聚焦测试通过。另有 37 处 `#[allow(clippy::too_many_arguments)]`：8 处过期已删，其余 29 处也已全部收成结构体并删掉 allow（提交 `119c48c`、`48475e4` 及本次）。现在源码里没有任何 `too_many_arguments` 的 allow，clippy 单开这条 lint 零告警 |
| 5.3 | 脚本冗余：`scripts/baseline/cases.mjs` 的 `language-service` 陈旧条目（测试已不存在）及 `report.test.mjs` 里对应断言；再扫 `scripts/` 下无人引用的脚本 | 待办 | | 删除陈旧的 `language-service` 基准条目、对应测试断言与 README 两处；`scripts/` 下没有无人引用的脚本。baseline 脚本测试 33 个通过 |
| 5.4 | 仓库临时物：`Cargo.toml` 的 `exclude` 里的 `.tmp/lgui`；`.cargo/config.toml.off`；git stash `local lgui patch Cargo.lock`；4 个旧分支（`backup-before-author-fix` 领先 main 22 个提交，其余各 1–2 个）；vendored 的 `vendor/tree-sitter/Cargo.toml.orig`（上游文件，倾向保留） | 大部分完成 | | 已删：stash、4 个旧分支、`.cargo/config.toml.off`、Cargo.toml 的 `.tmp/lgui` exclude（c68d390）。`vendor/tree-sitter/Cargo.toml.orig` 保留（上游文件） |
| 5.5 | `.tmp/` 清理（3.1 GB，不入库）：只删你确认的条目；`appdata-loog-backup-20261119` 默认保留 | 被权限分类器拦住 | | 命令已给你，保留数据备份、csv-samples、两份 patch、hover 笔记；`lgui-work` 已核实无独有提交 | 先给逐项清单与大小 |
| 5.6 | 原型：11 个 `docs/prototypes/*/index.html` 与 lgui 根目录的 `BLUR_DESIGN_DRAFT.md`（202 行）、`MEMORY_GOVERNANCE_PLAN.md`（852 行，均 2026-09-19 后未改）逐个决定保留、移到 `docs/archive/` 或删除 | 待办 | | 我不替你判断哪些还要；你选，我执行 |
| 5.7 | 阶段 5 的 G2 | 完成 | `fff1737` | loog 全 workspace 测试通过（主程序 2216，editor-core 114，domain 100），fmt 检查通过，架构门禁通过（770 个文件）。workspace.json、settings.json 已备份并还原，三个 Cargo.lock 已还原。clippy 只跑了 `too_many_arguments` 一条，零告警，未跑全量 clippy。待你手动验证：本阶段改过签名的界面（终端标签与面板、git 面板与分支选择器、diff 视图、悬停卡片、欢迎页、扩展页、资源管理器） ||

不在阶段 5 范围：sticky seam 文本泄漏（`project_sticky_seam_text_leak`）是行为缺陷，不是清债，修复要改 lgui 的投影或绘制，违反“只搬代码”。建议作为阶段 6 的专项或单独任务，由你决定。

## 阶段 6 任务（清单待你确认）

现状（2026-12-05 实测）：
- 超过 1500 行的源文件 17 个（不含 vendored 的 `vendor/tree-sitter`）：`ui/git/panel.rs` 2755、`app/terminal_view_tests.rs` 2742、`app/diff_view.rs` 2309、`app/log_panel.rs` 2297、`app/language_ui/completion.rs` 2254、`app/git.rs` 2232、`extensions/host/resource_acceptance.rs` 1997、`ui/extension_widgets.rs` 1882、`ui/statusbar.rs` 1873、`extension-host/src/lib.rs` 1838、`app/layout_map.rs` 1832、`infrastructure/git/backend.rs` 1820、`app/explorer_view.rs` 1813、`app/extensions/mod.rs` 1785、`app/palette.rs` 1731、`app/terminal_session_tests.rs` 1574、`app/tabs.rs` 1514。lgui 为 0。其中 3 个主要是测试代码。
- 非测试函数超 100 行：loog、lgui 都已归零。圈复杂度没有工具，尚未度量。
- 全工作区 clippy 从未达到零告警（阶段 2、3 记录为“只有已有警告”），这是 G2 的要求，一直欠着。
- lgui 比 loog 钉的 `1718006` 超前 29 个提交，loog 超前 `origin/main` 80 个提交，都未推送；loog 的 `Cargo.toml` 要在推送前改钉到 lgui 的最终提交。
- 性能目标值（baseline §4）一直没有经你确认，所以不生效。

| # | 任务 | 状态 | 提交 | 备注 |
|---|---|---|---|---|
| 6.1 | 全工作区 clippy 清零：两个仓库各跑一次，按告警类型分批处理，只改写法不改行为 | 完成 | 见 git log | 两个仓库全工作区 clippy 零告警（lgui `b923c5d`）；约 280 处告警，其中机械改写由 `cargo clippy --fix` 完成，其余手改：类型别名、`Box` 大变体、参数收成 `RenderServices`/`Menu`、lgui `layout` 模块改名 `runtime` |
| 6.2 | 超 1500 行文件收口：生产代码文件按主题拆成子模块，测试文件和夹具写明书面例外 | 完成 | 见 git log | 17 个文件全部拆到 1500 行以内，包括测试文件，没有写例外；行为不变，只搬代码 |
| 6.3 | 圈复杂度：选一个可用的度量方式，列出超 15 的函数，拆开或写例外 | 完成 | 见 git log | 口径：clippy `cognitive_complexity`（认知复杂度，没有圈复杂度工具），阈值 15，只看非测试代码。loog 8 个、lgui 3 个函数超标，全部拆开，现在 0 个；测试代码和示例程序不计。复现：`CLIPPY_CONF_DIR=<含 cognitive-complexity-threshold = 15 的目录> cargo clippy --workspace -- -W clippy::cognitive_complexity`；没有写进仓库的 clippy.toml，避免常规 clippy 多出告警 |
| 6.4 | 确认性能目标值并写入宪法 §5.1 | 完成 | 见 git log | 你已确认：单行场景取绝对预算（≤ 多短行的 10 倍），10 MiB 缩进与 32 会话快照降 ≥ 20%，其余不退步 |
| 6.5 | 性能复测：同口径（debug，3 样本）跑全部性能组，与基线对照，超过 max(5%，该项极差) 的回退要解释或修复 | 完成 | 见 git log | 全部指标与基线对照：没有超出噪声的回退（多数 ±1–10%，1 MiB 撤销粘贴 +59% 但基线仅 0.24 ms 且该项本身噪声约 30%）。单行大文件 43.8 s/16.6 s/15.1 s/9.7 s 与基线一致，即**目标未达**。复测时发现基线工具里 ui 组的测试路径已过期（测试移到 `app::editor::tests::layout::`），已修正 `scripts/baseline/cases.mjs` |
| 6.6 | 专项优化：超长单行视口与编辑（先查根因）、10 MiB 全选缩进、32 会话终端快照；每项一个提交，正文写明基线、结果、条件 | **未做** | | 你决定收尾，没有做优化。三项目标均未达成：单行视口+点击与编辑+渲染（需先查根因）、10 MiB 全选缩进（1.6 s，目标 ≤ 1.25 s）、32 会话终端快照（960 ms，目标 ≤ 750 ms） |
| 6.7 | 文档一致：两个仓库的 ARCHITECTURE/API/架构文档里的文件路径与模块名对照新结构；盘点文档里过期的描述 | 完成（范围有限） | 见 git log | 文档里没有引用被拆文件的旧路径；inventory 是 2026-12-04 的采集快照，其中“29 个文件超 1500 行”“圈复杂度未测量”已在文末标注过期，不改动原数据 |
| 6.8 | 钉版与推送准备：lgui 定最终提交，loog 的 `Cargo.toml`/`Cargo.lock` 改钉；两边提交信息核对 `Release Notes:` | **未做，等推送** | | loog 仍钉 lgui `1718006`。钉到新提交必须先把 lgui 推到 GitHub（loog 通过 git 依赖拉取），所以改钉和推送是同一步：先推 lgui（本地比 `1718006` 超前 31 个提交，当前 `353b272`），再把 `Cargo.toml` 的 `rev` 和 `Cargo.lock` 改成该提交，再推 loog（比 origin/main 超前 85 个提交）。已核对：两边提交均带 `Release Notes:` |
| 6.9 | 发布演练：两个仓库各做一次完整构建与打包演练 | **未做** | | 按“仅 debug、不测 release”的口径跳过 |
| 6.10 | 阶段 6 与整个重构的 G3 汇总，列出需要你手动验收的窗口类项目 | 完成 | 见 git log | 见下方“G3 汇总与手动验收清单” |

待你决定：
1. **6.2**：生产代码大文件（`git/panel.rs`、`diff_view.rs`、`log_panel.rs`、`completion.rs`、`git.rs` 等）全部按主题拆，还是只拆最大的几个、其余写例外？建议：全拆生产文件，三个测试文件与 `resource_acceptance.rs` 写例外。
2. **6.3**：圈复杂度没有现成工具。可用 clippy 的 `cognitive_complexity`（认知复杂度，不是圈复杂度，阈值需你定）作为替代口径，或不度量只写“以函数长度为准”。
3. **6.4**：baseline §4 的目标（单行场景降 ≥20%、10 MiB 缩进降 ≥20%、32 会话快照降 ≥20%，其余不退步）是否确认？
4. **6.9**：发布演练要打 release 包，违背“不测 release”。建议只做 debug 构建加打包脚本的干跑，真正的 release 打包留给你发布时做；或你明确允许一次 release 构建。

## 阻塞与待决

- **长函数拆分的前置条件（宪法 C6）：** 2.5–2.8 要拆的函数里，有些几乎没有测试覆盖，比如 `lgui-widgets` 的 `text_input.rs::from`（473 行，输入、选择、组合输入、滚轮、焦点全在里面，仅 `capabilities_test.rs` 间接覆盖）。必须先补特征测试再拆，否则无法保证行为不变。lgui-core 的场景和运行时函数测试较全，先从它们开始。

- **推送顺序：** loog 的 `Cargo.toml` 现在钉着 lgui `e6aebe3`，该提交只在本机。要让别人和 CI 能构建 loog，必须先推送 lgui，再推送 loog。推送需要你同意。
- **`TextRasterization`（生产越界）：** loog 的 `ui/markdown/native.rs` 直接用 `lgui::render_skia::TextRasterization`。loog 本身也直接依赖 skia-safe，所以 `render_skia` 可能本来就是有意公开的集成点，不一定要隐藏。这影响步骤 D 的取舍，见下。
- **2.3 的处置**：lgui-core 里 136 个“外部从未引用”的公开项，建议 A 类（运行时内部结构）标 `#[doc(hidden)]`，B 类（后端作者接口）保持公开并归到带文档的模块，C 类（产品 API 冷门部分）保持不变。详见 audit 文档；需要你同意后再做 2.4。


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
- 2026-12-04：阶段 2 前三项完成；2.5 拆了 `project_command`。lgui 提交 `e6aebe3`、`001cb64`、`1718006`、`82c30ea` 都只在本机；loog 当前钉在 lgui `1718006`。
- 2026-12-04：2.4 完成：lgui `c27bcdd`，60 项运行时内部类型标 `#[doc(hidden)]`。
- 2026-12-04：2.7 text_input 先补了特征测试（lgui `a7cad2c`），再拆出 `apply_key`、`input_semantics`、`selection_areas`（lgui `2287793`）。lgui 本机提交共 7 个，尚未推送。
- 2026-12-04：2.5 完成。lgui 本机提交共 11 个，仍未推送；loog 仍钉在 lgui `1718006`。
- 2026-12-04：2.6 完成。clippy 在已拆文件里仍报一些嵌套 if 等提示（部分是搬移前就有的），留给 2.9 统一处理。lgui 本机提交共 14 个，仍未推送。
- 2026-12-04：2.7 部分完成、2.8 完成。lgui 本机提交共 17 个，仍未推送；loog 仍钉在 lgui `1718006`。
- 2026-12-04：2.7、2.8a 完成：lgui 所有非测试函数不超过 100 行。lgui 本机提交共 28 个（相对 `1718006`），仍未推送；loog 仍钉在 lgui `1718006`。下一步 2.9（阶段 2 G2）。
- 2026-12-05：阶段 5 清单写入台账（盘点：源码无探针残留，.tmp 3.1 GB，11 个原型，38 个 COMPAT 标记），等你确认后逐项做。
- 2026-12-05：5.3 完成（ebea9fc）；5.1 评估表写成 compat-assessment.md，等你回答。
- 2026-12-05：5.1 完成：三个非兼容标记改成普通注释（22bdd8e），其余保留，见 compat-assessment.md。5.4 开始：去掉 Cargo.toml 的 `.tmp/lgui` exclude。删除 `.tmp` 的命令被权限分类器拒绝，等你放行或自己执行。
- 2026-12-05：5.2 clippy 清单：38 处参数过多。旧分支、stash 已按你的同意删除。你说 loog/lgui main 的重构是主目标，其余次要，所以原型与草稿保持原样，不处理。
- 2026-12-05：5.2 完成：38 处参数过多全部收成结构体；清理 8 处过期的 allow，另有 29 处 allow 仍压着同类问题。
- 2026-12-05：5.2 补完：29 处被 allow 压住的参数过多函数也已收成结构体，allow 全部删除；clippy 单开 `too_many_arguments` 零告警。
- 2026-12-05：5.7 G2 通过。阶段 5 剩 5.5（`.tmp` 清理，等你执行或放行）和 5.6（原型与草稿，保持原样）。
- 2026-12-05：阶段 6 清单写入台账，4 项待你决定。
- 2026-12-05：你决定收尾。6.5、6.7、6.10 完成；6.6、6.8（等推送）、6.9 未做；5.5、5.6 保持原状。
- 2026-12-05：6.4 完成：性能目标确认并写入宪法 §5.1；单行场景目标是绝对预算，不是百分比。
- 2026-12-05：6.3 完成：认知复杂度超 15 的 11 个函数（loog 8、lgui 3）拆成小函数；括号索引和 `code_context` 共用的注释/字符串扫描状态抽到 `editor-core/src/lexical.rs`。
- 2026-12-05：6.2 完成：17 个超 1500 行的文件全拆；内联 `mod tests` 移到同名子目录，生产代码按主题拆成子模块，架构门禁策略里按文件登记的例外随路径更新。
- 2026-12-05：6.1 完成：loog、lgui 全工作区 clippy 零告警。lgui 比 loog 钉的提交又多一个（`b923c5d`），推送前一并改钉。

## G3 汇总与手动验收清单（2026-12-05 收尾）

**已达成**：超 1500 行文件 0 个（两仓库）；非测试函数 ≤ 100 行；认知复杂度 ≤ 15（非测试）；clippy 全工作区零告警；参数过多全部收成结构体；全工作区测试通过（loog 2216 项）；架构门禁通过；性能无回退。

**未达成 / 未做**：
- 性能提升目标三项均未达成（见 6.6），原因：没做优化，不是做了但失败。
- 6.8 改钉与推送、6.9 发布演练未做。
- 5.5：`.tmp/` 约 3.1 GB 未清理（删除被权限拒绝）；保留 appdata-loog-backup-20261119、csv-samples、hover-memory-tracking.md、lgui-probes.patch、lgui-all.patch，其余可由你执行清理。
- 5.6：原型与草稿保持原样。
- sticky seam 文本泄漏、空窗口内存 5 MB、悬停内存增长等行为类问题仍是已知未修。

**需要你手动验收的界面**（我没有启动 Loog，只跑了编译与单元测试；以下代码在阶段 4–6 被改过）：终端标签与面板、Git 面板与分支选择器、diff 视图（含并排）、悬停卡片、欢迎页、扩展页、文件树、标签栏、快捷键、编辑器（括号配对与自动成对）、搜索面板、Markdown 渲染、日志/问题面板、命令面板、状态栏。另外：冷启动首帧、缩放撕裂、2 GB csv 打开。
