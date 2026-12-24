# 原生 WYSIWYG / Live Edit 路线图

状态：W0 原生输入验证已通过并在 PR #48 合入。W1 可选 Live Edit 与 W2a/W2b 受限结构编辑已合入。W3a 顶层围栏的原生代码编辑已合入。W3b1 原生表格网格及普通文本格已合入。W3b2a 增加原生表格局部行列、对齐结构命令；W3b2b 复杂行内单元格、媒体、公式及 W4 完整验收仍为后续交付。参考 Typora 的直接编辑体验，不复制品牌或重新实现第二套编辑器。保持 Nomder 原生 GPU 渲染、英语 UI、现有 Preview / Source / Split；首版 Live Edit 为独立可选模式，不默认替换原有体验。

## 1. 架构与上游复用

唯一持久化数据模型是 Markdown UTF-8 源字节。渲染 AST、样式、块和临时编辑控件都是当前源代次的投影，不另存 HTML / 富文本文件，不通过 Markdown → HTML → Markdown 全文往返。

现有固定版本的 Rune 提供 `TextEdit` 富文本标记及块、原生输入法和 Undo、`set_concealed` / `set_replacements`、双向 `DisplayMap`，以及原生 Markdown 渲染和 `Rendered::source_ranges`。后者目前面向非空可见文本范围，而不是完整的可编辑光标映射，因此不能直接宣称已经具备 WYSIWYG。先验证可复用 API 在实际 Native/Source 节点中的布局与编辑行为，再补齐最小扩展，而非另找富文本/WebView 框架。

    Markdown source + document identity + content revision
        → incremental block parser / exact source spans
        → read-only projection + active block native editor
        → verified model/display caret and selection mapping
        → existing typed command registry / guarded source patch
        → one native undo transaction + note_source_change
        → existing autosave, recovery, local history, Find / Outline

- 静止块直接复用现有 Markdown 原生渲染，保持虚拟化；只挂载活动块（必要时少量邻近块）的编辑控件，避免每块一个常驻 TextEdit 或每次输入重排全文。
- 活动块隐藏经解析证明的语法分隔符，光标进入边界时按需显示标记；编辑源范围与显示范围双向映射，保留 Unicode、IME、选区方向与版本身份。空光标、跨行/格式边界以及转义/实体不得猜测字符串偏移。
- 富文本能力用于展示或临时块编辑，不成为第二份可保存文档。命令重用 M1/M2 的 planner、精确源修改及原生 Undo；禁止在 UI 回调内直接重写文件或创建独立恢复机制。
- 不支持的语法、复杂表格、混合 HTML、宏或无法证明的映射先退回原生 Source 块编辑，明确显示状态；不丢弃或重格式化原始内容。

## 2. 阶段与依赖

|阶段|交付|必须验收|
|---|---|---|
| W0 / 可行性 | 在独立实验中用 Rune `DisplayMap` / conceal 与真实文档源范围，验证普通段落、标题、行内格式的一对一光标映射及标记隐藏/显示；确定最小上游补丁。 | 真窗口鼠标点击、光标左右、选区、IME、转义、CJK、BOM/CRLF；切换模式无源改动。若上游接口不足，先补映射证明，不盲目上线。 |
| W1 / Live Edit 首版 | 增加可选模式，原地编辑普通段落、ATX 标题、粗体、斜体、删除线、行内代码；复用统一工具栏与快捷键。 | 实际所见即所得、光标进出标记、输入/删除/粘贴、单次 Undo/Redo、原文之外字节不变；深浅、窄窗、原生 GPU。 |
| W2 / 块级结构 | 无序/有序/任务清单、引用、横线和链接，复用已实现的列表 Enter、空项退出和插入对话框；跨块 Enter/Backspace 与安全选区。 | 列表嵌套、编号、中文输入、跨块选择、结构重排和焦点；未证明的源码不写。 |
| W3 / 专业区块 | 代码块原生编辑、表格单元格和已有表格结构命令、图像/链接局部编辑、公式与 Mermaid 渲染及显式编辑入口。 | 实体、引用、转义、表格边界、异步资源失败、源码保持；表格可编辑必须先有真实源单元格范围。 |
| W4 / 完整验收 | 统一文档内模式切换、Find/Outline、版本历史/恢复、独立根、多标签与冷缓存；虚拟化及专项性能放在功能完整后。 | 原始字节保真、冲突/外部改动/崩溃恢复、标签切换、真实参考效果与 native screenshot；保留 16 MiB 编辑保护，独立做长文性能。 |

先完成已批准的历史快照节奏、M3 悬浮选区与 M4 预览侧源范围基础；W0 核对这些接口后推进 W1，不并行制造互不兼容的命令模型。可独立的只读设计和纯源映射测试可以并行，产品合入需通过对应阶段 Linux 功能、安全与真实界面验收。

W0 初步隔离验证：固定 Rune `TextEdit::set_concealed` 将 `` **中文** and `code` `` 投影为 `中文 and code`，源文本、内容代次、撤销历史未改变。中文内部显示光标精确映射回 UTF-8 源字节；粗体末尾显示边界对应原始字节 8 或 10（前/后偏向），证明后续必须显式定义光标亲和性。清除隐藏后对原始位置插入、一次 Undo 返回原文均通过。这是固定范围 API 小实验，不是解析器、真实窗口或产品 WYSIWYG 已实现的证明。

后续独立纯模型实验：对解析器精确返回的 canonical ATX 标题、段落、粗体/斜体嵌套、删除线、简单行内代码构造隐藏标记区间，三组可编辑投影和七组保守拒绝场景通过。发现转义文本的源事件可能不包含反斜线，证明不能只比较可见字符串；转义、实体及其他未覆盖源间隙暂退回原文。未挂载真实编辑区，不宣称原生界面已完成。

### W1 的实际范围

同一篇文档可在 Live / Source / Split / Preview 之间切换。Live 对最多 256 KiB（不含文件 BOM）的原文启用；超出时仍可使用普通 Source。段落、ATX 标题、精确可映射的粗体、斜体、删除线与行内代码使用原生排版。普通英文撇号、连字符、R&D 和不构成 Markdown 转义的路径不应意外破坏样式，也不会被自动替换为排版符号。

在 W1 当时，尚无结构编辑器的围栏、链接、实体等保留原始字节并使用等宽字形。混合文档说明有多少块按源码显示；光标进入后指明对应块，并可直接切换到 Source。这个回退不等于已经实现 W2 的链接编辑或 W3 的代码块编辑。复制取可见文本；剪切只在同一源码事务确实成功后更新剪贴板。复杂选区无法安全改写时，不静默丢失输入或修改文件。测试入口为 `tests/verify-live-edit.py`，针对真正的 Linux Nomder 窗口；软件 Vulkan 不代表物理 GPU、Windows 或真实系统输入法已验收。

### W3a 的范围与限制

完整无缩进的顶层 backtick/tilde 围栏成为同一原生输入中的代码区：等宽、暗浅主题原生背景、已知语言/显式 auto 的原生语法颜色（未知/plain 原色）、软折行、明确的语言及 Source 入口。正文可以直接编辑、Enter/Tab/Shift+Tab、剪切/粘贴、一事务撤销。Markdown 源围栏长度、信息行、关闭拼写、既有换行和周围任务状态不从显示内容重建。未闭合、缩进/嵌套、无实际正文行等未认证对象保留源码；编辑围栏信息、跨代码边界改写仍须 Source。Find/Replace 的字面源码替换只在 Source/Split 执行。

实际 Native 窗口验收入口 tests/verify-live-code.py；映射及事务详见 LIVE_EDIT_ARCHITECTURE.md。仍限 256 KiB，不代表 W3b/W3c、W4 已完成。

### W3b1 的范围与限制

实际顶层矩形表格成为随正文滚动的原生网格；同一时刻只挂载正在编辑的一个单元格输入。普通文本和空单元格、不同列宽/对齐、Tab / Shift+Tab、真实选区与 IME、单元格剪切/粘贴、一事务撤销重做均使用同一 Markdown 源编辑器。未认证的复杂语法、形状及跨表格对象的正文改写/复制不能猜测；提供明确的 Source 入口。保护原始管道、分隔行、换行和其他单元格；源上限仍为 256 KiB，每表受行列资源上限。

独立原生验收入口 tests/verify-live-table.py，架构详见 LIVE_EDIT_ARCHITECTURE.md。

### W3b2a 的范围与限制

原生表格的局部右键菜单、Shift+F10 和活动格 Table actions 入口复用既有表格源事务规划器，支持显式增加、删除、移动相邻行列及设置列对齐。每次变更经全源重新认证，在唯一原文编辑器中记录一次 Undo/Redo，移动到确定的新格；操作前的真实定向选区（可能来自其他格或正文）可恢复。非空行或列删除明确确认；没有对无法认证的表格、IME、拒绝输入、外部冲突或过期目标的猜测。保留原字节、BOM/换行边界和相邻对象。

不恢复全局 Table/More 菜单，不新增 Tab 自动创建行；仍受既有 256 KiB、16 列、512 格全局原生容量约束。独立真实结构验收入口 tests/verify-live-table-structure.py。富行内单元格将由 W3b2b 单独认证；W3c 和 W4 未完成。

## 3. 不可妥协的验收不变量

- 打开、浏览、切换模式且不编辑时，文件字节完全相同，不能产生历史差异点。有效编辑只修改验证过的源范围；不悄悄统一 Markdown 拼写或 EOL。
- 光标、选区、Unicode/BOM/CRLF、中文输入法组合态、键盘、一次 Undo/Redo 必须实测。无法双向证明的范围回退到 Source，而非猜测。
- 复用已有活跃/非活跃标签管理、自动保存、外部冲突与本地历史事务。网络图片策略、文件安全规则保持；不引入同步，不修改暂停的 PDF/SWR。
- 根本目标是 Typora 类直接编辑体验，非仅颜色/隐藏标记的“假 WYSIWYG”。每个阶段用真实 Linux 原生画面和交互验收，不能仅依据设计图或单元测试判断完成。

架构决策、源映射/事务合同及分阶段验收标准见 [Live Edit：原生所见即所得的架构决策](LIVE_EDIT_ARCHITECTURE.md)。
