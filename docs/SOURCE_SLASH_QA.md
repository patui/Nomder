# Source/Split slash insertion menu, stage 1

On a genuinely empty, unindented line in editable Source or Split, one
unmodified logical slash key leaves a literal / in the document and opens
a Rune Kit popup by the source caret. Shift is allowed for layouts that
need it to type /. Mouse or ↑/↓ and then Enter selects an action. Bare Enter
before a selection, Escape, blur, clicking out, continuing to type a path,
scrolling the document, or moving the caret dismisses without erasing the slash. The actual slash
keystroke is normal typing, including the ordinary autosave policy; the
popup itself adds no edit or write.

- First real actions: Horizontal rule, Link, Image, Heading 1 and Heading
  2. All use existing F1b or Format planners. There is no unimplemented
  table/diagram/WYSIWYG button. Existing Table actions still require a real
  editable cell and use their existing separate menu.
- A selected command replaces exactly the slash using one native source
  transaction, Undo restores the literal slash, and Redo restores the
  command. A Link/Image dialog retains the original slash until explicit
  Insert, including cancel, invalid value, and chooser-only interactions.
- An arm is created only for the actual text key before the native edit.
  The change must then be a matching revision/length, caret, document and
  model, with only the literal slash on the line. Paste, redo, reopening a
  document containing slash, selection/IME, and multi-caret events do not
  arm a popup. Earlier files, hidden forms and stale pointer callbacks
  cannot consume a newer trigger. No parser runs on ordinary non-slash
  typing. The shared 512 KiB explicit-command bound and top-level F1b
  proof reject unsupported blank lines (code, HTML, quotes, tables/lists,
  metadata, math), not just visibly fenced regions.
- There is no impact on Preview/disk-only/paged/continuous rendering, the
  edit cap, or image/link I/O policy. A separate localized-edit overlay
  needs its own source-target/revision proof and compatibility tests; this
  is a Source/Split insertion menu, not WYSIWYG or preview-side editing.

## Gates before merging

Run existing Linux workspace tests with and without table-structure-edit
on the exact locked product tree. Required cases include the new Runtime
tests for native caret/selection, Escape, path typing, code, exact owned
slash replacement, single undo/redo, F1b cancel/confirm, tab-switch
staleness, and unchanged source until the normal save policy. Keep existing
F1b source insertion, Table actions, Save/Conflict, Files, and History
regression gates. No per-keystroke extra layout snapshots should appear in
the source-typing benchmark when the menu is closed.

Use Release application ELFs with rune/tooling and the normal verified
Vulkan setup:

    python3 -B tests/verify-source-slash.py /path/to/frozen-f1b f1b-no-slash --baseline-red
    python3 -B tests/verify-source-slash.py /path/to/slash-candidate slash-wide
    python3 -B tests/verify-source-slash.py /path/to/slash-candidate slash-narrow --narrow-dark

The actual frozen baseline must still type the literal slash and expose
Format; the specific red is the missing popup. The candidate writes a real
popup screenshot, checks its geometry in both widths and covers Escape,
ordinary path continuation, paste, fenced code, Rule with undo/redo,
F1b link cancel and commit, and exact BOM/CRLF after explicit Save. The
fixtures are private synthetic files, with normal remote image loading
explicitly disabled. Linux software Vulkan is not Windows or physical GPU
acceptance.

## 2026-12-23 功能阶段实际验收

独立已发布 Files/Wrap 基线 `af0c0f5` 上整合 Format、Link/Image/Rule、Table 与 Slash，Release 代码树 `d2f2aa8413ab377e0b29b98884593d041db90918`，普通软件 Vulkan App ELF SHA256 `7723d07623dd38089578f81c8d7cc21b703073b401e456bd7cb9e357b4f492d8`。随后只修正测试截图的实际工作目录、深色设置及像素确认，不改产品文件。旧 F1b 真实字面 `/` 而无菜单红测通过；候选 1440pt Split、580pt 实际深色 Source 真帧通过，包含路径、代码、Paste、Escape、Undo/Redo、链接取消/确认及显式保存的 BOM/CRLF。功能开关打开的 workspace 393 项通过，关闭的 388 项通过，均 0 失败、3 既有忽略；格式、两次链接/图片、两次表格、单块换行、Files 七组整合真实回放全部通过。

本阶段按功能优先发布；`table-structure-edit` 保留现有 opt-in 构建特性，未改变 16 MiB 编辑保护。原来的专门首屏墙钟计时校准没有通过，不把功能验收当成性能测试通过，专项性能留到功能阶段之后。实际 Linux 软件 Vulkan 不替代 Windows/Surface 或物理 GPU 验收。
