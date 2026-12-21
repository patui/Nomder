# Windows 启动后滚动卡顿

本报告记录这一个问题。测量来自本机 Windows 10 x64、Intel HD Graphics 530、Release 构建。用户反馈：按当前策略启动后立刻滚动预览，页面会卡一下。

## 现象

窗口先用 CPU 画出首帧并显示，GPU 在后台交接。打开后马上滚动时，前一段滚动间隔大约 34 ms，仍能跟上。GPU 接手后不久，画面会停大约 0.7 到 0.9 秒，然后才继续滚动。

## 当前策略

Windows（含 ARM64 与 x64）使用 `cpu_first(Auto)` 和 `resize_sync(On)`。首帧不等 GPU。交接过程由 `patches/rune-startup-handover.patch` 调整：滚动或拖边框期间不强制切到 GPU，后台线程先等 pinned 管线就绪，交接前拖边框也保留旧像素。

## 修复前测量

同一份 Release `nomder.exe`，隔离状态目录，长 Markdown 文档。滚动时每 12 ms 发送一次滚轮，用预览区域像素变化计算帧间隔。`RUNE_GPU_LOG=1` 下，`surface draws with` 视为 GPU 表面就绪。

| 配置 | 首帧 | GPU 就绪 | 交接前滚动 | 交接后滚动 |
| --- | ---: | ---: | --- | --- |
| 当前默认，第一次 | 1168 ms | 2612 ms | 中位 34 ms，最长 51 ms | 中位 33 ms，出现一次 851 ms 停顿 |
| 当前默认，复测 | 1174 ms | 2530 ms | 中位 34 ms，最长 56 ms | 中位 33 ms，出现一次 701 ms 停顿 |
| 当前默认，再测 | 1231 ms | 2580 ms | 中位 34 ms，最长 50 ms | 中位 34 ms，出现一次 686 ms 停顿 |
| `RUNE_RESIZE_SYNC=0` | 1300 ms | 2915 ms | 中位 33 ms，最长 52 ms | 中位 33 ms，出现一次 901 ms 停顿 |
| `RUNE_CPU_FIRST=0` | 3127 ms | 3261 ms | 窗口显示前 GPU 已就绪 | 中位 34 ms，最长 52 ms，无这次停顿 |

更早的首帧对照，每种配置预热 1 次后再跑 5 次，首帧从进程启动算到窗口取消遮罩并出现内容：

| 配置 | 中位首帧 |
| --- | ---: |
| `cpu_first=auto`，`resize_sync=0` | 1213 ms |
| 只关 CPU 首帧 | 2963 ms |
| 只开同步缩放 | 1134 ms |
| 当时的 GPU 首帧默认 | 3243 ms |

CPU 首帧加同步缩放时，首帧中位 1149 ms，GPU 交接中位 2595 ms，中间空窗大约 1.5 秒。启动后约 2.5 秒拖边框尚未进入同步路径；约 4.5 秒再拖，才进入同步路径。

## 分段计时

清掉临时 `[diag]` 打印后，用 `RUNE_STARTUP_SPANS=1` 和 `RUNE_GPU_LOG=1` 复现启动后立刻滚动。一次复现里，画面停顿 868 ms。同一轮的启动分段是：

| 步骤 | 耗时 |
| --- | ---: |
| `startup.gpu.handover_frame` | 6.8 ms |
| `startup.gpu.ready.2` | 2.3 ms |
| `gpu.window.warmed` 到 `gpu.window.deferred` | 同一次唤醒 |
| `gpu.window.deferred` 到 `gpu.window.ready` | 1000 ms |

`gpu.window.deferred` 说明 GPU 已经就绪，但当时视图仍在动。满 1 秒 `QUIET_WAIT` 后，即使滚轮还在继续，交接仍被强制开始。交接帧本身只有几毫秒，0.7 到 0.9 秒停顿不在 `gpu_draws_same_frame` 或 `hand_over_if_done` 里，而在强制交接之后。

## 修复

补丁只改被这次计时证实的路径，并补上交接前拖边框缺少的旧像素保留：

- 非紧急交接在视图仍在动，或还有待处理输入时，不再因为 `QUIET_WAIT` 满 1 秒就强切 GPU。
- `rune-gpu-window` 的 `prepare` 一开始就调用 `unidle_d3d_threads_soon()`，并在后台完成 `start_pinned` / `wait_pinned` 后再上报就绪。
- `HandingOver` 期间如果正在拖边框，暂停交接，避免拖到一半从 GDI 切到 DirectComposition。
- 已开启同步缩放的窗口，在 `in_size_move` 期间返回 `WVR_VALIDRECTS`，交接前的 CPU 阶段也保留旧像素。

Nomder 仍使用 `cpu_first(Auto)` 和 `resize_sync(On)`，没有退回等 GPU 画完再显示窗口。

## 修复后复测

本机 x64 Release，同一套滚动脚本。三次连续滚动：

| 次数 | 首帧 | GPU 表面就绪 | 交接前滚动 | 交接后滚动 |
| --- | ---: | ---: | --- | --- |
| 1 | 1343 ms | 2740 ms | 中位 34 ms，最长 59 ms | 中位 33 ms，最长 50 ms |
| 2 | 1174 ms | 2703 ms | 中位 34 ms，最长 57 ms | 中位 34 ms，最长 51 ms |
| 3 | 1259 ms | 2908 ms | 中位 34 ms，最长 52 ms | 中位 33 ms，最长 52 ms |

单独测首帧 3 次：1231 ms、1225 ms、1213 ms，中位 1225 ms。

启动后约 1.2 秒、2.5 秒、4.5 秒分别拖四边。右、左、下、上都能拉大窗口。上边缘拖动时顶边黑色像素为 0。右边缘拖动时右侧黑色像素为 0。左、下边缘拖动时自动采样到 3 到 4 像素深色边，截图里是窗口边框，预览内容铺满客户区，没有原来那种大块露黑。

## 结论

- 修复前的卡顿发生在 CPU 向 GPU 交接之后。关掉 `RUNE_RESIZE_SYNC` 后，交接后的长停顿仍然出现。
- 分段计时确认：滚动中 GPU 就绪后会被 `QUIET_WAIT` 强制交接；交接帧本身只有约 7 ms。
- 修复后，启动后立刻滚动不再出现 0.7 到 0.9 秒停顿。三次复测的最长帧间隔是 59 ms。
- 首帧仍走 CPU，中位约 1.2 秒。
- 交接前、交接中、交接后拖边框，本机 x64 没有再出现大块露黑。
- ARM64 使用同一套 Windows 策略。本报告的滚动和拖边框数字只来自这台 x64 机器，没有 ARM 实机复测。

## 源码分析（修复前）

> 以下为修复前的源码排查。后来用 `RUNE_STARTUP_SPANS=1` 拆出了停顿位置，见上文「分段计时」。

1. **后台 GPU 设备预热已存在，但未覆盖真正耗时的阶段**
   - `deps/rune/crates/rune-host/src/window/event_loop.rs:202` 在事件循环启动前已调用 `prewarm_gpu_for(config.cpu_first)`（→ `deps/rune/crates/rune-host/src/render/warm.rs:504`），提前在后台创建 `Gpu` 与 `WarmRenderer`（`8×8` clear pass）。
   - `RUNE_GPU_LOG=1` 打印的 `surface draws with`（`deps/rune/crates/rune-host/src/render/surface_setup.rs:625`）位于后台线程 `prepare` 调用 `Gpu::for_surface_setup`（`deps/rune/crates/rune-host/src/window/win32/handover/thread.rs:222`）阶段，**早于**真正的交接完成。其后仍需执行：
     - 后台：`warm_frame_prepared`（`handover/thread.rs:245`）
     - 主线程：`gpu_ready` → `gpu_draws_same_frame` → `hand_over_if_done`（`handover/host.rs:172-562`）→ 第一帧 `SurfaceMode::Handed` GPU 绘制。

2. **`warm_frame_prepared` 未真正预热首帧管线与文本/图片路径**
   - `deps/rune/crates/rune-host/src/window/warm_frame.rs:53-141` 使用 `<= 8×8` 离屏目标与空 `Atlas::new()`，并将 `Kind::Image`、`Kind::Effect`、`Kind::BackdropBlur` 改写为 `KIND_RECT`、把 `Kind::Glyph` 的 `params[2]` 清零。
   - `HandingOver` 期间设了 `set_retain_cpu_for_handover(true)`（`handover/host.rs:238`），将 `OutlineStore` 保持在 `Support::MasksOnly`；直到 `hand_over_if_done`（`handover/host.rs:505-552`）才切回 `false`、调用 `warm_effects` 和 `attach_text`，触发首帧完整的 GPU 轮廓/文字/图片路径。
   - `start_pinned`（`deps/rune/crates/rune-render-core/src/variant/pinned.rs:295-330`）在 `!first_frame_submitted() && prepare_seq > 0` 时推迟编译，且后台线程优先级为 `THREAD_PRIORITY_BELOW_NORMAL`。
   - `unidle_d3d_threads_soon()`（`handover/host.rs:303`、`515`）到 `gpu_ready` / `hand_over_if_done` 才调用，此前 D3D12 后台编译线程保持 Idle 优先级。
   - `deps/rune/crates/rune-host/src/window/win32/cpu_frame/backend.rs:30-54` 中，当 `done.is_some()` 且当前轮次无 `has_pending_input()` 时，CPU 绘制直接 `return Gate::Skip` 等待 GPU 完成；若此时来新输入，则会清除 `done`、置 `paused = true` 并重试。

3. **持续滚动时交接仍会被强行触发**
   - `deps/rune/crates/rune-host/src/window/win32/handover.rs:207-215`、`304` 将 `QUIET_WAIT` 固定为 `1s`。即使 `animating == true`，满 1 秒后 `watch_handover`（`handover/host.rs:637`）仍会强制调用 `self.gpu_ready()`，在滚动中途切入 GPU 交接。

4. **交接前拖边框露黑的原因**
   - `deps/rune/crates/rune-host/src/window/win32/resize_sync/events.rs:37-43` 要求 `SurfaceMode::Handed` 且 `d3d12_live`，交接前的约 1.5 s 空窗期内 `resize_sync` 不介入。
   - Nomder 使用 `.titlebar(...own_frame(true))`，在 `deps/rune/crates/rune-host/src/platform/win32/frame/procedure.rs:50-74` 中：`WM_ERASEBKGND` 始终返回 `1`（抑制背景擦除），而 `WVR_VALIDRECTS` 仅在 `dpi_drag::wants_valid_rects(hwnd)` 为真时返回——该标记目前只在交接后的 `resize_sync` 中开启。因此在 `SurfaceMode::Cpu` 阶段拖边框缺少 `WVR_VALIDRECTS` 锚定旧像素，新露出的条带又禁止擦除，容易露黑。
   - 此外，`resize_sync/machine.rs:308` 在拖拽过程中收到 `Event::Handover` 会重置为 `Idle`；若交接恰好落在拖拽中途，存在切路径闪黑的风险。
