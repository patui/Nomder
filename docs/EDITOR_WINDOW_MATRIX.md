# 原生编辑器窗口回归矩阵

以 Windows ARM64 本机为例。使用未打标签的干净开发提交、锁定的 Rune 和任务独立的目标目录。下列脚本运行 Release 优化的工具版，要求 Python 3.11+、Pillow 和 Git。滚动过程录制还需要当前进程的 PATH 能找到 FFmpeg。视口组会将自己的合成测试窗口置于前台，运行时请勿遮挡或操作该窗口。脚本不下载程序，不改 CI，不上传记录。

```powershell
./bootstrap.ps1 -PrepareOnly
$env:CARGO_TARGET_DIR = Join-Path $PWD 'target'
cargo build --locked --offline --release --features rune/tooling --bin nomder
py -3 -B tests/test_editor_matrix.py
py -3 -B tests/verify-editor-matrix.py --binary target/release/nomder.exe --commit (git rev-parse HEAD) --out target/windows-check-1
```

每次使用新的输出目录。无筛选时执行全部组，单独复测可追加一个或多个 `--case source`、`--case live`、`--case history` 或 `--case viewport`。筛选掉的组在报告中列为 `excluded`。运行目录中的 `matrix.json` 记录提交、平台、程序 SHA-256、分组起止时间、操作和结果。每一组出错后仍继续其他组。要求所有选中组通过且二进制摘要保持一致，缺少录制依赖也会返回非零。中断残留的 `running` 不能作为通过证据。

## 覆盖与缺口

| 分组 | 复用的检查和已有覆盖 | 本入口组合验证 |
| --- | --- | --- |
| source | `verify-format-toolbar.py` 提供控件与源码断言，`verify-editor-command-input.py` 单测格式命令、列表和 Markdown 上下文 | 原生窗口中点击、键盘全选、粘贴中英文和表情、保存、撤销与重做后分别保存、菜单 Esc、全新进程重读，核对 BOM 和全部字节 |
| live | `verify-live-input-113.py` 覆盖语法标记、空标题、单元格和链接。该完整语法回放仍单独执行 | 实时编辑中选中已有文本，模拟输入法预编辑，提交前磁盘不变，提交后复用保存和重开检查 |
| history | 直接运行 `verify-history-contract.py --window` | 历史确认、取消、重新打开、未保存内容的保护、恢复、撤销重做及确认期间外部替换的拒绝，保留原脚本的诊断校验和结果 |
| viewport | `verify-workspace-visibility-modes.py` 关注跨模式可见性，`verify-live-structures-stress.py` 关注列表几何与选择 | 长中文换行、标题、任务、引用和代码块，分屏和预览切换，文件栏和标签往返，调整窗口和缩放，在保持选区的同时连续滚动，文末输入与撤销均核对落盘字节 |

本入口通过现有 `verify-file-watch.py` 的标准输入输出检查器驱动应用。临时文档只使用合成内容，禁用网络图片和自动保存，历史用例自行控制保存策略。每组保留独立配置、原始失败和恢复证据。只共享脱敏后的概要。原始录屏、磁盘内容和日志留在本机。

## 帧与判断边界

滚动阶段连续发送 8 组滚轮输入，每组 4 个同刻事件。记录每组窗口回执的帧编号、视口位移与包含进程通信的应答耗时。检查回执确认窗口呈现、排除离屏应答并要求帧号推进。相同输入序列和缩放环境下比较这些数据，不能直接当作显示器延迟或每秒帧数。

使用 Rune 的 `record.start` 和 `record.stop` 以目标 24 fps 对滚动期间窗口自己的渲染流抽样，最多录制 12 秒或 32 MiB，检查主体区域是否出现低对比空白，要求至少三个不同画面。`test_editor_matrix.py` 用夹在正常画面之间的空白帧、静止序列、重复帧号和离屏回执验证检查能够失败。采样可能遗漏短于采样间隔的闪烁，也无法观察桌面合成器交接。若发布范围包括物理显示白闪或真实输入法，需要另行记录该机器的显示证据或实体输入法操作。报告的 `manual` 项不会随自动回放变成已通过。
