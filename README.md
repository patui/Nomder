# Nomder 0.1.0

A lightweight native Markdown reader in Rust and Rune. No embedded web browser, no server and no AI dependency.

## Scope

- Read-only UTF-8 Markdown; multiple tabs, file picker, drag-and-drop and command-line paths.
- CommonMark/GFM rendering from Rune Kit; syntax highlighting, supported Mermaid and LaTeX formulas.
- Document outline, rendered-text search, light/dark theme, reload and periodic file-change check.
- Local images under the document's directory only; no automatic remote image downloads.
- HTTP(S) links open in the system browser only when clicked.
- Ctrl/Cmd+O to open, Ctrl/Cmd+F to find, Ctrl/Cmd+W to close a tab, Ctrl/Cmd+R to reload, F3 / Shift+F3 to find next/previous.

Not an editor, knowledge base, or PDF exporter. Inline HTML and complete dialect compatibility are not promised. Current file size limit: 16 MiB. Native platform validation is required before a wider release.

## Build

Install Git and Rust via rustup. On Linux install the system development package for xkbcommon (e.g. `sudo apt install libxkbcommon-dev` on Debian), and the X11 runtime library `libxkbcommon-x11-0` if using X11.

Rune is pre-release. Rather than following a moving branch, the bootstrap scripts fetch commit `60cc4d6173295bc40ed772d48fe60587ee4b1669` from https://github.com/anomalyco/rune. No source is patched. Run from the repository root:

Linux/macOS:
```sh
./bootstrap.sh
./target/release/nomder Welcome.md
```

Windows (PowerShell, native target toolchain with VS C++ build tools):
```powershell
.\bootstrap.ps1
.\target\release\nomder.exe Welcome.md
```

For Surface ARM64, install a native ARM64 Rust/MSVC toolchain and confirm `rustc -vV` reports `aarch64-pc-windows-msvc`; do not treat an emulated x64 build as native validation.

## Tests

After fetching the pinned dependency:
```sh
cargo test --locked
cargo run --locked -- --snap nomder.png --size 1100x780
```

Use sample `Welcome.md` to test headings, code, table, diagrams, math and Chinese text. Try opening two distinct files, closing tabs, clicking outline items, and modifying an open document from another editor.

The pinned Rune and third-party components retain their own licenses. This prototype has not been published to GitHub.
