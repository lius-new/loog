# 重构进度台账

依据：[重构宪法](refactoring-constitution.md)。每次工作开始先读本文，结束时更新本文。

状态：`待办` / `进行中` / `完成` / `阻塞`。任务完成 = 代码改完 + 验收门槛通过 + 本表更新 + 已提交。

## 总览

| 阶段 | 内容 | 状态 | 完成度 | 阶段 G2 |
|---|---|---|---|---|
| 0 基线 | 性能内存基线、热点剖析、模块地图、COMPAT 与探针盘点、跨 lgui/loog 使用点盘点 | 进行中 | 6/6，待跑 G2 | 未跑 |
| 1 边界 | lgui 公开 API 梳理，loog 使用收敛，依赖方向检查入 CI | 待办 | 0/0（阶段 0 后拆任务） | 未跑 |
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

## 阻塞与待决

（无）


## 日志

- 2026-12-04：台账建立，宪法 v1.2。
- 2026-12-04：完成 0.3–0.6，产出 refactoring-inventory.md；0.1/0.2 因测量口径冲突阻塞。
- 2026-12-04：测量口径定为“仅 debug、不启动应用”（宪法 v1.3）；0.1/0.2 完成，基线见 refactoring-baseline.md。发现 `scripts/baseline/cases.mjs` 的 `language-service` 条目陈旧（测试已不存在），列入阶段 5。
