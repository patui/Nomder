# Tracked state slots, coarse clocks, and dyn host boundaries (#199)

This records the #199 evaluation of OpenCode's `StateSlots`, coarse host clocks and
`&dyn *Host` boundaries, and the bounded pilot adopted in Nomder.

## Pinned Rune compatibility matrix

Nomder pins Rune `60cc4d6173295bc40ed772d48fe60587ee4b1669` (`patches/rune.lock`) plus the
locked source patches. OpenCode's reference is `d31628b0d7cfbd9cb68dad2ad7cdec9c70736371`
(Rune `591bc516d500b169855c176a50eab40f38c11dec`).

| Requirement | Pinned Rune `60cc4d61` | Result |
| --- | --- | --- |
| `rune::Tracked<T>` public | `deps/rune/crates/rune/src/lib.rs` re-exports `tracked::{Reads, Tracked, TrackedToken, tracked_reads}` | Available |
| `Tracked::new`, `Tracked::untracked`, `Tracked::touch`, `Tracked::version` | `rune-core/src/tracked.rs` | Available |
| `Deref` records a read, `DerefMut` bumps the version | `tracked.rs` `impl Deref/DerefMut for Tracked` | Available |
| `rune::tracked_reads` + `Reads::changed` for invalidation tests | `tracked.rs` | Available |
| `TrackedToken` / `Tracked::token` | `tracked.rs` | Available (not needed by the pilot) |
| Object-safe host traits | Plain Rust traits, no Rune dependency | Available |

Gap list: none. No Rune upgrade, backport, or second reactive engine is required.

## Adopted design

- `crates/nomder-app/src/state_slots.rs`: `Slot<T>` static handles with a process-wide dense
  index, and per-window `StateSlots` storing `Tracked<T>` cells (or `(T, Tracked<()>)` for
  `Slot::new_untracked_mut`). `register` rejects duplicates; missing, duplicate and
  non-split untracked-poll access panic at the caller (`#[track_caller]`).
- `CoarseClock` keeps second/minute wall-clock values and reports a change only when the
  second or minute changes. `AppEnv` exposes `now_ms`, `now_second_ms`, `now_minute_ms` and
  `reduced_motion`; `AppFeedback::show_status` and `AppOverlays` complete the object-safe
  host boundary. `workspace::State` implements all three. OpenCode's session/subagent panel
  identifiers are omitted.
- Pilot subsystem: the Preview code-copy confirmation (`ui::code_copy::Confirmation`), a
  non-core UI state polled every tick. It moved from the direct `State::code_copy` field into
  a split slot, so `workspace::State` swaps one direct field for `slots` and the field count
  stays the same. The per-tick expiry poll uses `poll_mut` and touches the slot only when the
  confirmation actually expires. The confirmation stays keyed by document id, preview
  identity and revision, and each window owns its own table.
- Diagnostics: the exported report gains `"state_slots": {"count", "estimated_heap_bytes"}`
  with no document content or paths. The schema id is unchanged.

## Deferred

Local History UI migration and broader `State` decomposition wait until #131 Phase B
(B1/B2) stabilizes, as the issue proposes. The #177 `workspace::State` ceiling is not
raised; it is tightened only as real fields migrate later.
