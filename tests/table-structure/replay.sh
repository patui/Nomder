#!/usr/bin/env bash
# Direct, offline tests using the actual zero-dependency Rune Markdown parser.
set -euo pipefail
if [[ $# -ne 3 ]]; then
  printf 'Usage: %s /pinned-rune-before /pinned-rune-with-adapter /new-output-directory\n' "$0" >&2
  exit 2
fi
base=$(realpath "$1")
candidate=$(realpath "$2")
out=$(realpath -m "$3")
test_dir=$(cd "$(dirname "$0")" && pwd)
rustc=${RUSTC:-rustc}
mkdir "$out"
"$rustc" --edition 2024 --crate-type rlib --crate-name rune_markdown \
  "$base/crates/rune-markdown/src/lib.rs" -o "$out/librune_markdown_baseline.rlib"
"$rustc" --edition 2024 --test --extern "rune_markdown=$out/librune_markdown_baseline.rlib" \
  "$test_dir/legacy-shape-red.rs" -o "$out/baseline-red"
set +e
"$out/baseline-red" --test-threads=1 --nocapture > "$out/baseline-red.log" 2>&1
red=$?
set -e
cat "$out/baseline-red.log"
[[ "$red" -eq 101 ]]
grep -Fq 'the published event-only shape is lossy' "$out/baseline-red.log"
grep -Fq 'left: ["one", "two"]' "$out/baseline-red.log"
grep -Fq 'right: ["one", "two", "hidden witness"]' "$out/baseline-red.log"
"$rustc" --edition 2024 --crate-type rlib --crate-name rune_markdown \
  "$candidate/crates/rune-markdown/src/lib.rs" -o "$out/librune_markdown_with_adapter.rlib"
"$rustc" --edition 2024 --test --extern "rune_markdown=$out/librune_markdown_with_adapter.rlib" \
  "$test_dir/actual-rune.rs" -o "$out/candidate-test"
"$out/candidate-test" --test-threads=1 --nocapture 2>&1 | tee "$out/candidate-test.log"
