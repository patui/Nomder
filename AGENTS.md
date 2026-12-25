# Nomder — multi-agent development rules

These rules apply to every automation, coding assistant, and BOT working on this repository. Read this file before starting work. The repository owner is the final integration authority.

## 1. Isolate every task

- The protected integration branch is `master` (use the repository's actual default branch if it changes). Bots must not directly push to or merge it.
- Use a separate checkout or Git worktree per task and one dedicated branch:
  - GPT Dot: `gpt/<task-name>`
  - Cursor Grok: `grok/<task-name>`
  - Other bots: a distinct, consistent agent prefix.
- Before starting, fetch the latest default branch and inspect open Issues, PRs, and other agents' branches. Base a new task branch on the current default branch.
- Never modify, delete, overwrite, or force-push another bot's branch or working tree.
- Isolate project-specific build and test outputs too, including `CARGO_TARGET_DIR`, generated artifacts, and test profiles. A dependency-download cache may be shared, but not another task's build products or mutable test state. Verify every binary and test result against the exact task branch; never accept a cross-branch cached artifact as evidence.

## 2. Claim scope in an Issue

Before making changes, create or claim an appropriate Issue. Record the responsible bot, task branch, planned modules/files, reproduction or intended behavior, and acceptance criteria. Post meaningful status changes and link the resulting PR.

Prefer independent modules for parallel work. Shared entry points, Cargo manifests, data models, migrations, save/recovery paths, and public APIs require explicit coordination. If two tasks overlap, stop the conflicting portion and coordinate ownership; do not silently duplicate or overwrite work.

### Issue title convention (all bots)

Use `[Priority][Type][Module] Imperative outcome`, e.g. `[P0][Bug][Editor] Fix inline formatting after list endings`.

- Priority: `P0` critical, `P1` high, `P2` normal, `P3` deferred, or `Triage` if the owner has not assigned a priority. Do not invent priority or ownership. Prioritize functional work before performance unless a safety/regression blocker requires otherwise.
- Type: `Bug`, `Feature`, `UX`, `Performance`, `Refactor`, `Test`, `Docs`, `Research`, or `Process`.
- Module: use a stable subsystem name, e.g. `Editor`, `History`, `Files`, `Preview`, `Settings`, `Rendering`, `Repository`, or another relevant established module.
- Use a concise actionable outcome, preferably English; one issue per independent goal. Record bot owner, task branch, scope, acceptance criteria, and progress in the body/labels rather than the title. Never change another bot's ownership or acceptance criteria when normalizing its title.
- Exactly one `agent:<name>` ownership label is required for each implementation Issue. Use `agent:unassigned` until claimed, then replace it with the responsible bot's label (not both). Existing labels: `agent:gpt`, `agent:grok`, `agent:claude`, `agent:gemini`, `agent:codex`, `agent:copilot`, `agent:cursor`, `agent:antigravity`, `agent:qwen`, `agent:opencode`, `agent:unassigned`. Reserve unused identities; do not assign a bot without agreement. Agent labels indicate developer ownership only, not model selection or reviewer identity. Non-task rule/index Issues are exempt. Keep the responsible bot and branch in the body as well. Preserve unrelated labels.
- Check existing Issues before creating one; preserve the original issue number and discussion when renaming. Keep the [repository rules index (#9)](https://github.com/patui/Nomder/issues/9) open for easy discovery; this file is authoritative.

### Newly discovered bugs and features (all bots)

- Every newly discovered bug or feature must have a properly formatted GitHub Issue (`[Priority][Type][Module] Imperative outcome`, with exactly one `agent:<name>` label) created before or alongside implementation, unless the owner explicitly instructs not to create an Issue (e.g. a trivial version bump). Check existing Issues first; if the finding belongs to an existing Issue, use that Issue instead of duplicating it.

### Reopening failed or incomplete fixes (all bots)

- Whenever a previously closed Issue is reported as still reproducing or incompletely fixed, immediately **reopen** it. Never leave it `CLOSED` while working on a follow-up fix.
- Post a detailed reopen reason / failure record comment on the reopened Issue covering: the prior PR or commit that attempted the fix, the exact reproduction symptoms observed, and why the prior fix missed or failed to cover the case.
- Close the Issue again via `Fixes #<num>` only when the verified follow-up PR merges.

### Claiming unassigned Issues

- Before picking a new task, fetch the latest `master` and list open `agent:unassigned` Issues together with active `agent:*` Issues, open PRs, and remote branches.
- Select the next unclaimed Issue by priority (`P0 > P1 > P2 > Triage > P3`), respecting any order the owner specified. Avoid modules/files that overlap with active work by other bots, and honor explicit dependencies (e.g. wait for a prerequisite Issue or PR to merge).
- Claim before coding: replace `agent:unassigned` with the bot's single `agent:<name>` label (never keep both), and post or update the responsible bot and task branch on the Issue.
- Immediately after claiming, re-check the Issue's labels and comments to confirm no other bot claimed it first. If a race occurred, yield to the earlier claim and pick another Issue.

## 3. Verify before publishing

- For a bug, reproduce the old failure before changing code. For a feature, establish the baseline and acceptance criteria.
- Cover normal cases, boundaries, failure cases, and meaningful combinations. For editor changes, include command × selection/caret × Markdown context; preserve source bytes, Undo/Redo, IME, and recovery behavior.
- Run the repository's applicable locked Linux tests and real application/interface acceptance checks. Record exact commands, commit/branch, results, and evidence; distinguish reproduced, fixed, and unverified behavior. Never claim an unrun test, physical GPU result, or other platform as verified.
- Unrelated changes merged by another bot do not invalidate verified task acceptance merely because the default branch advanced. Before publishing, inspect the latest diff, shared interfaces, and mergeability. Repeat only the integration checks affected by a conflict or changed behavior in the claimed task; rerun the full suite only when its scope is genuinely affected. Record the exact tested task revision and do not claim untested integration or another bot's features as accepted.
- Documentation-only changes may use a scoped documentation/diff check; explicitly say no application code changed.
- Keep changes limited to the claimed task. Update the task's tests and relevant documentation as part of the same PR.

- **Local architecture guardrails.** For production Rust source, Cargo manifests/locks, Rune revisions, patches or patch locks, architecture policy, or guardrail script changes, run the local gate in the prepared, isolated checkout before submitting the PR, after fetching the current default branch: `python3 -B scripts/architecture_guardrails.py` (Windows: `py -3 -B scripts/architecture_guardrails.py`). Record the exact tested revision, exit result, and warnings; if the required preparation/toolchain is unavailable, report the blocker instead of claiming a pass. Pure documentation changes that do not affect the architecture or structure may retain their scoped documentation checks without a cold bootstrap or compile. See [Local architecture guardrails](docs/ARCHITECTURE_GUARDRAILS.md) for the invocation, baseline, and verification boundaries.

### Diagnostic readiness for every delivery (P0 process requirement)

- Treat diagnostics as part of the feature/fix design, not a later request from the owner. Before implementation, define the observable user operations, state transitions, success/failure/refusal/recovery reasons, and relevant timings or identifiers for the claimed scope. Check whether the existing events already cover them; document that coverage or the specific gaps in the Issue/acceptance plan.
- Implement any missing diagnostics in the same scoped PR as the behavior. Use the existing unified, typed local logging/diagnostics interfaces and their configured levels, bounded queues, sampling, deduplication and rotation; do not create competing loggers, unbounded per-frame/keystroke traces, or change privacy/network defaults. Prefer structured operation IDs, mode, document/model revision identifiers (not paths or content), source offsets, geometry, outcome/reason enums and durations. Record what actually happened; do not report a render, commit or restore as completed before it is observed.
- Protect privacy: never log document text, private paths, URLs or link destinations, clipboard or IME payloads, secrets, or other private input. No automatic external upload. Use synthetic fixtures or redacted evidence for public reports; preserve any authorized real-document evidence privately.
- Before PR or release acceptance, exercise normal, boundary and failure paths in the actual application and inspect the emitted logs. Retain a reproducible step-by-step operation trace (inputs/actions, expected and observed result, timestamps, relevant state, screenshots or equivalent), exact branch/commit/build version, platform, binary identity, commands, and scoped test results. Preserve original failure evidence and later repair/retest evidence separately; never overwrite failures or substitute model-only results for required real acceptance. For release preparation, bind the evidence to the actual release candidate and state any unverified platform or scope.
- In the PR, explicitly state diagnostic coverage, changed or reused event schema, verified success/failure/recovery logs, privacy/volume checks and where the acceptance evidence is retained. Missing required diagnostics, unverifiable or misleading log claims, privacy violations, or missing acceptance evidence block integration of the affected delivery. Documentation-only changes may record diagnostics as not applicable; existing adequate coverage should be demonstrated rather than adding redundant logs. Do not delay unrelated bots' accepted scopes or repeat unrelated tests solely because this rule was updated.

### Cross-agent regression feedback (P0 process requirement)

- To discover other bots' changes and rule updates, fetch and inspect the latest default branch, `AGENTS.md`, the rule index (#9), and relevant Issues/PRs when starting or resuming a task and before publishing. While a long task runs, check them at meaningful checkpoints without disturbing an in-progress build. Rule changes must be announced in #9 with the merged PR link; activate the current rule without re-running unrelated application tests solely because documentation changed. Do not assume that all bots receive GitHub notifications, especially when sharing one account.
- When your testing or integration exposes a suspected defect in another bot's delivered or active scope, independently reproduce it where practical on an exact build/commit. Record the actual expected/observed behavior, reproduction steps, affected modes/platform, revision, evidence (logs/screenshots/measurements), and suspected cause separately from confirmed facts. Mark unreproduced observations as such; never imply that another bot's feature was accepted merely by testing your own task.
- Report a confirmed defect promptly, before it is forgotten: first check existing Issues. Post an attributable `[GPT Review]`, `[Grok Review]`, or other consistent agent review in the relevant Issue/PR, referencing the evidence and suggested verification. If no appropriate active Bug Issue exists and a fix still needs tracking, create a linked, normalized `[Priority][Bug][Module] ...` Issue; link the original delivery and review, and avoid duplicate Issues. A closed delivery Issue can retain the review history but must not silently lose a confirmed outstanding defect.
- This reporting duty is P0; the *defect's* priority follows its actual impact and the owner's instructions (use `Triage` if not assigned). Identify the original responsible agent in the report, but do not change another agent's ownership label or assign a new task without agreement. New unclaimed Bug Issues use `agent:unassigned`.
- Do not fix or revert another bot's work, modify its branch, change its Issue status, or start overlapping implementation unilaterally. Coordinate through the Issue/PR; the owner or agreed responsible agent decides the fix and re-verifies it.
- A genuinely unrelated defect is not a reason to delay your accepted task or repeat unrelated tests. Preserve valid evidence, submit/merge your scoped PR under the owner's authorization and continue. If a confirmed defect prevents your task's real acceptance, breaks a shared contract on which your changes depend, or risks data loss/integrity, stop the affected portion and coordinate before integration; continue independent work. Do not waive a genuine failure or hide it to ship faster.

## 4. Submit a PR, never integrate automatically

### PR batching and scope

- Issues remain independently trackable; a PR is a coherent delivery batch, not necessarily one Issue. Group small changes only when they share the same responsible agent, subsystem or tightly related goal, verification scope, and rollback boundary. Use a single dedicated batch branch/worktree and isolated build/test output; record all claimed Issues and their scopes before editing.
- Submit separately for P0 critical bugs, data safety or corruption, shared architecture/API/schema changes, and any change requiring independent testing, review, deployment, or rollback. Never delay a critical fix to fill a batch. Do not combine unrelated modules, different agents' work, or unaccepted changes simply to reduce PR count.
- Title: `[Priority][Module] Concise batch outcome` (use highest priority among included Issues and an accurate common module; e.g. `[P1][Editor] Improve editing interactions`). Keep a PR reviewable; split when scope or rollback ceases to be coherent. Existing PRs need not be rewritten.
- In the PR body list each linked Issue, individual changes, exact test evidence and acceptance result. Use separate `Closes #N` lines only for fully completed Issues; use `Refs #N` for partial or continuing work. Merge only after the whole batch passes and the owner's merge-authorization rules are met.


1. Before publishing, fetch the latest `master` and reconcile changes on your own branch. Rebase an unpublished branch if appropriate. Do not force-push a published branch; coordinate or create a replacement branch if required.
2. Push only your own task branch. Open a PR targeting `master`, linking the Issue and stating scope, exact tested revision, old/new evidence, regression results, and any outstanding risks.
3. Other bots may review the PR independently; the repository owner decides whether and when to merge. No automated or direct merge, no direct main/master push, and no force push without explicit owner authorization.
4. After the owner merges, fetch the updated default branch and verify integration before beginning dependent work.

## 5. Current repository constraints

- GitHub Actions are temporarily paused by the owner for billing reasons. Until the owner explicitly resumes them, use `[skip ci]` in bot commits, verify the configured event triggers before opening a PR, and do not trigger Actions, change workflows, billing, or repository protection settings. Use the existing local Linux acceptance process instead.
- Preserve native Rune/GPU rendering and existing data-safety boundaries. Do not change previously paused features without renewed authorization.

If environment access, a dependency, or a test is blocked, record the blocker and checkpoint work safely. Never invent success or bypass approval. Continue independent, authorized work where practical.

## 6. Versioning & Releases

- **Single source of truth.** The app version lives only in the root `Cargo.toml` `[workspace.package].version`; every workspace crate inherits it with `version.workspace = true`. Do not hardcode the version elsewhere.
- **SemVer.** Before `1.0.0`, use `0.MINOR.PATCH`: bump `MINOR` for milestone features or major interaction/UX changes, `PATCH` for bug fixes and small improvements. Pre-releases use suffixes such as `-beta.N` or `-rc.N` (e.g. `0.3.0-rc.1`). From `1.0.0` onward, use standard `MAJOR.MINOR.PATCH`.
- **Normal PRs do not bump the version.** Feature and fix PRs leave `Cargo.toml` unchanged to avoid conflicts between parallel bots. Builds are distinguished by compile-time metadata computed in `crates/nomder-app/build.rs` and exposed as `NOMDER_BUILD_VERSION`: the plain `<version>` only for a clean checkout of the exact `v<version>` tag; otherwise `<version>+dev.<short-sha>` (plus `.dirty` when tracked files are modified), or `<version>+dev` when git metadata is unavailable. It appears in the structured startup log record (`build_version`), the diagnostics report (`app.build_version`; `app.version` stays the plain version) and the typed diagnostics log (`build=`).
- **Releases.** A release is a dedicated release commit/PR that bumps `[workspace.package].version` and records release notes, followed by an annotated or lightweight tag `vX.Y.Z` (or `vX.Y.Z-rc.N`) on that commit. The tag must match `Cargo.toml`. The Windows portable workflow change that checks `v*` tags against `v<version>` and applies the artifact names below is prepared separately (pending owner application, because bot tokens cannot update workflow files); until it is applied, the workflow keeps its previous triggers and `Nomder-windows-<arch>-<run_number>` artifact names. Release artifacts are named `Nomder-v<version>-windows-<arch>`; non-tag builds are named `Nomder-v<version>-dev-<short-sha>-windows-<arch>-<run_number>`. Tagging and publishing releases still require the owner's authorization.
- **Internal versions are independent.** Persisted data and wire/schema versions (e.g. continuous bookmark storage, local history and configuration schemas, diagnostics `schema`) keep their own version numbers and are not tied to the app version.
