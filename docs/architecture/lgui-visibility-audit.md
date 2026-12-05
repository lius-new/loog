# lgui 公开面审计（阶段 2）

依据：[lgui 与 loog 的边界](lgui-boundary.md)。采集于 2026-12-04。

## 方法与局限

1. 在每个 lgui crate 上启用 `unreachable_pub` 检查：lgui-core、lgui-render-api、lgui-diagnostics 均为 **0** 项，说明没有“声明为 pub 却无法从 crate 根访问”的死公开项，所有 `pub` 都真实暴露给了外部。
2. 扫描模块级 `pub` 项（struct/enum/trait/type/const/static/顶层 fn），统计“在本 crate 之外（lgui 其他 crate、示例、loog）从未出现过名字”的项。名字匹配是粗略的：同名方法会让某些项被误判为已使用，所以真实数字不会更少。
3. **“没人用”不等于“该隐藏”。** lgui 是发布到 crates.io 的库，router、store、widgets 里很多项就是给第三方用的产品 API，只是 loog 和示例恰好没用到。真正值得收紧的是“运行时内部结构”和“后端作者接口”被一起暴露在门面里的部分，集中在 lgui-core。

## 结果

| crate | 模块级 pub 项 | 外部从未引用 |
|---|---|---|
| lgui-core | 377 | 136 |
| lgui-widgets | 73 | 25 |
| lgui-router | 30 | 17 |
| lgui-store | 19 | 16 |
| lgui-assets | 38 | 8 |
| lgui-platform-win32 | 17 | 7 |
| lgui-services | 37 | 5 |
| lgui-diagnostics | 21 | 2 |
| lgui-render-api | 13 | 0 |
| lgui-render-skia | 10 | 0 |
| lgui-platform-winit | 3 | 0 |

## lgui-core 的 136 项（按文件分组）

- `runtime/host/model.rs`（11）：`HostNodeId`、`HostUpdateKind`、`HostMutation`、`SceneMutation`、`HostCommitMetrics`、`HostCommitTimings`、`HostCommit`、`DamageReason`、`DamageDetail`、`DamageReport`、`HostRuntime`
- `core/input/handler.rs`（9）：`UiInputEventHandler`、`UiActionHandler`、`UiValueEventHandler`、`async_handler_with`、`UiInputEventBinding`、`UiHandlerEvent`、`UiActionEvent`、`UiActionBinding`、`IntoUiHandler`
- `backend.rs`（7）：`FontEnvironment`、`configured_font_families`、`TextEnvironment`、`RenderCacheEnvironment`、`install_render_cache`、`session_trim_component_outputs`、`session_trim_host_scene`
- `renderer/cache.rs`（6）：`StaticLayerMemoryCacheStats`、`StaticLayerMemoryCachePrefixStats`、`RenderCacheHandle`、`static_layer_cache_stats`、`static_layer_cache_stats_for_prefix`、`static_layer_cache_entry_ids_for_prefix`
- `core/layout/layout.rs`（5）：`apply_layout`、`LayoutCommitMetrics`、`LayoutInvalidation`、`LayoutRuntime`、`apply_layout_tree`
- `core/task.rs`（5）：`UiTask`、`UiExecutor`、`UiTaskSpawner`、`noop_task_spawner`、`TokioExecutor`
- `core/animation.rs`（4）：`AnimationTiming`、`AnimatedValue`、`AnimationRegistry`、`AnimationSnapshot`
- `events/contract.rs`（4）：`EventKey`、`InvalidEventKey`、`EventFuture`、`AsyncEventHandler`
- `core/component/component_tree/identity.rs`（3）：`ComponentId`、`HookSlotKind`、`HookId`
- `core/component/signal.rs`（3）：`NodePatch`、`NodeBinding`、`SignalBindings`
- `core/input/event.rs`（3）：`WindowStateEvent`、`UiInteractionState`、`InteractionFlags`
- `core/scene/render/compiler.rs`（3）：`compile_scene`、`scene_root_ids`、`compile_scene_root`
- `core/semantics.rs`（3）：`SemanticState`、`SemanticRelationships`、`SemanticText`
- `core/view/declarative/events.rs`（3）：`IntoClickHandler`、`NoClickArguments`、`ClickEventArgument`
- `core/view/description.rs`（3）：`DescriptionError`、`DescriptionUpdate`、`DescriptionTree`
- `events/mod.rs`（3）：`listen_with`、`listen_async`、`listen_async_with`
- `command/contract.rs`（2）：`CommandFuture`、`CommandHandler`
- `core/component/component_tree/storage.rs`（2）：`ComponentRuntimeMetrics`、`ComponentTree`
- `core/component/context_value.rs`（2）：`ContextRegistry`、`ContextProviderGuard`
- `core/component/effect.rs`（2）：`IntoEffectCleanup`、`EffectRegistry`
- `core/component/hook_state.rs`（2）：`HookStateStore`、`UiUpdateQueue`
- `core/component/runtime/state.rs`（2）：`PendingUpdateOutput`、`UiDefaultAction`
- `core/foundation/id.rs`（2）：`StaticUiId`、`UiIdPath`
- `core/layout/dirty.rs`（2）：`DirtySet`、`DirtyTracker`
- `core/view/declarative/primitives.rs`（2）：`backdrop_blur_path`、`content_blur`
- `core/view/public.rs`（2）：`PublicNode`、`PublicSemantics`
- `memory/governor.rs`（2）：`MemoryReservation`、`MemoryTaskReservation`
- `memory/persistent.rs`（2）：`PersistentCacheStats`、`CacheStoreError`
- `platform/runtime.rs`（2）：`WakeHandle`、`InputSink`
- `runtime/frame/dirty.rs`（2）：`DirtyStrategy`、`DirtyRegionSet`
- `runtime/frame/invalidation.rs`（2）：`InvalidationRequest`、`InvalidationSet`
- `text/model.rs`（2）：`TextSpan`、`TextHit`
- `window/options.rs`（2）：`WindowDragExclusion`、`WindowCloseHandler`
- `application/error.rs`（1）：`RenderError`
- `command/handle.rs`（1）：`CommandHandle`
- `command/mod.rs`（1）：`invoke`
- `core/component/component_state.rs`（1）：`ComponentStateStore`
- `core/component/reactor.rs`（1）：`StateSetter`
- `core/component/scope.rs`（1）：`UiScope`
- `core/input/action.rs`（1）：`ActionId`
- `core/input/dispatch.rs`（1）：`dispatch_hit_handlers`
- `core/input/event/animation.rs`（1）：`apply_events_to_animations`
- `core/input/event/dispatcher.rs`（1）：`UiEventDispatcher`
- `core/layout/model.rs`（1）：`LayoutItem`
- `core/layout/position.rs`（1）：`PositionError`
- `core/scene/render/damage.rs`（1）：`compositing_layer_damage`
- `core/scene/render/phase.rs`（1）：`commands_for_phase`
- `core/scene/render/scroll_cache.rs`（1）：`scroll_raster_command_snapshot_exists`
- `core/scene/render/transform.rs`（1）：`translate_scene_primitive_for_backend`
- `core/scene/static_layer.rs`（1）：`StaticLayerCacheSignature`
- `core/view/builder.rs`（1）：`HostProjectionMetrics`
- `core/view/declarative/element.rs`（1）：`DeclarativeView`
- `core/view/element.rs`（1）：`UiComponent`
- `core/view/tree.rs`（1）：`HitResult`
- `events/subscription.rs`（1）：`EventSubscription`
- `platform/dpi.rs`（1）：`MIN_READABLE_SCALE`
- `runtime/session.rs`（1）：`SessionRenderTimings`
- `text/rendering.rs`（1）：`TextRenderingError`
- `window/manager.rs`（1）：`WindowHandle`
- `window/mod.rs`（1）：`WindowView`

## 建议的处置（需要你确认，见台账“阻塞与待决”）

lgui-core 的这些项分三类，处置不同：

| 类别 | 例子 | 建议 |
|---|---|---|
| A. 运行时内部结构 | `HostMutation`、`HostCommitMetrics`、`LayoutRuntime`、`DirtyTracker`、`ComponentTree`、`HookStateStore`、`EffectRegistry`、`ContextRegistry`、`compile_scene` | 标 `#[doc(hidden)]`，文档注明“不属于稳定 API，可能随版本改变”；之后逐个评估能否降为 `pub(crate)` |
| B. 后端作者接口 | `backend.rs` 的 `FontEnvironment`、`install_render_cache`；`UiExecutor`、`UiTaskSpawner`、`TokioExecutor` | 保持公开，但统一放进带文档的 `backend`/执行器模块，不再混在门面顶层 |
| C. 产品 API 的冷门部分 | `listen_async`、`async_handler_with`、`EventKey`、`AsyncEventHandler` | 保持公开：它们是给应用用的，loog 没用到只是巧合 |

做法不会改变行为，只改可见性和文档；A 类若被降为 `pub(crate)` 才是真正的破坏性变更，需升 lgui 版本并写迁移说明。
