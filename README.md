# Nomder 0.2.1 preview

A native Markdown workspace in Rust and Rune. No embedded web browser, server,
or AI dependency. The workspace layout is inspired by
[IntelliJ IDEA's Markdown editor](https://www.jetbrains.com/help/idea/markdown.html).

## Workspace

- Multiple file tabs with per-tab editor, split and preview modes. Preview is
  the initial mode; the three mode buttons are at the top right.
- Editable Markdown with syntax coloring, line numbers, undo/redo and a live
  side-by-side preview. Drag the divider to resize it.
- The **⋮** menu contains Open, New Tab, Save, Save As, Find, Show Outline,
  Reload from Disk, theme switching and Exit Nomder.
- Right-click a tab for Close Tab, Close Other Tabs, Close Tabs to the Right,
  Copy File Path and Show in File Manager. Batch close keeps unsaved tabs.
- Native CommonMark/GFM rendering with code highlighting, supported Mermaid
  diagrams and LaTeX. No automatic remote image downloads.
- UTF-8 Markdown and plain text; 16 MiB per file. Save is explicit. External
  changes do not silently replace a local draft.
- App icon: editable SVG, 256 px PNG wired into the running window, and a
  multi-size Windows ICO under `assets/`. Installer/executable icon resources
  are a separate packaging step.

**Keyboard:** Ctrl/Cmd+O opens and Ctrl/Cmd+N creates a tab. Ctrl/Cmd+S saves,
Ctrl/Cmd+Shift+S saves under a new filename. Ctrl/Cmd+W closes a tab, Ctrl+Tab
switches tabs, and Ctrl/Cmd+F searches the preview. F3 / Shift+F3 steps between
results; Ctrl/Cmd+R reloads without replacing a draft.

## Build

Install Git and Rust via rustup. On Linux install the system development package
for xkbcommon (e.g. `sudo apt install libxkbcommon-dev` on Debian), and
`libxkbcommon-x11-0` if using X11. The bootstrap scripts fetch the pinned Rune
commit `60cc4d6173295bc40ed772d48fe60587ee4b1669` without modifying its source.

Linux/macOS:

```sh
bash bootstrap.sh
./target/release/nomder Welcome.md
```

Windows PowerShell (Rust + native Visual Studio C++ build tools):

```powershell
.\bootstrap.ps1
.\target\release\nomder.exe Welcome.md
```

For Surface, confirm `rustc -vV` reports `aarch64-pc-windows-msvc` before
building. This preview was checked in cloud Linux x64, not on native Windows.

## Windows file associations

After building, keep nomder.exe and nomder.ico together. From the repository root,
run the following to put Nomder in the current user's **Open with** list for .md,
.markdown and .mdown. The script does not change the default editor.

    .\packaging\windows\Set-NomderFileAssociation.ps1 -Mode Register

Pass -Executable with an absolute path for a portable installation. To remove
the registration, run it with -Mode Unregister and the same executable path.
To open files by double-clicking, choose Nomder as the default in Windows.
The script does not register .txt files.

## Architecture and tests

See [architecture and dependency rules](docs/ARCHITECTURE.md) and
[verification results](TEST_REPORT.md) and the [full QA matrix](docs/QA_MATRIX.md).

```sh
cargo test --workspace --locked
cargo run --locked -- TEST_REPORT.md --script tests/preview.json --snap nomder.png --size 957x522
```

The pinned Rune and third-party components retain their own licenses.
