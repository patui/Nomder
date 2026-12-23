# 代码块单独换行：实现与 Linux 验收

普通代码块标题栏的 `Wrap` / `Scroll` 只切换本块的显示方式；默认仍为横向滚动。保留已有语言标签、折叠、原文无损复制与 diff 补丁复制；Mermaid 和 diff 的显示方式不受此按钮影响。复用 Rune Kit 的 `code_wrap`、`code_wrap_key` 与原生代码布局，不另做文本测量、解析或渲染。只有显示覆盖存在时才注册 wrap 回调，缓存键来自同一修订版本的覆盖集合。覆盖数限制 4096，修改正文、分页及休眠释放时清理，同一正文切换编辑模式重标记修订；不修改 Markdown 字节。

## 可复现验收

固定 Linux x86_64、Rust 1.100.1、相同 Rune B30 源锁与 Mesa 软件 Vulkan（非物理 GPU）。先对已发布 59cc412 的普通 Release 运行基线，验证原版代码和折叠可见，但新按钮缺失。候选代码 4 个产品文件，无 Rune/依赖变更。构建树 `e34a8f7a5c70832e4ca16d95b39b3aefe0452253`，普通 ELF SHA256 `3ea0c1f2575306a494f263a99a4714efd767109d95305f0de8d8b9e25c07944c`。之后仅增加/修正测试脚本，不修改二进制对应的产品文件。

```bash
cargo build --locked --release --bin nomder --features rune/tooling
cargo test --release --locked --features rune/tooling --workspace -- --test-threads=1
python3 tests/verify-code-wrap.py --binary target/release/nomder --out /tmp/nomder-wrap-light
python3 tests/verify-code-wrap.py --binary target/release/nomder --out /tmp/nomder-wrap-dark --theme dark --width 580
python3 tests/verify-code-wrap-windowed.py --binary target/release/nomder --out /tmp/nomder-wrap-windowed-light
python3 tests/verify-code-wrap-windowed.py --binary target/release/nomder --out /tmp/nomder-wrap-windowed-dark --theme dark
```

真实宽窗和实际设置选择深色的 580pt 窄窗均通过（像素确认深色）。第一块 wrap 高度增加、邻块保持原高度，切回 Scroll 恢复，Fold/Copy、两文档切换、未修改正文的模式切换保留覆盖，剪贴板全内容经编辑器粘贴验证（编辑器既有 CRLF 转 LF 行为不等于原始剪贴板字节）；原文件 SHA 不变。窗口化长文在尾部 Find 跳转、离开再挂载后保留 Wrap（111→311pt，重挂载仍为311pt），分栏重布局与真实像素验证通过。旧折叠脚本真实短文和长文通过。全工作区 361 项通过、0 失败、3 项预先标记的忽略；其中独立折叠/换行作用域、容量上限、Find、代码原样复制及横向滚动回归通过。

已知独立问题：大文档 Find 尾部后切换 Split 再 Preview，旧发布版和本版默认未换行模式的实际标题 Y 坐标同为 611→941→937.45，控件变为视口外，因此不是此补丁默认布局新引入的问题。换行时因重排同样需要重新 Find 命中。本用例明确重新定位，不以树中已挂载但不可见的节点冒充真实点击；另行修复模式切换时的阅读锚点，不在本补丁修改滚动架构。

## 独立默认预览内存门槛

使用完全相同的 500 KiB / 15 MiB 富 Markdown 语料、1024×640 视口及 Mesa 软件 Vulkan 驱动；每种语料先两次预检，再固定交替顺序五对进程。4/4 预检及 20/20 正式实际像素与源字节检查有效。由 `/proc` PSS 100 ms 采样，首次实际 PNG 后 2–6 秒的稳态中位数、启动至该窗口结束的峰值；双中位数差及配对差均在 max(16 MiB, 5%) 闸门内。

| 文档 | 峰值 PSS 旧→新（MiB） | 稳态 PSS 旧→新（MiB） |
|---|---:|---:|
| 500 KiB | 206.70 → 207.73 | 206.70 → 207.73 |
| 15 MiB | 504.73 → 503.88 | 502.27 → 502.89 |

结论：默认预览的内存非劣效验收通过；它不是硬件 GPU 测试，也不证明墙钟首屏提速或 350 MiB 目标达成。之前同版本首屏计时校准失败仍保留，不用于本项结论。
