# Nomder

Nomder 是一个用 Rust 和 Rune 开发的原生 Markdown 阅读器与编辑器。界面参考 [IntelliJ IDEA 的 Markdown 编辑器](https://www.jetbrains.com/help/idea/markdown.html)，不嵌入浏览器，不需要服务器或 AI 服务。文档在本机打开、编辑和渲染。

## 功能

- **多标签**：双击标签栏空白处可新建文档并直接输入。新建文档自动命名为 `Untitled-1.md`、`Untitled-2.md` 等，关闭其他标签不会改名。每个标签可独立切换「仅编辑」「编辑并预览」「仅预览」。默认打开预览，使用右上角三个按钮切换。 悬浮到标签会显示关闭按钮，停留后显示已打开文件的完整路径。
- **复制代码块**：预览中悬浮在代码块上，左上角出现复制图标。悬停提示「Copy to clipboard」。复制只包含代码正文，不包含围栏或语言名，也可用键盘聚焦后按 Enter。
- **拖动与固定标签**：拖动文件名即可排序，相邻标签平滑让位。右键选 `Pin Tab` / `Unpin Tab`，也可点图钉；固定标签排在左侧并常显针尖向下的实心图钉。固定组和普通组各自可排序，拖到分组边界会停住，并提示先固定或取消固定。
- **分栏同步滚动**：在编辑区或预览区滚动，另一侧会跟随到对应的 Markdown 内容。可拖动分隔线调整两侧宽度。
- **编辑与渲染**：语法高亮、行号、撤销／重做和实时预览。支持 CommonMark、GFM 表格、代码高亮，以及受支持的 Mermaid 图和 LaTeX 公式。本地图和公开 HTTPS 图片在预览中自动显示。原始 HTML 按字面文本显示。可编辑文档可在预览中勾选任务列表。
- **长文预览**：多块长文按可见区域构建渲染块，离屏内容不同时铺进窗口；支持全文查找和大纲跳转。这不等同于 16 MiB 以上文件的只读分页。
- **本地文件工作区**：左侧 Files 打开一个本地目录，逐层按需读取文件树。点击文件复用现有标签或打开新标签；Outline 可与 Files 共用侧栏，Find、History、Settings 有独立入口。当前目录树不会在重启后自动恢复。
- **文件操作**：可用菜单打开，也可拖入窗口。支持 UTF-8 Markdown 和纯文本。单文件不超过 16 MiB 可编辑；超过 16 MiB 自动用磁盘分页只读（单文件 1 GiB 保护上限，已实测 256 MiB）。外部修改不会静默覆盖未保存的编辑。
- **自动保存**：已有文件在编辑后自动写回。无路径或原文件已变更、只读时，将编辑保存为本地草稿，重启时可恢复未关闭的标签，不覆盖原文件。
- **本地文档历史**：在正常保存和接受外部文件变更时自动生成本地版本；通过标签右键或右上角历史图标查看时间线、搜索版本、双栏对比、整篇或单处恢复。恢复前先持久化当前工作副本，恢复可一次撤销或重做。
- **会话恢复**：重启恢复标签顺序、固定状态、选中项、编辑光标和阅读位置，也恢复未关闭的无名标签。大量标签恢复时，优先读取当前文档；其他未编辑的文件在切换时才加载。外接盘未连接时保留标签记录，文件可用后选中标签并点击「Retry」；旧会话中暂时不可用的文件也可通过「⋮ → Retry Unavailable Tabs」重试。单份会话最多保存 2,048 条标签记录，标签元数据上限为 8 MiB，与 Markdown 文件的大小限制无关。超限时提示并保留上次成功保存的会话，不静默截断。
- **大量标签导航**：标签很多时，横向标签栏只绘制可见位置附近的标签。点击右上角「Open Tabs」可按文件名搜索并跳转，不用滚过整条标签栏。
- **最近文件**：右上角「⋮ → Recent Files」或 Ctrl/Cmd+E。最近 20 个文件的路径仅保存在本机，重启后可再打开；清空历史不影响文件或当前标签。
- **窗口和主题**：自绘标题栏随浅色／深色主题切换。重启恢复上次的窗口大小、位置和最大化状态；最小化退出，下次仍正常显示。若原屏幕已经断开，窗口会在可见屏幕重新放置。目前 Wayland 不保存窗口状态，窗口位置由系统决定。右上角关闭与菜单退出都会检查未保存的标签。
- **菜单**：右上角「⋮」提供打开、新建标签、保存、另存、查找、复制（Markdown 源码或富文本）、大纲、从磁盘重新加载、主题切换和退出。鼠标中键可关闭所点标签。标签右键可关闭当前、其他或右侧标签，也可复制路径或在文件管理器中定位；关闭／退出前会保存原文件或草稿；无法安全写入时保留确认提示。

当前为 **v0.2.23 源码预览**，不是安装包。此版去掉尚未成熟的 PDF 导出和打印，并让欢迎页不再一启动就初始化公式、Mermaid 和代码高亮。编辑和保存上限仍为 16 MiB。[验证报告](TEST_REPORT.md#v0222-验证)区分 Linux 实测、Windows ARM64 交叉检查和待做的 Surface 实机验证。

## 界面截图

以下截图来自 Nomder 在 Linux 上的实际运行，使用中英文示例文档。

### 浅色阅读

![Nomder 浅色阅读：多标签、双语 Markdown 和 Mermaid 流程图](screenshots/nomder-light-preview.png)

### 分栏编辑与预览

![Nomder 分栏模式：左侧编辑 Markdown，右侧预览表格与代码块](screenshots/nomder-split-editing.png)

### 本地文件工作区（浅色与深色）

![Nomder 文件树、大纲、源码和预览（浅色）](screenshots/nomder-files-workspace-light.png)

![Nomder 文件树、大纲、源码和预览（深色）](screenshots/nomder-files-workspace-dark.png)

### 深色主题

![Nomder 深色主题：预览 Markdown 表格与代码块](screenshots/nomder-dark-theme.png)

## 自动保存与恢复

默认开启。编辑后的写入通常在约一秒内完成，不需要按 Ctrl/Cmd+S；手动保存仍可立即触发。退出前会立即处理尚未保存的改动，只有原文件和本地草稿都无法写入时才提示。外部修改的原文件不会被自动覆盖。来不及落盘的最后一段输入在断电后仍可能丢失。

发现磁盘文件和当前编辑发生冲突时，Nomder 会停止向该原文件自动写回，即使文件内容后来回到旧版本。当前标签底部可用 **Save As…** 保存到一个新文件，或在确认后用 **Reload Disk Version…** 读取磁盘版本。重载前会把本地编辑写入一份独立、与原路径无关的恢复草稿，下次启动可打开；草稿无法保存或磁盘文件无法读取时，当前编辑不会被替换。

手动关闭已输入内容的未命名标签时，Nomder 会先将内容备份为本地 Markdown，再关闭标签；备份不会在重启时自动打开。关闭后状态栏会显示备份位置，也可以在 Nomder 状态目录的 `closed-drafts` 子目录手动打开这些 `.md` 文件。Windows 默认目录是 `%LOCALAPPDATA%\Nomder\closed-drafts`；自定义 `NOMDER_STATE_DIR` 时则位于该目录下。备份不会自动删除，不再需要的 `.md` 文件可以手动删除。确认「放弃并关闭」不会保留这次放弃的内容。

## 本地文档历史

打开具名、可编辑的 Markdown 文档，右键标签选择 **Local History**，或点击右上角历史图标，进入版本时间线。正常保存和接受外部修改会自动记录版本；需要单独保留当前草稿时，右键标签选择 **Create snapshot…**，命名快照不会强制保存原文件。

选择版本后，Nomder 原生显示新旧双栏、变更数量和逐处差异。可用 Previous / Next 导航，使用 Restore version 整篇恢复，或用对应差异右箭头只恢复该处。确认前保存当前工作副本，恢复仍通过正常编辑事务，因此可以撤销／重做；遇到外部文件替换或不安全的映射会拒绝恢复。重命名保留原历史，另存为新路径独立记录。

历史文件保存在当前用户本机状态目录的 history-v1 子目录，不联网。默认总容量 200 MiB，自动版本每文件最多 128 个、保留 90 天；命名和恢复前快照不按自动版本期限删除，但同样受容量约束。存储失败不覆盖原文。本阶段可捕获不超过 16 MiB 的可编辑文档；交互式完整差异及恢复仅支持 1 MiB、20,000 行以内的版本。BOM 不同、无法精确映射的换行等情况会明确提示，不提供猜测性恢复。

## 图片预览

`![说明](assets/shot.png)` 从已保存文档的所在目录读取图片；`![说明](https://example.org/shot.png)` 在后台请求公开 HTTPS 图片。不需要点击，不会改写 Markdown。原始 HTTP、私网/本机地址和不安全的跳转不会被加载；加载失败显示替代文字。远程图默认会联系图片来源，但不发送浏览器 Cookie 或文档路径。严格离线时可在启动前设置 `NOMDER_REMOTE_IMAGES=0`（PowerShell：`$env:NOMDER_REMOTE_IMAGES = '0'`）；本地图不受影响。

远程图支持 PNG、JPEG、WebP、GIF 和 SVG；单图下载最多 8 MiB（SVG 1 MiB），同一预览最多 64 张远程图，动画显示首帧。来源不能访问或超过限制时，文档仍可编辑和阅读。 切换标签优先复用已解码图片；可缓存的公开 HTTPS 图片默认写入当前用户的系统缓存目录（约 200 MiB 上限），重启后仍新鲜的图片无需联网。超过有效期按来源声明进行条件校验；仅在来源允许时先显示旧图并后台更新。跳转后的公开图片使用同一套新鲜度和过期规则，不另开特例。带查询参数的链接、可识别的签名路径，以及来源禁止存储的图片不会写盘。签名跳转地址本身不会保存。「⋮ → Settings… → Images & privacy」中的「Cache images on disk」控制磁盘缓存，「Offline mode」禁止发起新请求并尝试读取允许复用的缓存，「Clear cached images…」确认后清空已持久化的图片。本地图不写入此缓存。Ctrl/Cmd+R 可重新加载。

点击预览中的图片会打开放大查看。普通鼠标滚轮绕指针放大或缩小；Shift／Ctrl／Cmd 加滚轮平移已放大的图片。底栏 − / +、双击和拖动仍然可用。当前文档里可加载的图片组成图集：可用左右按钮或方向键切换上一张／下一张，并显示当前位置。大文件只包含当前页的图片。切换时沿用已有缓存和离线设置，不会改写 Markdown。

## 字体与字号

在「⋮ → Settings… → Appearance & preview」里，编辑器和 Markdown 预览各有独立的字体下拉框。可以搜索已安装字体或恢复默认字体。切换字体、调整编辑器字号或预览缩放时，下方样张立即更新，不会改写当前文档。

## 预览样式

在右上角「⋮ → Settings… → Appearance & preview → Preview style」中可选「Nomder」或「GitHub」。默认保持 Nomder 样式。GitHub 风格是本地原生渲染，沿用 Nomder 左对齐的预览布局和可用宽度，只调整排版、配色、标题分隔线、引用、代码块与表格样式，不嵌入网页。样式跟随当前浅色／深色配色，并在重启后记住；不会改动编辑器、窗口主题或文档内容。大文件的 Markdown 分页预览也可换样式，原文模式与其查找结果保持不变。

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
| 显示并聚焦大纲 | Ctrl/Cmd+Shift+O；右上角大纲图标可显示或隐藏 |
| 查找／下一处／上一处 | Ctrl/Cmd+F／F3／Shift+F3 |
| 从磁盘重新加载（保留未保存草稿） | Ctrl/Cmd+R |
| 图片放大查看：上一张／下一张 | ←／→ |
| 退出 Nomder | Ctrl/Cmd+Q |

## 从源码构建

先安装 Git 和 Rust（建议使用 rustup）。构建脚本会拉取锁定的 Rune 提交 `60cc4d6173295bc40ed772d48fe60587ee4b1669`，并对本地依赖副本应用仓库内的 Markdown 方向判断、预览查找与图片滚轮缩放补丁，不更改 Rune 上游。脚本可重复运行；如依赖目录还有其他改动，会停止而不会覆盖。旧仓库拉取更新后请重新运行相应平台的 bootstrap。只准备依赖可加 Windows 的 `-PrepareOnly` 或 Bash 的 `--prepare-only`。

### Windows（PowerShell）

安装 Visual Studio C++ 生成工具和 Windows SDK。Surface 上先运行 `rustc -vV`，确认 `host` 为 `aarch64-pc-windows-msvc`，不要用 x64 仿真构建代替 ARM64 实测。

```powershell
.\bootstrap.ps1
.\target\release\nomder.exe
```

一键构建并打包便携版：

```powershell
.\scripts\package_windows.ps1
```

产物在 `dist\Nomder-<版本>-Windows-<x64|arm64>.7z`（没有 7-Zip 时改为 `.zip`），旁边有对应的 `.sha256`。

已有本地仓库时，先运行 `git pull --ff-only`，再重新构建。

Windows（含 ARM64 与 x64）先用 CPU 画出首帧，GPU 在后台交接；交接完成后，符合条件的 D3D12 窗口在拖动边缘时启用同步呈现。此项针对拖宽时短暂露黑。交接完成前拖边框时，窗口会保留旧像素，避免新露出的边缘露黑。可运行 `.\tests\verify-win-gpu-resize.ps1` 做 GPU 对照和帧日志采集；如遇兼容问题，设置 `$env:RUNE_RESIZE_SYNC = '0'` 再启动可只关闭同步呈现。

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

Windows MSVC 构建会把图标直接嵌入 `nomder.exe`，不依赖旁边的 ICO。可用 `python tests/verify-windows-icon.py target/release/nomder.exe` 检查打包后的 GUI 子系统和图标资源（可选，需 Python）。

## Windows 文件关联

在 Nomder 右上角选择「⋮ → Settings… → System & diagnostics → File associations…」。点 **Add to Open with**，就能在当前 Windows 用户的「打开方式」里看到 Nomder，支持 `.md`、`.markdown`、`.mdown`，不关联 `.txt`，也不需要管理员权限。要让双击默认打开 Nomder，点击 **Open Windows Settings**，然后在系统设置中逐个选择文件类型。Nomder 不会自行更改默认应用。

可在同一界面移除当前程序的注册，不会卸载另一个已注册的 Nomder 副本。如果移动了便携程序，可以用新位置打开 Nomder 后重新注册。批量部署仍可使用 `packaging/windows/Set-NomderFileAssociation.ps1`，但手动操作不再需要脚本。

## 架构与测试

核心库 `nomder-core` 负责文件与 Markdown 解析规则；`nomder-platform` 封装系统集成；桌面端 `nomder-app` 将窗口生命周期、工作区状态和界面组件分开。详见[架构说明](docs/ARCHITECTURE.md)、[验证报告](TEST_REPORT.md)和[全功能验收矩阵](docs/QA_MATRIX.md)。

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

上面是 [Linux CI](.github/workflows/linux-ci.yml) 的本地复跑命令。CI 在指向 `master` 的拉取请求和推送到 `master` 时执行。回放用真实可执行文件和本地夹具，检查文件打开、编辑与保存、关闭草稿再重启，以及 32 MiB 文档的首屏、末页查找和不写回原文。实际系统对话框、IME、窗口缩放和物理 GPU 不在无头回放的验收范围。Windows 可给通用回放脚本传入 `target/debug/nomder.exe`，原生功能仍需按矩阵实机验收。

`assets/` 内含 Nomder 图标的 SVG、PNG 和 Windows ICO。Rune 及第三方组件保留各自许可证。

### 图片加载日志

遇到图片一直等待或重启又需要加载时，复现后打开右上角 **⋮ → Settings… → System & diagnostics → Open diagnostics folder…**，取最新的 `nomder-images-*.log`。Windows 默认目录为 `%LOCALAPPDATA%\Nomder\logs`。每次运行最多 512 KiB，保留最近 5 份；日志只保存在本机，不自动上传。

`request` 是本次进程内的临时图片请求编号。`elapsed_ms` 从该请求创建起算。`LookupReady`、`HttpRouteElapsed`、`HttpHeadersElapsed`、`BodyReady`、`NotModified`、`NewBody`、`HttpTimeout` 和 `DiskStored` 的 `value` 是对应阶段毫秒数；`HttpRoute` 和 `HttpImage` 的 `value` 是 HTTP 状态码。`StaleFirst` 表示可以先用已有缓存，`BlockingAttachment`、`BlockingPolicy`、`BlockingExpired` 则表示本次需要先验证。`DecodeReady` 和 `TextureReady` 分别是程序观察到解码完成及 GPU 纹理就绪，不代表画面已呈现。不会记录 URL、文件路径、文档内容、请求头、凭据或账号。
