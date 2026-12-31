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


# Find highlight geometry (#298), outermost overlay. Normalize only the exact
# complete set while running all prior lock verifiers; never hide local changes.
find_paths=()
find_pre=()
find_post=()
find_extra=()
find_present=0
find_count=0
while IFS=$'\t' read -r find_path find_before find_after || [[ -n "$find_path" ]]; do
  find_after=${find_after%$'\r'}
  case "$find_path" in
    crates/rune-kit-core/src/markdown.rs|crates/rune-kit-core/src/markdown/builder.rs|crates/rune-kit-core/src/markdown/highlight.rs|crates/rune-kit-core/src/markdown/render/inline.rs) ;;
    *) refuse 'invalid Find highlight overlay path' ;;
  esac
  [[ "$find_before" =~ ^[0-9a-f]{40}$ && "$find_after" =~ ^[0-9a-f]{40}$ && "$find_before" != "$find_after" ]] ||
    refuse 'invalid Find highlight overlay hash'
  for known_find in "${find_paths[@]}"; do
    [[ "$known_find" != "$find_path" ]] || refuse 'duplicate Find highlight overlay path'
  done
  [[ -f "deps/rune/$find_path" && ! -L "deps/rune/$find_path" ]] || refuse "modified source $find_path"
  find_blob="$(rune hash-object --path="$find_path" "$find_path")"
  if [[ "$find_blob" == "$find_after" ]]; then find_present=$((find_present + 1)); fi
  find_paths+=("$find_path")
  find_pre+=("$find_before")
  find_post+=("$find_after")
  if [[ "$(rune rev-parse "HEAD:$find_path")" == "$find_before" ]]; then find_extra+=("$find_path"); fi
  find_count=$((find_count + 1))
done < patches/rune-find-highlight-index.lock
[[ "$find_count" -eq 4 ]] || refuse 'incomplete Find highlight overlay lock'
[[ "$find_present" -eq 0 || "$find_present" -eq "$find_count" ]] ||
  refuse 'only part of the Find highlight overlay is applied'
find_normalize=0
if [[ "$find_present" -eq "$find_count" ]]; then find_normalize=1; fi

# Preview table borders (#130): a final overlay. While verifying the prerequisite
# layers, expose their exact preimages without rewriting an already prepared tree.
border_paths=()
border_before=()
border_after=()
border_present=0
border_count=0
while IFS=$'\t' read -r border_path border_pre border_post || [[ -n "$border_path" ]]; do
  border_post=${border_post%$'\r'}
  [[ "$border_path" =~ ^crates/rune-[a-z0-9_/-]+[.]rs$ && "$border_pre" =~ ^[0-9a-f]{40}$ && "$border_post" =~ ^[0-9a-f]{40}$ ]] ||
    refuse 'invalid Preview table border lock entry'
  [[ -f "deps/rune/$border_path" && ! -L "deps/rune/$border_path" ]] ||
    refuse "modified source $border_path"
  border_blob="$(rune hash-object --path="$border_path" "$border_path")"
  if [[ "$border_blob" == "$border_post" ]]; then border_present=$((border_present + 1)); fi
  border_paths+=("$border_path")
  border_before+=("$border_pre")
  border_after+=("$border_post")
  border_count=$((border_count + 1))
done < patches/rune-preview-table-borders.lock
[[ "$border_count" -gt 0 ]] || refuse 'empty Preview table border lock'
[[ "$border_present" -eq 0 || "$border_present" -eq "$border_count" ]] ||
  refuse 'only part of the Preview table border overlay is applied'
border_normalize=0
if [[ "$border_present" -eq "$border_count" ]]; then border_normalize=1; fi

rune() {
  if [[ "${1-}" == hash-object && "$#" -eq 3 && ( "$border_normalize" -eq 1 || "$find_normalize" -eq 1 ) ]]; then
    local actual i
    actual="$(git -C deps/rune "$@")" || return $?
    if [[ "$find_normalize" -eq 1 ]]; then
      for ((i=0; i<find_count; i++)); do
        if [[ "$3" == "${find_paths[$i]}" && "$actual" == "${find_post[$i]}" ]]; then
          actual="${find_pre[$i]}"
          break
        fi
      done
    fi
    if [[ "$border_normalize" -eq 1 ]]; then
      for ((i=0; i<border_count; i++)); do
        if [[ "$3" == "${border_paths[$i]}" && "$actual" == "${border_after[$i]}" ]]; then
          actual="${border_before[$i]}"
          break
        fi
      done
    fi
    printf '%s\n' "$actual"
    return 0
  elif [[ "${1-}" == status && ( "$border_normalize" -eq 1 || "$find_normalize" -eq 1 ) ]]; then
    local raw line extra hidden
    raw="$(git -C deps/rune "$@")" || return $?
    while IFS= read -r line; do
      hidden=0
      if [[ "$border_normalize" -eq 1 && "$line" == " M crates/rune-kit-core/src/markdown/table/rows.rs" ]]; then hidden=1; fi
      if [[ "$find_normalize" -eq 1 ]]; then
        for extra in "${find_extra[@]}"; do
          if [[ "$line" == " M $extra" ]]; then hidden=1; break; fi
        done
      fi
      if [[ "$hidden" -eq 0 ]]; then printf '%s\n' "$line"; fi
    done <<< "$raw"
    return 0
  fi
  git -C deps/rune "$@"
}

status="$(rune status --porcelain=v1 --untracked-files=all)"

# Table structure is a final overlay over the released Rune lock. Its one
# new source is never staged by bootstrap and may be untracked only when exact.
table_new_path="crates/rune-markdown/src/blocks/table_source.rs"
table_paths=()
table_before=()
table_after=()
table_seen_base=()
table_count=0
table_new_count=0
table_present=0
table_record=$'^([a-z0-9_/-]+[.]rs)\t(absent|[0-9a-f]{40})\t([0-9a-f]{40})$'

table_blob() {
  local path="$1" file="deps/rune/$1"
  if [[ -L "$file" ]]; then refuse "non-regular table source $path"; fi
  if [[ ! -e "$file" ]]; then
    printf 'absent\n'
  elif [[ -f "$file" ]]; then
    rune hash-object --path="$path" "$path"
  else
    refuse "non-regular table source $path"
  fi
}

table_index() {
  table_idx=-1
  local n
  for ((n=0; n<table_count; n++)); do
    if [[ "${table_paths[n]}" == "$1" ]]; then table_idx=$n; return; fi
  done
}

while IFS= read -r line; do
  line=${line%$'\r'}
  [[ "$line" =~ $table_record ]] || refuse 'invalid table source lock entry'
  path="${BASH_REMATCH[1]}" before="${BASH_REMATCH[2]}" after="${BASH_REMATCH[3]}"
  [[ "$path" == crates/rune-*/src/* && "$before" != "$after" ]] || refuse 'invalid table source lock entry'
  table_index "$path"
  [[ "$table_idx" -eq -1 ]] || refuse 'duplicate table source lock entry'
  if [[ "$before" == absent ]]; then
    [[ "$path" == "$table_new_path" &&
       -z "$(rune ls-tree HEAD -- "$path")" && -z "$(rune ls-files --stage -- "$path")" ]] ||
      refuse "unexpected tracked or staged new table source $path"
    if rune check-ignore -q -- "$path"; then
      refuse "ignored new table source $path"
    else
      [[ "$?" -eq 1 ]] || refuse "could not check ignore status of $path"
    fi
    table_new_count=$((table_new_count + 1))
  else
    [[ "$path" != "$table_new_path" ]] || refuse 'invalid preimage for new table source'
  fi
  blob="$(table_blob "$path")"
  if [[ "$blob" == "$after" ]]; then table_present=$((table_present + 1)); fi
  table_paths+=("$path")
  table_before+=("$before")
  table_after+=("$after")
  table_seen_base+=(0)
  table_count=$((table_count + 1))
done < patches/rune-table-structure.lock
[[ "$table_new_count" -eq 1 && "$table_count" -gt 1 ]] || refuse 'incomplete table source lock'
[[ "$table_present" -eq 0 || "$table_present" -eq "$table_count" ]] ||
  refuse 'only part of the table overlay is applied'

# The lock identifies every modified blob. Handle both initially clean Rune
# and existing checkouts with the exact previously shipped patch blobs only.
expected=""
ready=""
pending=""
upgrade=""
find_incremental_upgrade=""
table_upgrade=""
static_window_upgrade=""
empty_cells_upgrade=""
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
    table_index "$path"
    if [[ "$table_idx" -ge 0 ]]; then
      [[ "$patched" == "${table_before[table_idx]}" ]] || refuse "inconsistent table overlay base for $path"
      table_seen_base[table_idx]=1
      if [[ "$table_present" -eq "$table_count" ]]; then blob="$patched"; fi
    fi
    if [[ "$piece" == rune-verified-preview-find.patch &&
          "$path" == crates/rune-kit-core/src/markdown/find.rs &&
          "$blob" == 0b63cdb6b5dee0590e71dcb9d2af9d0bf86a48a6 && "$patched" == 05a3936ac92a962b4df1225c378c180b152952ac ]]; then
      expected="${expected} M $path"$'\n'
      ready="${ready}$piece"$'\n'
      upgrade="$PWD/patches/rune-verified-preview-find-dialect-upgrade.patch"
      find_incremental_upgrade="$PWD/patches/rune-verified-preview-find-incremental-upgrade.patch"
    elif [[ "$piece" == rune-verified-preview-find.patch &&
            "$path" == crates/rune-kit-core/src/markdown/find.rs &&
            "$blob" == d352219da2e7f366c1b32e4647ce4a44bfc59f93 && "$patched" == 05a3936ac92a962b4df1225c378c180b152952ac ]]; then
      expected="${expected} M $path"$'\n'
      ready="${ready}$piece"$'\n'
      find_incremental_upgrade="$PWD/patches/rune-verified-preview-find-incremental-upgrade.patch"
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
    elif [[ "$piece" == rune-adaptive-tables.patch &&
            "$path" == crates/rune-kit-core/src/markdown/table.rs &&
            "$blob" == b00fbeb5d96ee74942e459d380f6c1720718b246 &&
            "$patched" == 781e0a963ca0814325551e2ede377feadad1eae1 ]]; then
      # Already upgraded table renderer: every row keeps its empty cells.
      expected="${expected} M $path"$'\n'
      ready="${ready}$piece"$'\n'
      empty_cells_upgrade="$PWD/patches/rune-preview-empty-table-cells.patch"
    elif [[ "$piece" == rune-preview-image-placement.patch ]]; then
      # Placement identity is applied after every prerequisite patch (see below).
      case "$blob" in
        "$patched") expected="${expected} M $path"$'\n'; ready="${ready}$piece"$'\n' ;;
        "$base") expected="${expected}" ;;
        *) refuse "modified source $path" ;;
      esac
    elif [[ "$path" == crates/rune-kit-core/src/markdown/render/blocks/window.rs &&
            "$blob" == 223f88877e6b0ee5d212695aa0564030d6132537 &&
            "$patched" == 018106a0ab5cf3941684926994c9451a9a1653a2 ]]; then
      # Already carrying the Preview image placement identity.
      expected="${expected} M $path"$'\n'
      ready="${ready}$piece"$'\n'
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
for ((i=0; i<table_count; i++)); do
  if [[ "${table_seen_base[i]}" -eq 1 ]]; then continue; fi
  path="${table_paths[i]}"
  before="${table_before[i]}"
  if [[ "$before" != absent ]]; then
    [[ "$(rune rev-parse "HEAD:$path")" == "$before" ]] || refuse "inconsistent table overlay base for $path"
  fi
  blob="$(table_blob "$path")"
  if [[ "$table_present" -eq "$table_count" ]]; then
    if [[ "$before" == absent ]]; then
      expected="${expected}?? $path"$'\n'
    else
      expected="${expected} M $path"$'\n'
    fi
  else
    [[ "$blob" == "$before" ]] || refuse "modified table source $path"
  fi
done
# Late follow-up patches over files the released lock never touched: the Windows titlebar
# double-click guard and the staged hand-over reveal (#86). An existing checkout already
# carrying the table overlay still receives them.
late_patches=()
if [[ "$table_present" -eq "$table_count" && -n "$pending" ]] &&
   [[ -z "$(printf '%s\n' "$pending" | sed '/^$/d' | LC_ALL=C sort -u | grep -Fxv -e rune-win32-titlebar-dblclick-guard.patch -e rune-handover-staged-reveal.patch -e rune-el-child-buffer-reuse.patch -e rune-win32-startup-font-fallback.patch)" ]]; then
  while IFS= read -r piece; do
    if printf '%s\n' "$ready" | grep -Fxq -- "$piece"; then
      refuse "only part of $piece is applied"
    fi
    late_patches+=("$PWD/patches/$piece")
  done < <(printf '%s\n' "$pending" | sed '/^$/d' | LC_ALL=C sort -u)
  pending=""
fi
if [[ "$table_present" -eq "$table_count" && -n "$pending$upgrade$table_upgrade$static_window_upgrade" ]]; then
  refuse 'table overlay with incomplete prerequisite patches'
fi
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
if [[ -n "$find_incremental_upgrade" ]]; then
  rune apply --check --ignore-space-change --whitespace=error "$find_incremental_upgrade"
  rune apply --ignore-space-change --whitespace=error "$find_incremental_upgrade"
fi
# A fresh or migrated checkout reaches the previously shipped table renderer first;
# upgrade that exact blob so every Preview table row keeps its empty cells.
if [[ "$(rune hash-object --path=crates/rune-kit-core/src/markdown/table.rs crates/rune-kit-core/src/markdown/table.rs)" == 781e0a963ca0814325551e2ede377feadad1eae1 ]]; then
  rune apply --check --ignore-space-change --whitespace=error "$PWD/patches/rune-preview-empty-table-cells.patch"
  rune apply --ignore-space-change --whitespace=error "$PWD/patches/rune-preview-empty-table-cells.patch"
fi
if [[ "${#late_patches[@]}" -gt 0 ]]; then
  rune apply --check --ignore-space-change --whitespace=error "${late_patches[@]}"
  rune apply --ignore-space-change --whitespace=error "${late_patches[@]}"
fi
# Preview image placement identity (#162): applied last, over the patched window rows.
if [[ "$(rune hash-object --path=crates/rune-kit-core/src/markdown/image.rs crates/rune-kit-core/src/markdown/image.rs)" == b47c946f0ac8234709cfa98ecdc935c8a2be8018 ]]; then
  rune apply --check --ignore-space-change --whitespace=error "$PWD/patches/rune-preview-image-placement.patch"
  rune apply --ignore-space-change --whitespace=error "$PWD/patches/rune-preview-image-placement.patch"
fi
# Check the prerequisite before applying the overlay, then check the complete
# final lock (including exact untracked content and the complete status set).
if [[ "$table_present" -eq 0 ]]; then
  for i in "${!targets[@]}"; do
    path="${targets[$i]}"
    [[ "$(rune hash-object --path="$path" "$path")" == "${patched_blobs[$i]}" || ( "$path" == crates/rune-kit-core/src/markdown/table.rs && "${patched_blobs[$i]}" == 781e0a963ca0814325551e2ede377feadad1eae1 && "$(rune hash-object --path="$path" "$path")" == b00fbeb5d96ee74942e459d380f6c1720718b246 ) || ( "$path" == crates/rune-kit-core/src/markdown/render/blocks/window.rs && "${patched_blobs[$i]}" == 018106a0ab5cf3941684926994c9451a9a1653a2 && "$(rune hash-object --path="$path" "$path")" == 223f88877e6b0ee5d212695aa0564030d6132537 ) ]] ||
      refuse "patch output did not match the lock for $path"
  done
  overlay="$PWD/patches/rune-table-structure.patch"
  rune apply --check --ignore-space-change --whitespace=error "$overlay"
  rune apply --ignore-space-change --whitespace=error "$overlay"
fi

expected=""
for i in "${!targets[@]}"; do
  path="${targets[$i]}"
  want="${patched_blobs[$i]}"
  if [[ "$path" == crates/rune-kit-core/src/markdown/table.rs && "$want" == 781e0a963ca0814325551e2ede377feadad1eae1 ]]; then want=b00fbeb5d96ee74942e459d380f6c1720718b246; fi
  if [[ "$path" == crates/rune-kit-core/src/markdown/render/blocks/window.rs && "$want" == 018106a0ab5cf3941684926994c9451a9a1653a2 ]]; then want=223f88877e6b0ee5d212695aa0564030d6132537; fi
  table_index "$path"
  if [[ "$table_idx" -ge 0 ]]; then want="${table_after[table_idx]}"; fi
  [[ "$(rune hash-object --path="$path" "$path")" == "$want" ]] ||
    refuse "patch output did not match the lock for $path"
  expected="${expected} M $path"$'\n'
done
for ((i=0; i<table_count; i++)); do
  path="${table_paths[i]}"
  [[ "$(table_blob "$path")" == "${table_after[i]}" ]] ||
    refuse "table patch output did not match the lock for $path"
  if [[ "${table_seen_base[i]}" -eq 0 ]]; then
    if [[ "${table_before[i]}" == absent ]]; then
      expected="${expected}?? $path"$'\n'
    else
      expected="${expected} M $path"$'\n'
    fi
  fi
done
contents="$(printf '%s\n' "$expected" | sed '/^$/d' | LC_ALL=C sort)"
[[ "$(rune status --porcelain=v1 --untracked-files=all)" == "$contents" ]] ||
  refuse 'table patch status did not match the lock'
# Apply and verify the final Preview table border overlay.
border_normalize=0
if [[ "$border_present" -eq 0 ]]; then
  for ((border_i=0; border_i<border_count; border_i++)); do
    path="${border_paths[$border_i]}"
    [[ "$(rune hash-object --path="$path" "$path")" == "${border_before[$border_i]}" ]] ||
      refuse "patch output did not match the Preview table border base for $path"
  done
  rune apply --check --ignore-space-change --whitespace=error "$PWD/patches/rune-preview-table-borders.patch"
  rune apply --ignore-space-change --whitespace=error "$PWD/patches/rune-preview-table-borders.patch"
fi
for ((border_i=0; border_i<border_count; border_i++)); do
  path="${border_paths[$border_i]}"
  [[ "$(rune hash-object --path="$path" "$path")" == "${border_after[$border_i]}" ]] ||
    refuse "patch output did not match the Preview table border lock for $path"
  expected="${expected} M $path"$'\n'
done
contents="$(printf '%s\n' "$expected" | sed '/^$/d' | LC_ALL=C sort -u)"
[[ "$(rune status --porcelain=v1 --untracked-files=all)" == "$contents" ]] ||
  refuse 'Preview table border patch status did not match the lock'
# Apply the last Find highlight overlay over the exact previous final tree.
find_normalize=0
if [[ "$find_present" -eq 0 ]]; then
  for ((i=0; i<find_count; i++)); do
    path="${find_paths[$i]}"
    [[ "$(rune hash-object --path="$path" "$path")" == "${find_pre[$i]}" ]] ||
      refuse "patch output did not match the Find highlight base for $path"
  done
  rune apply --check --ignore-space-change --whitespace=error "$PWD/patches/rune-find-highlight-index.patch"
  rune apply --ignore-space-change --whitespace=error "$PWD/patches/rune-find-highlight-index.patch"
fi
for ((i=0; i<find_count; i++)); do
  path="${find_paths[$i]}"
  [[ "$(rune hash-object --path="$path" "$path")" == "${find_post[$i]}" ]] ||
    refuse "patch output did not match the Find highlight lock for $path"
  expected="${expected} M $path"$'\n'
done
contents="$(printf '%s\n' "$expected" | sed '/^$/d' | LC_ALL=C sort -u)"
[[ "$(rune status --porcelain=v1 --untracked-files=all)" == "$contents" ]] ||
  refuse 'Find highlight patch status did not match the lock'

[[ "${1-}" != "--prepare-only" ]] || exit 0
cargo build --locked --release
