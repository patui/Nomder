# Window menus (#131, #218)

Each window owns a single document popover, either More or Recent Files. The
trigger and rows capture the rendered state. Every opening gets a distinct
serial, including after a close and reopen of the same kind. A valid selection
consumes that serial before running its command. A late dismissal cannot close
the next menu. Switching tabs or modes and entering a modal retire the old menu.

Escape returns focus to More without clearing a Find query underneath. Ctrl+E
(Cmd+E on macOS) toggles Recent Files. An outside primary press dismisses the
menu and is consumed by Rune's scrim. A subsequent press activates the control.
Windows keeps secondary-press retargeting. Exit still uses the same unsaved
changes guard. No change to document storage, undo, picker or rendering policy.

## Windows acceptance

Use a prepared isolated checkout and the task-specific Cargo target and profile.
For development builds on ARM64 use the local stack reservation described in
[the build guide](DEV_FAST_BUILDS.md) until #194 is resolved. From a clean commit:

```powershell
$env:CARGO_TARGET_DIR = Join-Path $PWD 'target'
$env:NOMDER_STATE_DIR = Join-Path $PWD 'target/menu-test-profile'
cargo test --workspace --locked --features rune/tooling -- --test-threads=1
cargo rustc --locked -p nomder --bin nomder --features rune/tooling -- -C link-arg=/STACK:16777216
py -3 -B tests/verify-window-menu.py --binary target/debug/nomder.exe --commit (git rev-parse HEAD) --out target/menu-evidence
```

Use a fresh output directory for each run. The native replay keeps screenshots,
the synthetic profile and a timestamped trace with binary identity. Check the
visible Exit row, handoff, focus, outside press, query, unchanged draft, disk
bytes and actual process result. Deterministic Rust tests also inject old
selections, duplicate actions and cross-window receipts.

The bounded local logger records `window_menu` opened/closed/refused transitions
with kind, opening serial and a fixed reason. A selection records consumption,
not completion of the command. `window_exit` reports deferral, cancellation
and an application quit request. Only the process exit proves termination.
No document data, paths or key payloads belong in these fields.
