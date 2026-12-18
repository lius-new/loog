# Loog 代表性完整代码语料

本轮生成 98 个代表性测试源码文件，覆盖全部 58 种内置语言，共 10,226 行（8,971 非空行）。

这些是独立编写的项目风格代码文件，包含复杂声明、调用、语法嵌套及自然的语言上下文。Go 库存系统示例包含可执行的标准库模块和测试。其他语言的样本优先覆盖语法特性，并可用于编辑器和语法插件审计。

文件使用其实际语言扩展名或清晰的配置文件名称。`manifest.json` 固定源码内容哈希、行数及语法场景标签。支持文件（如 Go 的 `go.mod`）不计入高亮语料统计。

## 语言清单

| 语言 | 文件数 | 总行数 | 非空行 | 文件 |
|---|---:|---:|---:|---|
| c | 2 | 251 | 226 | `inventory.c`, `frame_codec.c` |
| cmake | 2 | 143 | 125 | `FindTelemetry.cmake`, `CMakeLists.txt` |
| cpp | 2 | 222 | 200 | `dispatch_queue.cpp`, `telemetry.cpp` |
| csharp | 2 | 222 | 189 | `OrderProcessor.cs`, `TelemetryAggregator.cs` |
| css | 2 | 177 | 165 | `dashboard.css`, `report-print.css` |
| dart | 2 | 213 | 180 | `inventory.dart`, `message_router.dart` |
| diff | 1 | 109 | 105 | `inventory.patch` |
| dockerfile | 2 | 114 | 95 | `Dockerfile`, `Dockerfile.worker` |
| elixir | 2 | 192 | 156 | `telemetry.ex`, `warehouse.ex` |
| erlang | 2 | 136 | 115 | `batch_reader.erl`, `event_store.erl` |
| fish | 2 | 137 | 121 | `snapshot.fish`, `review_jobs.fish` |
| gitattributes | 2 | 84 | 75 | `vendor.gitattributes`, `workspace.gitattributes` |
| gitcommit | 2 | 65 | 55 | `COMMIT_EDITMSG`, `MERGE_MSG` |
| gitconfig | 2 | 119 | 100 | `developer.gitconfig`, `repository.gitconfig` |
| gitignore | 2 | 115 | 107 | `mobile.gitignore`, `workspace.gitignore` |
| go | 4 | 1068 | 977 | `http_api.go`, `planner.go`, `store.go`, `store_test.go` |
| graphql | 2 | 191 | 171 | `inventory-operations.graphql`, `inventory.graphql` |
| haskell | 2 | 177 | 147 | `Inventory.hs`, `Telemetry.hs` |
| hcl | 2 | 147 | 135 | `staging.tfvars`, `main.tf` |
| html | 1 | 144 | 140 | `dashboard.html` |
| ini | 1 | 89 | 77 | `telemetry.ini` |
| java | 2 | 276 | 239 | `RequestPipeline.java`, `ReservationLedger.java` |
| javascript | 2 | 278 | 248 | `IncidentDashboard.jsx`, `offline-queue.mjs` |
| json | 1 | 204 | 204 | `service-catalog.json` |
| json5 | 1 | 84 | 79 | `editor-profile.json5` |
| julia | 2 | 186 | 162 | `measurement_pipeline.jl`, `weighted_search.jl` |
| kotlin | 2 | 175 | 152 | `EventReducer.kt`, `ShipmentPlanner.kt` |
| latex | 1 | 104 | 93 | `field-report.tex` |
| less | 1 | 115 | 104 | `operations-theme.less` |
| lua | 2 | 200 | 175 | `event_dispatcher.lua`, `resource_loader.lua` |
| makefile | 1 | 85 | 66 | `Makefile` |
| markdown | 1 | 120 | 89 | `operations-handbook.md` |
| nginx | 1 | 110 | 91 | `nginx.conf` |
| nix | 1 | 104 | 98 | `observer-module.nix` |
| objc | 2 | 215 | 186 | `ReadingCache.m`, `RouteFormatter.m` |
| ocaml | 2 | 195 | 164 | `event_index.ml`, `request_router.ml` |
| perl | 2 | 193 | 169 | `archive_indexer.pl`, `template_expander.pl` |
| php | 2 | 242 | 213 | `MetricsReport.php`, `OrderService.php` |
| powershell | 2 | 208 | 188 | `ArtifactManifest.ps1`, `EventReport.ps1` |
| protobuf | 1 | 115 | 97 | `fulfillment.proto` |
| python | 2 | 271 | 221 | `cache_repository.py`, `shipment_service.py` |
| r | 2 | 207 | 186 | `forecasting.R`, `validation.R` |
| rst | 1 | 137 | 97 | `operations-runbook.rst` |
| ruby | 2 | 212 | 175 | `event_report.rb`, `reservation_service.rb` |
| rust | 2 | 237 | 208 | `event_stream.rs`, `reservation.rs` |
| scala | 2 | 166 | 138 | `parse_report.scala`, `reservation.scala` |
| scss | 1 | 120 | 99 | `dashboard.scss` |
| shell | 2 | 158 | 140 | `rotate-reports.sh`, `validate-manifest.sh` |
| sql | 2 | 171 | 154 | `inventory_schema.sql`, `regional_report.sql` |
| svelte | 1 | 127 | 112 | `InventoryDashboard.svelte` |
| swift | 2 | 217 | 188 | `ReportCodec.swift`, `ReservationStore.swift` |
| toml | 1 | 87 | 75 | `warehouse-service.toml` |
| typescript | 2 | 188 | 158 | `DemandTable.tsx`, `inventory.ts` |
| typst | 1 | 89 | 73 | `stock-report.typ` |
| vue | 1 | 135 | 120 | `ShipmentQueue.vue` |
| xml | 1 | 77 | 74 | `inventory-feed.xml` |
| yaml | 1 | 114 | 114 | `warehouse-stack.yaml` |
| zig | 2 | 189 | 161 | `packet.zig`, `warehouse.zig` |

## 使用方式

从 Loog 仓库根目录准备语料（不执行高亮测量）或开始单语言插件视觉审计。

```sh
node scripts/syntax-eval/representative.mjs --languages go --out .tmp/representative-go
node scripts/syntax-eval/representative.mjs --languages go --packs /path/to/packages --visual --offline --out .tmp/representative-go
```

这批完整源码尚未进行独立角色标注，后续可在多个真实上下文中审核声明、调用、引用和嵌套语法，并将确认的预期范围加入完整文件金标。原先的量化基准仍使用此前固定的独立标注语料。

Go 文件可在 `go/` 中使用 `go test ./...`，只依赖 Go 标准库。
