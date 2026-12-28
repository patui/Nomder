# 本地快速开发构建

`dev-fast` 适合在同一工作树反复修改桌面应用。它继承 `dev`，只为 `nomder` 包启用 Rust 增量编译。Rune、`nomder-core` 和其他依赖保留默认开发配置。第一次编译仍须构建依赖，磁盘还要容纳增量缓存。一次性构建可直接用默认 `dev`。

## 使用

在任务专用工作树中准备锁定的 Rune 及补丁。下列示例把产物放在该工作树的 `target` 目录，最多同时运行两个 Cargo 作业。依赖尚未下载时需要网络。仅在需要回放时加 `--features rune/tooling`，比较时保持两边特性一致。

### Windows ARM64 · PowerShell

```powershell
.\bootstrap.ps1 -PrepareOnly
$env:CARGO_TARGET_DIR = Join-Path $PWD 'target/dev-fast-local'
$env:CARGO_BUILD_JOBS = '2'
cargo build --locked -p nomder --profile dev-fast --bin nomder
& "$env:CARGO_TARGET_DIR/dev-fast/nomder.exe"
```

Windows ARM64 MSVC 的未优化开发构建（`dev` 与 `dev-fast`）在链接 Nomder 时自动为主线程预留 16 MiB 地址空间，避免打开文档时发生 [#194](https://github.com/patui/Nomder/issues/194) 的栈溢出。初始提交量仍由链接器决定。Release 和其他目标的栈设置保持原样。切回普通开发构建时将目录改为 `target/dev-local`，配置改为 `--profile dev`，启动 `debug/nomder.exe`。

在干净的开发提交上用新的输出目录验收。以下命令先验证默认窗口，再用仅开启源码模式的独立配置验证编辑、自动保存和关闭。开启工具后用同样的样例验证手动保存。脚本只向自身启动的窗口发送消息，记录 PE 栈大小、构建号、程序摘要、退出码和事件名。使用英文键盘布局，运行时不要按修饰键。

```powershell
$rev = git rev-parse HEAD
$exe = "$env:CARGO_TARGET_DIR/dev-fast/nomder.exe"
$check = @('-B', 'tests/verify-windows-dev-stack.py', '--binary', $exe, '--commit', $rev, '--reserve', '16777216')
py -3 @check --out target/check-startup
py -3 @check --out target/check-edit --source
cargo build --locked -p nomder --profile dev-fast --features rune/tooling --bin nomder
py -3 @check --out target/check-inspector --tooling
```

### Linux · Bash

```bash
bash bootstrap.sh --prepare-only
export CARGO_TARGET_DIR="$PWD/target/dev-fast-local"
export CARGO_BUILD_JOBS=2
cargo build --locked -p nomder --profile dev-fast --bin nomder
"$CARGO_TARGET_DIR/dev-fast/nomder"
```

回退时另设当前工作树内的 `target/dev-local`，省略 `--profile dev-fast`，运行 `debug/nomder`。Linux 命令供仓库所有者验证。

## 比较方法

下方实测保留了当时使用的显式链接参数，当前构建已自动设置。复现原测量时使用同一提交和工具链，在各自空的目标目录依次构建，复用已下载的依赖。两组都使用下列命令，把 `<profile>` 分别替换为 `dev-fast` 和 `dev`。

```text
cargo rustc -p nomder --locked --offline --profile <profile> --features rune/tooling --bin nomder -- -C link-arg=/STACK:16777216
```

先冷构建，再无改动重建。在干净的临时工作树内将 `crates/nomder-app/src/ui/settings_layout.rs` 的 Appearance 标签加上 ` profile trial`，重建后逐字节恢复原文件并再建一次。确认工作树干净且启动日志中的构建号对应提交。单独测量每一步的墙钟时间，约每 220 毫秒采样一次 Cargo 进程树中编译和链接进程的工作集总和。共享页可能重复计数，短峰值可能漏采。目标目录按文件逻辑长度求和，含可执行文件，硬链接可能重复计数。

## Windows ARM64 实测

测试提交 `c76809f198e448780036f740efcd1c7ddf4359a5`，Rust 1.100.1，两个作业。各做一次冷构建。三轮小改动和恢复交替安排两种配置的先后次序，重复使用各自的目标目录。表中多次测量的耗时取中位数，工作集取测得的最大值。

| 操作 | dev 耗时 | dev-fast 耗时 | dev 峰值工作集 | dev-fast 峰值工作集 |
| --- | ---: | ---: | ---: | ---: |
| 空目录构建 | 164.01 s | 195.03 s | 2780 MiB | 2340 MiB |
| 冷构建后立即无改动重建 | 2.35 s | 2.15 s | 84 MiB | 84 MiB |
| 改动应用标签，3 次 | 16.65 s | 11.86 s | 1967 MiB | 1928 MiB |
| 恢复原文件，3 次 | 15.10 s | 10.63 s | 1960 MiB | 1924 MiB |

本机小改动的中位耗时减少约 29%。冷构建多用约 31 秒，目录从 1732 MiB 增至 1844 MiB。冷构建先测 `dev-fast`，没有清空系统文件缓存，单次结果不能说明其他机器的冷启动成本。两次跨轮重建时，源码虽已恢复，Cargo 仍重新编译了应用。此时 `dev` 用时 15.19、14.29 秒，`dev-fast` 用时 17.51、10.82 秒。即时无改动重建的耗时不能代表这种情况。

两种开发产物均在真实 Rune 窗口打开合成文档，粘贴中文与表情符号，保存、撤销、重做并正常退出。三次保存的磁盘字节分别与改动、原文和重做结果一致。

不同任务不得共用构建产物、可变配置或测试状态。构建 Release 时使用独立目录和原有锁定构建、原生验收流程。开发版本的时间、日志和回放只能用于对应的开发版本。
