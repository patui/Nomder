# Adaptive Markdown table regression

These are synthetic, opt-in Linux program replays. They do not time the app,
contact the network or modify fixture files. Use a Nomder binary built with
Rune tooling and an available Vulkan test device. A Lavapipe driver here
checks renderer behavior, not performance or physical-GPU acceptance.

```sh
# Generate repeatable UTF-8 inputs and a SHA-256 manifest (without running Nomder):
python3 tests/adaptive-table/replay.py /tmp/nomder-table-fixtures --fixture-only

# Record full/split frames, node geometry, and ordinary/URL/windowed wrap checks:
python3 tests/adaptive-table/replay.py /tmp/nomder-table-real \
  --binary /path/to/nomder --icd /path/to/lavapipe.json \
  --build '<exact git tree, dependency pin, build profile, binary hash>' \
  --fixture all --style both --require-wrap

# Exercise actual wheel/resize/divider interactions, one process at a time:
python3 tests/adaptive-table/interaction.py /tmp/nomder-table-input \
  --binary /path/to/nomder --icd /path/to/lavapipe.json --style both --scenario all

# Reproduce the deep GitHub-style row resize regression using a real wheel gesture:
python3 tests/adaptive-table/wheel_anchor.py /tmp/nomder-table-wheel \
  --binary /path/to/nomder --icd /path/to/lavapipe.json \
  --fixture-root /tmp/nomder-table-real --style github --case windowed

# Edit a synthetic document, exercise nested tables, and restart in split mode:
python3 tests/adaptive-table/lifecycle.py /tmp/nomder-table-lifecycle \
  --binary /path/to/nomder --icd /path/to/lavapipe.json --style both --scenario all

# Exercise clean and previously prepared pinned Rune worktrees in offline clones:
python3 tests/verify-rune-adaptive-table-upgrade.py ./deps/rune
```

The normal prose fixture has mixed CJK and English, a narrow number column, and
a short reference row. The uninterrupted URL fixture isolates the longest-word
minimum from ordinary wrapping. The rich windowed document exceeds 64 KiB
with >32 top-level blocks and 104 table body rows; the replay checks its
actual virtual render paths. The first check captures full and 439.5-point
split frames with the final numeric cell clipped or visible as evidence,
compares row heights, and counts actual ink bands in the long cell. Use
`--zoom 150`, for example, to test stored preview zoom separately without
multiplying window dimensions. Each output directory should be fresh.

`--require-wrap` is a test exit gate, not a report on startup quality. Exact
98855dd fails all six narrow-view checks. The App-width-only prototype fixes
ordinary and virtualized tables in both styles but still fails the two
uninterrupted URL cases. Its overall gate should remain red until that gap is
addressed, with no need to rewrite the fixture.

The interaction script identifies each case separately. It must observe a
real wheel gesture bringing the final column/code edge into view, not just
an off-screen text node. It checks code in a standalone document and before a table in the same document.
A separate pathological link label verifies that a roughly 2 KiB unbroken
token retains horizontal scroll instead of filling the viewport with finely
wrapped lines. Its short URL target keeps this test independent of URL policy.
It also checks multiple window widths and a split divider change, and probes
visibility of named reading targets. Copy/source
mapping, scrolling to unsampled far virtual rows, and physical-GPU resize
remain separate validation steps; do not claim they passed from this probe.

## Find inside a deep windowed table

`deep_find.py` drives the unfaked Nomder executable using Rune's stdio frame
acknowledgements. It keeps Find open, records both the first observed frame
after F3 and a separate idle frame, and demands a target-row marker plus actual
amber highlight pixels *inside* the Markdown viewport. A match count is not a
pass. The two-table case exercises equal row indexes in different tables,
both directions, wraparound, and optionally resizing/150% zoom.

```sh
python tests/adaptive-table/deep_find.py /tmp/nomder-deep-find \
  --binary /path/to/nomder --sha EXACT_BINARY_SHA256 --commit EXACT_TREE \
  --icd /path/to/lvp_icd.json --scenario both --style both
```

To replay the pre-recovery release-blocking failure without muting failed
frames, use `--scenario historical --expect observe` on the comparison binary.
The script always records whether the same strict gate passed. It never
requires a benchmark deadline, never writes original files, and does not make a
physical GPU performance claim. `--fixture-only` verifies the historical source
SHA and generates the separate two-table case without a binary.
