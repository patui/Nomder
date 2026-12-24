# Nomder architecture

Nomder is a native Markdown workspace. This layout is the implementation,
not a proposed future refactor.

```text
Nomder/
├── Cargo.toml                  # Defines the two-crate workspace
├── crates/
│   ├── nomder-core/           # Markdown and filesystem policies; no UI runtime
│   │   └── src/
│   │       ├── files.rs       # UTF-8, safe saves, file conflicts and image-path validation
│   │       ├── outline.rs     # Parsed headings and source offsets
│   │       └── session.rs     # Bounded, versioned local workspace snapshot
│   └── nomder-app/            # The Rune desktop executable
│       └── src/
│           ├── app.rs         # Desktop lifecycle, platform events and shortcut routing
│           ├── remote_images.rs # Bounded HTTPS image transport; no document writes
│           ├── workspace/     # Open tabs, document buffers, modes and file commands
│           └── ui/            # Chrome, editor, rendered preview, panels and palette
├── assets/                    # Nomder SVG, PNG and ICO
├── docs/
└── tests/                     # UI replay scripts and Markdown fixtures
```

## Dependency direction

The desktop composition and widgets call the workspace's commands. The
workspace calls the core's file and parser APIs. The core knows nothing about
Rune, windows, menus, callbacks, active tabs or application state. It can be
tested independently via `cargo test -p nomder-core --locked`.

- **Core** owns document content and resource boundaries at the I/O interface:
  decoding, BOM, disk baselines, replacement, Markdown heading offsets, and
  confinement of image paths. It has no renderer or native dialog policy.
- **Workspace** owns one editable source buffer plus a saved baseline per tab.
  It routes commands to the correct stable tab ID; a dialog result must not
  accidentally apply to a different tab after a switch. Mode and split ratio
  are per tab. UI adapters receive the same buffer in all three modes.
- **UI** owns layout, typography, icons and interaction widgets. No UI widget
  writes documents directly. Buttons, menu items and shortcuts funnel to the
  same workspace actions. Markdown rendering uses Rune Kit; do not fork it
  just to move chrome or retune typography.
- **Host** starts the desktop runtime, handles native lifecycle/events,
  initializes the image/math workers and wires OS close/quit to the workspace.

## Editing and disk invariants

- Automatic write-back checks the disk contents and BOM against the loaded
  baseline, even when timestamp metadata is unchanged. Clean files may reload
  after external edits; dirty files keep their local changes.
- Existing files are written to a same-directory temporary file and replaced
  only after it has been flushed and the final baseline checked. This is not
  a cross-process file-lock protocol. Save As creates a new filename without
  overwriting an existing file; on a filesystem without hard-link support,
  it currently reports failure and retains the draft.
- Closing or exiting flushes scheduled saves. Successful local checkpoints let
  untitled or conflicting documents close without a prompt and recover on launch.
  If neither the original nor the checkpoint can be written, the explicit
  keep/discard guard remains; batch close keeps unsafe-to-close tabs.
- Local images are confined to the canonical document directory; regular links only
  leave the application when clicked. Markdown images alone may use the bounded
  HTTPS transport in `remote_images.rs`. It accepts only public 443 destinations,
  filters resolved socket addresses, disables proxies, cookies and Referer, checks
  each redirect, and applies download/decode caps on Rune's separate worker pools.
  Decoded images can be reused across tabs through a bounded process-memory cache.
  Cacheable public HTTPS responses persist in the per-user cache directory with a
  default 200 MiB budget, plus validators for conditional revalidation. Fresh
  entries can paint after restart without another request. Query-bearing URLs,
  recognisable signed paths, and responses that forbid storage are not written to
  disk. Local images are not stored in this cache. Fetched images never rewrite
  the Markdown document.
- Automated tests cover both file rules and the shipped UI entry point.
  Headless tests do not stand in for native ARM64, Windows filename/IME,
  OS toolkit integration, or real large-file performance tests.

## Where future work belongs

| Change | Owner |
| --- | --- |
| Rendering or tab visuals | `ui/` |
| Key dispatch or platform lifecycle | `app.rs` |
| Tab reorder, restore, drafts or command semantics | `workspace/` |
| Parsing, save correctness, new document formats | `nomder-core` |
| Installer icons/file associations | platform packaging, not the renderer |

Add new modules at these boundaries instead of giving the core access to UI
state. Introduce another crate only for an independently testable dependency
boundary, not for every feature.

## Split scrolling and window chrome

- `ui/scroll_sync.rs` pairs source layout and preview layout at Markdown
  block boundaries. It interpolates between anchors, clamps to both viewports,
  and falls back to proportional scrolling if a layout anchor is unavailable.
  Only user scroll and its momentum initiate synchronization; the matching
  pane's programmatic movement is never fed back. Geometry belongs to each
  document tab in `workspace/split_scroll.rs`.
- `ui/window.rs` paints the titlebar and buttons from Nomder's own theme.
  The Rune custom frame still provides the operating system's window handle,
  platform movement/resize and maximize/minimize. Menu Exit and custom Close
  both call the workspace's guarded exit command. The command checks every
  tab for drafts before asking the host to terminate. OS close/quit callbacks
  apply the same guard to system shortcuts.


## Large documents

The filesystem layer has separate read caps for editing and for read-only
opening. Files above the editing limit keep one UTF-8 source plus page ranges;
they do not populate a TextEdit buffer or saved duplicate. Only the active
page is formatted. Pagination belongs to the core; the workspace owns the
active page and jump field; the UI owns the page controls. An additional
workspace budget limits the aggregate raw size of open large documents.
Markdown references and structure are page-local; hard-split lines and
spanning code fences fall back to literal text rather than dropping content.

## Recently opened files

The core owns the bounded, versioned list of native paths and its per-user
atomic persistence. The workspace records only successful opens and new save
destinations. Reopening goes through the normal workspace open action;
existing tabs and their drafts are reused. The Recent Files popup and its
keyboard shortcut share the same workspace command. Clearing this history
never closes tabs or removes a document from disk.


## Automatic write-back and recovery

The workspace queues edited tabs on a short fixed deadline so continued typing
cannot postpone write-back indefinitely. The core commits a local recovery
checkpoint before attempting the same guarded atomic replace used by manual
Save. Successful original writes clear their checkpoints. A locked directory
per instance prevents a second running Nomder from adopting a live draft.
On launch, verified checkpoints from inactive instances are restored without
asking. A missing, changed, or already-open original becomes a separate
unsaved recovery tab rather than being overwritten. This is crash recovery,
not a version history or a guarantee against edits made before a disk flush.

## Workspace session

The core atomically persists open native file paths, tab order, selected tab,
view mode and editor caret in a local file. Draft recovery runs first, then
the workspace restores existing file tabs without changing Recent Files. A
file explicitly opened at launch takes focus. Session state contains no content.

## Tab gestures and pinning

The tab strip draws drag and neighbour offsets from measured tab widths,
leaving the workspace order untouched while the pointer is down. App-owned
stable IDs preserve document state and active focus on a committed drop;
layout motion glides to the reordered positions. The pinned prefix and the
ordinary suffix are separate reorder lanes. Pin actions change the prefix and
are persisted for named files; old snapshots decode without any pins.

## Native window placement

Window placement is separate from the editor session. Rune supplies native
placement and validates the saved position against connected displays before
showing the window. The app batches unchanged or repeated events and atomically
flushes pending bounds to the local profile on its maintenance tick and normal
close. Transient minimized/fullscreen measurements do not replace normal bounds.

Numbered unnamed tabs use a local identity independent of the displayed name.
The session stores their identity, order and view settings even when blank. A
decoded draft with the same identity is reused on startup; document text stays
in the recovery journal, not the session snapshot. Older named-only sessions
and older drafts remain readable.

## Windows file association settings

`nomder-platform` wraps per-user Windows registration and the native shell
notification and settings launch. The desktop Settings File associations section calls only
that public interface; it never changes Windows' chosen defaults. The
registry plan is shared with a memory-backed regression test, and deployment
scripts keep the same registration identifiers.
