#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
rev=60cc4d6173295bc40ed772d48fe60587ee4b1669
mkdir -p deps
if [[ ! -d deps/rune/.git ]]; then
  git init deps/rune
  git -C deps/rune remote add origin https://github.com/anomalyco/rune.git
fi
if [[ "$(git -C deps/rune rev-parse HEAD 2>/dev/null || true)" != "$rev" ]]; then
  git -C deps/rune fetch --depth 1 origin "$rev"
  git -C deps/rune checkout --detach "$rev"
fi
if [[ -n "$(git -C deps/rune status --porcelain)" ]]; then echo "Rune checkout is dirty; refusing build" >&2; exit 1; fi
cargo build --locked --release
