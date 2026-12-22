# Stage C continuous-preview replay contract

The scripts target the **dedicated `continuous-replay` Cargo example**, which uses the same renderer and controller as Nomder. This example requires the `continuous-replay` feature and is not packaged with the app. The regular `nomder` binary does not read the test control directory. The replay can hold an actual background completion and drive the normal viewport controller; no renderer output is simulated.

Input is a new private throwaway directory passed as `NOMDER_CONTINUOUS_TEST_CONTROL`. All messages are ≤4 KiB JSON written by a sole owner to a temporary sibling path then atomically renamed. Only ASCII phase/ticket names shown here are recognized. They contain authored fixture bytes/IDs, never real user text or filenames.

| Record | Author | Required fields and semantics |
|---|---|---|
| `arm.json` | test | `version:1`, `hold_once:[...]`, names in `publish-plan`, `publish-anchor`. Enable the experimental path for this synthetic run. |
| `arrived-publish-plan.json` | app hook | `phase:"publish-plan",ticket,epoch`. The plan exists, but the hook must hold delivery at the optional semantic publication boundary, leaving existing first page/physical indexing, navigation and Find available. Never block UI or original paging lane while held. |
| `arrived-publish-anchor.json` | app hook | `phase:"publish-anchor",ticket,epoch,source_byte`. The actual worker has decoded the target unit; result has not yet reached the same UI publication gate as a normal job. One hold per run. |
| `release-<ticket>.json` | test | `ticket,deliver_superseded:false`. Resume the held result. In the one stale test this is true to deliver the *already prepared* old completion through the normal UI receiver after the reload. Cancellation still runs normally; a test-only injection models the result having already been queued, and never overrides the production guard. |
| `seek-<ticket>.json` | test | `ticket,source_byte`. Call the actual continuous view source-anchor navigation controller, not a script-only geometry mutation. Respond by updating snapshot only after the matching marker was requested on the mounted viewport. |
| `state.json` | app hook | `epoch` (new positive number on actual source replacement/reload), `frame` (positive serial of the matched submitted frame within this application), `mode:paged\|continuous`, `status:planning\|ready\|active\|compatibility`, `reason` for compatibility, `source_byte` durable real viewport anchor, `viewport_offset` (numeric wide scroll offset in the current viewport; wheel must advance it on a new frame, not merely leave previously visible pixels in place), `last_seek` (ticket of an applied seek), `last_discarded` (ticket rejected as stale after real receiver delivery). Evidence must reflect actual controller state; do not copy expected anchor from arm file. |

UI stable probes: current controls `large-reader`, `large-reader-mode`, `page-next`, `page-jump`, `page-count`, `find`, `next`, `close-find`, `disk-hit-1` remain while paging. New experimental actual controls `continuous-status`, `continuous-open`, and rendered continuous `continuous-view`. Status text must clearly indicate preparation/compatibility, not be hidden test-only pretend text. Captures use actual Rune headless frame outputs; software Vulkan is acceptable for functional pixels, not hardware-GPU performance evidence. Local Tesseract OCR reads the synthetic snapshots to prove the start/left/right/tail tokens truly appeared instead of relying on a tall off-screen element's tree payload.

The stale scenario replaces a same-length authored ALPHA source with BRAVO atomically at the same name, disables watcher for determinism, and invokes the normal Ctrl+R reload. It waits for a new real source epoch/BRAVO frame before releasing the parked ALPHA completion, then requires explicit stale rejection and a BRAVO pixel recheck. No synthetic script calls the production user's files. The assertions still require a real completed example build; fixture generation alone does not run the UI.

## Reproduce the no-GUI checks

```sh
python3 tests/continuous-ui/fixtures.py /tmp/nomder-continuous-fixtures
python3 tests/continuous-ui/selfcheck.py /tmp/nomder-continuous-fixtures
rustc --edition 2024 -Awarnings tests/continuous-ui/check_fixture_core.rs -o /tmp/nomder-fixture-core
/tmp/nomder-fixture-core /tmp/nomder-continuous-fixtures
```

Use a missing output directory. The fixture requests 3 ×18 MiB on disk. Its ALPHA/BRAVO copies are the exact same length and have the same marker byte offsets; in both positive files the real current pager cuts first at 24,576 and then at 57,344 (the latter between the two fence witness lines). The Core B probe must see one entire fence across that cut and retain the final heading. A distinct same-size file inserts a document reference definition in its last physical page, which must force Compatibility without publishing partial semantics.

## Reproduce the real UI replay

```sh
cargo build --locked --example continuous-replay --features continuous-replay,rune/tooling
OMP_THREAD_LIMIT=1 OMP_NUM_THREADS=1 \
  python3 tests/continuous-ui/replay.py /tmp/nomder-continuous-ui \
  --binary target/debug/examples/continuous-replay --icd /path/to/lavapipe.icd.json --scenario all
```

Dependencies: Python 3, Linux, an English local Tesseract model, and the desktop Rust/Rune tooling build with the adapter defined above. Use an idle test host; screenshots and OCR run after frame markers and are never timed for performance. The scenarios check (1) current paged first screen/Find while the optional plan and target are held; real same-byte transition and two marker lines in one continuous framebuffer, followed by true wheel motion in that viewport, (2) fallback with the final content still visible through the old pager, (3) same-name, equal-size atomic reload and explicit rejection of the older prepared completion, with the new screenshot still visible. The normal app has no continuation adapter; do not report any of these UI scenarios as passed from the fixture-only checks.

## Try the experiment in an ordinary build

The setting is opt-in for the ordinary binary. Start `NOMDER_CONTINUOUS_PREVIEW=1 nomder /path/to/large.md` to try it; without that setting the app keeps the existing page-local preview. The ordinary build never accepts the replay controls, even when the preview experiment is enabled. Open an eligible read-only document, wait for **Continuous view available**, and select **Use continuous preview** at the top of the current page. The original pager remains available while preparing and for compatibility when the document cannot be split without changing Markdown semantics. Markdown editing limits are unchanged.

This slice does not provide document-wide navigation in continuous mode or persist continuous scroll positions across restart. Existing source Find takes you to the relevant paged view. **Paged preview** returns to the page from which you entered. The controlled 18 MiB scenarios are functional evidence, not startup/latency benchmarks or evidence of a 1 GiB continuous rendering capability.

To verify the packaging boundary with an ordinary binary, rather than an example:

```sh
cargo build --locked --bin nomder --features rune/tooling
OMP_THREAD_LIMIT=1 OMP_NUM_THREADS=1 \
  python3 tests/continuous-ui/verify-normal.py /tmp/nomder-continuous-normal \
  --binary target/debug/nomder --icd /path/to/lavapipe.icd.json
```

It checks default paging, an explicit opt-in round-trip at a verified page, and that neither run consumed a deliberately planted example control file.
