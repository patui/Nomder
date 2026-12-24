# Files workspace: focused reading and local directory management

The top-left titlebar icon toggles the complete Files workspace, with a More menu fallback (e.g. full screen). Preview defaults to the full reading viewport without a rail or reserved sidebar; Source/Split defaults to an expanded Files workspace. Each mode remembers its choice during the app session. When Files is visible, the entire left panel and the right tab/header column start on the same line directly below the global titlebar; the tab strip and document expand together on collapse. Opening a file directly from Files keeps the workspace open even when the target opens in another mode. The native folder tree uses compact monochrome SVG glyphs, indentation, disclosure, ellipsis, selection, and a theme-adaptive border. No separate vertical activity rail or duplicate routes. Outline is now a document-local collapsible panel along the reading area's left edge (independent of Files). Its collapsed control is over the document margin below the toolbar; its expanded header provides a collapse action. The duplicate top-toolbar Outline/History and More Outline entry are absent. Local History remains accessible via the document tab context menu, while Find and Settings retain their commands.

Files supports up to 32 explicitly chosen local project roots, in the order added. Selecting an already present physical root does not duplicate it. The initial read lists only direct children; a branch reads on expansion. The tree owns native keyboard navigation and virtual rows. Selecting the current document does not duplicate its tab or change its mode, position or bytes.

Folder state is stored atomically and locally, independent of recent files and session recovery. Project roots, expansion and selection restore on demand when Files becomes visible; closed branches are not recursively scanned. Removing a project detaches only the root from the workspace, not its documents, open tabs or disk files. The scanner reads at most 4,096 directory entries per visited level, shows at most 256 rows per level and 4,096 total nodes, and does not descend beyond 32 components. Lists hide nested .git, symlinks and Windows reparse points. Native paths remain distinct from lossy display labels. Expansion and opening recheck path, source type and root containment.

Directory notifications reuse the existing nonrecursive native watcher in an independent lane (at most 256 folder subscriptions). A fair bounded periodic fallback revisits each loaded root and already expanded loaded branches; new unopened branches are never recursively scanned. Reconciliation retains row IDs, selection, and expansion of unchanged native paths; removal chooses the nearest surviving ancestor, without opening any document.

New Markdown and New folder require a chosen root. Selected directory is the destination; selected file uses its parent; otherwise the sole root. With multiple roots a target must be selected. Portable single-name validation rejects path traversal, separators, reserved Windows names and invalid suffixes. Missing Markdown suffix defaults to .md. The preparation and write worker captures physical directory handles and reopens the no-link chain for verification; Unix uses create-exclusive openat or mkdirat, Windows holds verified directory handles and uses create-new/mkdir. Existing objects are never replaced. Cancel does not create anything. A new Markdown file opens in Source and a new directory stays in Files. No cloud sync or automatic recursive search. Windows/macOS real-machine verification remains separate.

Import copies files into an explicitly selected destination directory through the native multiple-file picker. The operation preserves original source bytes including UTF-8 BOM and CRLF, verifies supported names and UTF-8, and publishes a verified temporary file without replacing any existing path. Each invalid/unavailable/occupied file is left untouched and reported. The source is not moved.

Native file tree context actions are scoped to the clicked row. Files: Open, Rename (through the existing document-tab rename transaction), Copy path, Show in File Manager; folders: New Markdown, New Folder, Import, Copy path, Show in File Manager. Roots additionally support Remove from Workspace. Non-root items can request Move to Trash with a separate explicit confirmation and path/identity revalidation; open documents and nested workspace roots block it. Failure is reported, not converted to permanent deletion.

## Release gate (current design)

On Linux use the exact ordinary Release executable with rune/tooling and the verified Vulkan renderer:

```sh
cargo test --release --workspace --locked --features rune/tooling -- --test-threads=1
cargo build --release --locked --features rune/tooling --bin nomder
NOMDER_REMOTE_IMAGES=0 python3 -B tests/verify-files-management.py --binary target/release/nomder --out files-management-evidence
NOMDER_REMOTE_IMAGES=0 python3 -B tests/verify-files-workspace.py target/release/nomder --out files-ui-evidence --theme dark --narrow --continuous
NOMDER_REMOTE_IMAGES=0 python3 -B tests/verify-multi-root-files.py --binary target/release/nomder --out multi-root-evidence
```

Compare actual frames, not a generated product mock: no left rail, a left Files-only panel with top-left toggle, preserved tabs/source/reading anchor, responsive Split and independent document-local Outline with the collapsed button, left-side expanded panel and active chapter. Test new Markdown, folder creation, collision, invalid name, cancellation, real directory events and fallback. Native notification proof and fallback are separate; timing is not a performance claim. The continuous reading lane retains the exact far heading after Settings and History, with original bytes unchanged.

## Historical validation of the previous rail architecture

Final plain Release executable SHA-256 `c71c3a1f3a08886484b91718e1d503f2d9f91af92121d7922897eae1a1d2f2fb`. 359 workspace tests passed, three preexisting manual tests ignored. Native 1440×900 light/dark screenshots: rail 54, sidebar 248, Source and Preview each 567.5 pt; actual 620×680 dark Files-open Split panes each 212.09 pt, Files-closed editor 575 pt. The dark theme was selected through the real Settings UI, not just a renderer flag. The 18 MiB whole-outline target remained at y=653 after Settings and History; source bytes and tab identities were preserved. The single-frame adaptive body-width test measures 848 pt after the 54-point rail plus 1-point divider, still one root commit. Screenshots are actual software-Vulkan Linux frames; no physical GPU/Windows claim.

## Current aligned layout validation (2026-12-23)

Exact ordinary Linux Release executable SHA-256:
`ed86639dc68df0d6b6df57c058615b151c6eb84312dd9e47806ba09ff7e7b3b9`.
398 workspace tests passed, 0 failed, 3 existing skips. Real native folder-event test with no open document and no polling passed. In actual Preview, Files is hidden, document/tab width 1280 pt; expand Files gives 1031 pt, and collapse restores 1280 pt without losing the reading anchor or active tab. A native-notification and a watcher-disabled polling case both create/rename/delete a real external file, preserve existing row IDs/expansion, reject invalid and occupied names, cancel without writing, and create a directory and Markdown file. The dark lane uses actual Appearance settings and checks rendered dark pixels.

Actual 1440×900 screenshot geometry: sidebar [0,34,248,866], tab bar [249,34,1191,44], tree starts at y=78. Tabs reorder successfully inside the offset right column. Dark wide and narrow Split/editor replays pass. The 18 MiB continuous ordinary-app outline target remains y=653 through Settings and Local history return, original bytes and tabs unchanged. Native format toolbar and narrow dark Slash insertion replays pass. Software Vulkan only; no Windows/macOS/physical-GPU result. The single-root slice was complete in this historical baseline.


## Multi-root, import and context validation (2026-12-23)

Exact ordinary Linux Release ELF SHA-256 `8305f44b231fb2b63e6dfa337493366abeb8e74236e47024963286c4cdfa9cf7`. Workspace regression: 403 passed, 0 failed, 3 existing skips. Real native notification and watcher-disabled polling lanes both passed additive duplicate-safe roots, nested lazy expansion and restart restoration, external additions in both trees, import of a 75 KB UTF-8/BOM/CRLF document with exact source/destination hashes, collision and invalid UTF-8 protection with persistent partial-report UI, folder-specific native context creation, file rename, cancellable Trash confirmation, and project detach without touching source bytes or document tabs. The actual screenshot geometry retains the aligned Files/tab layout. No claim about physical GPU or Windows/macOS real devices.

## Neutral workspace palette (2026-12-23)

The titlebar, tab strip, Files and Outline share a neutral background instead of mixing subtly different white and cool-gray surfaces. Light: `#F7F7F7` chrome, `#FFFFFF` reading canvas, `#E6E6E6` separator/tree frame, `#E6ECF8` selected row. Dark: `#2A2B2D` chrome, `#1E1F22` reading canvas, `#38393B` separator and subdued dark-blue selection. The existing tree frame remains visible but understated.

Real 1440×900 ordinary-app captures from baseline and candidate both include two project roots, a selected Markdown row and actual rendered technical content. `tests/verify-workspace-palette.py` checks actual frame colors (four solid samples), document bytes and tab identity. Candidate Linux Release ELF SHA-256 `c6bce743328b9b4022082b97cbcdc685380dec5c9779d7773a7b835deff1ab99`; all four captures and exact expected candidate background samples passed. This is visual/software-Vulkan correctness, not a physical display performance claim.

Workspace regression: 403 passed, 0 failed, 3 existing skips; dark wide/narrow and 18 MiB continuous reading through Settings and History retained y=653.

## Root durability and restart regression (2026-12-23)

The earlier root-list UI publication could precede the one-second persistence poll. A normal Linux titlebar close eventually saved the root, but the Files workspace reset to hidden on reopen. Three consecutive ordinary-app process interruptions immediately after the root and a child became visible lost the root entirely. The new version commits root membership in the same poll that publishes the successful scan, and persists detachment and explicit workspace visibility immediately. A pristine profile still defaults to focused reading.

The existing `folder-workspace-v1` pathname is retained. The versioned binary format reads old v1 snapshots and writes v2 with two explicit visibility bits. Native paths, ordering, expanded paths and selection are preserved. A separate per-profile file lock prevents this version's stale windows from replacing another versioned state, and unreadable existing state is not silently overwritten. A failed save remains visibly flagged in Files independently of scan notices; local typed diagnostics include only workspace load/save events and counts, never paths or document content. No database is required for these bounded local settings.

Actual Linux Release candidate SHA-256 `d48f0ea71a89a321c26320400902fd8f1de8021949598d4b3d647c112e1d34bf`. One ordinary titlebar close and three immediate process interruptions all preserved the root bytes on disk before it appeared, the root/child after reopening, and the explicit Files visibility. Separate real app replays proved v1 migration, immediate detach then interruption, original document retention, a deliberately blocked persistence path with a durable warning through fallback refresh and a path-free diagnostic. This establishes the Linux failure mechanism and its repair; it is not a claim of direct Windows-device testing.

Full Linux workspace: 405 passed, 0 failed, 3 existing skips. The two-root native and watcher-disabled polling actual replays also passed.


## Document-local Outline (2026-12-23)

User video acceptance: collapsed button at the upper left of the document below its toolbar, no persistent outline rail; expand a compact hierarchical list and let the body reflow, collapse back to the full reading width. The Files project tree remains separate and can coexist with the document outline. The upper-right Outline and History icons and duplicate More Outline action were removed; Local History remains available from the tab context menu. The original Ctrl+Shift+O focus route and normal Open shortcut remain distinct. Dark/light color scheme follows the neutral workspace palette. The current chapter marker is tied to document revision and current viewport/anchor; explicit clicks and direct scrolling update it. Native viewport anchors and explicit visible-heading retention protect width-only reflow.

Actual Linux candidate SHA-256 `772346923e951dac682753069f17b5c2b00591024225f626723897638ad05db4`, 1440×820 light and 900×820 dark. The first candidate reproduced a clipped heading after collapse in the narrower dark window; the second candidate independently reproduced a stale chapter highlight after scrolling while the Outline was closed. Final candidate real replays pass both regressions: collapse keeps a distant heading visible, open/collapsed scrolling then reopen follows the actual viewport, exact selected-row pixels match the palette, Files and history remain independently accessible, and original source bytes/tab IDs are unchanged. No platform or performance claim beyond the actual Linux software-Vulkan frame.

Full Linux workspace: 405 passed, 0 failed, 3 existing skips. Actual 305-heading keyboard navigation, dark/narrow Files, continuous 18 MiB return through Settings and History (y=653), local-time/current-filter, whole/hunk restore, history after rename/restart, and native formatting toolbar also passed.

## Borderless Files and the shared document surface (2026-12-23)

The later Codex reference supersedes the original framed Files design. Remove the tree card border and footer rule, keep the tree's bounded native viewport, and use neutral selection `#E9EAEB` / `#343639`. The document and tabs share the reading surface when Files is open, with a 12-point top-left radius and one 1-point top/left stroke instead of a separate vertical rule. Only the shallow native tab bar is corner-clipped; the document viewport is not placed in a rounded offscreen layer. Collapsing Files restores the original unframed full-width layout.

Exact ordinary Linux release ELF SHA-256 `5bd25142a8939339b15fde804c1c6f9f4dce869e53e4e7ec5261204d485ce5ca`. The real 1260px light / 1000px dark screenshots verify the former tree-edge pixels match the sidebar, the footer gap is the sidebar color, the selected row is neutral, the rounded corner reveals the same sidebar background, the top/left stroke matches the theme, and the tab bar matches the reading canvas. After the actual collapse event commits, the document expands to the original full width. The previous square-corner candidate remains recorded as a separate visual baseline. Full Linux workspace regression: 418 passed, 0 failed, 3 existing skips. Software Vulkan is not Windows or physical-GPU validation.

## Clean opened file: system Trash transaction

The previous ordinary app reproducibly disabled Trash after a primary file-row click opened a clean tab. A secondary click on an unopened row does not itself activate that file. Allow clean open affected tabs after explicit confirmation; capture exact tab IDs and paths before requesting the native system Trash. Block editing and other conflicting interactions during the outstanding operation. Only successful completion closes matching clean tabs; failure leaves them open. Unsaved changes, external conflicts and nested workspace roots prevent dispatch. A defensive unexpected dirty editor remains open as a conflict rather than being discarded or written to the original path.

Real application replay verifies the right-click route, enabled confirmation for a clean open file, cancellation, and the unsaved guard. Headless native callback tests separately simulate a successful move of a synthetic fixture and verify the corresponding tab closes, unaffected tabs and bytes survive, failure keeps the source and tab, Escape cannot dismiss an outstanding move, and directory descendants/nested roots are protected. These are not claims that the host OS Trash service itself was exercised.

## Files header menu placement (#74)

The Files sidebar bottom footer is removed. `Add folder…` and `Import…` live in the Files header `⋮` menu (`files-more`) together with `Remove <folder> from workspace`, keeping the same actions, dialogs and enabled/disabled states (Import stays disabled without a destination folder, while a file picker is open, or while a close is pending). The file tree extends to the bottom of the sidebar. While no workspace folder is added, the empty state shows `No folder open`, a short "Add a folder to get started." hint and a visible `Add folder…` call to action (`files-open-folder`) so first-time users can get started without opening the `⋮` menu. `Import…` is not shown there because it needs a destination folder (it is disabled until one exists). Folder row context-menu `Import…` is unchanged.

## Default workspace folder on first launch (#80)

On a genuine first-ever launch (no saved `folder-workspace-v1` in the profile and no `default-folder-v1` marker yet), Nomder creates `<Documents>/Nomder` if needed and mounts it as the Files root, so `New Markdown file`, `New folder` and `Import…` work without adding a folder first. The Documents directory is `%USERPROFILE%\Documents` on Windows, `$HOME/Documents` on macOS, and on Linux `$XDG_DOCUMENTS_DIR`, then `XDG_DOCUMENTS_DIR` from `user-dirs.dirs`, then `$HOME/Documents`. The mounted root is saved to `folder-workspace-v1` and the one-time marker `default-folder-v1` is written in the per-user state directory. Removing the default folder from the workspace is respected on later launches; with no folders the existing empty state with `Add folder…` is shown. Profiles that already have a saved `folder-workspace-v1` are never modified. `NOMDER_DOCUMENTS_DIR` overrides the Documents directory. Isolated or portable profiles (`NOMDER_STATE_DIR`) skip the default folder unless `NOMDER_DOCUMENTS_DIR` is set, so tests never create the real `~/Documents/Nomder`. If the default folder cannot be created, the empty state stays and initialization is retried on a later launch.
