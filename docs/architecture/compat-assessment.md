# COMPAT 复核（阶段 5.1）

日期：2026-12-05。范围：loog 里全部 `COMPAT(...)` 标记，共 31 个稳定原因、约 38 处位置。lgui 没有。

结论：**现在没有一项可以仅凭代码证据安全删除。** 每个标记的移除条件都取决于仓库之外的事实（已发布的扩展包、用户磁盘上的旧文件、旧版本启动器、支持的 Bash 版本）。下面按“要问谁”分组，列出每组需要你回答的问题；你给出答案之前我不删。

## A. 扩展 ABI（宪法 C3：删除要同步 `loog-extensions`，并写迁移方式）

| 原因 | 位置 | 保留的行为 | 删除需要的事实 |
|---|---|---|---|
| `base-extension-world`（4 处） | `extension-host/src/lib.rs`（2）、`wit/.../world.wit`（2）、`deps/ui/world.wit` | 基础 0.1.0 ABI 与旧 world | 已安装的扩展里是否还有只导入基础 world 的 |
| `legacy-ui-mount`（6 处） | `extension-host/src/ui.rs`、`app/extensions/ui.rs`、`features/extensions/ui.rs`、`ui/extension_widgets.rs`、`ui/statusbar.rs`、`world.wit` | `mount(string)` 状态栏挂载 | 已发布扩展里是否还有用 `statusbar.extensions` 挂载的 |
| `preview-protocol-v1`（3 处） | `features/extensions/manifest.rs`、`features/extensions/preview.rs`、`infrastructure/extensions/preview.rs` | 只有帧缓冲的预览包 | 已发布预览包是否都已升到 v2 |
| `preview-deeplink-opt-in` | `manifest.rs` | 旧预览视图不接收链接字段 | 同上 |
| `document-command-default`（2 处） | `manifest.rs`、`app/extensions/mod.rs` | 命令默认捕获可编辑文档快照 | 已发布清单是否都已显式声明 |
| `native-*`（共 9 个原因，11 处） | `app/extensions/{mod,events,requests,save,resource_providers,feeds}.rs`、`app/language_ui/{actions,edit,link}.rs`、`app/outline_view.rs`、`features/language_service/reply.rs` | 基础 ABI 的路径字符串，只处理本地文档 | 基础文档 ABI（`DocumentRef.path`）退役；其中 `native-symbol-navigation`、`native-outline-navigation`、`native-word-paths`、`native-workspace-edit-journal` 是应用自己的消费者尚未迁到 `ResourceRef`，**这几处不依赖外部事实，是真实的待迁移功能，不是单纯清债**，迁移会改变资源文档的行为，不属于“只搬代码” |
| `local-document-context`、`local-document-interface` | `domain/document.rs`、`app/extensions/feeds.rs` | 旧 `DocumentRef` 合约 | 同基础 ABI 退役 |
| `manifest-engine-ranges` | `scripts/extensions/package/pack.mjs` | 旧配方里的精确版本 | 仓库内 recipes 是否还有精确版本（可 grep 验证） |
| `wasm-only-packages` | `extension-host/src/aot.rs` | 没有签名 AOT 的包走 WASM 缓存 | 所有支持的包与平台都带签名 AOT |
| `component-cost-arguments` | `extension-host/examples/component_cost.rs` | 示例的两参数调用 | 存档的性能运行不再需要复现 |

## B. 本地存盘格式（宪法 C2：删除前要确认没有用户持有旧格式）

| 原因 | 位置 | 保留的行为 | 删除需要的事实 |
|---|---|---|---|
| `unversioned-layout` | `domain/workspace_session.rs` | 无 schema 的旧会话 | 需要一个显式迁移，并确认无用户仍持有 |
| `local-layout-v2` | 同上 | 读 v2 会话 | 同上；注意 v2 读法同时保证旧应用拒绝 v3 而不丢标签 |
| `local-only-workspace-session`、`local-only-terminal-session` | `app/workspace_session.rs` | 旧会话文件缺 resource 字段时按空读 | 同上；这是 `serde(default)`，代价几乎为零 |
| `local-only-trust-file` | `features/extensions/trust.rs` | 旧信任文件缺 resource 列表 | 同上 |

## C. 与外部环境相关

| 原因 | 位置 | 删除需要的事实 |
|---|---|---|
| `single-instance-paths-request` | `infrastructure/single_instance/wire.rs` | 更新期间或双安装时旧启动器还会连接新窗口；若你不再支持这种情况才可删 |
| `bash-without-ps0` | `infrastructure/terminal/integration.rs` | 最低支持 Bash 版本是否提到 4.4 |
| `legacy-vt-keys` | `features/terminal/input.rs` | 这是传统 VT 编码，只要支持传统 shell 就必须留，实际上是永久的功能而非兼容 |
| `environment-index-file` | `infrastructure/git/backend/commits.rs` | provider 环境的执行器能否传环境变量 |
| `shared-ansi-theme-palette` | `ui/theme_package.rs` | 现有主题是否都已写 `ansi_backgrounds`（仓库内主题可 grep） |

## 建议

1. **现在可以做、不需要你的事实**：无。这里没有“已经没有调用者”的标记。
2. **可用仓库内证据验证的两项**：`manifest-engine-ranges`（grep recipes 里的精确版本）、`shared-ansi-theme-palette`（grep 内置主题）。你同意的话我去查，结果合适就移除。
3. **应改记为永久功能的**：`legacy-vt-keys`、`local-only-*` 里 `serde(default)` 这几处，它们更像“默认值”而不是兼容层。把标记改写成普通注释会更诚实，但这会改变 `COMPAT` 的盘点口径，需要你决定。
4. **其余全部保留**，登记为“等待外部事实”，不在本轮重构里处理；这些事实需要你或 `loog-extensions` 的发布记录提供。

## 仓库内证据查证结果（2026-12-05）

- **`manifest-engine-ranges`：没有可删的代码。** `pack.mjs` 的 `validEngineRange` 和宿主的 `features/extensions/range.rs` 用的是同一套区间语法，裸版本 `1.4.0` 是这套语法里的一种比较子写法（`range.rs` 文档明确列出），不存在单独的“精确版本”分支。仓库内所有清单（5 个）都已用区间 `>=0.1.8 <0.3`。若要“删除”，等于让文档化的语法拒绝裸版本，是行为变更，而且收益为零。这个标记描述的并不是一个兼容分支，更准确的处理是把它改成普通注释；是否改，等你回答上面第 3 点的口径问题。
- **`shared-ansi-theme-palette`：不可删。** 那行 `palette.ansi_backgrounds = [None; 16]` 是语义而非遗留：内置主题自带背景色，不重置的话，所有没写 `ansi_backgrounds` 的外部主题会继承内置主题的背景。仓库内只有 3 个夹具主题写了该字段，不能代表外部主题。

## 处置（2026-12-05，你同意）

`manifest-engine-ranges`、`legacy-vt-keys`、`shared-ansi-theme-palette` 三处不是兼容分支，已把 `COMPAT` 标记改写成普通注释，代码不变。COMPAT 标记由 38 处减为 35 处（28 个稳定原因）。`local-only-*` 是本地存盘格式兼容（C2），保留标记。
