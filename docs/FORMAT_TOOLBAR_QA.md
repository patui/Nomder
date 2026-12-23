# Native Markdown formatting, F1

The toolbar belongs to editable Source and Split, beside the Files/Outline workspace. It edits original Markdown through one Rune undo group. Heading/Paragraph, Bold, Italic, Strikethrough, Inline code, Bulleted list, Numbered list, Task and Quote are the only actions here. An incomplete or ambiguous structure is unchanged and reported. Inline commands accept a safe single-line selection or one clear word containing the caret. F6 focuses the native menu, and narrow windows keep the remaining real commands in the menu. F1 does not include Link/Image/Rule/Table/Math/Diagram, the preview floating toolbar or a second editor.

## Linux release gate

Run the locked exact workspace tests with `rune/tooling`, then run an ordinary application ELF on the target's verified Vulkan device:

```sh
python3 -B tests/verify-format-toolbar.py /path/to/nomder new-format-evidence
```

First run the same replay against the released Files baseline: it must stop at a missing Bold entry, not fail from a missing renderer or disk path. On the candidate verify exact source, before/after/undo/redo real preview pixels, BOM/CRLF once saved, temporary test files/private profile only, a 1440px capture, 580px narrow overflow, and Files interaction. Verify actual UI independently of standalone planner/undo/unit tests. Repeat Files/continuous reading routes, keyboard and selection, save/recovery, external conflict and dark/zoom regressions. F1 uses Rune's document-wide one-off undo-group snapshot and a Markdown parser check on explicit actions, not on selection or rendering; the 15 MiB Source performance gate is tracked separately and must not be described as passed by these functional tests. Do not infer physical-GPU or Windows evidence from a Linux software-Vulkan run.


## Professional toolbar, compact native icon stage (2026-12-23)

The app now groups supported direct commands with compact 29×29 point original SVG glyphs on the unified neutral chrome. H has a dedicated native heading dropdown; Rule, Link and Image are direct buttons reusing the existing parser-proven transactions and modal/file-picker path. More remains an accessible, keyboard-focusable command fallback, including omitted actions at narrower widths. The toolbar can be collapsed to icons and is absent in Preview, paged and continuous read-only reading. In Source/Split only, the collapsed document-local Outline control lives at the left of the formatting toolbar, avoiding obstruction of the source gutter; the Preview control remains in the document margin. Expanded Outline and Files remain independent.

Exact ordinary Linux Release candidate: `7ae8dc3fb1941aeccccbc2540165fedeb4fb07562e4a77258a53cd73d6c22bb6`. Actual wide light/dark tests exercised heading selection, direct Link/Image/Rule, undo, unchanged disk bytes, read-mode visibility, native menu fallback and the unobstructed source gutter. The existing wide/narrow Format keyboard and pixel tests, virtual Outline shortcut, document-local Outline visual tests, and Files dark/narrow/18 MiB continuous return also passed. Full default workspace 406 passed, 0 failed, 3 existing skips. This is a supported-action UI slice, not all Youdao syntax: additional source insertion functions require their own parser and rendered acceptance; unsupported raw HTML or nonstandard highlight/underline buttons are deliberately not faked. Performance investigations remain after functional work.

```sh
python3 -B tests/verify-toolbar-design.py --binary /path/to/nomder --out toolbar-design-evidence
```

Opt-in table structure workspace: 411 passed, 0 failed, 3 existing skips; default feature policy unchanged. Existing real wide and narrow dark insertion flows preserved one-step Rule undo/redo, byte-exact Cancel, local picker confirm-only, actual rendered image pixels, and exact BOM/CRLF Save.

## Professional toolbar, block templates and checked tasks

The wider toolbar shows separate empty/checked task glyphs and real code block, table, math and Mermaid controls. At narrower widths every command remains reachable from More, including F6/Enter. Block commands require one caret on an otherwise blank line outside protected Markdown contexts; the bounded planner proves an independently parsed block, inserts only the template and necessary line breaks, preserves LF/CRLF and neighboring source, and selects an editable placeholder. The existing undo transaction and save/conflict guard are shared; these insertions never write the source file themselves. The explicit checked-task command keeps existing bullet markers and does not toggle completed items back to open.

```sh
python3 -B tests/verify-toolbar-templates.py --binary /path/to/nomder --out toolbar-template-evidence
```

The ordinary Release application uses the native Rune code fence, display math, Mermaid and GFM table renderers; the actual Split replay checks source, actual rendered nodes and captured pixels, one-step undo and unchanged original bytes. The 580px dark replay invokes More through F6/Enter and inserts/undoes math with every new command available. The actual math frame shows typeset x², not literal dollar signs. The Source editor selects the first editable template field. Table insertion does not enable the opt-in table structure editing feature.

The pinned Rune Kit Markdown parser only enables strikethrough, tables and task lists in its CommonMark option set; Nomder intentionally sets `html_as_text(true)`. There is no native underline/highlight dialect in that parser, so HTML markup or fake highlight/underline commands are not injected. Those extensions require an independent safe source/span/render/copy design.

Stage-two exact ordinary ELF: `ee12d3b34528d3a8e77a0d036ff3ca91f0ce08df29de3a6d8636f74febddc18c`. Linux default workspace 409 passed / 0 failed / 3 prior skips; table opt-in 414 passed / 0 failed / 3 prior skips. Existing real toolbar design, wide/narrow keyboard, wide/narrow insertion, virtual and document Outline, Files dark/narrow/18 MiB return replays also passed.
