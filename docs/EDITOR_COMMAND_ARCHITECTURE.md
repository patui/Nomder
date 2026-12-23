# Nomder 专业编辑器：统一命令架构（设计稿）

状态：M1、M2 已实现，M3–M5 待分阶段实现。本设计服务于编辑功能、后续扩展和维护；不拆分动态库、不引入 WebView 或第二套编辑器，不新增同步，不改变现有 16 MiB 编辑上限。界面英语，文档源仍为标准 Markdown UTF-8。先处理已复现的 P0 数据安全和界面 BUG，再分阶段实施本设计。

## 1. 问题和目标

当前原生 Source/Split 已有 Format、Link/Image/Rule、代码块、公式、Mermaid、表格模板、Slash、表格结构操作。它们已复用部分源修改事务，但 UI 的动作、标签、图标、适用范围分别在工具栏、Slash 和表格菜单声明，选择/光标行为也不一致。例如粗体命令目前必须有选区或光标位于词内部；空白光标处不能开始格式化。

目标是新增命令只需定义一次，再选择呈现入口和处理上下文。禁止在 UI 的点击回调内直接拼接 Markdown、写磁盘或创建第二套 undo/history 保存逻辑。保留现有可靠行为、Rune 原生输入、原生 GPU 预览以及上游解析证明。

## 2. 分层模型

    主工具栏 / More / 悬浮条 / 快捷键 / Slash / 预览快捷操作
                          │  CommandId + 参数 + 触发入口
                    CommandRegistry（声明元数据）
                          │
                    EditorCommandService
                          │ 捕获并复核 CommandContext
                  ┌───────┴─────────────┐
          精确源规划器             对话框 / 专用命令
     nomder-core::formatting       existing insert / table_edit
                  └───────┬─────────────┘
                  Guarded edit transaction
      Rune TextEdit undo_group + 已有选择代次/版本/冲突验证
                          │
          note_source_change → 预览 / Find / autosave / history

| 层 | 职责 | 明确边界 |
|---|---|---|
| UI 架构 | 从 registry 得到英文名称、SVG 图标、分组、快捷键及入口；展示能力/原因；交付请求。 | 不改源、不写盘、不猜光标对应的 Markdown 字节。 |
| 命令描述 | 稳定 CommandId、类型参数、图标标识、分组、允许入口、能力要求。 | 不含 Rune El 或文档内容；同一命令所有入口共享。 |
| 上下文 | 统一利用现 Target 与表格 Stamp 的身份校验；选择类型、模式、文档身份、路径、模型和内容版本、选择代次、冲突/只读/IME/多光标。 | 不缓存文档正文，不持久化 UI 选择。 |
| 规划 | 纯源字节规划，输出范围、替换、最终选择/光标和可说明的拒绝原因；必要时使用固定上游 Rune Markdown 证明。 | 不依赖 UI/磁盘/GPU，不重新实现 Markdown 解析器。 |
| 执行/事务 | 回调再次验证上下文和计划；统一调用原生 Undo group、输入预算、16 MiB 文件预算、现有 note_source_change。 | 不另建 writer / recovery，不绕过冲突保护。 |
| 历史与视图 | 现有 autosave、draft、local history、Find 和反向同步观察事务结果。 | 不以命令操作直接写源文件或历史；保存仍走原有路径。 |

### 2.1 描述与请求（示意类型，非已存在 API）

    enum CommandId { Bold, Italic, Strike, InlineCode, Heading, Bullet, Number,
                     Task, CheckedTask, Quote, Rule, Link, Image,
                     CodeBlock, Math, Mermaid, Table, TableStructure }
    enum CommandArgs { None, HeadingLevel(u8), Structure(TableAction) }
    enum EntryPoint { Toolbar, More, FloatingSelection, Shortcut, Slash, Preview, Enter }
    enum SelectionKind { Caret, SingleLine, MultipleLines, Unsupported }
    enum CommandOutcome { Edit(GuardedPatch), OpenDialog(DialogIntent), NoChange, Rejected(Reason) }

实际实现复用 nomder_core::formatting::Action、Patch、insert::Kind/BlockTemplate、表格专用 Action；不要建立两个内容一样但必须同步维护的命令枚举。上层 CommandId 的用途是统一可发现、可路由的命令，而非替代现有底层类型。图标 ID 在 UI 层映射至已有 SVG，core 不引入 Rune 依赖。

### 2.2 无选区和有选区

- Inline：有选区精确包裹或取消已证明的标记，保留反向选择。没有选区时，光标在普通词内部可以继续复用现有词边界；空行、空白或词边界则准备一个可直接键入的标准 Markdown 模板（例如 **text** 内的 text 自动选中）。这是 Source 编辑器的第一阶段，不写空的无效标记，也不需要用户自己先选文字。用户可以替换占位内容或一次撤销模板。
- Heading/List/Task/Quote：有选区作用于适用的源行；没有选区作用于当前源行；必要时给空行模板以可编辑内容。当前行已有正文时，保留后续段落边界，拒绝未选中后续行的 lazy continuation 被意外改变。当前行是空行时，允许插入空列表或引用项，因为空项不会吞并后面的段落、标题或分隔线。
- Link/Image：同一个对话框，有选区自动填入标签；无选区有效光标处允许填写标签和目标，再确认插入。取消绝不修改源。
- Block templates：空白光标直接插入并选中占位内容；有选区的代码块/公式等只在证明安全的完整区块范围支持变换，先从明确支持的范围开始。表格操作根据真实源结构决定，不从预览坐标推测源内容。
- 列表回车：复用 Rune CodeEditor 的原生 Enter/自动缩进作为默认行为，仅在已证明的 Markdown 列表行且单个光标的适用位置，路由 ContinueList 命令。无序列表保留标记和缩进；有序列表递增编号并保留分隔符；任务列表新项默认未完成；空列表项再 Enter 退出当前列表层级。保留 CRLF 和一次 Undo，复杂嵌套、代码、表格、IME 或超预算时让原生 Enter 接管，不抢占普通输入。
- 拒绝：代码内、表格歧义、HTML、数学内部、跨行不合法选区、过大源、IME 多光标、冲突、只读，返回准确原因；不得为追求入口统一而放宽源安全证明。

### 2.3 生命周期

    请求 → 当前能力判定 → 捕获 Target + 参数 → Prepare
        ├─ Reject/NoChange → 提示或正常返回，不修改历史
        ├─ Dialog → 用户确认 → 重验同一 Target → Prepare
        └─ Patch → 重验 Target + 预算/原始字节 → Apply once
                       → 更新 caret/selection → note_source_change

点击、快捷键、悬浮按钮和 Slash 必须走同一套执行入口。延迟菜单/对话框不得在其他标签、换路径、重载、选择变化或 IME 开始后应用旧请求。Slash 的原有 Slot 必须保留，确认前不删除用户键入的斜线。预览侧编辑必须有 Rune 提供真实物理源范围的证明，禁止根据显示字符串推断偏移。未支持的下划线/高亮在 registry 中不提供可用按钮，直到安全渲染和复制语义就绪。

### 2.4 性能和可维护性

- 选择/鼠标悬停只做便宜的能力检查；明确命令时才运行有预算的解析。不得每次渲染重新解析全文或拷贝大文本，更不为悬浮工具栏新增常驻 AST。
- 悬浮条由原生 caret/viewport 定位；无选区、失焦、滚动、模式/标签变化时取消，不挤动源区布局，不截获拖选或复制。
- 注册表单独测 ID 唯一、支持入口与处理器一致；新扩展优先复用 Rune 既有功能，只有明确缺失的方言或源映射才向上游扩展。
- 统一 Rejection / UI 英文信息映射，避免每个按钮散落条件判断。保留现有专用 table planner 和 insert modal 状态而不是强行合并算法。
- 先功能与数据安全验收，专项性能仍由单独计划测量，不把功能通过等同于提速。

## 3. 分阶段迁移与验收

1. **M1 声明/路由**：在 app workspace 新增独立 editor_commands 模块，抽取公共静态 spec 与 typed dispatch；保持已发布行为，迁移工具栏、More、快捷键以及现有 Slash。专用执行器暂保留，只修改入口；确认每个已存在命令一对一映射。默认和 fallback 构建全量回归。
2. **M2 上下文和无选区**：扩展纯 planner 的 caret 模式，不新建写入路径；选区和光标在同一处理器。实际验证空白、词内、行中/行尾、Unicode、BOM/CRLF、输入替换、一次 Undo、Redo、原文件保护。加入列表 Enter 的续行/退出、普通换行和嵌套场景，复用上游默认自动缩进而非再实现代码编辑器。
3. **M3 悬浮选择**：仅对可安全执行的当前单行选区提供真实原生 SVG 按钮；共享 registry/dispatch，无独立格式化实现；测试鼠标拖选、键盘反向选区、失焦、滚动、切换标签/模式、窄窗/深色。
4. **M4 预览局部快捷编辑**：先上游真实表格单元格/物理源 range 证明，再复用表格结构执行器。支持范围内真实编辑，失败不留下部分写入；不扩展全 WYSIWYG。
5. **M5 视觉验收**：两张已确认的 1720×1020 参考图与应用真实 PNG 逐项比对；按用户后来要求更新左栏、Outline 位置、Codex 配色、历史右键等，不把旧参考中已取消的导航布局当缺陷。另验深浅/窄窗/键盘与源保护；不是像素相似度一项通过就算完成。

## 4. 必测不变量

- register 一次、所有入口同一 command id / 处理器；已知命令不重复，禁用有理由。
- Source/Selection/Target 不一致：零修改，旧弹窗/菜单失效。
- 格式化、模板、表格动作：原文不直接写盘；每次有效操作只产生一次原生 undo 事务。
- 选区与无选区均实测；文本或模板可正常后续输入；未选中当前行的其他内容不改变语义。
- BOM/CRLF/中文/反向选区正确；输入预算、缺失文件、外部冲突、只读/大文档和 IME 组合安全。
- 真实运行截图与原文、撤销栈、说明一致。Linux 软件 Vulkan 不替代 Windows/Surface 或物理 GPU 性能测试。

本设计不代表完成。每阶段只发布验收通过的独立切片，失败先定位、保留证据并修复；GitHub Actions 在账单问题解决前不触发。

## 5. M1 实施记录（2026-12-23）

`workspace/formatting/editor_commands.rs` 声明 23 个原有命令的稳定 key、英文标签、图标标识、More 标签/关闭行为、可用 Slash 显示名及既有快捷键。`Spec` 包裹既有 `Action`、`Kind`、`BlockTemplate`，而不是第二套源操作枚举。主工具栏、More、Ctrl/Cmd+B/I 与 Slash 使用同一派发入口；Slash 的原始 literal Slot、代次与精确替换证明保持，专用表格结构命令仍由已验收的上下文事务处理。真实命令 UI 的图标映射从类型而非英文标签取得。M1 不改变无选区行为、不引入新写入或历史路径。

普通 Linux Release 默认 ELF SHA-256 `92b7cca7d3c1f3adcb7102a28b1e904ec4e3c4e88ad8e09f8b5187430e55b623`。默认完整回归 419/0/3；`--no-default-features` 413/0/3。实际原生界面验证主工具栏宽/窄、浅/深、More、Heading、模板、Link/Image/Rule、Slash、一次 Undo/Redo、原文件未写入及 BOM/CRLF。此结果是功能回归，不是物理 GPU 或启动性能证明。

## 6. M2 实施记录（2026-12-23）

`nomder-core::formatting::caret` 对空光标创建可立即输入的行内占位，保留词内选词与原有选区行为。经有界原始上下文、既有纯规划器及完整候选解析的精确标记范围证明后，仅插入原光标处，选择 `text` 供输入覆盖。未证明的语法、编码边界或超出命令预算时不猜测。`nomder-core::formatting::list_enter` 仅在解析器确认物理列表项时续行，支持无序、有序、任务、嵌套、空项退出、CRLF 和安全普通文本行中分割。任务新项未完成；代码、歧义 Setext、未证明语法及普通回车沿用 Rune 原生行为。两者通过已注册命令服务及既有 Target/Undo 事务，非新增写入/历史通道。

旧版实际空光标 Bold 拒绝、列表 Enter 仅原生换行已复现。普通 Linux Release 默认 ELF SHA-256 `d0b813ded17d5e9ae0d95f67e814e21ff492c39fc1a7c0e45eca695afd3b339b`：空光标 Bold 占位、键入覆盖、两次撤销、键盘 Italic 以及九类实际列表/普通回车场景通过；原文件字节未修改，一次列表撤销；既有实际选区工具栏与 Slash 继续通过。默认完整回归 424/0/3，备用 418/0/3。功能验收不代表物理 GPU 或性能验收。
