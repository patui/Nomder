# Native Source/Split Table actions candidate (not accepted, source-only)

This patch depends on **exact F1 v4** built tree 0a092fcfb12e52ccb0d88fcf65db4695c7ad10d0
on 59cc412, plus the separately verified T1a pure planner. The opt-in application
feature table-structure-edit is off by default. It adds no Cargo dependency and
does not change Cargo.lock, any Rune source lock, bootstrap, or shared code outside
the isolated patch. **A normal prepared Rune checkout cannot compile this feature
without the separate T1a raw and T1b Kit proof adapters.** Rebase them onto the
actually accepted Rune head (including pending Source/Alerts work), write exact
lock entries for all adapter files and prove bootstrap/upgrade before shipping.
F1 itself is unpublished and remains a prerequisite independently; do not publish
F1 or a Rune lock simply to enable this experiment.

The feature adds a genuine Table actions trigger to the opt-in F1 Source toolbar;
Shift+F10 opens the same native menu when Source/Split is active. No preview
cell mutation, local paragraph rich editing, arbitrary dragging, or whole-file
Markdown serialization. This is **not** the concept's preview-side table floating
controls: the preview remains a renderer, and the validated Source cell selects
the action's row and column.

- Add or insert body rows, delete a body row, move a body row one step; titles and
  delimiters never move as body rows. Insert, remove, or move a column one step;
  moves include the original delimiter alignment text. Four alignment settings
  change only the selected delimiter syntax. No action mutates a true ragged
  table containing unrendered additional cells. Action-side caps and closed
  state recheck the same plain TextEdit ID/revision, selection generation,
  document path/mode, raw source and native caret. Open menus are invalidated
  on tab switches, mode changes, source mutations and Settings/History entry.
- A column deletion requires a separate native confirmation tied to that exact
  selection; cancelled, disabled or stale callbacks do not edit an original.
  The range-only splice uses one plain TextEdit undo_group and F1's existing
  preview/Find/edit notification path. BOM stays metadata; move rows leave
  LF/CRLF terminals at their physical positions. Saving never bypasses the
  existing conflict check and no action writes disk directly.
- Only explicit invocations inspect structure. The initial source budget is
  512 KiB to avoid performing a cold, synchronous block scan of a multi-MiB
  edit buffer; the ordinary Source editor remains usable through its existing
  limit. Search ordinary and refreshed preview stays untouched; preview reuse
  opts into the existing verified snapshot, not a new permanent AST owner.
  Nested/ambiguous, oversized, external-conflict, IME, stale source or read-only
  state refuses the edit; when Kit's math preprocessing changes bytes, the
  conservative authority also refuses. Read-only pages have no tool.

## Validation gates (not run in this turn)

1. Apply both Rune adapters in a separate checkout before building the opt-in
   Linux product. Compare exact actual F1 v4 (baseline, no table button) with
   the frozen combined source tree. Existing F1 regression must pass even
   with this opt-in disabled. Run direct T1a Rune/byte tests first, and new
   adjacent-move and double-guard cases. Test true no-op repeated identical rows.
2. Build/run locked Linux workspace + targeted table Runtime tests and Rune
   Kit proof tests (ordinary/leading whitespace/forward selection, nested
   negative, same revision, math masked, cached/windowed Kit agreement).
3. Build an exact Release with rune/tooling,table-structure-edit. Run
   verify-source-menu.py --red against F1 and then candidate at 1020/light
   and 580/dark. Require a readable pre-state, actual presented menu/pixels,
   Source changes, native Ctrl/Cmd Undo/Redo, cancelled delete and regular Save
   with exact prior BOM/CRLF. Keep timing separate.
4. Before enabling by default, cover save/autosave on/off under same-length
   and late external edits; hard-stop draft/History recovery and exact Undo
   cursor/selection; 512 KiB/16 MiB and paged/continuous no-controls; real
   rendered tables, Find/Outline through position updates, and quiet
   non-regression on no-command 500 KiB/15 MiB. Source-only fixtures and
   compile-only results are not hardware/Windows nor shipping acceptance.

Deferred: preview-side Add Row, cell hover, rich cell editing, WYSIWYG, or
unlocking disk-backed/huge documents. Reuse this command if a future true
preview entry gets matching source proof, never infer a write from a row key.
