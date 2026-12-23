# Experimental source table commands: preparing Rune

The `table-structure-edit` Cargo feature remains off by default. The normal
Nomder bootstrap must nevertheless prepare and validate the same exact Rune
source tree in both feature configurations. The feature flag controls the
editor commands, not the dependency checkout's identity.

## Prepare and build

On Linux with the same pinned dependencies as ordinary Nomder development:

```sh
bash bootstrap.sh --prepare-only
cargo build --locked --release --bin nomder --features table-structure-edit
```

On Windows the equivalent preparation entry point is
`./bootstrap.ps1 -PrepareOnly`; these instructions do not attest a Windows
build. Omitting the feature leaves the existing native editor unchanged.

The table patch applies **after** the existing `patches/rune.lock`.
The base lock still contains the same 30 records and pinned upstream commit.
`rune-table-structure.lock` records eight overlay preimages and postimages:
seven tracked modifications and one new Rust source with the literal
`absent` preimage. One path overlaps the existing Rune lock, for 37 distinct
postimages. Git's path-aware content hash respects the checkout's line-ending
conversion. Preparation never stages changes. The only non-ignored
untracked file allowed is the exact pinned `table_source.rs`, and only with
a complete verified overlay and prerequisite. A symlink, directory,
ignored/staged/intent-to-add source, wrong bytes, or partial overlay is not
treated as installed. Unknown edits are refused, not reset. If the new file
is local work, save it outside `deps/rune` before trying preparation again.

A clean checkout at the pin and a dependency prepared by actual Nomder
`59cc412` can both reach the same final lock. Repeating preparation should
leave the source timestamps and bytes alone. Do not stack this
overlay on a separate experimental Rune overlay; rebase and regenerate the
combined preimages first, then rerun all migration and actual editor gates.

## Offline verification

```sh
python3 tests/verify-rune-table-structure-upgrade.py --rune-source /path/to/pinned/rune
```

The suite uses scratch sparse checkouts, the real pinned Git objects, and
the previous released bootstraps. It runs pristine, idempotent and migrated
cases, then verifies rejection leaves initial bytes, index and status
unchanged. Both Git `core.autocrlf=false` and `true` are exercised. Pass
`--powershell` on a machine with PowerShell to run the same suite under
`pwsh`; this is independent of actual Windows UI tests. Pass
`--build-verifier /path/to/nomder/build-script-build` with the exact
candidate build-script binary, if available, to verify final direct Cargo
guard acceptance and refusal in the corresponding scratch checkouts.

This only verifies source preparation. Plan safety, command focus,
undo/redo, persistence and real software-GPU UI behavior still have separate
tests, such as `tests/table-structure/verify-source-menu.py`.
