# Nomder TODO

## Kiri 编辑器架构复用（2026-12-27 登记，待认领与排期）

参考 [Kiri 架构](https://github.com/ErikHellman/kiri/blob/main/ARCHITECTURE.md)、[测试](https://github.com/ErikHellman/kiri/blob/main/docs/TESTING.md) 与 KiriKit 核心源码。仅借鉴算法、设计及验收；保留 Rust + Rune 原生 GPU、Markdown 源唯一性、既有实现和协作边界，不引入 WKWebView。以下优先级为建议，实际以 GitHub Issue 标题和负责人为准；新增 Issue 均 Triage / agent:unassigned，功能验收优先，不自动实施。

- [ ] **建议 P0：跨模式统一逻辑滚动锚点** [#131](https://github.com/patui/Nomder/issues/131)（已有，保留 Codex 归属）：参考 [ScrollPlace](https://github.com/ErikHellman/kiri/blob/main/KiriKit/Sources/KiriKit/ScrollPlace.swift) 和 [LineScroll](https://github.com/ErikHellman/kiri/blob/main/KiriKit/Sources/KiriKit/LineScroll.swift)，复用现有源字节位置/块内偏移、文档版本和导航顺序；保证 12 种有向模式切换、Split 双向同步无回弹、缩放、调整尺寸、末尾及外部刷新。不是重开已关闭 #95/#101。
- [ ] **建议 P0：真实窗口自动化回归验收矩阵** [#221](https://github.com/patui/Nomder/issues/221)：在现有单测与原生回放基础上补齐实际连续帧、快速滚轮、长文、四模式、编辑/IME/撤销、焦点、保存恢复、失败场景；以准确提交和二进制、隔离夹具、可复现证据验收。复用 [#178](https://github.com/patui/Nomder/issues/178)/[#204](https://github.com/patui/Nomder/issues/204) 的诊断能力，不另建采集引擎，不启用 CI。
- [ ] **建议 P1：稀疏磁盘行索引与 GB 级按需阅读评估** [#222](https://github.com/patui/Nomder/issues/222)：对现有磁盘分页/连续阅读先建立基线，评估稀疏检查点、分块读盘、异步取消和内存预算；验证 UTF-8、Markdown 边界、查找及外部截断/替换。协调 [#179](https://github.com/patui/Nomder/issues/179) 资源调度，不解除 16 MiB 编辑保护或承诺 GB 级 WYSIWYG，不重复实现已具备能力。
- [ ] **建议 P1：增量解析、可视区优先高亮** [#223](https://github.com/patui/Nomder/issues/223)：在 #131 统一源事务基础上评估 Rune 现有能力，版本化异步结果、只更新受影响语义区域、优先可见区，保持输入焦点及布局连续，拒绝陈旧结果。验证长文、语法跨块影响、IME、源码/撤销一致、闪屏及真实帧；不建立其他编辑数据模型。
- [ ] **建议 P1：多根文件树可视行虚拟化及增量刷新** [#224](https://github.com/patui/Nomder/issues/224)：先核对现有实现；稳定行 ID、展开树扁平投影、受影响目录刷新、异步恢复以用户最新操作为准；保留多根、重启恢复、右键与文件安全。与 [#201](https://github.com/patui/Nomder/issues/201) 路径索引/模糊检索分工，避免重复索引。
- [ ] **建议 P2：多光标编辑与统一命令面板** [#225](https://github.com/patui/Nomder/issues/225) / [#198](https://github.com/patui/Nomder/issues/198)（已有）：先统一不重叠源范围事务、批量输入/删除/粘贴、一次 Undo/Redo、光标映射和安全拒绝；Source/Split 先行，Live Edit 待证明可编辑映射。命令面板和快捷键沿用 #198，不新增独立注册表。

不引入 Kiri 的 SSH、十六进制、PDF 批注、CSV 筛选等偏离 Markdown 主线的功能。主题/动效、启动仅参考其规范和延迟加载经验，已有 [#190](https://github.com/patui/Nomder/issues/190)、[#191](https://github.com/patui/Nomder/issues/191)、[#176](https://github.com/patui/Nomder/issues/176)、[#212](https://github.com/patui/Nomder/issues/212) 等任务保持原归属。

### 统一原生主题体系（建议 P1，待认领与分期验收）

- [ ] **Kiri-inspired 主题子系统** [#227](https://github.com/patui/Nomder/issues/227)。不以增加几组 HEX 为目标；用单一语义 Token、原生 Rune 适配和可生成/验证的主题模型贯通 Workspace、Source / Live Edit / Split / Preview、Outline、History 及 Settings。默认保留现有 Codex 式中性配色，避免主题强制变化；Nomder/GitHub 预览排版、字体和缩放保持独立。
  - [ ] **T0 架构审计与设计**：核对 Kit、MarkdownStyle、编辑器/DiffView、自定义 Palette/Ink 及存储接口，明确 Token、状态/预览/持久化与复用边界，评审后再实施。
  - [ ] **T1 默认主题迁移**：单一语义颜色模型与适配层，保持现有视觉及高对比回退；先基础壳层，再四种编辑模式、History 等真实窗口验收，不同时重构界面。
  - [ ] **T2 生成式主题**：参考 [Kiri OKLCH 生成器](https://github.com/ErikHellman/kiri/blob/main/scripts/themes/make-themes.py)，静态确定性生成 sRGB、色域/对比度校正、完整色值测试。默认 Neutral/Graphite 类＋可选暖色、抹茶、青蓝，淡紫/樱粉经视觉审核再加；Light/Dark/High Contrast 变体。正文/代码常规 ≥4.5:1，高对比主要正文/代码 ≥7:1，焦点/光标 ≥3:1；验证选区、链接、diff、警告和实际合成像素。
  - [ ] **T3 Settings 与瞬时主题预览**：选择、悬停/键盘预览、恢复默认、系统外观/对比度；预览不落盘，确认才保存，取消/退出/陈旧回调恢复已保存主题。版本化配置保持旧版设置兼容；磁盘失败真实提示。
  - [ ] **T4 Style Gallery 与真实窗口验收**：复用实际控件展示全部 Token 与状态；按现有回归框架 #221 验证真实帧、浅深/高对比、宽窄/DPI、四种编辑模式、未保存内容、光标/选区/滚动及 Undo/Redo 不变，Windows ARM64 实机单独验证。静态验收后再接 #190 的原生动效，减少动效时立即切换。
- 协作：#227 负责主题权威数据与色彩模型；[#200](https://github.com/patui/Nomder/issues/200) 负责共享控件/浮层并消费主题 Token，#191 负责 Settings 框架，#190 负责动效原语，#131 保持统一视图契约。不得并行建立两套 theme 或修改其他 BOT 的范围。不照搬 Liquid Glass、AppKit、WebView，不开启额外依赖或 CI。

## 大文件阅读

- [x] **先突破 64 MiB 只读上限，不放开 16 MiB 编辑上限。**
  - 只读路径按磁盘范围读取，以后台索引支持跳转和全文查找；首屏不等全文索引完成，不将整份文件常驻内存。
  - Linux 程序已验证 128 MiB、256 MiB 首屏、末页与全文查找定位，原文件未写回。单文件 1 GiB 为保护上限，1 GiB 仅验证磁盘读取核心。
  - 验证 UTF-8 与段落边界，避免分页将 Markdown 结构拆坏；只读模式不得写回原文件。
  - 保留现有小文件编辑、自动保存和恢复行为。大文件编辑不是本项范围。

## 远程图片

- [x] **公开 HTTPS 图片的磁盘缓存与后台校验。**
  - 保留现有内存 LRU；先只持久化合规的远程图片，不新增本地图片/SVG 跨重启栅格缓存。
  - 新鲜命中不联网；允许使用过期内容时在后台做条件校验。304 保留原图，200 校验解码后原子替换；遵守 `Cache-Control` 和 `Vary`，不持久化可识别的签名链接。
  - 有容量上限、关闭磁盘缓存、清理缓存和独立的「仅用缓存，不联网」模式；保留现有公开 HTTPS、重定向校验、大小限制和无 Cookie/Referer 等约束。
  - Linux 程序验证了新鲜图片重启命中无需再次请求，以及仅缓存模式；自动化用例覆盖条件校验、损坏条目及容量清理。

## 阅读交互

- [x] **代码块悬浮复制（参考 IDEA）。**
  - 鼠标进入代码块时，在左上角显示复制图标；悬停提示「Copy to clipboard」，点击成功后短暂显示 ✓。
  - 复制代码正文，保留缩进、空行和换行，不含围栏或语言名；不挤动排版，不妨碍拖选，并支持键盘触发。
  - 验收浅色／深色、普通与分栏预览、长文虚拟滚动中的多代码块，检查剪贴板和复制反馈不会串到别的块。

## Rune Kit 阅读扩展（按推进顺序）

1. [x] **GitHub 风格预览样式。** 预览样式可选 Nomder / GitHub，独立于窗口的浅色／深色，重启记住偏好。沿用 Nomder 左对齐的预览布局和可用宽度，用原生 `MarkdownStyle` 调整排版、配色、标题分隔线、引用、代码块和表格，不引入 WebView 或 CSS 注入。验收普通、分栏、虚拟滚动与大文件分页变体。
2. [x] **代码块操作。** 已支持语言标签、单块 `Wrap` / `Scroll`、折叠及原文复制；diff 围栏可单独复制补丁。默认保持横向滚动，状态不串块、不串文档。Linux [实际验收](docs/CODE_BLOCK_WRAP_QA.md) 已通过。
3. [x] **图片、Mermaid 与链接。** 图片点击后放大查看，遵守原有缓存和离线设置；Mermaid 支持放大、复制源码。链接悬停显示完整目标地址，不在悬停时发网络请求。
4. [x] **复制格式与任务列表回写。** 单独提供复制 Markdown 源码／富文本。任务列表只在可编辑文档中回写，接入撤销、自动保存、外部修改冲突保护；只读文档不改变文件。
5. [ ] **脚注、GFM 提示框与标题 ID。** `rune-markdown` 已有对应开关，但当前 Kit Markdown 解析只启用删除线、表格和任务列表。Nomder 不能单独打开这些语法；等 Kit 增加方言后再接，并同时改大纲解析。

## 分页 PDF 导出与系统打印（暂停）

仅保留已完成的选型与验收计划；导出和打印暂不进入实施，等明确恢复后再推进。

- [x] **阶段 0：验证独立的本地排版与 PDF 生成层。** 保留 Rune 原生屏幕预览；先对照原生 Rust 分页排版方案和现有 Markdown→PDF 方案，用固定中文/英文 Markdown 夹具验证文字可提取、字体、分页质量、依赖与 Windows ARM64 构建，再定实现。不把滚动截图或临时浏览器预览作为正式导出。
- [ ] **阶段 1：导出 PDF。** 导出当前文档快照（包括未保存编辑，不改写原 Markdown），首版 A4、白底、合理页边距。文本可搜索与复制；验收中英混排、长代码换行、跨页表格、图片/图表、缺失素材提示和取消；优先复用已允许的本地/缓存图片，不在导出时隐式联网。工作线程生成，成功后再原子写入目标，失败不留半成品。
- [ ] **阶段 2：打印。** 用同一份已分页 PDF 接 [Rune 的打印 API](https://github.com/anomalyco/rune/blob/60cc4d6173295bc40ed772d48fe60587ee4b1669/crates/rune-shell/src/print.rs)。先在 Windows ARM64 验证系统接管、取消、缺少可打印 PDF 关联时的提示或交接，再验 macOS / Linux。
- 范围：首版不承诺超大文档导出或与屏幕逐像素一致；用实际 CJK 文字提取和边界页截图验收，而不只看文件生成成功。

## 应用日志与可导出的诊断报告（高优先级）

- 优先复用 Rune 上游：通过 `rune::on_diagnostic` 接入 GPU／渲染／图像运行时事件，应用消息优先使用 `rune-log`，日志路径复用 Rune 的应用目录接口。Nomder 只补后台写盘、轮转、脱敏与导出，不另建一套日志 API。

- [ ] **接入结构化日志。** 统一记录时间、等级、模块、事件、应用版本和平台；桌面 GUI 无控制台时也能写当前用户的本地日志。默认只记录必要的 INFO/WARN/ERROR，诊断开关才开启详细日志；异步写盘、限额轮转，日志失败不得拖卡渲染或导致应用退出。
- [ ] **先补图片全链路。** 同一请求用匿名关联 ID 串起内存／磁盘命中、过期、跳过写盘的原因、重定向、条件请求、200/304、读盘／解码／展示耗时及失败分类；区分关标签和退出后重开。随后覆盖文件打开与读写、自动保存／冲突、会话恢复、文件监视、GPU 初始化和启动失败。
- [ ] **加入诊断入口。** 可打开日志位置、清理日志，以及导出本地脱敏诊断包。默认不上传；不记录 Markdown 正文、完整 URL/查询参数、重定向签名、凭证或真实文件路径。验证坏目录／满盘可降级、轮转上限、Windows ARM64 无控制台仍有日志，以及图片复现能从日志明确归因。

## Windows 启动交接

- [x] **修复启动后立刻滚动时的卡顿，并缩短交接前拖边框仍可能露黑的空窗。** 记录见 [Windows 启动后滚动卡顿](docs/WINDOWS_STARTUP_SCROLL.md)。本机 x64 复测：首帧中位 1225 ms；启动后立刻滚动，三次最长帧间隔 59 ms，没有再出现 0.7 到 0.9 秒停顿；约 1.2 秒、2.5 秒、4.5 秒拖四边，没有大块露黑。补丁在 `patches/rune-startup-handover.patch`。ARM64 仍待实机复测。

## 标签阅读位置（高优先级 BUG）

- [x] **修复切标签后阅读位置回到顶部。** 先在现版本稳定复现。每个已打开文档独立保留预览位置；切回来恢复自己的位置，不能用另一标签的偏移，也不能只恢复编辑光标。
- 验收：A/B/C 分别滚到不同段落，来回切换后各自恢复；覆盖普通、虚拟长文、分栏（预览与编辑不回弹）和大文件只读（页码及页内位置）。保留会话重启的既有恢复行为；文档变短或段落被改时合理夹紧或找邻近锚点。

- [x] **退出重启后恢复各标签的预览位置。** 复用现有会话存档，按文档保存预览锚点或滚动位置；大文件同时保存有效页码与页内位置。与编辑光标、标签顺序和固定状态分开，兼容已有会话文件。
- 验收：在两个以上不同文档上分别滚动，退出并重启后各自恢复；覆盖普通／分栏／虚拟长文／磁盘分页及外部改短、缺失文件等情况。只存定位元数据，不新增文档正文副本。

## 远程图片重启出图速度（高优先级）

- [ ] **修复重启后远程图片出图等待。** 用同一份 10 图场景做真正退出、重新启动的前后对照，不把切换标签、304 数量或无重复下载当作验收。多轮记录从打开到首张和最后一张图片实际显示的时间，拆分等待网络校验、读盘与解码，并记录整图传输字节。Windows ARM64 实机体验与受控测试分别标注。
- [ ] **先显示允许使用的本地缓存。** 验收普通 SWR 图片在故意延迟的服务器响应前就已显示；304 不闪动，200 校验、解码后再更新。所有可缓存远程图走同一套新鲜度和过期规则，不按跳转来源另开特例。优化重复磁盘写入及可并行的等待，不跳过缓存／访问策略，不保存签名 URL。
- 关闭条件：发布前提供固定条件的前后对照，确认首张或整组实际出图更快且另一指标不退步；若只改善流量或网络等待限制无法消除，单独说明，不标记为速度修复完成。


### 原生 Live Edit 稳定性（当前优先）

完成以下存量缺陷的真实交互验收后再扩展 WYSIWYG 新功能（总任务 [#6](https://github.com/patui/Nomder/issues/6)）。Issue 为复现、归属、验收与修复的权威记录；新增测试问题按用户通知进行查重、分级与集中补入；Grok 后续定时同步已暂停，待用户通知恢复，不重复开 Issue、不覆盖其他 BOT 工作。

- [x] **P0 删除操作引发编辑和模式切换卡死** [#107](https://github.com/patui/Nomder/issues/107)：[PR #125](https://github.com/patui/Nomder/pull/125) 已合并，统一删除意图与源事务、可达的待恢复输入保护；796 项锁定串行测试、427 组既有和 45 组最终专项真实交互通过（Linux 软件 Vulkan，Windows 实机待验）。其他非删除输入问题独立跟踪。
- [x] **P1 框选删除** [#110](https://github.com/patui/Nomder/issues/110)：普通/富文本、跨块及鼠标与键盘选区，删除、剪切、撤销和重做。与 #107 共用编辑事务；#125 覆盖完整富文本选区，本批次覆盖混合结构整文选择；仍拒绝未认证的部分跨复杂对象范围。
- [ ] **P1 编辑刷新闪屏与尺寸变化导致源码回退** [#109](https://github.com/patui/Nomder/issues/109)、[#111](https://github.com/patui/Nomder/issues/111)：解耦语义投影、视觉布局和有效命中几何；局部布局失败不得使其他已认证块退回源码；验证真实连续画面及窗口缩放恢复。
- [ ] **P1 四种模式位置恢复** [#95](https://github.com/patui/Nomder/issues/95)：统一源字节锚点，覆盖 12 个有向切换、分栏两侧、滚动、尺寸变化及保存/重开。
- [ ] **P1 Outline 保持模式** [#108](https://github.com/patui/Nomder/issues/108)：打开/关闭/导航不强制切为 Split，保留源位置与编辑状态；按 Issue 协调共享范围。
- [x] **Grok 测试：删除事务扩展（已合并 #125）** [#116](https://github.com/patui/Nomder/issues/116)、[#121](https://github.com/patui/Nomder/issues/121)：分别覆盖折叠光标删除富文本最后一个字符、完整 bold 选区删除；与 #107 同一事务批次，14 组真实补测独立通过，两个 Issue 已关闭。
- [ ] **Grok 测试：对话框输入安全（Triage，建议数据安全优先）** [#118](https://github.com/patui/Nomder/issues/118)：图片/链接对话框初始焦点应在输入字段，Space 不关闭、后续输入不得泄漏至文档；核对已有数据安全保护与全部同类入口。
- [ ] **Grok 测试：语法输入与插入事务（Triage，Grok 建议 P1/P2）** [#113](https://github.com/patui/Nomder/issues/113)、[#114](https://github.com/patui/Nomder/issues/114)、[#115](https://github.com/patui/Nomder/issues/115)、[#119](https://github.com/patui/Nomder/issues/119)：空标题、空行列表/引用标记、完成/粘贴行内语法、表格字面竖线等正常输入不得锁定编辑；验证粘贴、IME、原文字节与撤销。不是 #107 删除意图的已交付范围。
- [x] **Grok 测试：块边界命令（Triage，Grok 建议 P2）** [#117](https://github.com/patui/Nomder/issues/117)、[#120](https://github.com/patui/Nomder/issues/120)：相邻多余空行删除及标题/引用/列表内容起点 Backspace 解包、退级或合并；保留各结构语义，明确行为契约后单独验收。
- [ ] **空列表项插入链接** [#124](https://github.com/patui/Nomder/issues/124)：合法空无序列表项链接命令拒绝；独立复现普通、有序、任务及嵌套项，并检查 Source/Split/Live 的源命令与对话框入口，按同一根因协调 #118 或语法输入事务。
- [ ] **整体稳定性验收**：在前述问题及用户后续确认的缺陷逐项通过后，检查长文档、混合 Markdown、真实鼠标/键盘、IME、自动保存、历史/恢复、连续呈现及完整四模式往返；没有证据的平台及功能保持未验收。功能稳定后再处理性能。

### 专业 Markdown 编辑器与本地文档历史

- [x] 本地文档历史首阶段：持久快照、重命名身份、原生时间线和差异、整篇/局部恢复、撤销重做；通过 Linux 真实回放。
- [x] 原生本地 Files 文件树、统一活动栏、共享 Outline 侧栏，按需读取本地文件并复用现有标签；浅色、深色、窄窗与大文档返场验证通过。
- [x] 专业编辑工具栏 Format、Link/Image/Rule，Source/Split 斜杠菜单第一阶段；Linux 真帧和撤销/原文保护已验收。
- [x] 表格结构编辑默认启用（可通过 `--no-default-features` 构建关闭）：行列插入、删除、移动和对齐，源字节保护与单次撤销、冲突、重启恢复、历史、大小边界验证通过。
- [ ] 完成专业工作区效果图、局部即时编辑及预览侧表格进一步扩展；功能完成后集中优化性能。
- [ ] [Typora 类原生 WYSIWYG / Live Edit 模式](docs/WYSIWYG_ROADMAP.md)：Markdown 源唯一、原生块级编辑与虚拟化，复用 Rune 双向显示映射和现有统一命令/Undo/自动保存/历史；W0 光标映射原型 → W1 段落/标题/行内格式 → W2 列表/块结构 → W3 代码/表格/图片/公式 → W4 完整原生画面与数据安全验收。首版独立可选，保留 Preview/Source/Split，不建立第二套文档模型。
- [ ] 先按[统一编辑器命令架构](docs/EDITOR_COMMAND_ARCHITECTURE.md)迁移主工具栏、More、Slash、快捷键及未来悬浮和预览入口，共用上下文、源规划和撤销事务；有选区直接格式化，无选区在光标处提供安全可输入模板或作用当前行。先设计分层，再逐阶段实现，不建立第二套保存或渲染引擎。
  - [x] M1：23 个已有命令的统一静态描述和 typed dispatch，主工具栏、More、快捷键、Slash 复用原有安全源规划及撤销；默认 419 项、关闭表格结构功能 413 项 Linux 测试通过，均 3 项既有跳过。无选区新行为仍属 M2。
  - [x] M2：无选区的安全行内占位、原生词内格式化和实际键盘/输入/撤销；使用有界原始上下文和完整候选解析证明，只在已证明的位置操作。既有选区与撤销/恢复保护不变。
- [x] Markdown 列表自动续行：普通/有序/任务列表回车使用正确标记和缩进，任务默认未完成，空项回车退出；安全行中分割以及 CRLF，复用 Rune 原生 Enter/缩进兜底；不把代码、Setext 标题或歧义语法当作列表。真实九类行场景及一次撤销、原文保护通过，默认 424 / 备用 418 项 Linux 测试通过，均 3 项既有跳过。
- [ ] 参考有道云笔记编辑工具栏，逐步补齐专业命令及统一 SVG 图标；阅读模式隐藏。
  - [x] 一期：已有安全命令的紧凑原生矢量分组和 H 下拉，链接/图片/横线直达，More 兼容窄窗与键盘；Source 的 Outline 入口置于工具栏，避免遮挡行号；浅深色实际验证及 Linux 回归。
  - [x] 二期：代码块、数学公式、Mermaid、表格模板和已完成任务快捷插入；选中占位内容、一次撤销、原文保护、宽窗直接操作和窄窗 More 实测通过。
  - [ ] 非标准下划线/高亮：现有上游 Markdown 方言不支持，保留研究项；不提供无效按钮，不插入不可渲染的原始 HTML。
- [x] 统一 Logo SVG 源：保留原设计，从同一 SVG 直接生成 256px PNG 及六尺寸 ICO；重复生成字节相同、结构和透明边缘检查、Linux 实际界面与回归通过。工具栏、文件树及主要窗口控件使用原生矢量图标，无启动时光栅化。
- [x] 多根本地文件夹工作区：可同时添加、独立展开/移除多个项目；按需逐层加载、目录通知和轮询、保存项目顺序及展开状态以便重启恢复；禁止递归全盘预扫描。显式导入保留原文件和字节，拒绝覆盖及无效 UTF-8；文件/文件夹/项目根原生右键，复用文件重命名事务，移除根仅解除关联，回收站另行确认。Linux 403 项通过，原生与轮询两组真实回放均通过。

### 大文件连续阅读

- [x] 实验性连续阅读：全篇大纲、可见全文查找、实际字节锚会话恢复及设置/历史页面返回，Linux 48/100 MiB 真实回放通过。保持默认关闭及 16 MiB 编辑保护。
- [ ] 跨语义块选区、复制与更多真实大文件语料；在扩大兼容范围和性能验收前不默认开启。

- [x] 修复已复现的窗口化长文在 Find 定位后切换 Split / Preview 的阅读锚点漂移；保留原文、选区与每块折叠/换行状态。

### Files 与本地历史交互

- [x] 单根 Files 一期：纯阅读默认隐藏左侧工作区；左上角采用 Codex 折叠图标替代应用名称，移除竖排工具栏，Files 与右侧标签栏顶部齐平，保留顶部 Outline/Find/History/Settings 入口。保留原文、标签、阅读位置和目录树状态，编辑模式默认显示；Files 采用有道式紧凑矢量文件树和主题适配边框；系统目录通知加轮询兜底；支持安全新建 Markdown 和目录。Linux 实际 native/fallback、深浅主题、窄窗及 18 MiB 读者返场通过；多根与导入见 P1 待办。
- [x] 本地历史显示系统本地时间；隐藏与当前正文完全相同的最近无名自动快照，保留历史记录，默认比较真实有差异的历史版本。Linux 392 项通过、3 项既有跳过，真实界面重放验证日期跨日、命名快照和恢复。
- [ ] [本地历史快照节奏与自动保存解耦](docs/HISTORY_CAPTURE_POLICY.md)：850ms 自动保存和恢复保障不变；持续编辑每 2 分钟，停止编辑 30 秒补记最后一个有效版本；命名/外部/恢复前等即时保护，正常关闭/重命名不丢最后待记版本。先用虚拟时钟模拟一小时编辑、再实际程序验证，不改变现有历史数据。
- [x] P1 文档内 Outline：按 2026-12-23 用户提供的交互视频，默认折叠为文档左上缘小图标（位于工具栏下方）；点击展开独立、紧凑的层级目录面板，正文调整宽度，支持当前章节高亮和标题跳转；顶部收起按钮恢复阅读宽度。Files 工作区始终独立，移除右上角 Outline / Local History 入口；本地历史保留标签页右键入口。保持阅读锚、编辑状态及主题，实际界面验收展开/收起、Files 开关、Preview/Source/Split、深色/窄窗；405 项通过、3 项既有跳过，原生实际快捷键、历史恢复、格式工具栏与 18 MiB 长文返回均通过。
- [x] P0 Files 回收站：用户报告单击即打开导致干净已打开文件的回收站入口不可用。旧版实际复现；安全已打开项经确认可请求系统回收站，只有成功回执才关闭相应标签；未保存、外部冲突、嵌套根仍保护，失败保留原文件和标签。实际窗口验证右键不误打开、确认/取消与未保存保护；原生结果回调使用隔离夹具验证成功/失败，不声称已运行宿主回收站操作。
- [x] Outline 鼠标折叠不再错误显示整屏键盘焦点环；保留键盘快捷键和 Esc 焦点可见性。Linux 实际明暗主题、像素及阅读锚验证通过。
- [x] History 差异区占满可用宽度：修复纵向容器零宽及窄窗比较区溢出；1720/1024/900/800/760/580 像素真实回放通过。
- [x] P1 工作区配色：统一顶部与 Files/Outline 中性灰，保留纯白阅读背景，弱化边框与选中蓝色；深色采用对应中性层次；实际浅深色前后四帧和色值验收通过，Linux 403 项通过、3 项既有跳过，窄窗及长文返场保持。
- [x] P1 Codex 风格工作区：以用户 12-23 后续截图为准，废止文件树外框及底部横线；中性灰选中态；标签栏与正文共同采用左上圆角、单条顶部/左侧细边沿，移除独立竖分隔线。仅对浅层标签栏作圆角裁剪，正文仍使用原生视口。1260px 浅色、1000px 深色实际像素验收，折叠后阅读宽度恢复；Linux 418 项通过、3 项既有跳过。
- [x] P0 根目录持久化：根目录添加/移除在界面确认前落盘，恢复显隐状态，旧 v1 路径数据可读取；错误独立可见、诊断只记录事件和数量，不覆盖损坏或其他实例更新的状态。旧版 3/3 中断丢失，修复版正常退出及 3/3 中断恢复、v1 迁移、立即解绑、写失败保护与双根原生/轮询均实测通过；Linux 405 项通过、3 项既有跳过。

### P3 架构研究（仅记录，暂不实施）

- [ ] Rust 可选功能模块动态库与延迟加载：先基于同一普通发行版测量冷启动首帧、首文档可读时间、RSS/PSS、各模块首次调用延迟；区分静态链接、启动即加载 DLL 与真正按需加载，并评估 `cdylib` + C ABI 的适配、打包、升级与跨平台成本。仅记录，未经后续明确同意不修改链接方式、不实施拆库或专项性能实验。

## OpenCode / Rune 框架复用路线图（待分诊与排期）

参考基线（2026-12-26 核对）：OpenCode `dev` 提交 `d31628b0d7cfbd9cb68dad2ad7cdec9c70736371`（`packages/desktop`，锁定 Rune `591bc516d500b169855c176a50eab40f38c11dec`）；Nomder `master` 锁定 Rune `60cc4d6173295bc40ed772d48fe60587ee4b1669` 及 `patches/*.lock`。以下新登记项均为 `Triage` / `agent:unassigned`，功能缺陷与既有排期优先；涉及较新 Rune API 的项目须先核对版本兼容。

### 已有复用规划（保持原归属）

- [x] **自动化架构护栏** [#177](https://github.com/patui/Nomder/issues/177)：依赖层/环检测、Rune 锁校验、文件行数与核心结构体字段棘轮。
- [ ] **统一原生编辑框架** [#131](https://github.com/patui/Nomder/issues/131)：Phase A 已合并，Phase B 推进中（已借鉴 `scheduler/resolve.rs` 与 `overlay/dispatcher.rs` 理念）。
- [ ] **分阶段原生启动** [#176](https://github.com/patui/Nomder/issues/176)：CPU-first、首帧后延迟非关键工作与后台 GPU 交接。
- [ ] **隐私安全原生诊断采集与受控回放** [#178](https://github.com/patui/Nomder/issues/178)：`.runecap` 采集与合成夹具回放。
- [ ] **标签驻留与大文档资源调度** [#179](https://github.com/patui/Nomder/issues/179)：active/parked 模型与 `opencode-code-view` 评估。
- [ ] **快速本地开发编译配置** [#180](https://github.com/patui/Nomder/issues/180)：本地 `dev-fast` 配置，不削弱 Release 验收。
- [ ] **统一原生界面动效** [#190](https://github.com/patui/Nomder/issues/190)：复用 Rune 弹簧/过渡与 `reduced-motion`。
- [ ] **原生 Settings 架构与组件复用** [#191](https://github.com/patui/Nomder/issues/191)：两栏设置壳层、存储/校验与兼容迁移。

### 新增待分诊复用项（`agent:unassigned`）

- [ ] **统一 Keymap 表、应用级 `CommandRegistry` 与多阶段快捷键分发** [#198](https://github.com/patui/Nomder/issues/198)：单一跨平台 `Bind` 表（匹配、标签、键帽、未来快捷键覆写）、统一 `order` 排序表与启动校验。
- [ ] **`StateSlots`、粗时钟 `AppEnv` 与 `&dyn *Host` 边界** [#199](https://github.com/patui/Nomder/issues/199)：隔离模块状态并降低单态化重编译；需先核对锁定 Rune 对 `Tracked` / `TrackedToken` 的支持。
- [ ] **同窗 Portal 宿主层、`DialogSize` 预设与通用 UI 组件** [#200](https://github.com/patui/Nomder/issues/200)：规范化 `DialogSize` 与护栏、`toast` / `tooltip` / `focus` 环与主题令牌；`El::portal` / `OverlayTarget` / `EscapeBand` 需先核对 Rune 版本。
- [ ] **无头模糊检索与紧凑路径索引** [#201](https://github.com/patui/Nomder/issues/201)：参考 `opencode-search`（零 UI 依赖，`Arc`/`Weak<PackedPaths>`），统一 Quick Open、Open Tabs、Outline 过滤与 Recent Files。
- [ ] **YAML Frontmatter 属性预览（不改写源字节）** [#202](https://github.com/patui/Nomder/issues/202)：参考 `features/files/src/frontmatter.rs`，避免闭合 `---` 误渲染为 Setext 标题；另记录后续可独立评估的 `code_paths`、`link_tip`、`cache_budget`、`tree_machine`、`delimited`、`video`。
- [ ] **静默轮询门控与跨平台堆回收预算** [#203](https://github.com/patui/Nomder/issues/203)：`tick-cadence` 结构化戳记门控、Windows/Linux/macOS 堆回收策略、`30 fps` 装饰动效封顶与热结构体 `size_of` 编译期锁（互补 #176 / #179）；需核对 `.trim_c_heap_at_rest` 与 `AnimRate`。
- [ ] **评估 `rune-drive` 跨平台自动化驱动与脱敏 `.zip` 诊断包导出** [#204](https://github.com/patui/Nomder/issues/204)：互补 #178，统一 Linux/Windows 回放传输并补齐 `export-logs` 式脱敏打包（默认无监听端口、不自动上传）。
- [ ] **扩展架构护栏、Rust 编译/栈帧规范与 Windows stderr 安全** [#205](https://github.com/patui/Nomder/issues/205)：补充 #177 的 `folder-shape`、`tables-check`、`clippy.toml` `disallowed-methods`、`diag_eprintln!` 与 `momo` / `Box<*Error>` / `#[cold]` 规范（关联 #180 / #194）；保留全部 Rust 单元测试。
- [ ] **窄窗口自适应布局状态机** [#206](https://github.com/patui/Nomder/issues/206)：参考 `features/narrow`，统一 `< 768 px` 视图切换、抽屉/Sheet 与焦点恢复（关联已暂停的 #185）。
- [ ] **共享异步初始化的 TLS 信任库** [#207](https://github.com/patui/Nomder/issues/207)：参考 `net-trust`，保持现有公开 HTTPS 图片隐私/SSRF 防护，评估 `reqwest` 复用或 `ureq` + `rustls` 方案。
- [ ] **纯 Rust 安全解包、增量更新与 Windows 签名/安装基础件** [#208](https://github.com/patui/Nomder/issues/208)：参考 `tar-zst`、`update-delta`、`authenticode`、`win-install`、`features/updater`（严格 opt-in 检查，不引入静默后台联网）。

### 低优先级观察项（暂不单独建任务）

- **Windows 薄 EXE + DLL 启动拆分**（`apps/desktop-thin` + `apps/desktop-library`）：OpenCode 实测 Windows Defender 对新 EXE 首启扫描约 30–36 ms/MiB 而对旁置 DLL 不做同等扫描；可在 #176 Windows 冷启动实测阶段单独对照评估（区别于按功能拆 DLL 的研究项）。
- **标签悬停预览卡片**（`features/tab-preview`）：大量打开标签场景下的防抖浮动预览卡片。
- **编译期校验多语言框架**（`crates/opencode-i18n`）：当前界面保持英文，后续设计 `CommandTitle` 时可预留 `Key` 扩展位。

### 明确不复用

- 不引入 Psychoscript JS 插件运行时（`plugins/`、`opencode-plugin-runtime`、`opencode-plugin-spec`）。
- 不将 Markdown 原文件切换为 SQLite / FTS5 存储（`opencode-storage`）；仅参考其仅驱逐干净未锁定缓存的策略（#179）。
- 不引入 AI / 多服务端 / CEF 浏览器 / 终端 PTY / Office 侧车等相关 crate。
- 不采纳 OpenCode Rule 7（禁止自动化单元测试）；保留 `nomder-core` / `nomder-app` 单元与集成测试及原生 UI 回放。
- 不维护 `apps/web`（`wasm32` / WebGPU）目标。
