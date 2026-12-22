#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
case "$#:${1-}" in
  0:|1:--prepare-only) ;;
  *) printf 'Usage: %s [--prepare-only]\n' "$0" >&2; exit 2 ;;
esac
IFS= read -r rev < patches/rune.lock
rev=${rev%$'\r'}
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

# The lock identifies every modified blob. Handle both initially clean Rune
# and existing checkouts with the exact previously shipped patch blobs only.
expected=""
ready=""
pending=""
upgrade=""
table_upgrade=""
static_window_upgrade=""
targets=()
patched_blobs=()
entries=0
{
  IFS= read -r _rev
  while IFS=$'\t' read -r piece path base patched; do
    patched=${patched%$'\r'}
    [[ -n "$piece" && -n "$path" && "$base" =~ ^[0-9a-f]{40}$ && "$patched" =~ ^[0-9a-f]{40}$ ]] ||
      refuse 'invalid source lock entry'
    blob="$(rune hash-object --path="$path" "$path")"
    if [[ "$piece" == rune-verified-preview-find.patch &&
          "$path" == crates/rune-kit-core/src/markdown/find.rs &&
          "$blob" == 0b63cdb6b5dee0590e71dcb9d2af9d0bf86a48a6 && "$patched" == d352219da2e7f366c1b32e4647ce4a44bfc59f93 ]]; then
      expected="${expected} M $path"$'\n'
      ready="${ready}$piece"$'\n'
      upgrade="$PWD/patches/rune-verified-preview-find-dialect-upgrade.patch"
    elif [[ "$piece" == rune-adaptive-tables.patch &&
            "$path" == crates/rune-kit-core/src/markdown/cache.rs &&
            "$blob" == 36e39d41162f39444d9cfe21074cb83cb8313bdb ]]; then
      # Only the exact previously distributed Find cache is accepted here.
      # Other files in the new piece must still be pristine.
      expected="${expected} M $path"$'\n'
      pending="${pending}$piece"$'\n'
      table_upgrade="$PWD/patches/rune-adaptive-tables-upgrade.patch"
    elif [[ "$piece" == rune-adaptive-tables.patch &&
            "$path" == crates/rune-kit-core/src/markdown.rs &&
            "$blob" == 702bedd671c2f104b6c6be111a585c3beac8bcb6 &&
            "$patched" == 89469af1aa3a2b68c401f8568ea7da417df2c353 ]]; then
      # Upgrade only the exact released V6 renderer. Keep other adaptive-table blobs unchanged.
      expected="${expected} M $path"$'\n'
      ready="${ready}$piece"$'\n'
      static_window_upgrade="$PWD/patches/rune-adaptive-tables-phase-b-upgrade.patch"
    else
      case "$blob" in
        "$patched") expected="${expected} M $path"$'\n'; ready="${ready}$piece"$'\n' ;;
        "$base") pending="${pending}$piece"$'\n' ;;
        *) refuse "modified source $path" ;;
      esac
    fi
    entries=$((entries + 1))
    targets+=("$path")
    patched_blobs+=("$patched")
  done
} < patches/rune.lock
[[ "$entries" -gt 0 ]] || refuse 'empty source lock'
contents="$(printf '%s\n' "$expected" | sed '/^$/d' | LC_ALL=C sort)"
[[ "$status" == "$contents" ]] || refuse 'unexpected staged, untracked or modified files'
if [[ -n "$table_upgrade" ]] &&
   ! printf '%s\n' "$expected" | grep -Fxq -- ' M crates/rune-kit-core/src/markdown/find.rs'; then
  refuse 'only the legacy Rune Find cache is applied'
fi
patches=()
if [[ -n "$pending" ]]; then
  while IFS= read -r piece; do
    if [[ -n "$ready" ]] && printf '%s\n' "$ready" | grep -Fxq -- "$piece"; then
      refuse "only part of $piece is applied"
    fi
    if [[ "$piece" == rune-adaptive-tables.patch && -n "$table_upgrade" ]]; then
      patches+=("$table_upgrade")
    else
      patches+=("$PWD/patches/$piece")
    fi
  done < <(printf '%s\n' "$pending" | sed '/^$/d' | LC_ALL=C sort -u)
fi
if [[ -n "$upgrade" ]]; then
  patches+=("$upgrade")
fi
if [[ -n "$static_window_upgrade" ]]; then
  patches+=("$static_window_upgrade")
fi
if [[ "${#patches[@]}" -gt 0 ]]; then
  rune apply --check --ignore-space-change --whitespace=error "${patches[@]}"
  rune apply --ignore-space-change --whitespace=error "${patches[@]}"
fi
for i in "${!targets[@]}"; do
  path="${targets[$i]}"
  [[ "$(rune hash-object --path="$path" "$path")" == "${patched_blobs[$i]}" ]] ||
    refuse "patch output did not match the lock for $path"
done
[[ "${1-}" != "--prepare-only" ]] || exit 0
cargo build --locked --release
