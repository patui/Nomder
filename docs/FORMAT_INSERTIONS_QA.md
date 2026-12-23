# F1b: native Markdown insertions

The existing Format menu in editable Source and Split adds **Insert link…**,
**Insert image…** and **Insert horizontal rule**. There are no new widgets in
pure Preview, paging, continuous reading or History. The first two use Rune
Kit's existing modal, fields and file picker. Selecting a file only fills the
destination; it does not import, open, copy, download or edit anything. The
source changes only after explicit Insert. Escape, Cancel, tab/mode navigation
and an outdated source/layout context do not commit a draft.

- Use a complete HTTPS URL or the path of a local file inside a saved
  document's folder. HTTPS input never probes the website. An inserted remote
  image still follows the normal preview privacy switch; the message in the
  dialog explains the difference. Local images reuse the existing extension,
  size and directory fence; no preview or remote cache policy changes. Local
  links are portable Markdown; Nomder does not start local files from preview.
- Link text is required. Image alternative text may be empty. The planner
  escapes literal delimiters, quotes any destination, and requires proof that
  the full patched source parses the exact generated Link or Image.
  Existing links/images and complex selections are not implicitly rewritten.
  Put a rule on an empty line outside code, HTML, a table, list or quote.
  An actual top-level thematic rule is required after the bounded splice.
- One Rune editor transaction changes the exact current original UTF-8
  range. The document open identity, selection generation, path, editor
  model/content revision, mode and directed selection are checked on confirm.
  A debounced render-only preview revision does not dismiss a current form.
  The normal editing/autosave and preview callbacks are reused. The planner
  runs only on explicit commands for source up to 512 KiB (the ordinary
  editing limit and large read-only path are unchanged). It does not run
  during rendering or text entry. Existing BOM and CRLF must survive Save.

## Acceptance before release

Run the exact locked Linux workspace tests, both default and with
table-structure-edit enabled, using the existing pinned Rune bootstrap.
The core unit tests cover UTF-8, literal labels and destinations, HTML/code,
incomplete URLs/unsafe URL and local path forms, selection context and
thematic rule proof. The native Runtime tests cover modal Escape and non-write,
fresh and stale target confirmation, one-step undo/redo, native file selection
without source mutation and CRLF.

Use real exact Release ELF files with rune/tooling:

    python3 -B tests/verify-format-insertions.py /path/to/baseline new-insert-red --baseline-red
    python3 -B tests/verify-format-insertions.py /path/to/candidate new-insert-wide
    python3 -B tests/verify-format-insertions.py /path/to/candidate new-insert-dark --narrow-dark

Red must verify the old F1 menu works and stop specifically at no insertion
entries. Green covers true controls, invalid URL notice, cancel without
mutation, literal URL serialization, real local file picker, image color in
actual preview pixels, and still-exact BOM/CRLF after explicit Save. All
fixtures and profiles are synthetic and the test disables remote loads.
Windows and physical GPU behavior are not covered by software-Vulkan replay.
Also rerun the existing F1/T1b and Settings, read-only, local history and
source benchmark gates on the integrated tree.
