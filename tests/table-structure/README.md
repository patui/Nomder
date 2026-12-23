# Table-structure core-only proof

The Nomder candidate only introduces a GUI-free byte-splice planner. It does not add a
Rune dependency, change a Rune lock, provide an editor action, or install a source hook.

The separate experimental Rune adapter patch is against the existing pinned dependency
after the 30 original baseline patches. It exposes physical rows/cells before padding or
truncation. Ordinary Rune parsing/rendering does not invoke it. Apply that patch to a
second isolated Rune checkout; never apply it to the dependency of a concurrent build.

Run with the workspace's pinned compiler (or set RUSTC explicitly):

    bash tests/table-structure/replay.sh /path/to/released-rune \
      /path/to/isolated-rune-with-adapter /path/to/new-evidence-dir

The first executable deliberately proves the previously public event API did not report
an authored extra body cell. It must fail for that specific comparison. An invalid
checkout, compiler error, or empty parse is not a useful red. The second executable uses
the real Rune adapter with the preview's block options, not a special test splitter. It
covers full-source verification and guarded replacement. These are parser/domain tests,
not application tests, performance results or proof the adapter handles future caller
preprocessing. App validation must specifically prove agreement with the effective Kit
view (including math preprocessing), active document/revision guards, IME/Undo, autosave
conflicts and real wide/narrow rendering before connecting commands.

Hidden or missing physical cells, ambiguous and nested tables, source windows,
out-of-budget syntax and unsupported line boundaries are not candidate write targets.
The end-to-end button/keyboard flow, undo and recovery must be provided by Nomder's
existing editor/transaction adapters, not assumed by the pure planner.
