# 目标：把 Git 工作流原型做进应用

分支 `feat/gpu-ui`。设计依据是 `docs/prototypes/git-workflow/index.html`。

## 约束

- 界面先用现成组件（`crates/ui`、`src/ui/shell` 已有的封装）；组件做不到的，给相近组件加
  可定制的接口；只有两者都不行才从头写。
- 只有读代码才占编辑区；确认一件事用小弹窗；列表在原处改。
- 应用层能力保持通用，不出现插件 ID 或插件专用逻辑。
- 只做调试构建；不启动应用做界面检查，用单元测试和离屏截图。
- 每一项只跑一次编译和一条相关测试。不主动提交。

## 组件怎么用

| 需要 | 用什么 | 要加的接口 |
|---|---|---|
| 分支中心面板 | `draw_modal`（`surfaces::modal`）、`Field`、`virtual_list` | 无 |
| 行菜单 | 现有 `context_menu` / `MenuItem` | 无 |
| 确认、命名、预演弹窗 | 现有 `Dialog` | 可选的正文：提交列表、结论行、勾选项、输入框 |
| 勾选框、单选、开关 | `forms::check_box` 等 | 无 |
| 操作结果和撤销 | 现有通知中心 | 无 |
| 提交、比较、stash 差异 | 现有 `git_diff` 视图 | 只读的比较来源 |
| 变基清单 | 历史列表的 `virtual_list` | 行首的动作和拖动手柄 |
| 三方合并 | `git_diff` 的分栏和代码区 | 第三栏和可编辑的结果栏 |

## 验收清单

状态：`[ ]` 未做，`[~]` 部分完成（括号说明缺什么），`[x]` 完成（有测试或离屏截图）。

### 第 1 批：信任修复
- [x] 打开仓库或在命令行 `git add` 后，勾选与暂存内容一致，并能一键全选
- [x] 命令行操作后界面自动刷新（已在 c60fe5bc 完成）
- [x] 分支选择处能用输入的新名字建分支

### 第 2 批：分支中心与远程
- [x] 状态栏分支按钮打开分支中心：当前分支与上游、Fetch / Pull / Push / Publish
- [x] Pull 方式（默认、rebase、仅快进、merge）和 Push 方式（force with lease）
- [x] 查找分支；输入新名字可建分支或建到新 worktree
- [x] 分支行：当前、已合并、worktree、领先和落后、最后提交时间
- [x] 分支菜单：切换、从此建分支、合并、变基、比较、看历史、改名、删除、删远程分支、worktree
- [x] 远程：添加、fetch、改地址、改名、删除（fetch 单个远程没有单独断言）
- [x] 游离 HEAD 时显示并能回到原分支

### 第 3 批：提交菜单、预演与撤销
- [x] 提交菜单：检出、建分支、打标签、cherry-pick、revert、reset、复制哈希（测试走了检出、cherry-pick、reset）
- [x] 合并、变基、reset、cherry-pick 的预演弹窗：冲突结论、提交列表、选项、查看改动并返回
- [x] 拉取被挡或推送被拒时给出能走通的下一步
- [x] 操作记录：可撤销的本地操作能一键撤销，并能查看执行过的命令

### 第 4 批：历史面板、stash 与标签
- [x] 范围：当前分支 / 全部 / 当前文件，以及指定分支
- [x] 按信息、作者、哈希查找；按改动内容查找（前三者只筛已读入的提交）
- [x] 左右两栏的开关放在面板页签行
- [x] stash 勾选的改动；stash 里的文件看差异（部分勾选的文件整个进 stash）
- [x] 标签菜单：查看提交、检出、建分支、比较、推送、删除
- [x] 任意两个版本（分支、标签、提交、工作区）比较：两侧下拉框、交换、各自独有的提交

### 第 5 批：差异与提交框
- [x] 按行勾选进入提交（行号旁的勾选框，可按住划过多行）
- [x] 忽略空白差异（开着时不能从该视图勾选或还原）
- [x] 历史提交信息和模板（模板读 `commit.template`）
- [x] 跳过钩子（只对下一次提交生效）

### 第 6 批：冲突与变基
- [x] 三方视图解决冲突，结果可直接编辑（点冲突文件打开；中栏就是编辑器，两侧只读）
- [x] 交互式变基：pick、reword、squash、fixup、drop，拖动和键盘排序（含合并提交的区间不支持）

### 第 7 批：编辑器与仓库
- [x] 逐行 blame 栏，点提交跳到历史（编辑器右键菜单里开关；有未保存改动的文件不显示）
- [x] 标题栏项目菜单里切换仓库和克隆

## 不做

init、子模块、LFS、sparse checkout、bisect 留给终端。

## 与原型的逐屏差异

上面的清单是按“功能能用”验收的，没有对照原型画面。下面按画面重新对照。应用改动前就有的
部分（分支树按文件夹分组、提交详情的布局、引用标签样式、`@@` 行的函数上下文、菜单的标题
大小写）沿用应用的做法，不算差异。

### 右侧 Git 栏
- [x] A1 标题区：仓库切换按钮（多仓库时）、“Commit to 分支 / 操作进行中 / detached”、上游和待推待拉
- [x] A2 游离 HEAD 提示和“Create a branch”
- [x] A3 暂存提示的文案和样式
- [x] A4 “Changes N” 带数量
- [x] A5 行：部分勾选的行数、重命名的原名、未跟踪记为 U
- [x] A6 提交框：一行输入框，聚焦展开；下方常显 “N files, M lines”、历史按钮、Commit
- [x] A7 操作进行中：标题写明进行中的操作，Continue / Abort 两个按钮，不显示勾选框（Conflicts 标题和“改动被搁置”的提示见 G4）
- [x] A8 版本比较时右栏仍是下一次提交

### 菜单
- [x] B1 分支菜单措辞（Compare with main、Rebase main onto This… 等）
- [x] B2 提交菜单顺序；去掉“Select for Compare”
- [x] B3 文件菜单：Blame、File History、Add to .gitignore
- [x] B4 提交选项菜单顺序
- [x] B5 Pull 菜单加 Show Incoming Commits，Push 菜单加 Push Tags Too
- [x] B6 标签、stash 菜单对齐

### 分支中心
- [x] C1 Fetch / Pull / Push 带图标，下拉箭头连在按钮上

### 历史面板
- [x] D1 工具行不挤压搜索框和提交数；范围标签的关闭用图标
- [x] D2 提交行标 incoming / outgoing（窄列表只画箭头）
- [x] D3 分支树显示领先落后和 worktree 标记
- [x] D4 详情下方的文字操作（Open changes、Branch from here、Revert / Cherry-pick、More…）
- [x] D5 操作记录里远端操作标 remote
- [x] D6 交互式变基：工具放在页签行，保留两侧栏，下方列出基底提交，折叠行标注

### 差异页
- [x] E1 “N of M lines ticked”
- [x] E2 “Ignore spacing” 文字按钮
- [x] E3 文件标题行的整文件勾选框和 Discard
- [x] E4 单个提交页：提交信息行和 Compare / Branch / Copy Link
- [x] E5 版本比较：页内列出两侧独有提交，标题 “a vs b”，文件数（提交列表固定在文件上方，不随文件滚动）
- [x] E6 预演里 View Changes 后，页内 “Back to Merge”

### 弹窗与通知
- [x] F1 预演弹窗加宽（结论句现在被截断），结论上下分隔
- [x] F2 拉取被挡、推送被拒改为带操作按钮的通知，不用弹窗

### 编辑器与冲突
- [x] G1 编辑器工具条：Blame、Inline Blame、History、Changes
- [x] G2 三方视图：接受按钮和 Start Over 放在工具条，单行列标题（保留应用自己的 Mark Resolved；Start Over 回到打开视图时的内容，可撤销）
- [x] G3 就地冲突处加 “Open Three-Way View”
- [x] G4 冲突时分组标题为 “Conflicts”（仅当列表全是冲突文件）、改动被自动搁置时给出提示、未解决时 Continue 置灰
