# Editor replay contracts

For current acceptance, run the scripts from the tested checkout against an
isolated build of the same revision. Give each run a fresh output and state
directory. Keep the executable SHA-256, build version, effective window/backend
and command with its result. A software-Vulkan run is not a physical-window,
hardware or system-IME result.

| Area | Current replay | What must hold |
| --- | --- | --- |
| Toolbar | `verify-toolbar-templates.py`, `verify-caret-context-matrix.py` | Opening the grid doesn't edit the document. Selecting a size inserts the corresponding blank Markdown table in one undoable edit. Protected caret contexts remain unchanged. |
| Selection and clipboard | `verify-live-edit.py`, `verify-live-delete-intent.py`, `verify-live-boundaries.py` | Certified selections delete exactly their source slice, preserving surviving Markdown and clipboard semantics. A collapsed join between incompatible task kinds and a partial cross-fence range are separate negative cases. |
| Tables | `verify-live-table.py`, `verify-live-table-structure.py`, `verify-live-rich-cells.py` | An escaped literal pipe is editable in a native cell. A multiline cell replacement still enters recovery and cannot silently overwrite external changes. Whole-widget Cut carries Markdown; prose Cut carries visible text. |
| Navigation | `verify-outline-direct.py` | Desktop inline Outline can navigate a virtualized tail. A narrow Files/Outline drawer is an exclusive surface, not a second inline pane. |

**Historical negative controls, not current acceptance failures:**
`verify-wysiwyg-w0.py` requires the isolated W0 experiment's controls.
`verify-live-table-baseline.py` requires the pre-native-table application and
intentionally asserts a raw-source fallback. Retain these replays for
before/after comparisons against their original builds; do not include them
in a current-product pass/fail denominator.
