#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
case "$#:${1-}" in
  0:|1:--prepare-only) ;;
  *) printf 'Usage: %s [--prepare-only]\n' "$0" >&2; exit 2 ;;
esac
{
  IFS= read -r rev
  IFS= read -r path
  IFS= read -r base
  IFS= read -r patched
} < patches/rune.lock
patch="$PWD/patches/rune-leading-ascii-bidi.patch"
rune() { git -C deps/rune "$@"; }
refuse() { printf 'Unexpected Rune checkout at deps/rune (%s); refusing to overwrite local work.\n' "$1" >&2; exit 1; }

if [[ ! -e deps/rune/.git ]]; then
  [[ ! -e deps/rune ]] || refuse 'missing Git metadata'
  mkdir -p deps
  git init deps/rune
  rune remote add origin https://github.com/anomalyco/rune.git
fi
found="$(rune rev-parse --verify --quiet HEAD || true)"
status="$(rune status --porcelain=v1 --untracked-files=all)"
if [[ "$found" != "$rev" ]]; then
  [[ -z "$status" ]] || refuse 'different commit with local changes'
  if ! rune cat-file -e "$rev^{commit}" 2>/dev/null; then
    rune fetch --depth 1 origin "$rev"
  fi
  rune checkout --detach "$rev"
  status="$(rune status --porcelain=v1 --untracked-files=all)"
fi

blob="$(rune hash-object --path="$path" "$path")"
if [[ "$status" == " M $path" && "$blob" == "$patched" ]]; then
  : # Exactly Nomder's already-applied patch, without staged or other changes.
elif [[ -z "$status" && "$blob" == "$base" ]]; then
  rune apply --check --ignore-space-change --whitespace=error "$patch"
  rune apply --ignore-space-change --whitespace=error "$patch"
  [[ "$(rune hash-object --path="$path" "$path")" == "$patched" ]] || refuse 'patch output did not match the lock'
else
  refuse 'dirty or different from the exact Nomder patch'
fi
[[ "${1-}" != "--prepare-only" ]] || exit 0
cargo build --locked --release
