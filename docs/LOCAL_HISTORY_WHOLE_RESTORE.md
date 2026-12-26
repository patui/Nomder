# 本地历史：整篇恢复（H4a）

## 恢复确认与异步结果

在历史界面发出请求、收到安全快照结果、取得编辑器写权限时，都要核对标签、Rune 文本模型和内容版本。只有同一次打开的历史界面、同一次确认和正确的请求编号才能使用结果。其他请求的结果不能取消当前请求。更换模型后，即使文字、标签与版本号相同，也要重新选择版本。整篇和差异块恢复共用这些检查。

应用日志的 `history_contract` 记录取消、失效、请求、回执和应用结果。收到回执后仍须通过磁盘和安全快照检查。只有原生编辑器版本发生变化后才记录 `apply=applied`。排查时按请求编号关联事件，勿把文档或路径放入日志。

## Windows 验证

在干净的独立工作树准备锁定的 Rune，设置任务专用的 `CARGO_TARGET_DIR`。下面的检查使用 Python 3.11 或更高版本及 Pillow。每次使用新的输出目录。测试只在该目录内生成合成文件、配置、日志和截图。

```powershell
cargo rustc --locked -p nomder --features rune/tooling --bin nomder -- -C link-arg=/STACK:16777216
py -3 -B tests/verify-history-contract.py --binary "$env:CARGO_TARGET_DIR/debug/nomder.exe" --commit (git rev-parse HEAD) --out "$env:CARGO_TARGET_DIR/history-window" --window
```

同一产物也可复跑整篇和分块恢复。窗口探测仅在本次回放期间开启。记录实际使用的构建配置，开发版回放不能用作 Release 验收凭据。

```powershell
$previous = $env:NOMDER_TEST_WINDOW
try {
    $env:NOMDER_TEST_WINDOW = '1'
    py -3 -B tests/verify-history-whole-restore.py --binary "$env:CARGO_TARGET_DIR/debug/nomder.exe" --out "$env:CARGO_TARGET_DIR/history-whole.json"
    if ($LASTEXITCODE) { throw "Whole restore failed" }
    py -3 -B tests/verify-history-hunk-restore.py --binary "$env:CARGO_TARGET_DIR/debug/nomder.exe" --out "$env:CARGO_TARGET_DIR/history-hunk"
    if ($LASTEXITCODE) { throw "Hunk restore failed" }
} finally {
    $env:NOMDER_TEST_WINDOW = $previous
}
```

上述 MSVC 命令仅为本次开发版可执行文件预留 16 MiB 主线程栈，避免未优化的 ARM64 构建打开文档时栈溢出，不改变 Release 配置。检查取消后重新打开、未保存内容的安全快照、手动保存、一次撤销和重做，以及确认期间外部替换文件时的拒绝。Windows 保持原文件句柄打开，测试先移走样例文件再换入另一个文件，并验证文件身份确实变化。省略 `--window` 可通过实时离屏模式复跑。窗口回放使用 Rune 的进程管道，不能证明物理屏幕的显示时间。迟到、重复及文档模型替换等时序由 Rust 测试单独验证。

## 原有行为与兼容性

这是整篇恢复，不包含选区或差异块恢复。选择旧版本后，只有与当前内容确有差异、能完整比较、能核实文件且没有冲突的普通文档才能操作。点击 **Restore version** 会先说明覆盖的是工作副本；**Cancel / Esc** 不会改写内容，**Restore to editor** 才开始准备。只有在当前工作副本已经作为 **Before restore** 快照持久保存并逐字节回读成功后，才应用到编辑器。

- 成功恢复是 Rune 的一次可撤销编辑。若自动保存关闭，磁盘不会因为“恢复”本身而改变；开启时，只有原有自动保存流程可以写入原文件。正常保存仍核对改前基线，不替换另一个外部版本。
- 步骤拒绝选中版本过大、源文件为链接/不可写、工作副本不再相同、标签关闭重开/改名、版本切换、原文件被替换、校验或配额失败。同路径同内容被换成新文件，也不等同于原来的文件。
- 与当前原生 Diff 相同，只支持完整内容在 1 MiB 和 20,000 行范围内的交互恢复；UTF-8 BOM 不同则明确说明不支持，不会悄悄改变编码。相同 BOM 时保留原换行、末尾换行和 Unicode 字节。
- 磁盘与安全备份的主要操作在已有的单一限额工作线程进行。最后应用前额外在前台核对一次至多 1 MiB 的磁盘基线（含身份与字节），避免核对后至界面回执之间的文件替换；这不是常规浏览、输入或保存的开销，慢速外接盘费用尚未测量。

**验收入口（Linux）**：运行 Release 实际应用，执行 `python3 tests/verify-history-whole-restore.py --binary <nomder> --out <result.json>`。分别核实取消、未保存工作副本的安全快照、真实键盘撤销/重做、自动保存开/关、正常退出重启、外部写入干扰、BOM 不兼容保护。H3 的视觉/键盘/时间线与搜索回归仍须同一精确产物复跑。此文档和测试入口不是验收通过声明。
