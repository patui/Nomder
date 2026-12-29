# Windows 首帧切换白屏（#86）

## 现象
Windows ARM64（Surface，Adreno X2-85）上，默认 `cpu_first(Auto)` 时：CPU 首帧已经显示出内容后，整个窗口会空白（白）一帧，然后恢复。PR #88 改成 GPU 直接画首帧（`CpuFirst::Off`）后不再闪，但启动明显变慢。

## 根因（最有依据的判断，待实机确认）
CPU 首帧通过 GDI 重定向表面显示；GPU 准备好后，Rune 把 GPU 交换链挂在一个尚未提交的 DirectComposition visual 上，画好同一帧、`Present`，等 GPU 工作完成（`on_submitted_work_done`）后调用 `IDCompositionDevice::Commit` 让 DWM 切到 GPU（`deps/rune/crates/rune-host/src/window/win32/handover/host.rs` 的 `gpu_draws_same_frame` → `hand_over_if_done`；`platform/win32/dcomp_handover.rs` 的 `Handover::commit`）。

问题在于：Rune 等的是 GPU 命令执行完，而不是 DWM 已经拿到（latch）这一帧。翻转模型下 `Present` 和 DComp `Commit` 走两条独立的通道交给 DWM。如果 DWM 先应用了 Commit，而交换链的第一帧还没被 DWM 接收，这一帧合成里就是一个不透明（`DXGI_ALPHA_MODE_IGNORE`）、没有内容的 visual 盖在 CPU 画面上，看起来就是整窗空白一帧，下一帧 GPU 内容到了又恢复。

这和已有证据一致：
- `RUNE_CPU_FIRST=only`（没有 visual）和 `RUNE_CPU_FIRST=off`（窗口在 GPU 出第一帧前处于隐藏状态，没有可见切换）都不闪。
- 两次失败的尝试（Commit 后 `WaitForCommitCompletion` + `DwmFlush`；Commit 后再画一帧再 `DwmFlush`）都只改了 Commit 之后的事情，而空白帧就出在 Commit 生效的那一次合成里，所以都没用。
- 截至 OpenCode 当前使用的 Rune `ec7aade`（比我们锁定的 `60cc4d6` 新 2220 个提交），交接提交的方式没有变化，上游没有现成修复可以移植。

## 修复
1. Rune 补丁 `patches/rune-handover-staged-reveal.patch`（只改 `dcomp_handover.rs`）：每个交接 visual 树的第一次 `commit()` 分两步：
   - 根 visual 裁剪成左上角 1×1 像素后 Commit，`WaitForCommitCompletion`，再 `DwmFlush()` 两次。这时 DWM 已经在合成这个交换链（只露出 1 像素，和 CPU 画面同一个像素），第一帧被正常接收，屏幕上仍是 CPU 画面。
   - 去掉裁剪再 Commit：整窗切到 GPU 时，交换链上已经有一帧，不会再出现空白帧。
   - 分步失败时打印原因并退回原来的直接提交。代价是交接时 UI 线程多等约 2～3 个刷新周期（此时屏幕一直是 CPU 画面）。
2. Nomder：Windows 恢复 `CpuFirst::Auto`（OpenCode 同栈默认），`run()` 一开始调用 `rune::prewarm_gpu()`，窗口创建前按已保存的外观设置 `color_scheme`（运行中随主题同步）。Linux、macOS 行为不变。

## 开关
| 环境变量 | 作用 |
| --- | --- |
| `RUNE_CPU_FIRST=0`（或 `off`） | 总开关：退回 PR #88 的 GPU 直接画首帧 |
| `RUNE_HANDOVER_STAGED_REVEAL=0` | 保留 CPU 首帧，但关闭分步显示（即修复前的行为，用于对照复现） |
| `RUNE_CPU_BOOT_DRIFT=1` | 诊断：交接时统计 GPU 帧和 CPU 帧不同的像素数，输出到 stderr |

## 验证
只能在真实 Windows ARM64 硬件上确认，Linux 测试无法覆盖。录屏方法见 PR 说明中的测试步骤。
