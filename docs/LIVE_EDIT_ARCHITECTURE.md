# Live Edit：原生所见即所得的架构决策

状态：W0 技术验证与 W1–W4 的设计合同。本文描述的是目标与验收条件，不是功能发布声明。W0 原生示例不会修改文件，也不等于产品中的第四种模式。

## 1. 决策：编辑 Markdown 本身，而不是维护两份文档

权威数据仍是 Nomder 的 Document 和现有 Rune TextEdit 中的 Markdown UTF-8 源文本。磁盘路径、原 BOM、换行、文档身份、内容代次、草稿、历史和冲突策略属于现有文档模型。Live Edit 只能改变它的视图，或通过现有、有保护的编辑事务修改它的源字节。

| 候选 | 取舍 |
| --- | --- |
| 富文本/HTML 作为主模型，保存时序列化 Markdown | 不采用。完全相同的画面可能来自不同 Markdown 拼写，转换会丢失分隔符写法、空行、转义、引用定义和原始换行。 |
| 用正则隐藏标点，再按显示位置改原文 | 不采用。嵌套、实体、相同显示边界的两侧和中文输入法都不存在可靠的一一映射。 |
| 原文 + 可抛弃的解析投影 + 原生输入 | 采用。投影可以失效、重算或退回源码；必须验证每次写入的位置、代次和结构，再交给同一编辑事务。 |

进入、退出、滚动、单纯切换活动块都不算编辑：不得写盘、产生历史版本、改变源码内容代次或压入 Undo。无理由绝不改变用户选用的 Markdown 拼写。

## 2. 分层与所有权

1. **源文档与事务层（已有）**：Document、TextEdit、选区票据、统一格式命令、保存/恢复/冲突检查。唯一写者。粘贴、命令、普通输入、恢复与撤销最终都作用于这一份源文本。
2. **解析投影（core，无界面依赖）**：按当前源字节解析 CommonMark/GFM，输出互斥的块范围，以及块内的可见源切片、隐藏分隔符、派生样式和不支持原因。不保存 HTML 或富文本。W0 的 conceal_ranges 是刻意保守的整段探针，并非最终的逐块引擎。
3. **交互映射（core + Rune 适配）**：保存有方向的选区端点、源/显示坐标、亲和性和编辑上下文。显示字节绝不是存储偏移。用小而显式的策略处理“插在样式里还是外面”；不让 UI 按键处理器自行推断星号。
4. **原生呈现（app）**：阅读区渲染静止块，仅挂载活动块所需输入表面。复用 Rune 的原生编辑、字形排版、GPU、IME 及 Markdown 呈现。若活动窗口只能拿到文本副本，它只能是受控的临时镜像：编辑由父文档事务接受后重新投影，不得独立保存、维护另一条 Undo 或抢占权威文档。不能证明这种绑定正确时，使用同一个 TextEdit 的原生源视图，不推出双写架构。

拟议的边界接口（不是已上线的 API）：

    ProjectionTicket = (document_id, model_id, content_revision)
    BlockView        = (source_range, kind, exact_runs | raw(reason))
    CaretEndpoint    = (source_byte, affinity)
    EditIntent       = (ticket, directional_selection, action, composition_state)
    EditPlan         = exact_source_patches | reveal_source(reason) | refuse(reason)

投影、显示坐标和样式不能直接调用文件系统。计划校验成功后，一次命令最多少量精确局部替换，放在一个原生 undo_group 中；仅有真实字节变化时通知现有 note_source_change。旧代次或已切换标签的异步结果直接丢弃，禁止尝试“找一个差不多的位置”。

## 3. 光标、选区、IME 与原字节

- 例：原文 **两侧星号都计入源字节**。在 `**中文**` 中，“文”之后是显示字节 6，对应源字节 8（粗体内）或 10（粗体外）；“中”之后则唯一对应源字节 5。不能把 6 当作 UTF-8 源位置，也不能简单选最近的 ASCII 星号。
- 映射使用 Rune DisplayMap 已区分的前缘/后缘，键盘移动使用原生字素边界。模型端分别保留 anchor 和 focus，不因向后拖选而交换。显式记录插入亲和性；跨分隔符删除时，保留仍包围非空内容的配对标记。若必须成对移除、拆分或合并样式，让结构计划统一完成；无证明则先显示当前块原文，不悄悄破坏旁边的 Markdown。
- 指针点击必须经真实排版命中测试映射回原文，包括软换行、不同字体、缩放、CJK 和组合字符。块 ID/代次失效时重新命中，不沿用旧像素坐标。
- IME 预编辑是原生显示层状态，不写源、不触发历史。组合期间冻结活动输入表面与映射；取消无变化，提交才是一次编辑。不要在组合期间拆块、偷焦点或启动工具栏样式替换。
- 已有解码层负责原 BOM、CRLF 和支持的编码约定；投影不做全局换行或 Unicode 规范化。不能用规范化后的渲染文本倒推偏移。

### 跨块选区与剪贴板

选区由文档持有，而不是由某个临时块控件持有：两个端点分别包含逻辑源位置、亲和性和方向，块只负责把相交部分画亮。跨块拖选、Shift 延伸、全选、滚出视口时，卸载块不能丢失端点。若 W1 只挂载一个可编辑活动块，而选择已经越过它，不启动第二个可写 TextEdit 来拼接字符串。复制可从冻结的、同一代次的块投影提取；任何尚不能证明的跨块替换/删除都先显式切回权威 Source，保留确切原选区，由用户在原文中完成，不静默吞掉第一次按键或重复应用操作。W2 建立跨块结构计划后，同一次输入才能直接就地修改多个块；这仍是一个事务。

普通复制在 Live Edit 取**用户看见的文本**（源回退块复制其可见原文）；纯文本粘贴按当前插入上下文作为文本处理，不从 HTML 猜 Markdown。要复制标记原样，使用现有 Source 视图；不为此复活顶层 Copy 菜单。剪切须先构造同一代次的可见负载与受保护源修改计划；任一不可证明则显式回退，不让剪贴板内容与实际删除范围相悖。黏贴多行/跨块、中文与组合字符、选择只覆盖部分样式/链接、块间换行、源/可见的对照及一次撤销是单独的验收项。富文本/HTML 粘贴、私有格式往返和复制渲染对象不在 W1 的隐式承诺内。

### 组合态的无损交接

首次 preedit 时固定文档/模型/内容代次、带方向插入范围、活动块与显示映射。之后的 preedit 更新只由原生 IME 排版；不要根据中间拼音触发 Markdown 重解析或把 IME 映射到已变的段落。commit 合并为一次原生源编辑，再以**新代次**重算投影、保留提交后的源光标；cancel 回到原代次与原选区。若外部变更、标签切换、恢复或销毁使票据失效，禁止将旧预编辑补写到新文档；先遵守原生输入法的显式提交/取消通知，再允许切换，不能把焦点丢失推断成提交。用预编辑→取消、预编辑→提交、组合中请求切换、切换后 Undo/reopen 的真实回放验收。

## 4. 增量解析与资源边界

每个文档只缓存当前代次的块索引、字节区间和必要样式，活动窗口之外不常驻一个 TextEdit/块。不复制一份富文本保存模型；冷标签可丢弃所有投影。滚动只改变可见块集合；光标移动通常不重解析，仅更新活动块或语法显隐状态。

输入变化时，优先在有解析邻接证据的安全块边界重新分析；可证明不变的区段按字节差平移。不能假设一次换行只影响当前段落：围栏、Setext 标题、列表缩进、引用定义、引用链接等都可能改变后续/远处的解析。遇到这类变化就扩展失效范围；无法确定时退回全量重算或显式源码，而不是复用旧映射。大文档的慢重算允许后台，但结果必须同时匹配文档与内容代次。等待期间不允许用过期坐标写入。保持现有 16 MiB 编辑上限；分页只读不是 WYSIWYG 编辑能力。

W1 先正确支持段落、ATX 标题和基本行内格式，混合文档仅让不支持的块显示原文。W2 扩展列表、引用、链接及跨块 Enter/Backspace；W3 处理表格、代码块、图片、公式与图表。不可编辑的渲染对象必须有明确的源码入口，不能把装饰性的控件冒充编辑。

W1 可以先在小而受限的文档上使用**全量生成**实现，但调用方只依赖投影查询、命中映射及失效接口，不依赖整篇字符串或全量重建的副作用。全量与后续增量/窗口化是可替换的生产者：同一输入同一代次须产生等价的范围与亲和性，定期用全量结果对照增量。投影结果只含派生范围/样式与必要临时布局；任何时候都可丢弃，用户输入绝不只保存在它里面。超预算、处理尚未完成或代次不匹配时保留可编辑原文入口，不冻结全应用，不以过期映射写入。在 W1 验收报告写明实测长度和回退条件，不从小样本声称全量方案适合大文档。

## 5. 哪些能力复用，哪些仍需证明

- 已有基础：锁定的 Rune TextEdit、set_concealed、DisplayMap 的双向映射和前/后缘、原生 IME、Undo，以及标记/块样式和原生 Markdown 渲染。Nomder 已有 parser offset、统一命令/选区票据、单份存储与安全策略。
- 不能直接复用为编辑协议的能力：Markdown 的可见文本 source ranges 不是完整光标映射；渲染出来的实体、图片、表格和空格不一定能反向编辑。只把它们当定位线索。set_replacements 也只解决显示，不能代替结构写回。
- W0 用真实原生输入验证能否安全映射。W1 必须再以实际 Nomder 控件验证排版样式及焦点、选区、IME 和保存。若上游缺能力，先给出最小复现和精确接口需求，例如携带亲和性的命中结果或绑定权威原文的局部视口；优先补最小原生扩展而非引入 WebView 或多份编辑引擎。
- 不启用把富文本粘贴/格式切换写入独立标记存储的模式。产品样式必须由源语义派生；加粗按钮是现有 Markdown 事务，而不是给一个平行模型上色。

## 6. 产品入口、数据安全与验收关卡

Live Edit 为独立可选模式，不替换 Preview / Source / Split。行为上与现有编辑器共享自动保存、草稿、文件监视、外部冲突锁、版本历史、Undo/Redo、查找、标签和恢复路径。只读大文件不能切入可写；冲突未解决不得写回原路径。模式切换不得绕过这些规则。

| 关卡 | 真正的通过证据 | 不足以通过 |
| --- | --- | --- |
| W0 映射 | 真实 Rune 窗口：同坐标指针明文/投影对照、左右键与双向选区、IME 预编辑/取消/提交、Undo/Redo、BOM/CRLF 或明确回退、实际输入面像素。绑定源提交与 ELF。 | 只有纯模型测试或只隐藏标记。 |
| W1 首个可用产品 | 实际 Nomder 从编辑模式菜单进入；标题、粗斜体、删除线、代码有对应视觉样式；在格式边缘、混合内容、中文中原地增删，对比每次操作的确切源字节；保存重开与一次 Undo/Redo；不支持块清楚回退。 | 实验独立窗口、只抄工具栏布局、只有截图没有输入回放。 |
| W2/W3 结构与复杂块 | 列表续行/空项退出、引用链接、跨块选区、表格与代码等逐类回放；输入无损，异步资源失败不破坏源码。 | 用少量行内样例声称完整 Typora 等价。 |
| W4 整合 | 真实应用轻/深色及窄/宽窗截图、切换标签/模式/窗口，外部改动/恢复/自动保存历史、只读与大文档边界。 | 重新跑无关模块、在软件 Vulkan 上声称 Windows/物理 GPU 性能。 |

发布前必须标明支持的结构、显式回退项、已测平台与未覆盖项；测试数字不能替代一次真实输入及文件完整性证明。

## W1 实现决策：输入可以暂存，只有 Markdown 可以提交

W0 使用同一个原文 TextEdit 证明了真实布局、命中、组合输入和撤销的基本映射。W1 **不**把这个探针直接变成文档编辑器：在 Rune 中，隐藏分隔符是原子的显示变换，并不理解 Markdown 左右成对的语义。若直接修改带隐藏区间的源字段，退格可能只删掉一个分隔符；系统剪切和 IME 提交也不保证经过快捷键处理器。

因此 W1 使用一个有上限的原生输入缓冲：

1. 源文档的 model ID、内容代次、原文选区和现有撤销栈仍是唯一权威；磁盘、自动保存、冲突和本地历史从不读取显示缓冲。源字段上不安装隐藏区间或富文本样式。
2. 对最多 256 KiB 的源文档，解析器给出逐块样式、可见文本与精确映射。普通段落、规范 ATX 标题、粗体、斜体、删除线和简单行内代码可投影；无法证明的整个块显示原码。保留每个块之外的所有字节，包括空行和引用定义。原生输入缓冲使用可见 UTF-8 坐标，样式由解析器派生，系统复制只看见显示文本。超过上限时保留现有 Source / Split / Preview，不宣称已做长文虚拟化。
3. 普通输入、粘贴、剪切、删除和 IME 只先作用在显示缓冲。输入前的方向选区、输入后的光标、源模型 ID/代次共同确定源编辑计划。再次投影候选源，确认等于期望的显示内容，再以现有源编辑器的一个原子撤销组提交，并通知原有自动保存和历史逻辑。渲染层不会先破坏原文再补救。
4. 拒绝跨越未建模的分隔符、歧义亲和性、源代次过期或超出资源上限的修改；不能以猜测删除星号来“兼容”。拒绝后恢复已接受的显示，**原文保持不变**；本标签显示恢复条，可以复制完整的尝试版本，或明确丢弃再改用 Source。拒绝状态和活动组合必须受直接/批量关闭、系统退出、文件监测和破坏性文件操作保护。关闭/重新打开时现行会话存储格式安全回退到 Source；尚未开放新的磁盘会话格式。
5. 显示缓冲的临时历史在每次原生编辑后清除；Undo/Redo 定向至权威源。组合期间撤销只取消未提交文字。持久状态不记录中间预编辑。功能或菜单若不能证明选区与源同步，就不能对上次的旧选区执行操作。纯源码 Find/Replace 明确使用 Source。
6. 这不是可导出的富文本文档，也不是“HTML 转回 Markdown”。块索引、输入视窗、样式和转译器都可替换；W2/W3 可增加结构规划器，而无需重造保存、冲突、恢复或历史。

验收独立检查原始 BOM/CRLF、拒绝前后磁盘内容和写入时间、真实窗口字体/点击、系统输入路径、跨模式撤销、多文档无交叉写入。该架构说明不代替具体分支、二进制和回放结果；W1 不代表表格、代码围栏、媒体、跨块结构改写或完整产品已完成。


回退块来自同一份解析结果（含解析器省略的非空引用定义区间），不通过在 UI 中猜测反引号或括号判定。界面只读取可见范围及来源类别，用等宽样式、文档提示和光标所在块提示说明何处在编辑原文。普通英文标点不执行智能引号/连字符替换，避免把排版变换误认为源码偏移。原文和剪贴板的写入都晚于事务可行性验证；特别地，拒绝剪切不重建输入框、不移动选区，也不清空系统剪贴板。

## W2a 结构编辑：源码、呈现与控件的边界

- 由同一次带源范围的 Markdown 解析生成整个容器的证明。列表序号和原标点、任务状态字节、引用行首、行内链接的标签和目标分别处理。界面正文和普通复制不包含装饰符；原文的 `009)`、`[X]`、换行、URL 和标题不从显示内容重新序列化。不确定的容器（如懒续行、混合结构、引用定义、转义或实体）整块保留 Markdown。
- 正文输入仅允许一次精确字节拼接；重解析后的可见文本必须符合输入，且所有受保护的标记依原顺序、原字节、平移后的确切范围存在。命令走显式路径：列表 Enter 和空项退出复用原有源码命令；勾选任务只改解析器认证的一个 ASCII 状态字节，保留原编辑选区，统一使用同一源码 Undo、保存和历史策略。
- 只有一份 Rune 原生文本输入持有选区、IME 和字形布局。行首缩进/折行缩进写入真实布局；编号与复选框不是输入字符。复选框是有检查状态与键盘操作的原生控件。横线和非交互标记不截获用户的正文输入。附件位置得自同一输入框在布局和滚动完成后的行首标记，不用基本字号估算另一套行高。
- 读取布局和实际点击分两次校验：同一文档和原文/显示模型、版本、输入代次、字号/宽度/缩放以及原生节点坐标都匹配才执行。即使不同文件勾选框文案相同，也不能调用旧的行位置；切标签、IME、磁盘冲突或正在恢复输入时均保护原文。
- 布局无法确证时，整个结构容器原样显示，并重新映射原始选区，无源码写入、无 Undo/历史步骤。完整文档投影仍限 256 KiB，窗口最多绑定 2048 个结构行；超过预算的容器保持原文，而非隐去控制。避免和模型持久化耦合，后续 W4 可换成按可见块装载。
- W2a 不声称解决完整跨块剪切/合并/整体缩进，也不处理复杂表格、公式、图片或所有链接语法。Linux 软件 Vulkan 的实际验收不能替代 Windows、真实硬件 GPU 或平台系统 IME 验收。

### W2a：外部替换与活动输入法

- 外部文件替换抵达时，如果 Live 输入框正在组合，观察器仅固定当时的文档、原文/输入模型与代次、原选区标识；不接受外部正文覆盖组合，不因通知抢走焦点。取消未提交的首个组合后才采用新磁盘内容。
- 仅 Rune 报告真实 IME commit、标识仍全等且本地恢复可用时，允许将输入合入原来固定的**本地原文版本**的一次撤销事务。直接把冲突版本存为没有原文件路径的恢复草稿，不能写回已变更的文件，也不是一个成功保存的历史版本。恢复禁用时不冒险应用：保留可复制的尝试文本并明确告知。

## W2b：跨块结构事务与子树编辑

1. **原生命令意图与普通输入分离。** 仅处理无修饰 Backspace/Delete、明确剪切、Tab/Shift+Tab；原生 Ctrl+Tab、普通字符编辑和活动 IME 不被误识别为结构变换。普通输入仍使用 W1 的版面差量与隐藏标记证明；未建模的选择修改不由字符最长公共前缀猜测。明确拒绝的结构键不进入默认删除；拒绝剪切保留选区和原剪贴板。复杂对象的跨界操作仍须原文模式。
2. **同一个解析证书。** Projection 在原有显示、隐藏标记和结构行之外，从实际 Markdown Offset 事件保留完整根块、列表第一个成员标记位置、父项标记位置、实际 marker 到内容的缩进列与项目范围。位置只在绑定的源版本内有效，不用相同文案、行数、序号或缩进猜父子关系。原有视觉信息、可访问控件、内容布局仍来自同一投影，没有新增可写 AST。
3. **局部语义授权。** 对两个规范段落的单个空行分界以及同一解析列表内紧邻的同级叶项，明确删除分界时仅移除被合并的后项前缀，保留左项标点/序号/任务状态、后项未选正文和其余项目；不同任务状态或普通项与任务项互相合并会改变语义，明确拒绝。跨选区需要完整、兼容的结构分界；隐藏 URL、行内标记、原文回退块或其他不相容的父子结构不能被顺带移除。
4. **缩进为一个子树操作。** 选区选中的是连续的同级子树根；子孙随父项移动，未选中的独立同级项不移动。增加缩进由前面实际兄弟项的 marker/padding 列确定，而不是固定两个空格；解除缩进以原父项列确定，不允许把未选中的后续子项偷偷变成另一项的子孙。CommonMark 的非一序号新嵌套有序列表需要实际合法的块分界；仅在原文已有合适分隔且解析证明成立时移动，不自动插删空行或替换序号来伪造成功。重解析后逐项对照精确平移后的 marker、父项身份、容器和可见内容；留在范围内的所有非缩进原始字节都不改，包括 CRLF、大小写任务字节、尾空格和行内目标。
5. **单事务落盘之前完成全部证明。** 纯规划器在当前源的不可编辑快照上组成有序字节拼接，校验候选大小/边界、解析根块、原文回退和保护标记，返回确切原文、原方向选区、候选原文、后选区与投影。界面再校验当前源模型/内容版本、当前输入代次、选择方向、原文全等和预算。Rune 常规 insert 会归一化换行，多片 insert 还可能部分成功，因此这里对完整验证后的候选执行一次 replace_text_recorded（原文所有字节原样），用唯一权威源码 Undo 组提交，重建同一原生输入面并清除临时历史、退休旧输入代次。剪切只在提交后把之前提取的可见选区交给系统剪贴板。Undo/Redo 恢复原方向选区，Redo 使用计划的后选区。
6. **安全门槛不扩权。** 组合输入、待恢复输入、外部文件冲突、旧模型/代次、无法精确显示的选择一律不授权结构命令。W2a 已经固定的 IME 外部冲突提交只走原有本地草稿保护路径，不适用于本阶段结构变换。正常模式、文件保存、监视、历史节奏保持单一现有实现。

范围：此阶段不承诺任意树重排、复杂表格单元格/公式/图像编辑、跨不同 Markdown 语义容器移动、结构化剪贴板序列化或大文档虚拟化。对尚不能证明的动作显式拒绝，不能把拒绝当作功能正向验收。Linux 软件 Vulkan 实际原生窗口、BOM/CRLF 精确原文、系统剪贴板回放、父子层级、IME/外部替换及一次 Undo/Redo 是本阶段正向与负向验收的基本证据。

### 原生列表层级视觉

同一解析列表的兄弟行共享该列表实际编号拼写及任务/普通标记所需的最大槽宽，避免宽编号的父正文反而出现在子任务正文右侧。嵌套列表的 marker 槽从实际父行正文起点开始，子正文必在其右侧；独立列表不继承另一个列表的超宽标记。显示行上下文只在同一投影代次中有效，不是源码写入许可。窄窗/字号不足仍走原有码字节保真的回退。只有真正获得焦点的原生输入字段调结构键；复选框的键盘遍历和已有 canonical Undo 路由保持分离，不可使用未获焦的旧文本选区。

键盘：在 Live 正文中 Tab/Shift+Tab 处理已认证的列表子树；有已挂载且可操作的任务控件时，Shift+F6 聚焦首个真实任务框，随后 Tab/Shift+Tab 正常遍历，Shift+F6 回到原正文选区。原 F6 工具栏入口、鼠标点击选区保护和复选框 Space/Undo 路径保留。

## W3a：围栏代码块的单原生输入与字节不变量

- 只认证完整、顶层、无缩进的 backtick/tilde 围栏。pulldown 的 EndCodeBlock 不证明实际闭合，须同时验证物理开头和闭合行、同字符、长度及尾空格、精确 offset 事件覆盖。正文里的 Markdown 标记、路径、反斜线、实体和管道都是代码字节。仅允许 parser 将 CRLF 中紧邻 LF 的 CR 归一化的已知事件间隙；显示和原文不归一化。复杂容器、未闭合、立即闭合无正文行等未证明对象仍显示原始 Markdown。
- 隐藏 opener 含自身 EOL、最终正文必要 EOL 与实际闭合围栏；最后正文位置因此精确落在闭合保护区前。闭合围栏本身后续的实际 EOL 保持可见，和外部块分界不混淆；正文内所有 LF/CRLF、空行、尾空格、围栏、语言和属性原拼写保留。若已有一个空正文物理行，重合的两个隐藏边界以该正文点为唯一明确目标。代码内或跨块的 Markdown 格式化/结构命令不能绕过证明；源模式可显式修改围栏。
- 原有 StructuralLine.row 是物理源码身份，列表/任务/键盘键始终基于该行。另由实际 Projection.visible LF 行起点证明 display_row（代码隐藏整行后两坐标不同）；只有 Rune LineLayout/eligibility 用显示行。每份投影校验行严格有序且不重叠；点击后的布局身份和 source revision 依旧二次校验。
- 同一 Rune TextEdit 持有普通正文和代码区。原生等宽、行级背景、固定边距和自然软折行；语言提示与 Source 入口不进输入和剪贴板。复用现有 Rune syntax lexer 的仅颜色、有界缓存（首 128 KiB）并验证 UTF-8 区间；已知语言别名及显式 auto 使用上游对应词法；未知或 plain 标签用等宽原色，不猜语言。仅缓存有界语言解析元数据。空行有原生位置提示而非插入虚构字符。
- 代码 Enter 采用实际当前行 EOL 与前导空白，遵循 Source 的括号/冒号缩进和默认四列 Tab；Tab/Shift+Tab 对真实代码行处理，选区保留方向，不调用 Markdown 列表续行或子树命令。普通原生输入和剪切只改一个已认证正文范围，含 CRLF 的粘贴在 Rune 通用归一化前以实际提供字节验证；全部原文替换由同一权威 Undo 栈记录。候选重解析证明精确平移后的原围栏、其他根及重复任务 marker 不受影响。跨对象删除/剪切或改变闭合结构的文本保留原文，需明确恢复尝试或改用 Source。
- 本地历史、IME preedit/commit、外部磁盘冲突、恢复草稿、输入代次及 tab 绑定沿用 W1/W2。字面 Find/Replace 只能在 Source/Split 进行；切回 Live 时仍有 Find，但旧 Replace 控件隐藏/事务守卫拒绝，显式 Replace in Source 才切换到原文替换。不会为了显示代码而写盘或新增历史点。
- W3a 独立验收入口 tests/verify-live-code.py，真实 Native 窗口及软件 Vulkan 证明代码正文/闭合围栏与数据安全；不代表 W3b 表格、媒体、公式或 W4 全产品/长文虚拟化完成。

## W3b1：原生表格对象与活动单元格

- 只有顶层、真实物理矩形的普通文本表格才成为原生表格对象。一次 pulldown 带源范围解析的根、行和单元格，必须与固定 Rune 的 Markdown::source_table_at 所提供的原始行/列及对齐、分隔符证明全等。缺列/多列、未认证的嵌套/缩进、转义、实体或复杂行内语法保持原始 Markdown。最多 16 个表格对象、每表最多 512 个物理单元格和 16 列，并受原有 256 KiB Live 输入上限；不能猜测不完整的解析结果。解析证书只是当前源的可丢弃视图，表格结构不会另存。
- 显示侧保留实际原文最后一行的换行，并在一个保护的空逻辑行使用 Rune line_widget_auto 挂载真正参与布局的原生表格。使用同一 TablePlan 的列宽，而不是空格、估算坐标或覆盖层模拟。原生行、单元格和活动子 TextEdit 共享一套列与行几何、滚动和命中，真实控件有表格/行/表头/单元格语义。布局不能证明时明确呈现原始 Markdown 与 Source 入口。表格行高变化使后续行附件位置失效并重测。复杂对象的原始坐标与显示行是两种不同标识。
- 正文和活动单元格的编辑授权互斥。一次只挂载一个临时原生单元格输入，活动标识包括文档、源模型及版本、外层输入代次、表格绝对源起点、实际表头/正文行和列、子输入模型。首次点击在该单元格末尾定位，之后使用真实原生字形命中；Enter/Tab、Shift+Tab 按已认证物理行列导航，Esc 回到保护对象外的正文。非活动单元格使用只读原生文本控件。源选择位于单元格原始范围，不从重合的正文保护锚点猜位置。已有多个相同值不会混淆身份。
- 活动输入窗口以解析器的精确 trimmed 范围为起点；空单元格使用解析器给出的明确插入点。新输入的边缘空白可留在当前活动窗口，原始范围之外的空白、管道、分隔行、原始 EOL 与 BOM 不能被顺带重排。每次候选必须以同一解析过程重证完整源：目标、所有其他单元格、其他表格/代码和结构根正确平移，形状不变；不认证的竖线、换行或复杂书写被拒绝。一次成功改动使用唯一权威源码编辑器的完整原文拼接和一个 Undo 组，清除显示/子输入临时历史。普通单元格 Copy/Cut/Paste 保留精确文本，剪切必须先验证源码事务后修改系统剪贴板；正文跨越保护对象的选区不能静默忽略表格，必须拒绝并指引 Source。撤销/重做按权威源选区重新定位单元格。
- 正在组合的子输入不触及源码或本地历史。外部替换时绑定活动单元格的精确输入代次；取消后接纳外部内容，只有真正的同源 IME commit 和可用恢复条件才允许把候选保存为不覆盖原文件的恢复草稿。无法认证/恢复的尝试以独立的单元格文本恢复条保留，支持 Copy 或 Discard；不把隐藏表格为空的正文显示缓冲当成尝试文档保存。关闭、切换/恢复模式、文件监视和源写入沿用前阶段数据安全门。
- 单元格内部的成功事务必须另证整个主输入的逻辑坐标域不变，包括全部可见字节/样式、隐藏边界亲和性、真实显示行、列表关系、代码范围与表格锚点/形状；源码所有区域仍有精确平移证明。保留该原生主字段模型/坐标票据，让 Rune 同一次原生点击完成子 IME 再按自己的实际布局命中正文，不手工模拟点击或字节偏移。每个活动单元格和静止格命中另外绑定独立源码模型/代次，源码变动立即退休；后续重复任务控件仍需实际行几何和源码双证。不能把逻辑坐标等价误称像素不变，真实表格会重排/折行；测试须验证实际重排后的鼠标命中、源选区和旧回调拒绝。
- 原生子输入的组合态不得通过外层祖先 read_only 禁用子控件；以父字段不可写 accessor、命令/焦点/剪贴板授权和子控件自身冲突/待恢复状态区分。直接点击正文时 Rune 先完成原生组合，只有经过认证的单元格 commit 能成为源码事务。复制、粘贴、显式结构及单次 IME 提交各自按真实原生命令事务处理；工具逐字符模拟 Key::Text 产生各自的源 Undo 组，须逐次验证精确原文与选区，不将多个键误称一次粘贴。
- 外部替换或待恢复输入保留旧投影的过渡帧不允许使用旧表格范围索引新源码，所有格票据绑定展示证书自身的源模型/代次，当前源码不同即拒绝。旧证书只用于明确只读的原Markdown恢复显示，不是新源的编辑授权；丢弃尝试后超过Live上限的新文档回到Source。
- W3b1 只交付已认证的普通文本单元格编辑，行列结构命令、对齐更改和复杂行内语法/转义需要 W3b2 独立源证明与实际验收；媒体与完整产品验收也在后续阶段。原生窗口的测试入口 tests/verify-live-table.py，基线对照 tests/verify-live-table-baseline.py。真实 Native 输入、方向选区、剪贴板、BOM/EOL、IME、精确源、几何/焦点和多个表格及任务身份是本阶段门槛，而非仅有网格截图。Linux 软件 Vulkan 不代表 Windows、真实 GPU 或完整系统 IME。

表格的父输入按压接管只在原生活动格实际挂载时安装；该格退出后恢复既有的 Rune 原生选区/选中文字拖动路径。仅凭接管回调返回 false 并不能恢复 Rune 的拖动路径。既有的跨位置移动仍按明确的源事务门禁拒绝未经认证的复合移动，不通过模拟拖选来替代，也不向原文件写入猜测结果。

### W3b2a: native table-local structural actions

The actual grid's right-click / native context-menu keyboard action and active-cell Table actions button carry a certified physical address. A context target may differ from the currently edited cell; opening or canceling the menu never activates another input, moves the canonical selection or writes the source. Popup/confirmation tickets combine the active-tab generation, exact source revision, physical table proof, mounted outer/child field and directed selection, viewport and typography. They are discarded on changed context and revalidated immediately before an action. Existing Source command descriptors and capability mapping are shared; Source and Split toolbar visibility and write behavior remain unchanged.

A distinct table-topology transaction calls the existing byte-exact physical table planner. The planner's verified local parser witness and protected splice must agree with a fresh full-document source projection: exact target topology and destination cell, unchanged other tables, code and list identities, roots, source markers, outer hidden/style/raw regions, and native global table capacity. Mixed LF/CRLF may expose a different *existing* table-terminal line ending after deletion; only that certified display splice is permitted. No serializer, inferred cell identity or hidden delimiter edits are authorized. The actual original directed source selection is retained for Undo, even when a right-click action targets a different table. Nonempty rows and all column deletions require confirmation of the exact physical target.

The source transaction is one recorded replacement in the original source TextEdit undo group. On accepted topology changes the old outer input epoch, child model, cell hit and layout tickets retire even when display text is equal; exactly one native child is reconstructed at the planner's destination caret. Existing source-dirty, autosave, conflict and history paths remain authoritative. Reject unresolved IME, pending input, external conflict, no-op and unproved/budget-exceeding actions without a source/clipboard/history write. Tab/Enter navigate existing cells; inserting rows is an explicit action, never a side effect of traversal. Rich inline cells are not in this stage.

### W3b2b — Direct rich inline table cells and first-pointer entry

The real full-document parser and upstream RawTableSource remain the two
physical cell witnesses. Each regular top-level table has disposable relative
inline certificates beside its raw cells. The certificate retains exact
parser event coverage, relative visible text, hidden open/close delimiter
intervals and style runs. Strong/emphasis/strike/direct inline code and
simple inline link labels can be projected when every source and visible byte
is proven. Existing link destination/title spelling remains immutable during
label editing. Unknown transformations, normalized code, escaped pipes,
entities, references, media and unproved syntax retain exact raw-source
fallback. There is no serializer or second persistent table model.

Static cell text and the active native child share the same style spans and
decorations. On first pointer entry, the last presented static text layout
resolves the actual window point to a visible UTF-8 offset, before mounting
the native field. Recheck the physical cell/source and document-selection
tickets; missing or stale geometry never guesses a terminal caret. Empty
cells have one exact position; keyboard entry uses a defined default.
Source-restored positions inside hidden syntax may use a designated read-only
raw selection and explicit Source route instead of silently changing identity.

The existing CellChange owner makes one canonical source transaction using
a selection-anchored minimal splice and full-document reparse proof. It
retains unaffected cell and parser/style witnesses, protects hidden marker
bytes, exact directed selection and all other source regions. Inline format
commands use the same command registry and exact active cell certificate:
only explicit direct bold/italic/strike/code operations with a provable new
or removed marker pair are authorized. The ordinary input path never
implicitly rewrites protected syntax. Failed Cut keeps clipboard and source
unchanged; attempted input recovery, IME, history, conflict and autosave
remain source-owned. Structure commands continue to use the existing physical
table planner and preserve relative inline witnesses when moving cells.
Deletion of entire rich marked runs across hidden boundaries and certified
transformed-token editing remain separate follow-up gates.

Table diagnosis uses the existing rotating typed local app log. Bounded
projection reason metadata, first-pointer geometry outcomes, source/field
revisions and directed selection offsets, table transaction outcomes,
IME/clipboard/structure/history and save guards use only closed codes,
booleans and numeric metadata. Frequent accepted typing is aggregated and
flushed when its active owner retires. No document content, path, URL,
clipboard/IME text or network upload is recorded by these events.

### W3b2c: explicit selected rich-run Delete/Cut

Deletion of a completely selected certified rich run is a distinct source
transaction, not a side effect of a shorter proposed native field string.
The Rune Delete input cause must correspond to an exact noncollapsed prior
directed selection, actual prefix/suffix deletion, and the resulting caret;
Cut uses the same explicit planner. Ordinary replacement, typing, paste,
composition and collapsed deletion never receive this additional authority.

Every removed source byte must be either a directly selected visible byte or
part of the exact certified opener/closer pair of a fully selected, nonempty
mark. A full link label permits removal of the exact hidden destination/title
because the entire link is selected; partial label selection preserves those
bytes. Nested complete pairs may be deleted together, or an inner complete
pair alone may disappear while the enclosing style survives. Multiple complete
runs and selected plain text may be removed by one operation. Any partially
selected surviving marker must retain its exact spelling, translated source
ranges, and parser identity. No other marker, source trivia, pipe, line ending,
cell, row, table, code block or adjacent structural object may change. A
candidate that changes parsing when separated tokens become adjacent is
refused, not normalized or reserialized. Unsupported transformed syntax
(entities, escaped pipe, padded code, references, media and unproved tokens)
still falls back to exact source; typed/paste/IME replacement remains subject
to the previous ordinary protection, and collapsed deletion is not implicitly
promoted to complete rich-run removal.

The ordered empty splices produce one full-document reparse and existing
CellChange transaction; all unchanged certificates and displayed prefix/suffix
are independently verified. The canonical source Undo selection is the
original directed visible selection, not an expanded hidden syntax range.
The resulting native caret must roundtrip through the new exact cell lens,
including empty-cell trivia. Only after the same canonical transaction is
accepted does Cut place the original selected visible plaintext into the
clipboard. Refused Cut leaves its previous contents intact; refused native
input uses existing protected attempted-text recovery. Source/IME revision,
conflict, pending, history, and save rules remain unchanged. Typed selected
Delete diagnostic events use bounded closed metadata, never document content.

Real acceptance: tests/verify-live-rich-delete.py against the unchanged prior
master and new exact release (actual native Delete/Backspace/Cut, directed
selection, source and clipboard bytes, one Undo/Redo, true dark/wrapped
layout and physical object identity). Retain W3b2b rich/first-click and prior
regular/structure regression gates, including the newly authorized full-cell
rich Cut while still requiring refusal of partial unsafe selection. Linux
software Vulkan evidence is not Windows/system IME or physical GPU acceptance.

## W3c1 — 图片原生对象与显式引用编辑

独立的 `ImageObject` 仅接受完整顶层段落中的独立图片和单一物理行。
同时验证原文分隔符、alt/path/title 真实范围及解析器语义。简单标点转义
仅作为**整字段**可证明转换处理；实体、引用式链接、混合段落、嵌套或
多行等尚未证明的语法明确保留源码。原有 256 KiB 上限不变，最多 32
个原生图片对象，其余可见 Markdown source。图片整行隐藏不消费 LF/CRLF，
原生可见域保留真实行锚点；图片标题、alt、路径和隐藏范围不会从显示重建。

- 与原生表格共用 Rune `line_widget_auto` 布局原语，图片为真实原生 Pixels，
  按原图纵横比及可用宽度显示。复用现有本地图像围栏、PNG/SVG 等解码、
  相对路径及 HTTPS 启用策略和既有持有的 Image handle；不新增缓存、
  网络服务、同步或修改 Preview 的图像路径。不支持/缺失/禁用/解码失败
  都有明确 alt 占位。每个实际加载状态、尺寸变化有临时布局签名和代次，
  旧任务框、原生格几何票据不可直接复用；更新以一致的原生布局呈现。
- 图片对象地址是当前文档、source model/revision、input epoch 和精确源偏移，
  绝不按 alt/path 匹配重复对象。父 TextEdit 中的图片锚点和跨图片选区
  不授予普通文本、剪贴板、结构格式化、删除、粘贴、Find/Replace 的隐藏
  原文修改权限。所有既有正文/列表/代码/表格事务必须保留未触及图片的
  源范围、字节和身份；合法显式新增图片可通过原有编辑命令。
- 图片操作入口为 Edit image / Remove / Source；Enter 在图片行或首次
  直接点击可见图片/缺失占位即可打开同一原生草稿弹窗，无需滚动到高图
  底部。复用图片插入弹窗的 alt 和 destination 字段，仅草稿输入；
  不在输入中访问新路径，不自动导入文件。仅改变已认证对应字段的字节，
  未改字段、标题、空白、分隔符及其他对象原样保留。新路径遵循已有相对
  文件围栏或 HTTPS 策略，用户仍可保留已有缺失/禁用路径并修改 alt。
  外部替换或旧代次拒绝提交并明确保留可复制的草稿；输入法组合态不可提交。
  删除仅删除已认证 Markdown 引用 token，保留原空白和换行，绝不删除图像
  资产。通过现有唯一 source TextEdit 一次 exact snapshot Undo/Redo，源
  选区以明确的对象 start 或合法普通位置验证，不开启任意隐藏位置输入权限。
- Live 中空行 Image toolbar 插入复用已有 block-slot 和 reference planner，
  仅添加需要的独立段落分隔，LF/CRLF 不被 Rune 普通插入归一化；单一
  原文事务、插入后自然普通光标。非空/混合语境保留原插入及明确源码回退。
  常规 Source 隐藏也不影响安全 Source 入口。
- 本地 typed `live_image` 日志仅包含枚举、临时 model/revision、源偏移、
  长度、状态、命令结果和耗时；按对象序位及状态变化去重、有界记录，
  不含任何文档内容、alt、title、路径、URL、剪贴板或 IME 文本。
  不新增日志文件、服务或传输；复用既有有界本地日志和开关。

仅 W3c1 独立原生图片，不把尚未认证的 inline/mixed 图片、公式、Mermaid、
跨复杂对象编辑或完整 WYSIWYG 当作已完成。真实验收入口
`tests/verify-live-images.py`，覆盖 PNG/SVG 实际像素、源及 Undo/Redo、同名
对象/多文档、缺失/损坏/禁用、首次原生布局和邻接任务/表格、安全 Source
回退及严格字节保持，另需完整相关工作区回归。

## W3c2a — 独立显示公式原生对象

MathObject 只认证完整独立的 $$…$$ 单行或多行，以及闭合、bare math/latex
围栏；明确记录源 token、物理范围、原始 opener/body/closer 和 EOL，整对象
隐藏但保留末行原分隔，使用唯一真实行锚点。直接 Pulldown DisplayMath 完整
段落或原生围栏源码证书优先。针对多行 TeX 行首 +、-、=、> 等被普通
Markdown Parser 误认为列表／标题／引用的情况，使用与固定 Rune 显示公式
语法一致、故意更窄的物理闭合范围证明；只有上下独立空行或文档边界、非空
无歧义正文和顶层 opener 才可尝试。对原公式内部进行等字节遮罩（aa 段落，
body/closer 空格，CRLF 原位置不变）后，全局 parser 必须仅产生唯一内部
占位根，所有外部原事件和 source span 精确不变。若未遮罩时的 TeX 假列表
延伸到后续真实列表，额外要求其独立外部后缀 parser 与遮罩后全局真实事件及
偏移一致；不能证明时不消费外部内容、明确保留源码。最多 32 次完整证明，
且已有 256 KiB 文档、32 个公式、16 KiB TeX 尺寸边界。未经证明的混合行内、
嵌套、引用、非 bare 围栏等不声明原生支持。

- 复用固定的 Rune public Markdown renderer 和已有本地 RaTeX/wasmi 异步
  sandbox；只传入已认证独立原始公式片段，不自己计算、绘制或伪造公式。
  Native bitmap 成功时由 Rune 呈现；加载中或无效/不支持 TeX 时显示其真实
  源码回退。Rune Math Client 和 collect/version 提供完成代次，而不暴露
  公开的 Ready/Failed 状态或行内像素/基线；不假造状态，不引入渲染器、
  依赖、新网络或改动其他模式。每个独立对象使用同一 TextEdit line_widget_auto
  原生布局，费用有界、按真实可用宽度处理宽公式。完成和修改代次改变时更新
  任务框/表格/原生行坐标票据，并使用原子布局，避免命中旧对象。
- 只以当前文档、本地 model/revision、input epoch 和确切 source start 识别
  对象，重复公式同文本不共享命令身份。原生 Edit formula、Source、Remove
  控件位于公式上方；光标在被保护的公式行可按 Enter 打开原生多行 TeX 草稿。
  草稿原文准确、独立可复制、可取消，输入/IME/草稿 Undo 不直接写 Markdown。
  只有显式 Apply/Insert 的完整重解析、原对象分隔和其他所有对象证明通过后才
  改变唯一 canonical TextEdit，一次原文 Undo/Redo 和方向选区保护；源权限
  只授权精确的公式／图片对象锚点，不开放任意隐藏区间。未改原字节和混合
  EOL 原样保留；统一 CRLF 公式的新建换行沿用 CRLF。空正文、注入分隔、
  单行改为多行、跨度变化或超过限制拒绝而保留草稿。外部替换使旧草稿失权，
  不覆盖新内容；仅移除公式源码 token 不改其他对象。
- 现有 Live 空行 Math toolbar 打开私有 Insert formula 草稿，取消不插入，
  确认后按同一 proven block-slot 创建独立公式，Source/Split 现有模板行为
  不变。普通选择/剪贴板/粘贴/格式化、表格/列表/代码/图片事务无权修改或
  新增受保护公式；合法相邻事务核实精确源字节、根和对象身份。常规 Source
  隐藏不影响明确安全回退。
- typed local live_math 日志包含有限枚举、model/revision、源偏移/长度、对象
  序位、完成代次、命令结果和耗时；按对象和代次/原因有界去重，绝不包括 TeX
  或文档正文、路径/URL、剪贴板、IME 内容。不新增日志服务或外传。

实际原生门禁 tests/verify-live-math.py，独立旧基线 Preview 像素与 Live
未渲染对照，真实编辑、重复对象、IME、输入、撤销、源回退、外部冲突、
同 marker 任务及相邻表格/图片、暗色缩放和首帧重排等。固定 Rune 的
行内 math bitmap/baseline API 不公开；暂保留混合行内源码，而非把只读
渲染段落冒称可编辑行内公式；独立行内证明、Mermaid、W4 继续推进。

**Disjoint tables with display math.** The fixed Rune public table resolver
deliberately refuses an entire document whenever its math-preparation pass
changes bytes. It remains the first authority for ordinary tables; do not
weaken or patch it. Only if a real top-level Table root exists, the Live native
parse may ask its same-byte standalone display proof to also mask a direct
formula whose complete physical certificate agrees with its parsed certificate.
The whole original outside parser event stream, offsets and payloads must match.
The table resolver may then retry against that *proof-only* parser witness if
the complete requested table root is original-byte identical. The public Rune
raw row/cell boundaries, alignment, full table range, real parser events and
each inline token still validate against the canonical original. No masked
formula interval or unproved transformed syntax receives write authority,
ordinary Source/Split resolution is unchanged, and no surrogate is saved,
edited, rendered or used as a second model. Reprojection repeats this proof
for every edit. Tests cover native table structure and rich-cell changes
between duplicate formulas, a table-shaped TeX body, and refusal with a
remaining unproved transformed math region.

## W3c3 — 独立 Mermaid 原生可编辑对象

复用 W3c2a 一次 canonical source 事务的设计：`BodyObject<K>` 包含相同的
source/root/hidden/body 实际范围、原始分隔及对象锚点，`MathObject` 仍使用既有
公式证书，`DiagramObject` 仅认证顶层独立、闭合、无缩进、bare mermaid 围栏。
语言大小写、水平空白、围栏字符/长度、原始正文与 EOL 都以真实源码范围校验，
不由绘制结果反推。保留现有 256 KiB Live 文档限制；每个 Mermaid body 最多
64 KiB，至多 16 个原生 Mermaid 对象，原生 Rune 自有 parser/layout 上限不变。
属性、嵌套、未闭合、含危险字符/过大等不能证明的围栏保留完整源码，不误作
native code 或可交互对象。

- 唯一的 shared body modal/transaction 处理公式和 Mermaid。每个对象仍有
  class-specific 证书和真实锚点；仅 UI 文案、初始模板、对应 parser 证明和
  typed diagnostic 分流。Edit diagram、Source、Remove、对象行 Enter 和空行
  toolbar Insert diagram 操作私有原生 multiline 草稿。输入法组合、取消、无
  改动、外部替换或失权旧票据不写 canonical Markdown / history；草稿撤销不
  进入原文历史。Apply 必须验证原分隔、旧/新 source/selection epoch、全部其他
  根、隐藏范围与所有未触及公式、图片、代码、表格、任务和 Mermaid 原始字节。
  普通格式/剪贴板/Find/Replace/跨对象输入不拥有隐藏源码能力。一条原文事务和
  方向选择 Undo/Redo；显式 Source 准确选择围栏 token，不改变隐藏模式偏好。
- 同固定 Rune public `mermaid::try_drawing`，真实原生 scene/文本路径/板式，
  按 Live 实测内容宽度、主题、字体/缩放、返回的真实尺寸以原生
  `line_widget_auto` 对象呈现；太宽时独立原生横向滚动。固定 Rune native
  diagram 是同步、有界的 scene cache，而非自建 async worker、WebView、新
  renderer 或网络。状态/实际尺寸变化进入布局证书，使过时 task/cell 几何不
  授权新对象。Native renderer 允许跳过无法识别的行，因此图形可绘制仅证明
  支持的场景；不声明完整 Mermaid spec 验证。无可绘制元素或超出 Rune 深度、
  项目、布局复杂度限制等提供明确有限类别与**原始完整围栏**回退，继续可
  原生编辑，不保留上一版本图形冒充新状态。
- typed `live_mermaid` local projection/render/command/history 仅有限枚举、
  临时 model/revision、源偏移/长度、对象序位、尺寸数值、耗时。原生错误可能
  包含用户源文本，因此仅映射静态有限类别；日志不包含 diagram、URL、文件名、
  路径、剪贴板、IME 内容。以对象、原因、状态和实际几何去重；同源无变化不刷
  日志，连续 resize 同状态尺寸变化最多每 250ms 记录一次。不新增 logger 或外传。
- 原生门禁 `tests/verify-live-mermaid.py` 旧版实际 Preview 真实图形 vs Live
  无图形对照，真实绘制中的 native label 节点及像素，并检查独立重复对象、原始
  source、真实输入/IME、失败、Undo/Redo、暗色缩放/宽图、首呈现布局、真实
  表格/图片/公式/代码/任务等共存。该阶段只是独立 Mermaid；未认证行内混合对象、
  转义/实体变换、W3c2b 行内公式，以及 W4 完整产品级整合仍需独立证据。

## P1 #96 — Live 原生换行与真实新段落输入边界

- Rune 多行 text_input 的普通 Return 默认为 submit；Shift Return 虽可插
  入换行，但普通路径会将 CRLF 变成 LF。当 Live 只特殊处理列表、代码和
  对象时，普通段落/空白行的 Return 空操作，与写入能力无关。不能简单切
  换 Toolkit flag：本地 EOL、隐藏 marker 亲和、焦点/IME 及原文事务必须
  同时成立。
- 在一个源/一个事务/一个 Undo owner 下，outer Live Enter 由
  Projection::line_break 纯规划，使用既有字段 splice 证明，不引入新模型。
  普通/Shift 一次物理本地 EOL（连续两次产生 Markdown 段落分隔）；当前行
  EOL 优先，EOF 用上一物理 EOL，单行/空文档默认 LF。选择有方向，UTF8 /
  CRLF 边界及所有未触及 marker 和 native object source/cell/row 身份校验。
  结构换行在明确的全开启/全闭合 token 边界选择外侧亲和；普通输入继承样式
  规则不变。选择恰为相同的物理 EOL 仅折叠选择，不能造出内容历史。
- 复用现有 plan_list_enter 对真实编号、checkbox 和缩进的证明，不重写
  marker grammar；先前空列表项目删除 marker 后的第一空行会成为不可编辑
  的 CommonMark lazy continuation。Live 退出必须有可用独立新段落：先复
  用现有 spare blank，必要时最小补足局部 EOL，验证后续普通字形可使独立
  paragraph 且同级 marker/parent、其他块/对象不变；纯探针不写原文。单级
  明确 quote 继续使用原 quote prefix，并复用同一空块退出证明。未认证复杂
  嵌套或跨保护范围拒绝并保留 Source 路线。Source/Split 的现有列表和键路由
  不变；W2 A06 预期增加的最少 CRLF 是有独立实际失败/修复证据的行为更正，
  不是格式规范化。
- 同一元数据/epoch/pre-image 证书通过后只调用既有 canonical source
  transaction。初始空 marker 对应同一可视 collapsed caret 但 source 亲和
  不同且无实际 Rune selection change 事件时，仅当前同模型/修订/选择票据、
  物理边界有效且同一确切可视 caret 可采用已认证命令亲和；Undo 保留真实
  原前置方向/选择。代码/对象激活优先，原生 IME 持有组合时 Return 留给
  native composition，外部冲突/未应用输入/旧票据/模态防绕行。
- 实际 Copy/Paste 的显式 CRLF payload 复用既有代码块的精确粘贴路径及原文
  记录事务；保留实际收到的新字节，不擅改 LF 剪贴板内容或旧文件 EOL。
  普通无 CRLF 粘贴、Source/Split 与二进制/外部对象规则不改变。失败保留
  原文及既有可复制/丢弃的尝试，而非先归一化再修补。
- typed local live_input:line_break / paste / history，有限 gesture/route/
  outcome/EOL/临时model及修订、源和可视方向选择偏移、字节长度/微秒。
  仅真实合入修订后记录 accepted；相同 EOL 只折叠 selection_only；代码
  优先路线与 IME deferred/guard、拒绝、Undo/Redo 实际结果分开。沿用已有
  bounded queue/rotation；相同拒绝/空操作有界去重；无文档正文/路径/URL/
  clipboard/IME payload/外传。tests/verify-live-newline.py 使用实际 native
  inspector 键鼠/滚动/选区、Copy/Paste、IME、精确文件哈希、源与可视状态、
  真实截图/逐步 UTC+monotonic 记录、实际 Linux version 和 ELF identity，
  实测创建新行、段落、列表/quote 后续输入、Undo/Redo、模式切换/保存重开
  与失败数据保护。独立 #95 各模式逻辑锚点仍按自身验收，不以本修复冒称
  完成整合 WYSIWYG。

- 普通同一已认证列表正文的方向选区 Return 先纯证明可见文本删除，再在临时
  projection 复用 collapsed 列表规划，合成唯一原始 preimage 事务，不写中
  间状态。列表分词处源 suffix 既有 ASCII 分隔空格按 CommonMark 新 marker
  边界做有限精确亲和，不删除或归一化。当前 W2 native list 仅证明单物理正文
  行，未认证 Shift soft continuation/跨列表项选择时明确 Source 回退（旧 Shift
  先换行下一字必拒实证不能当有效编辑）。完整多物理列表正文作为后续核心扩展。
- 结构换行拒绝后，如当前方向选择与 canonical 精确映射且仍无 pending/IME/冲突，
  显示一次临时 Open in Source 操作。绑定当前 document/model/revision/field/epoch
  与方向选择，成功输入或选择/版本变更立即失效，不继承到另一标签；复用既有隐藏
  Source 临时逃生入口，不变更用户模式偏好或原文/选择。实际 Source 方向选区及回返后保留隐藏偏好
  通过原生窗口验证，typed source_escape 仅记录真实保真导航。

- 固定 Rune runtime 的键路由在任何 App hook 之前消费 composing 的
  Return/Escape。因此未到达 Nomder 的首个 IME Return **不生成伪造日志**；
  实际验收逐步记录其已呈现 frame、preedit/focus/caret/selection、原文件
  hash 均不变，随后真实 commit、第二次 Return 和两个各自 Undo，唯一
  accepted 换行日志必须落在第二次动作时间区间。诊断脚本对字段/枚举实施
  白名单，Source 回退使用固定 target_mode=source，不使用可能与链接
  destination 混淆的命名。

## P0 #107 — certified deletion intent and reachable recovery

- Deletion of existing bytes is a distinct input intent, not proposed new text.
  Before the focused Live field or cell can mutate, a disposable plain native
  TextEdit resolves platform key semantics (including word, grapheme, line and
  directed selection). Its exact contiguous deletion must match the current
  authenticated selection, or have the collapsed caret at one end. No source
  or clipboard mutation is performed by this probe. A certified native
  post-event pure deletion uses the same planning path; an unknown mutation
  with new payload retains the existing Pending input safety contract.
- In the source projection, first reuse established structural joins and
  exact splices. Within a certified physical row, an inline mark certificate
  records the exact open/close byte ranges and visible extent. A fully covered
  run may remove its paired markers; partially covered runs do not grant that
  permission. Reparse the candidate, prove the exact visible result, translated
  untouched hidden bytes and marker identities, structural/list/raw/object
  continuity and valid Unicode boundaries. A terminal paragraph may shrink
  across an existing whitespace-only EOL edge if the original untouched edge
  bytes and every other root are proven unchanged. Cells retain their distinct
  authenticated identity and reuse the existing complete-inline deletion plan.
  No normalization, reconstruction or implicit surgery across protected roots.
- Each accepted intent performs only the existing canonical source transaction
  and Undo with the original directional selection; Cut updates the clipboard
  with the selected visible text only after that transaction succeeds. A
  certified pure deletion that cannot be proven is a refusal, not an unapplied
  draft. It retains source/selection and permits immediate subsequent input
  and mode switching. Genuine unapplied paste, typed text, external conflict,
  active composition and object drafts retain the original explicit recovery
  safety gate. Mixed-root select-all and arbitrary cross-object deletion remain
  separately tracked under #110 rather than treating safe refusal as complete
  editing support.
- The existing recovery banner adopts width-responsive layout and keyboard
  focusability for both Copy Attempt and Discard Attempt; mode guards explain
  which real pending/composition/object/conflict state is protecting the
  document. Local typed diagnostics distinguish deletion route, range outcome
  and recovery decisions using only bounded numeric/enum data; never include
  source, document path, links, clipboard or IME contents. Native acceptance
  includes actual first-action word/drag deletion, both selection directions,
  visible clipboard, exact Undo/Redo and saved bytes, long mixed-document
  sequences, same-field input after refusal, and real narrow-window Copy and
  Discard recovery. Source and Split retain their existing native editing path.

### Exact text at a deletion seam

Live Edit first tries ordinary source splices and existing equivalent delimiter
spellings. Sometimes literal Markdown cannot represent the remaining run: deleting
the first two characters from `**这是 测试**` must retain a **bold space**, not
silently drop the space or move it out of bold. In this case the single source
transaction yields `**&#x20;测试**`. Preview and Live both show the original
space and two surviving characters; Source exposes the standard CommonMark
spelling. One Undo restores the original bytes, and Cut copies only selected
visible text.

Only the two surviving scalars at the seam in a touched prose root are eligible.
A numeric reference is admitted only if a parser text event proves its exact
range and decoded Unicode scalar. Both ends are edit stops; the spelling has no
interior caret position. Named entities, controls, partial raw objects and other
unproved spellings do not gain permission from this rule. The candidate still
has to pass visible-text, inline-style, structural-row, object and peer-root
checks. The existing typed `live_input.delete_intent` diagnostic records
outcome, byte counts, source revisions and selection offsets, never the text or
clipboard. For the real application regression run:

```sh
python3 -B tests/verify-live-selection-seams.py TOOLING_BINARY NEW_EVIDENCE_DIR --version EXPECTED_BUILD_VERSION
```
