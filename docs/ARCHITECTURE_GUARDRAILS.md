# Local architecture guardrails

[Issue #177](https://github.com/patui/Nomder/issues/177) translates the repository's existing [collaboration rules](../AGENTS.md), the current crate layout, and the approved [native editor foundation proposal](NATIVE_EDITOR_FOUNDATION.md) into **cheap, executable local checks**. It borrows the guardrail approach, not OpenCode's architecture or numerical limits. The editor foundation's future module contracts are not represented as completed migrations.

## Run before submitting a scoped PR

Use an isolated checkout, fetch today's integration branch explicitly, and prepare this checkout's dependencies with the existing bootstrap as needed. The guard itself never invokes bootstrap, changes dependencies, fetches Git, installs a toolchain, or builds a Cargo package.

Requirements: Git, Python 3.11+ (standard library only), Cargo and rustc from the installed project toolchain, and the normal host linker that can build the existing Rust build script.

Linux/macOS or Git Bash:

```sh
git fetch origin master
python3 -B scripts/architecture_guardrails.py
```

Windows PowerShell:

```powershell
git fetch origin master
py -3 -B scripts/architecture_guardrails.py
```

If the prepared Rune checkout is missing or stale, run the repository's ordinary `bash bootstrap.sh --prepare-only` or `.\bootstrap.ps1 -PrepareOnly` in that checkout **explicitly**, read any refusal to overwrite local work, then rerun the guard. If the toolchain is missing, install the named version intentionally; when using rustup the guard resolves installed executables instead of requesting an automatic download. This PR does not change either bootstrap, root `Cargo.toml`, build scripts, Actions, or workflow settings.

As usual, use the latest already-fetched `origin/master`; the guard does not silently replace missing or stale integration evidence. For a detached authorized audit, `--base <exact-trusted-commit>` selects that explicit baseline. Do not select your own candidate commit to bypass a comparison. During the one-time introduction of the policy, the base has no policy file yet; the deliberate **initial adoption** command is:

```sh
python3 -B scripts/architecture_guardrails.py --base origin/master --initial-baseline 53f87a4ac6751e1774df6f8cd2f7325992b758ad
```

The same arguments work on Windows with `py -3 -B`. The original commit must be known and a verified ancestor of the supplied base; fetch the needed history if a shallow checkout lacks it. Once the policy exists on master, omit `--initial-baseline`; a missing baseline fails rather than silently accepting new exceptions.

Exit codes: **0** pass (warnings allowed); **1** rule/pin/budget violation; **2** invalid/unsupported input, missing baseline/tool/dependency preparation, or metadata execution failure. Output lists the exact rule and offending package edge, path, lock row, limit, or verifier failure. Measurements remain marked `INFO` when their rule fails; no later verification is presented as executed if earlier violations prevent it.

## What is enforced

### Actual first-party members and declared crate dependencies

Cargo's real `cargo metadata --format-version 1 --no-deps --all-features --offline --locked` supplies package identities, manifest paths, normalized inherited/aliased dependencies, normal/build/dev kind and target conditions. This includes Windows-only declarations when the guard runs on Linux. `--no-deps` deliberately avoids resolving or downloading the external dependency graph; it is **not** a claim of validating all transitive registry packages, feature combinations, or Cargo.lock resolution.

The measured existing graph is:

```text
nomder (app) ─── normal ───► nomder-core
     └───────── normal, Windows only ───► nomder-platform
     └───────── dev-only ──────────────► nomder-platform
nomder-win-host (app) ─── no first-party library edge; loads nomder.dll at runtime
```

The explicit approved layer table lives in [the policy JSON](../scripts/architecture_guardrails.json). Core is the bottom layer, platform is below app; platform may depend downward on core, but core cannot call platform/app or directly depend on Rune's app/rendering family. Normal/build same-layer or reverse edges are errors, as is a cycle in their declared graph (even when target conditions differ; the declared architectural dependency remains). Dev edges are reported separately, not treated as production cycles; conventional Rust unit and integration tests remain welcome. Ordinary external crates are not subject to invented module-level restrictions; the guard does not infer whether an external crate calls OS, clock, or network APIs.

All tracked and not-ignored first-party `Cargo.toml` files must correspond to actual Cargo workspace members with explicit package identity/layer classification. Ignored dependency downloads, target/dist outputs, generated paths and `tests/fixtures/` are outside the first-party inventory. New members must be registered and deliberately classified; an existing layer/package identity cannot silently be changed. Local path dependencies must be registered first-party members or the explicitly pinned Rune vendor; an external/registry lookalike using a first-party package name cannot hide an internal edge.

### Rune source and patch identity

The only revision authority is [patches/rune.lock](../patches/rune.lock). Each declared Rune dependency (including an alias and target-specific or dev dependency) must use its actual local `deps/rune/crates/<package>` path, not a second registry/git provider. The guard checks the prepared Git HEAD, validates unique lock entries and their pristine upstream hashes, associates patch files and direct diff-index hashes where present, checks the table overlay's preimage chain and ensures referenced patch files exist.

For the final source blobs, it invokes the **existing Nomder build verifier**, not a separately maintained collection of hashes. In an isolated temporary directory it compiles only the existing std-only `crates/nomder-app/build.rs` (and its existing `build_support.rs`) with rustc, then executes it in the app crate with the correct manifest directory/package version and with native Windows resource-emission variables unset. It requires emitted checks for both locks and every locked source target. This preserves the exact existing verifier, including follow-up overlays, and catches stale or corrupted prepared dependencies without a full Cargo/Nomder/Rune compile. The prior full bootstrap/upgrade tests remain the proof that applying the patches from a pristine checkout works; this read-only gate does not claim to exercise every bootstrap migration or reconstruct changed patch hunks.

### Structural ratchets, not arbitrary limits

The initial policy was measured on merged `53f87a4`. Among 197 production Rust source files, approximately the 90th percentile is 0.53K lines and the 95th is 0.80K lines, rounded up to **600-line warning** and **900-line ceiling**. Nine pre-existing larger modules receive exact exceptions, between 929 and 1,484 lines. Their caps cannot increase against the fetched policy, and do not bar today's existing code. Shrink or split the module to remove/tighten its exception; don't increase the baseline, pack code onto artificially long lines, or move unrelated code simply to silence size checks. The warning is informational. Dedicated test source files and test directories remain exempt; inline tests in a production file count toward its physical size but are not prohibited. This measures readable physical source file boundaries, not complexity, test coverage, runtime performance, or a rigid architecture extracted from line counts.

Central named records are measured cfg-inclusively. The window menu migration (#131) replaces two flags with one record. Both its kind and opening serial count toward the expanded limit.

| Existing owner | Direct fields | Slots after explicit named wrapper expansion |
|---|---:|---:|
| `workspace::State` | 69 | 85 |
| `workspace::document::Document` | 37 | 62 |

Expanded counts replace each explicitly registered central aggregate field with the aggregate's field count. In particular, selection/residency/modal/menu/formatting/settings/outline/conflict state and the document's own residency/scroll/reading/anchor records are explicitly measured. `Vec<Document>` has a separately budgeted document lifetime; the count is not multiplied by open tabs. Moving fields into a registered aggregate does not create extra slots, adding hidden fields does. Removing an expansion from an unchanged field or silently wrapping a new/changed field in a definite same-file or explicitly qualified local named record is an error. Bare imported/ambiguous record types produce an explicit ownership-review warning, not an invented Rust type resolution. A genuine new ownership boundary should be reviewed and expressed in the policy with the same-or-lower ceilings, rather than gaming it.

This is intentionally a limited lexical scanner of named records with explicit record identity and field paths. It understands ordinary nested generics/delimiters, field attributes and comments/strings, but is **not a Rust semantic type resolver or proof of exclusive mutable ownership**. Existing independent/opaque feature records and indirect aliases, macros, nested opaque fields, arbitrary const expressions, trait objects and future editor contracts must still be reviewed; unsupported/ambiguous monitored record syntax fails with context rather than undercounting. Don't regard moving fields into a previously unmeasured opaque record as compliance. Tighten the guard from actual migrated boundaries and regression evidence as #131 is implemented, not from pseudocode.

## Verify the verifier

The standalone fixture matrix uses tiny, isolated real Git repositories and Cargo workspaces, a local pinned dependency and two overlay layers; it also executes the actual product std-only build verifier against that fixture. It covers ordinary/target/alias/dev controls, forbidden normal/build edges and cycles, unregistered/unclassified members and identity changes, source revision/path/pristine/overlay/diff-index and actual corrupt postimage failures, missing/duplicate locks, path traversal, structural size exceptions, legitimate grouping versus hidden field growth, and baseline changes. None of the fixtures writes the real application's files, target output, or user's document state.

```sh
python3 -B tests/test_architecture_guardrails.py
```

On Windows replace `python3` with `py -3`. This is an additional local check, not a replacement for the existing locked Rust unit tests, native UI acceptance procedures, diagnostics/privacy checks, or exact-build evidence. Automated enforcement of future Source/Live/History transaction ownership is **not** in scope yet. This delivery has no application behavior or log-schema change; diagnostics are the guard's own actionable plain-text exit/status messages and the retained local invocation/test receipts. Linux native execution of this tool is tested; Windows/macOS command compatibility is supported by the standard-library path/process implementation but awaits real platform execution.

## Folder shape and stderr safety (#205)

Two checks extend the same entry point; existing layering, Rune pin, file-size, and state checks are unchanged.

### Folder shape (ratcheted)

The optional `folder_shape` object in [the policy JSON](../scripts/architecture_guardrails.json) records `warn` (40), `max` (60), and `legacy` exceptions. Only production Rust files under `crates/*/src` are counted; dedicated test files are excluded.

- **Prefix family:** in one folder, files named `x_*.rs` form the family `<folder>/x_*` when there are 3 or more, or 2 or more when `x.rs` or the folder `x/` exists beside them. A family that is not listed is an error; a listed family warns while its count is at or below its recorded ceiling and fails above it.
- **Folder breadth:** production files directly inside one folder. More than 40 warns; more than 60 is an error unless listed as an exception.
- **Ratchet:** exception ceilings and thresholds cannot increase against the trusted baseline, and new exceptions cannot be added after adoption. When the baseline policy has no `folder_shape` yet, an initial exception is accepted only if that violation existed in the baseline commit and the ceiling does not exceed its baseline count. If a listed violation shrinks, the guard warns to tighten the ceiling; if it disappears, the stale exception is an error.

Current exceptions are the existing `ui/live_*`, `ui/preview_*`, `ui/settings_*`, `ui/tab_*`, and `nomder-core` `live_edit/boundary/table_*` families. `crates/nomder-app/src/ui` has 42 production files and only warns. No files were renamed or moved to satisfy this check.

### Stderr safety

Production `nomder` sources (not dedicated test files, examples, or `#[cfg(test)]` items) must not call raw `eprintln!`/`eprint!`. Use `crate::diag_eprintln!`, which ignores stderr write errors on detached or broken handles. See [RUST_SYSTEMS_RULES.md](RUST_SYSTEMS_RULES.md).

Violations print the rule, the offending key or path, and the count and threshold, and exit non-zero. Warnings do not fail the gate.
