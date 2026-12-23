# Native Markdown formatting, F1

The toolbar belongs to editable Source and Split, beside the Files/Outline workspace. It edits original Markdown through one Rune undo group. Heading/Paragraph, Bold, Italic, Strikethrough, Inline code, Bulleted list, Numbered list, Task and Quote are the only actions here. An incomplete or ambiguous structure is unchanged and reported. Inline commands accept a safe single-line selection or one clear word containing the caret. F6 focuses the native menu, and narrow windows keep the remaining real commands in the menu. F1 does not include Link/Image/Rule/Table/Math/Diagram, the preview floating toolbar or a second editor.

## Linux release gate

Run the locked exact workspace tests with `rune/tooling`, then run an ordinary application ELF on the target's verified Vulkan device:

```sh
python3 -B tests/verify-format-toolbar.py /path/to/nomder new-format-evidence
```

First run the same replay against the released Files baseline: it must stop at a missing Bold entry, not fail from a missing renderer or disk path. On the candidate verify exact source, before/after/undo/redo real preview pixels, BOM/CRLF once saved, temporary test files/private profile only, a 1440px capture, 580px narrow overflow, and Files interaction. Verify actual UI independently of standalone planner/undo/unit tests. Repeat Files/continuous reading routes, keyboard and selection, save/recovery, external conflict and dark/zoom regressions. F1 uses Rune's document-wide one-off undo-group snapshot and a Markdown parser check on explicit actions, not on selection or rendering; a 15MiB performance gate remains required before release. Do not infer physical-GPU or Windows evidence from a Linux software-Vulkan run.
