# Nomder 持续改进手册：一次只证明一件事

这里的 RSI 指**项目改进循环**：用已复现的问题提出一个假设，做一处可回退的改动，检验它是否真的更好，再把结果留给下一轮。不改 AI 模型，不让脚本自行修改、运行候选代码、上传或发布。不改当前编辑上限，不做 PDF 导出或 SWR。

## 每轮怎么推进

| 步骤 | 要留下的证据 |
|---|---|
| 1. 定基线 | 问题、最短复现路径、`git rev-parse HEAD`、测量脚本版本、现有指标原值。先判断是正确性问题还是性能问题。 |
| 2. 定验收再改 | 一个假设、一个主指标、两项以上防退化指标；固定样本摘要、测试命令、环境、轮数和阈值。用 `sha256sum plan.json` 记录计划摘要，不在出结果后修改计划。 |
| 3. 隔离改动 | 短分支/独立 worktree，候选提交必须可单独放弃。并行跑互不影响的排查和正确性复测；同机性能 A/B 不并行，不共用测量期的编译任务。 |
| 4. 验证并对照 | P0 加该问题的回归用例先全绿；再启动真实 Release 应用进行单机 A/B。每个样本记录矩形图或日志等原始证据。失败、超时、无设备、行为改变不删样本，写明原因。 |
| 5. 决定 | 只向项目维护者提交“可审查候选”，不是自动合并。保留修改、放弃或待验证的结论、原始对照和下一项优先任务。按变更粒度回退，不重写历史。 |

同一问题默认最多 **3 个候选、每个 1 次完整试验**，每次先预算 60 分钟的 P0 和最多 1 次、至多 60 分钟的 A/B。只能针对明确的环境故障重跑整轮，原轮日志仍保留；不给几个慢样本补测洗掉。触发上限、缺可用 GPU、连续复现失败或语义有退化，就停该支线并汇报证据和阻塞，继续不依赖它的工作。通过本地技术验收不等于有推送权限，也不等于可以发布。

进度写成“基线已复现 / 候选改动完成 / P0 与专项通过 / 硬件性能待验 / 已审查”中的当前一步，并附提交 ID、关键数据和下一步。用现有项目进度、PR 或验收报告承载即可，不另建服务。

## 正确性入口：复用正在准备的 P0

本手册以源码基线 `437781fd2051892bda110532fe54060af60be1ea` 和配套 Linux P0 候选为起点。P0 候选还未由本包合并或触发 Actions。它运行锁定依赖的工作区测试，然后用真实可执行文件做离线无头回放。CI 尚未启用时可以本地跑同一组命令，保留退出状态和提交号，不把它称为 GitHub CI 绿灯。

```sh
bash bootstrap.sh --prepare-only
cargo test --workspace --locked --features rune/tooling -- --test-threads=1
cargo build --locked --features rune/tooling --bin nomder
export CARGO_NET_OFFLINE=true NOMDER_REMOTE_IMAGES=0
timeout 900s python3 tests/verify-ui.py target/debug/nomder
timeout 480s python3 tests/verify-untitled-close.py target/debug/nomder
timeout 420s python3 tests/verify-disk-large.py target/debug/nomder --mib 32
```

专项测试在改代码前先用旧版跑出失败，再对同一行为运行候选。**无头验收可以证明基本行为，不能证明物理 GPU、系统交互或 Surface 真机效果。** 不适用跑分的正确性修复，用 P0 + 专项前后对照，别为了进入性能门槛制造数字。

| 下一轮候选 | 最低验收口径 |
|---|---|
| 会话与草稿（正确性） | 63/64/65 个标签的顺序、活动标签、固定状态与位置；尚开草稿恢复、主动关闭的草稿不复活；暂时失联的原稿不覆盖、不丢记录。 |
| 32/256 MiB 只读查找（功能和性能分开） | 开首屏、跳末页，首/中/末命中、无匹配和取消均正确；前后文件摘要相同；不改现有编辑上限。若做性能门槛，先在同等只读展示下选一个主指标，例如 256 MiB 冷进程查找 PSS 峰值；32 MiB 首屏及 256 MiB 响应时间作护栏。 |
| 富文档首屏（性能样例） | 固定 256 KiB 与 8 MiB 本地样本，正文、正文滚动和末尾的表格／代码均正确。例：8 MiB 首次可读正文至少快 10%，用各对中较保守的观测边界判定；首屏、滚动或 PSS 护栏中位数最多慢 5%，且单对不超 20%。这些是预设验收线，不是已测结果。 |

## 可选的对照门槛：先做运算，不建跑分平台

`gate.py` 是标准库 Python 工具。它只读两个显式输入文件，校验记录并打印决定，不执行外部程序，也不读取记录里的路径或 URL。适用于 **Nomder → Nomder** 同机对照；mdpeek 使用现有工具包自己的对照协议。可复用其 256 KiB / 8 MiB 公开生成样本、首尾截图、`result.json` 和内存记录，不能把 mdpeek 或历史测试结果塞进本 gate 充当 Nomder 基线。

1. 以 `example-plan.json` 为样板，填写实际条件、工具版本和样本摘要。记录确切的 Release 构建配方（平台工具链、Cargo 锁、上游依赖、profile、环境及启用特性），以及实际渲染适配器与驱动。共同构建配方一致；若候选本身恰好改变编译参数、引擎版本或依赖，须另立“构建/依赖变更”实验，不能混入一般代码 A/B。
2. 测量前另行留存计划 SHA-256。每个样本按 **A/B、B/A、A/B、B/A** 交替，默认 8 对，每次新进程、OS 文件缓存热，别把它说成操作系统冷启动。每对使用同一样本摘要、硬件、版本可查的 Release 二进制，锁定 DPI/主题/字体/视口，不能把可编辑/富预览换成不同口径。PSS 检查须覆盖完整应用进程树；无法确认时不报过线。没有物理 GPU 时只给功能验收，不填硬件分。
3. 从原始记录建立 ledger；每次都保留 `evidence_ref`，在同一小账本内两侧 build/environment 与计划相同，`quality.commit` 必须是候选提交。由运行者核对结果：`complete_output` 表示正文至末尾的完整渲染或对应完整结果，同时核对原文未改、前后行为同等、确是硬件 GPU。所有失败也要保留在原始日志中。`proof` 和 `quality` 是实测记录人签认的判断，不是脚本自行验证的硬件或测试证明。
4. 数值给 `[观察下界, 观察上界]`，正数且单位由名显式表达；确为单值的采样峰值可记为 `[x, x]`，那是“采样到的峰值”，不是真实峰值上界。门槛按候选上界除基准下界，主指标至少四分之三配对过线且不许出现超界慢样本，护栏看配对比值的中位数及最差一对。不把观测区间当统计置信区间，也不把滚轮命令至画面变化当 FPS。结果保留逐对值，不按单轮胜负宣布提升。

```sh
python3 -m unittest -v
python3 gate.py plan.json ledger.json --locked-plan-sha256 <测量前记录的摘要>
```

退出码 `0`：有审查价值，仍需看源记录；`1`：完整但没有同时满足预定主指标与护栏；`2`：不可比、缺证据或规则不符。脚本不会推送、创建 PR 或替代 P0。

### Ledger 记录约定

顶层是 `plan_sha256`、`baseline`、`candidate`、`quality`、`trials`。两侧对象字段为 `commit`（完整 40 位 Git SHA）、`artifact_sha256`（实际量测可执行文件摘要）、`conditions`（原样填计划里的条件）。`quality` 字段为 `commit`、`run_ref`（本地日志或 CI 工作链接的证据标识）、`targeted_ref` 和下列 `checks`：

```json
{"workspace_locked":"pass","ui_replay":"pass","untitled_close":"pass","disk_large_32mib":"pass","targeted":"pass"}
```

`trials` 按每种 workload 的实际发生顺序记录，每条对象包含：

| 字段 | 说明 |
|---|---|
| `workload`, `pair`, `side`, `status` | 计划 ID、从 1 数起的对号、`baseline` 或 `candidate`、实际状态。只有 `pass` 有资格参与。 |
| `artifact_sha256`, `fixture_sha256`, `mode` | 本次实际的可执行文件及样本摘要，以及 `rich_preview`、`disk_readonly` 或 `editor`。 |
| `evidence_ref` | 本次原始结果/截图的记录标识，不走网络、不由脚本打开。 |
| `proof` | `complete_output`、`same_behavior`、`input_unchanged`、`hardware_gpu` 均须显式为 `true`；测 `peak_pss_mib` 时还需 `full_process_memory`。 |
| `metrics` | 对应 workload 预先列出的指标名，每项填 `[下界, 上界]`。 |

保留完整台账和原始日志，真实业务文档、访问令牌、用户路径不进公开报告。本包只用合成数据验证门槛，不含新的 Nomder 实机分数。
