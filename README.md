# Nomder

**原生、专业的 Markdown 编辑器，内置本地文档历史。**

Nomder 使用 Rust 和 Rune 构建，不嵌入浏览器或 WebView。阅读、编辑、渲染、自动保存和历史比较均在本机完成，不需要注册账号、云服务或 AI 服务。文档仍然是普通的 Markdown 文件，可用其他编辑器打开，也可纳入 Git 等现有工作流。

适合技术文档、开发笔记、长篇 Markdown 和 AI 生成内容的日常阅读、编辑与版本审阅。界面参考 IntelliJ IDEA、Codex 的简洁工作区，阅读模式优先保留正文空间。

当前 `master` 为 **v0.2.24 源码预览**，不代表新的正式安装包。功能概览以 2026-12-26 的源码（[fd7b572](https://github.com/patui/Nomder/commit/fd7b5729617d404080d56aacffa147a356bda811)）为基线；下文的任务列表操作已按后续的[预览只读规则](https://github.com/patui/Nomder/issues/252)更新。

## 核心功能

### 专业编辑与阅读

- **四种视图**：源码编辑（Source Editor）、实时编辑（Live Edit）、分栏（Split View）、预览（Preview）。默认四种都可用，可在 Settings → Appearance → Available View Modes 中关闭其中几种，但至少保留一种。每个标签可独立切换；分栏同步滚动，支持拖动分隔线。Live Edit 已随源码提供，可直接选用。四种模式通过同一份 Markdown 源文档工作；模式切换以逻辑阅读位置为基准，而不是固定滚动像素。Live Edit 的稳定性和复杂结构仍在 [#6](https://github.com/patui/Nomder/issues/6) 跟踪，不等同于全部 WYSIWYG 能力已经完成。
- **Live Edit（原生所见即所得）**：常见段落、标题、引用、列表和任务项可以直接编辑；受支持的表格单元格、代码块、独立图片、行内图片、块级公式和 Mermaid 使用原生呈现或专用编辑入口。支持空白段落插入、列表续行、跨块选区删除、图片拖入和粘贴、撤销／重做。遇到未能安全映射的语法或资源限制时保留 Markdown 源文，提供源码编辑路径，不承诺所有 Markdown 扩展均可富文本编辑。
- **原生编辑工具栏**：语法高亮、行号、撤销／重做，标题、粗体、斜体、删除线、行内代码、引用、列表、任务列表、链接、图片与横线等快捷命令。支持斜杠菜单和代码块、公式、Mermaid、表格模板；有选区时处理选区，无选区时在已能安全判断的上下文中编辑。
- **列表与表格**：普通、有序及任务列表按 Enter 自动续行，空项退出；支持表格行列插入、删除、移动和对齐，操作可通过正常编辑事务撤销。工具栏可通过网格选择行列数快速插入表格；源码和分栏最大 20×20，Live Edit 根据 16 列、512 个单元格及文档内原生表格数量限制约束可选范围。原生表格支持合法的转义竖线；预览保留空单元格与网格，按可用宽度换行，极宽表格保留横向滚动。
- **Markdown 渲染**：支持 CommonMark、GFM 表格、删除线、任务列表、代码高亮及受支持的 Mermaid 和 LaTeX；本地图和合规的公开 HTTPS 图片可显示。原始 HTML 以文本显示，不执行脚本。Preview 和 Split 的预览侧均为只读：点击任务框不会改变完成状态。要勾选或取消任务，可切到 Live Edit 点击任务框，也可在 Source 或 Split 的源码侧编辑 `[ ]`／`[x]`。
- **代码与图像**：代码块提供折叠、Wrap / Scroll 和复制代码正文；Mermaid 支持放大和复制源码；图片支持放大、平移及同一文档内图集前后切换。
- **文档导航**：文档内 Outline 默认收起，可展开层级目录并跳转标题；阅读滚动时目录面板会自动滚动，使当前章节的高亮项保持可见（焦点在目录内、手动滚动目录或正在过滤时暂停跟随）；目录顶部的过滤框按关键字不区分大小写筛选标题，在过滤框中按 Down/Up 进入匹配列表，Enter 跳到首个匹配，Esc 先清除过滤，再按一次 Esc 返回正文；Find 支持全文查找及 F3 / Shift+F3，查找栏提供「Aa」区分大小写与「ab」全词匹配开关（普通预览、长文档虚拟化预览、大文件分页与连续阅读均生效）。在编辑或分栏模式下，Ctrl/Cmd+H 或查找栏的「Replace」可展开替换行，支持替换当前匹配与全部替换，每次替换或全部替换均为一步撤销；仅预览和只读大文件不提供替换。替换按 Markdown 源文本匹配，预览查找按渲染后的文本匹配。在源码模式编辑或替换后，查找结果按当前内容版本更新；查找面板打开时，分栏与预览切换保留当前匹配并确保可见。Outline 与标题锚点跳转对齐实际标题文字（包括窗口化长文档）。预览中可跟随标题锚点及相对 Markdown／纯文本链接，使用 Alt+Left 或 Back 返回先前位置；普通网页链接只在点击时打开。

### 本地多根工作区

- **Files**：支持同时添加多个本地根目录，逐层按需展开；目录变化通过系统监视与轮询更新。根目录、顺序和展开状态可跨重启恢复。左上角折叠按钮可隐藏工作区，纯阅读时默认保留更大的正文空间。
- **文件管理**：支持菜单或拖放打开文件、导入文件、新建 Markdown 和文件夹、重命名、复制路径、在文件管理器中定位。移除工作区根目录只解除关联；移入回收站单独确认，未保存、冲突或不安全的项目受保护。
- **多标签**：新建文档、拖动排序、固定标签、关闭当前／其他／右侧标签和标签右键菜单。悬浮可关闭，停留显示完整路径。双击标签栏空白处新建文档；未命名标签自动编号。
- **会话恢复与大量标签**：重启恢复标签顺序、固定状态、活动文档、光标和阅读位置，未关闭无名文档也可恢复。优先加载活动文档，其余未编辑标签按需加载；Open Tabs 可搜索已打开标签。外接盘暂不可用时保留记录并可 Retry。单份会话最多保存 2,048 条标签记录，元数据上限 8 MiB；超限提示并保留上次有效会话，不静默截断。
- **最近文件**：Recent Files（Ctrl/Cmd+E）记录最近 20 个文件，仅保存在本机。

### 本地历史与数据安全

- **自动保存、恢复草稿及外部冲突保护**：正常路径自动保存；无路径、冲突或不可写时保留独立草稿，不静默覆盖外部修改。
- **本地文档历史**：自动版本、命名快照、本地时间线、版本搜索、当前文档与历史版本双栏差异、整篇或局部恢复。默认不会把与当前内容完全相同的最近无名版本作为比较目标。恢复前保护当前工作副本，并经过正常编辑／撤销事务。
- **大文件**：16 MiB 以内支持编辑，超过后自动进入分页只读。后台磁盘索引支持查找和跳转，避免启动时读取全部正文。单文件 1 GiB 保护上限，已验证 256 MiB 分页阅读；实验性连续阅读另有适用范围。

### 外观与设置

- 同一窗口内独立 Settings 页面（Ctrl/Cmd+,），Back to app 或 Esc 返回原文档。可独立设置编辑器和预览字体、字号／缩放、预览样式、深浅主题、自动保存与恢复、图片缓存与隐私、系统集成及诊断入口。
- 自绘标题栏与文件树、阅读区协调；窗口大小、位置及最大化状态可跨重启恢复（Wayland 窗口位置由系统管理）。

## 开发状态

已合入的源码功能见 [验收矩阵](docs/QA_MATRIX.md) 和 [测试报告](TEST_REPORT.md)（各自记录对应版本与测试范围）。近期已合入 Live Edit 输入／删除与原生布局、表格及图片一致性、窗口化标题定位、查找与替换、模式可用性及动画修复；见 [PR #182](https://github.com/patui/Nomder/pull/182)、[#183](https://github.com/patui/Nomder/pull/183)、[#188](https://github.com/patui/Nomder/pull/188)、[#189](https://github.com/patui/Nomder/pull/189)、[#196](https://github.com/patui/Nomder/pull/196) 和 [#197](https://github.com/patui/Nomder/pull/197)。合入不等于第二轮独立复验已经通过；Live Edit 仍有稳定性与验收工作（[#6](https://github.com/patui/Nomder/issues/6)）。本地历史自动快照节奏已随源码交付：只在成功保存且内容确实变化后计入；停止编辑 30 秒后记录一次最终版本，连续编辑期间最多每 120 秒记录一次。PDF 导出与系统打印暂缓，实验连续阅读默认关闭。具体任务见 [TODO](TODO.md) 与 [GitHub Issues](https://github.com/patui/Nomder/issues)。

## 界面截图

以下七张为 **2026-12-26 采集的真实应用截图**，使用 v0.2.24 源码预览（提交 [fd7b572](https://github.com/patui/Nomder/commit/fd7b5729617d404080d56aacffa147a356bda811)）的实际 Release 程序，在 Linux x86_64 软件 Vulkan 环境中使用独立示例 Markdown 文件拍摄，尺寸为 1440 × 900。截图不是设计稿，Windows 实机表现需另行验证。采集来源见 [截图记录](screenshots/current-ui-manifest.json)。

### 多根工作区与阅读

![Nomder 浅色阅读：多根 Files、多个标签、代码及表格](screenshots/nomder-preview-current.png)

### 专业源码编辑

![Nomder 原生 Markdown 编辑器：工具栏、行号和语法高亮](screenshots/nomder-editor-current.png)

### 实时编辑（Live Edit）

![Nomder 原生 Live Edit：格式化正文、表格及编辑工具栏](screenshots/nomder-live-current.png)

### 分栏编辑与预览

![Nomder 分栏：源码编辑与 Markdown 实时预览](screenshots/nomder-split-current.png)

### 本地文档历史

![Nomder 本地历史：时间线、双栏差异与恢复](screenshots/nomder-history-current.png)

### 深色主题

![Nomder 深色主题：多根工作区及 Markdown 预览](screenshots/nomder-dark-current.png)

### Settings

![Nomder 设置：主题、编辑器和预览字体与字号](screenshots/nomder-settings-current.png)

## 自动保存与恢复

默认开启。编辑后的写入通常在约一秒内完成，不需要按 Ctrl/Cmd+S；手动保存仍可立即触发。退出前会立即处理尚未保存的改动，只有原文件和本地草稿都无法写入时才提示。外部修改的原文件不会被自动覆盖。来不及落盘的最后一段输入在断电后仍可能丢失。

发现磁盘文件和当前编辑发生冲突时，Nomder 会停止向该原文件自动写回，即使文件内容后来回到旧版本。当前标签底部可用 **Save As…** 保存到一个新文件，或在确认后用 **Reload Disk Version…** 读取磁盘版本。重载前会把本地编辑写入一份独立、与原路径无关的恢复草稿，下次启动可打开；草稿无法保存或磁盘文件无法读取时，当前编辑不会被替换。

手动关闭已输入内容的未命名标签时，Nomder 会先将内容备份为本地 Markdown，再关闭标签；备份不会在重启时自动打开。关闭后状态栏会显示备份位置，也可以在 Nomder 状态目录的 `closed-drafts` 子目录手动打开这些 `.md` 文件。Windows 默认目录是 `%LOCALAPPDATA%\Nomder\closed-drafts`；自定义 `NOMDER_STATE_DIR` 时则位于该目录下。备份不会自动删除，不再需要的 `.md` 文件可以手动删除。确认「放弃并关闭」不会保留这次放弃的内容。

## 本地文档历史

打开具名、可编辑的 Markdown 文档，右键标签选择 **Local History**，进入版本时间线。正常保存和接受外部修改会自动记录版本；时间线显示系统本地时间，默认过滤与当前内容完全一致的最近无名自动快照（仍保留历史数据）。需要单独保留当前草稿时，右键标签选择 **Create snapshot…**，命名快照不会强制保存原文件。

选择版本后，Nomder 原生显示新旧双栏、变更数量和逐处差异。可用 Previous / Next 导航，使用 Restore version 整篇恢复，或用对应差异右箭头只恢复该处。确认前保存当前工作副本，恢复仍通过正常编辑事务，因此可以撤销／重做；遇到外部文件替换或不安全的映射会拒绝恢复。重命名保留原历史，另存为新路径独立记录。

历史文件保存在当前用户本机状态目录的 history-v1 子目录，不联网。默认总容量 200 MiB，自动版本每文件最多 128 个、保留 90 天；命名和恢复前快照不按自动版本期限删除，但同样受容量约束。存储失败不覆盖原文。本阶段可捕获不超过 16 MiB 的可编辑文档；交互式完整差异及恢复仅支持 1 MiB、20,000 行以内的版本。BOM 不同、无法精确映射的换行等情况会明确提示，不提供猜测性恢复。

## 图片预览

`![说明](assets/shot.png)` 从已保存文档的所在目录读取图片；`![说明](https://example.org/shot.png)` 在后台请求公开 HTTPS 图片。不需要点击，不会改写 Markdown。原始 HTTP、私网/本机地址和不安全的跳转不会被加载；加载失败显示替代文字。远程图默认会联系图片来源，但不发送浏览器 Cookie 或文档路径。严格离线时可在启动前设置 `NOMDER_REMOTE_IMAGES=0`（PowerShell：`$env:NOMDER_REMOTE_IMAGES = '0'`）；本地图不受影响。

在已保存的 Markdown 文档中选择 **⋮ → Localize Images**，可把正文中的公开 HTTPS 行内图片保存到文档旁的 `assets/`，并一次性改写成功的图片地址。预览会切到分栏，实时编辑会切到源码编辑。相同网址只处理一次，文件名包含内容哈希。结果按图片出现次数统计成功、跳过和失败。Ctrl/Cmd+Z 可一次撤销链接改写，已保存的资源文件保留，供重做或其他引用使用。

此命令沿用远程图片安全限制。离线模式仅使用可复用的缓存。HTTP、私网、本地图片、共享引用定义和无法安全定位的地址保持原样；代码和原始 HTML 不参与处理。下载或文件写入失败保留原链接。每次最多处理前 4096 个图片引用中的 64 个不同网址，保留的图片数据总计不超过 32 MiB，45 秒后不再开始下一次下载。下载期间切换标签页、修改正文或外部更改文档会使待写入的结果失效。

远程图支持 PNG、JPEG、WebP、GIF 和 SVG；单图下载最多 8 MiB（SVG 1 MiB），同一预览最多 64 张远程图。本地和远程的 GIF、动态 WebP 和 APNG 默认播放动画，预览和点开后的图片查看器一致；系统开启“减少动态效果”时只显示首帧。解码后的动画帧超过 8 MiB 的大动画改为流式解码，只保留首帧、原始数据和最多两帧解码结果。预览中滚动到屏幕外的动画会暂停，回到屏幕内后继续播放；同一张动画在文档中的多个出现位置独立调度，避免一处离开视口使仍可见的另一处停止播放。来源不能访问或超过限制时，文档仍可编辑和阅读。切换标签优先复用已解码图片；可缓存的公开 HTTPS 图片默认写入当前用户的系统缓存目录（约 200 MiB 上限），重启后仍新鲜的图片无需联网。超过有效期按来源声明进行条件校验；仅在来源允许时先显示旧图并后台更新。跳转后的公开图片使用同一套新鲜度和过期规则，不另开特例。带查询参数的链接、可识别的签名路径，以及来源禁止存储的图片不会写盘。签名跳转地址本身不会保存。「⋮ → Settings… → Images & privacy」中的「Cache images on disk」控制磁盘缓存，「Offline mode」禁止发起新请求并尝试读取允许复用的缓存，「Clear cached images…」确认后清空已持久化的图片。本地图不写入此缓存。Ctrl/Cmd+R 可重新加载。

在编辑（Source）或分栏（Split）模式下，把本地图片（PNG、JPEG、GIF、WebP、SVG，单张不超过 16 MiB）拖到已保存的文档上，或在源码编辑器中粘贴剪贴板图片，Nomder 会把图片保存到文档旁边的 \`assets/\` 文件夹（不存在时自动创建），并在光标或选区处插入相对路径图片链接。拖入的图片和通过「插入图片」选择的外部图片保存为 \`<原文件名>-<8 位内容哈希>.<扩展名>\`（原文件名去掉不适合路径或 Markdown 链接的字符；哈希为图片内容 SHA-256 的前 8 位小写十六进制），剪贴板图片保存为 \`pasted-<8 位内容哈希>.png\`；这样迁移 Markdown 及其图片时不容易与其他图片重名。再次添加内容完全相同的图片时直接复用已有文件，不重复保存；极少数情况下同名文件内容不同时不会覆盖，而是追加 \`-1\`、\`-2\` 等后缀。旧版本保存的图片不会被重命名。已经位于该文档 \`assets/\` 内的图片直接引用，不再复制。文件名含空格时使用 \`![](<assets/my photo.png>)\` 形式。插入是一次普通编辑，可用撤销/重做。未保存的未命名文档会提示先保存，大文件只读文档会拒绝，预览模式下拖入图片也会提示切换到编辑或分栏模式；这些情况下不会写入文件或修改正文。拖入 Markdown/文本文件仍按原来的方式打开为标签。Live Edit 也支持在已保存文档的安全插入位置拖入本地图片、粘贴剪贴板图片；代码块、表格单元格、已有图片、IME 正在组合或编辑弹窗等无法安全定位的场景会拒绝，不会先写入资产文件。

点击预览中的图片会打开放大查看。普通鼠标滚轮绕指针放大或缩小；Shift／Ctrl／Cmd 加滚轮平移已放大的图片。底栏 − / +、双击和拖动仍然可用。当前文档里可加载的图片组成图集：可用左右按钮或方向键切换上一张／下一张，并显示当前位置。大文件只包含当前页的图片。切换时沿用已有缓存和离线设置，不会改写 Markdown。

## Settings：字体与字号

在「⋮ → Settings… → Appearance」里，编辑器和 Markdown 预览各有独立的字体下拉框。可以搜索已安装字体或恢复默认字体。切换字体、调整编辑器字号或预览缩放时，下方样张立即更新，不会改写当前文档。

## 预览样式

在右上角「⋮ → Settings… → Appearance → Preview style」中可选「Nomder」或「GitHub」。默认保持 Nomder 样式。GitHub 风格是本地原生渲染，沿用 Nomder 左对齐的预览布局和可用宽度，只调整排版、配色、标题分隔线、引用、代码块与表格样式，不嵌入网页。样式跟随当前浅色／深色配色，并在重启后记住；不会改动编辑器、窗口主题或文档内容。大文件的 Markdown 分页预览也可换样式，原文模式与其查找结果保持不变。

普通表格会按预览区宽度换行，优先让简短数值保持单行。列数太多或某些连续内容过长时，表格仍可横向滚动；代码块保持原有的横向滚动。

## 大文件阅读

超过 16 MiB 自动进入只读阅读模式，不需要更改设置。用箭头翻页，或输入页码按 Enter 跳转。页索引在后台分批生成，首屏无需等全文扫描。打开多份大文件时，全文查找不会排在其他文档的索引任务后面；命中页一旦可用就可跳转，不必等整份文档索引完。每个窗口最多八个大文件标签。大纲针对当前页；全文查找匹配源文本（英文 ASCII 忽略大小写），可跨页命中，并显示原文位置。渲染以页为单位，跨页引用不做全局解析；遇到超长行或被分开的代码块时明确显示原文。

### 实验性连续阅读（默认关闭）

在启动前设置 `NOMDER_CONTINUOUS_PREVIEW=1`（PowerShell：`$env:NOMDER_CONTINUOUS_PREVIEW = '1'`），打开只读大文件后仍可立即分页阅读；后台完成语义索引后，可点击 **Use continuous preview** 切换为连续滚动，或点击 **Paged preview** 随时返回分页。

连续阅读支持全篇大纲、可见正文的全文查找与 F3 回绕、设置/历史页面返回以及正常退出后的阅读位置恢复。阅读位置按实际可见的源字节锚保存；文件被替换时不会套用旧位置。遇到不兼容的 Markdown 结构或无法在渲染正文中准确表达的源文本命中时，仍使用原有分页路径，不丢弃内容。当前 Linux 软件 Vulkan 实际验证覆盖 48 MiB 和 100 MiB 合成文档；不是所有文档均适合连续模式，也不代表物理 GPU 性能或取消 16 MiB 编辑限制。

使用连续锚保存会话时，会话记录可升级为 v6；新版本仍读旧格式，但旧版程序不能恢复已经升级的会话。默认分页行为不变。

## 快捷键

| 操作 | 快捷键 |
| --- | --- |
| 打开文件／新建标签 | Ctrl/Cmd+O／Ctrl/Cmd+N |
| 最近打开的文件 | Ctrl/Cmd+E |
| 保存／另存为 | Ctrl/Cmd+S／Ctrl/Cmd+Shift+S |
| 关闭标签／切换标签 | Ctrl/Cmd+W／Ctrl+Tab |
| 显示并聚焦大纲 | Ctrl/Cmd+Shift+O；文档左侧小图标可展开或收起 |
| 查找／下一处／上一处 | Ctrl/Cmd+F／F3／Shift+F3 |
| 查找并替换（编辑／分栏） | Ctrl/Cmd+H |
| 返回链接跳转前的位置 | Alt+Left |
| Settings／返回文档 | Ctrl/Cmd+,／Esc |
| 放大／缩小／重置正在使用的窗格字号（与浏览器一致，右上角短暂显示当前比例） | Ctrl/Cmd++（或 Ctrl/Cmd+=）／Ctrl/Cmd+-／Ctrl/Cmd+0；Ctrl+滚轮向上放大、向下缩小（分栏时作用于指针所在窗格） |
| 从磁盘重新加载（保留未保存草稿） | Ctrl/Cmd+R |
| 图片放大查看：上一张／下一张 | ←／→ |
| 退出 Nomder | Ctrl/Cmd+Q |

## 从源码构建

先安装 Git 和 Rust（建议使用 rustup）。构建脚本会拉取锁定的 Rune 提交 `60cc4d6173295bc40ed772d48fe60587ee4b1669`，并对本地依赖副本应用仓库锁定的 Markdown、查找、表格、图片及平台交互补丁，不更改 Rune 上游。脚本可重复运行；如依赖目录还有其他改动，会停止而不会覆盖。旧仓库拉取更新后请重新运行相应平台的 bootstrap。只准备依赖可加 Windows 的 `-PrepareOnly` 或 Bash 的 `--prepare-only`。

### Windows（PowerShell）

安装 Visual Studio C++ 生成工具和 Windows SDK。Surface 上先运行 `rustc -vV`，确认 `host` 为 `aarch64-pc-windows-msvc`，不要用 x64 仿真构建代替 ARM64 实测。

```powershell
.\bootstrap.ps1
.\target\release\packaged\nomder.exe
```

一键构建并打包便携版：

```powershell
.\scripts\package_windows.ps1
```

产物在 `dist\Nomder-<版本>-Windows-<x64|arm64>.7z`（没有 7-Zip 时改为 `.zip`），旁边有对应的 `.sha256`。Windows 本地 Release 与便携包都使用薄宿主 `nomder.exe` 与同目录的 `nomder.dll`。宿主版本固定，只校验 ABI；应用构建版本留在 `nomder.dll`。`cargo run` 仍使用单文件开发二进制。缺少、损坏或 ABI 不匹配的 `nomder.dll` 时，宿主会拒绝启动。

已有本地仓库时，先运行 `git pull --ff-only`，再重新构建。

Windows（含 ARM64 与 x64）默认先由 CPU 画出首帧（`CpuFirst::Auto`），GPU 在后台就绪后再接管；接管时 Rune 补丁 `rune-handover-staged-reveal.patch` 先把 GPU 画面裁成 1 像素提交给 DWM，等 DWM 合成两帧后再整窗显示，避免切换瞬间出现空白帧（[#86](https://github.com/patui/Nomder/issues/86)，仍待 Surface ARM64 实机验收，详见 `docs/WINDOWS_HANDOVER_86.md`）。`$env:RUNE_CPU_FIRST = '0'` 可退回 GPU 直接呈现首帧（PR #88 的旧策略）；`$env:RUNE_HANDOVER_STAGED_REVEAL = '0'` 保留 CPU 首帧但关闭分步显示，仅用于对照。符合条件的 Windows 窗口拖动边缘时启用同步呈现，取决于实际适配器和交换链能力。可运行 `.\tests\verify-win-gpu-resize.ps1` 做 GPU 对照和帧日志采集；`$env:RUNE_RESIZE_SYNC = '0'` 可只关闭同步呈现。

### Linux / macOS

Linux 需要 xkbcommon 和 OpenSSL 开发包，例如 Debian 上的 `libxkbcommon-dev`、`libssl-dev` 和 `pkg-config`；X11 环境还需要 `libxkbcommon-x11-0`。

```sh
bash bootstrap.sh
./target/release/nomder
```

一键构建并打包：

```sh
bash scripts/package.sh
```

产物在 `dist/Nomder-<版本>-<Linux|macOS>-<x64|arm64>.tar.gz`，旁边有对应的 `.sha256`。

Windows MSVC 构建会把图标直接嵌入可执行文件，不依赖旁边的 ICO。可用 `python tests/verify-windows-icon.py target/release/nomder.exe` 检查开发用单文件产物的 GUI 子系统和图标资源；便携包中的薄宿主同样嵌入图标。Windows 发行打包边界与本机测量见 [docs/WINDOWS_THIN_HOST.md](docs/WINDOWS_THIN_HOST.md)（可选，需 Python）。

## Windows 文件关联

在 Nomder 右上角选择「⋮ → Settings… → File associations」。点 **Add to Open with**，就能在当前 Windows 用户的「打开方式」里看到 Nomder，支持 `.md`、`.markdown`、`.mdown`，不关联 `.txt`，也不需要管理员权限。要让双击默认打开 Nomder，点击 **Open Windows Settings**，然后在系统设置中逐个选择文件类型。Nomder 不会自行更改默认应用。

可在同一界面移除当前程序的注册，不会卸载另一个已注册的 Nomder 副本。如果移动了便携程序，可以用新位置打开 Nomder 后重新注册。批量部署仍可使用 `packaging/windows/Set-NomderFileAssociation.ps1`，但手动操作不再需要脚本。

## 架构与测试

核心库 `nomder-core` 负责 Markdown、文件、编辑命令、历史与索引等数据规则；`nomder-platform` 封装系统集成；桌面端 `nomder-app` 将窗口生命周期、工作区状态和原生界面组件分开，优先复用锁定版本的 Rune 上游能力。详见[架构说明](docs/ARCHITECTURE.md)、[验证报告](TEST_REPORT.md)和[全功能验收矩阵](docs/QA_MATRIX.md)。统一原生编辑框架的[设计与迁移门禁](docs/NATIVE_EDITOR_FOUNDATION.md) 已合入文档，具体实现按 [#131](https://github.com/patui/Nomder/issues/131) 分阶段推进；[架构约束自动检查](docs/ARCHITECTURE_GUARDRAILS.md) 已提供，避免把设计规划写成已经实现的产品功能。

```sh
bash bootstrap.sh --prepare-only
cargo test --workspace --locked --features rune/tooling -- --test-threads=1
cargo build --locked --features rune/tooling --bin nomder
export NOMDER_REMOTE_IMAGES=0 CARGO_NET_OFFLINE=true
python3 tests/verify-ui.py target/debug/nomder
python3 tests/verify-untitled-close.py target/debug/nomder
python3 tests/verify-conflict-actions.py target/debug/nomder
python3 tests/verify-disk-large.py target/debug/nomder --mib 32
```

上面是 [Linux CI](.github/workflows/linux-ci.yml) 的本地复跑命令。该工作流配置为指向 `master` 的拉取请求与推送触发；当前按 [AGENTS.md](AGENTS.md) 暂停自动运行，开发验收使用本地 Linux。回放用真实可执行文件和本地夹具，检查文件打开、编辑与保存、关闭草稿再重启，以及 32 MiB 文档的首屏、末页查找和不写回原文。实际系统对话框、IME、窗口缩放和物理 GPU 不在无头回放的验收范围。Windows 可给通用回放脚本传入 `target/debug/nomder.exe`，原生功能仍需按矩阵实机验收。

`assets/` 内含统一 SVG 源及其 PNG、Windows ICO 生成产物。Rune 及第三方组件保留各自许可证。

参与开发前请阅读 [AGENTS.md](AGENTS.md)：通过 Issue 认领任务、按 Agent 使用独立分支/构建输出、基于实际验收提交 PR；不得直接推送或强推主分支。

### 图片加载日志

遇到图片一直等待或重启又需要加载时，复现后打开右上角 **⋮ → Settings… → System → Open application log…**（或 **Open diagnostics folder…**），查看应用日志 `nomder-app.log`，筛选 `"target":"image"` 的记录即为图片加载日志；文件夹工作区的读写记录使用 `"target":"workspace"`。Nomder 不再生成单独的 `nomder-images-*.log`；旧版本留下的这类文件不会再写入，也不会被自动删除。Windows 默认目录为 `%LOCALAPPDATA%\Nomder\logs`。应用日志单个文件最多 512 KiB，轮转后保留最近 3 份（`nomder-app.1.log`～`nomder-app.3.log`）；日志只保存在本机，不自动上传。

`request` 是本次进程内的临时图片请求编号。`elapsed_ms` 从该请求创建起算。`LookupReady`、`HttpRouteElapsed`、`HttpHeadersElapsed`、`BodyReady`、`NotModified`、`NewBody`、`HttpTimeout` 和 `DiskStored` 的 `value` 是对应阶段毫秒数；`HttpRoute` 和 `HttpImage` 的 `value` 是 HTTP 状态码。`StaleFirst` 表示可以先用已有缓存，`BlockingAttachment`、`BlockingPolicy`、`BlockingExpired` 则表示本次需要先验证。`DecodeReady` 和 `TextureReady` 分别是程序观察到解码完成及 GPU 纹理就绪，不代表画面已呈现。不会记录 URL、文件路径、文档内容、请求头、凭据或账号。
