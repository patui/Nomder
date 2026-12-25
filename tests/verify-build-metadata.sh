#!/usr/bin/env bash
# Regression for #90: incremental builds must embed the current Git revision.
#
# Builds the real nomder binary repeatedly in a temporary normal checkout and
# in a linked Git worktree, changing the revision between builds (doc-only and
# product commits, branch switches, detached HEAD, dirty transitions, packed
# refs, release tags, update-ref), and checks the build version embedded in the
# binary against Git. Also checks that an unchanged rebuild stays fresh and
# that a source tree without .git falls back to <version>+dev.
#
# Usage: bash tests/verify-build-metadata.sh
# Environment: NOMDER_BUILD_METADATA_TARGET (scratch Cargo target dir).
set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
scratch="$(mktemp -d "${TMPDIR:-/tmp}/nomder-build-metadata.XXXXXX")"
target="${NOMDER_BUILD_METADATA_TARGET:-$scratch/target}"
failures=0
trap 'git -C "$scratch/normal" worktree remove --force "$scratch/linked" >/dev/null 2>&1 || true; rm -rf "$scratch"' EXIT

git_q() { git -c user.name=nomder-test -c user.email=nomder-test@example.invalid -c commit.gpgsign=false "$@"; }

embedded_version() {
  # The startup record stores the build version directly before "build_version".
  local found
  found="$(strings -n 6 "$target/debug/nomder" \
    | grep -oE 'autosave_env_disabled[0-9]+\.[0-9]+\.[0-9]+[^ ]*build_version' \
    | sed -E 's/^autosave_env_disabled//; s/build_version$//' | sort -u | tr '\n' ' ')"
  printf '%s' "${found% }"
}

pkg_version() { sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1; }

expected_version() {
  local pkg sha dirty=""
  pkg="$(pkg_version)"
  if ! sha="$(git rev-parse --short=7 HEAD 2>/dev/null)"; then
    printf '%s+dev' "$pkg"; return
  fi
  [[ -n "$(git status --porcelain --untracked-files=no)" ]] && dirty=".dirty"
  if [[ -z "$dirty" ]] && git tag --points-at HEAD | grep -qx "v$pkg"; then
    printf '%s' "$pkg"
  else
    printf '%s+dev.%s%s' "$pkg" "$sha" "$dirty"
  fi
}

last_build_state=""
build() {
  local log="$scratch/build.log"
  CARGO_TARGET_DIR="$target" cargo build --locked --features rune/tooling --bin nomder -v >"$log" 2>&1 \
    || { cat "$log"; exit 1; }
  if grep -qE '^ *(Compiling|Dirty) nomder v' "$log"; then last_build_state=rebuilt; else last_build_state=fresh; fi
}

check() { # label, expected build state (rebuilt|fresh|any)
  local label="$1" want_state="$2" got want ok=PASS
  build
  got="$(embedded_version)"; want="$(expected_version)"
  if [[ "$got" != "$want" ]] || [[ "$want_state" != any && "$last_build_state" != "$want_state" ]]; then
    ok=FAIL; failures=$((failures + 1))
  fi
  printf '%s %-44s build=%-7s embedded=%s expected=%s\n' "$ok" "$label" "$last_build_state" "$got" "$want"
}

scenario() { # label
  local label="$1" branch pkg before
  check "$label baseline" any
  # The first build after a checkout can refresh Git's index stat cache once;
  # settle, then require the next unchanged rebuild to reuse the binary.
  build
  check "$label unchanged rebuild" fresh
  echo x >> README.md; git_q commit -qam 'doc-only commit'
  check "$label doc-only commit" rebuilt
  printf '\n// build metadata probe\n' >> crates/nomder-core/src/lib.rs; git_q commit -qam 'product commit'
  check "$label product commit" rebuilt
  branch="$(git symbolic-ref --short HEAD)"
  git_q checkout -q -b "$label-other" HEAD~1
  check "$label branch switch" rebuilt
  git_q checkout -q "$branch"
  check "$label branch switch back" rebuilt
  git_q checkout -q --detach HEAD
  check "$label detached HEAD" rebuilt
  echo y >> README.md; git_q commit -qam 'detached commit'
  check "$label commit while detached" rebuilt
  git_q checkout -q "$branch"
  check "$label reattach branch" rebuilt
  echo z >> README.md
  check "$label dirty tracked edit" rebuilt
  git_q checkout -q -- README.md
  check "$label dirty to clean" rebuilt
  git pack-refs --all
  echo p >> README.md; git_q commit -qam 'commit on packed branch'
  check "$label commit while ref packed" rebuilt
  pkg="$(pkg_version)"
  git_q tag "v$pkg"
  check "$label exact release tag added" rebuilt
  git_q tag -d "v$pkg" >/dev/null
  check "$label exact release tag removed" rebuilt
  before="$(git rev-parse HEAD)"
  git update-ref "refs/heads/$branch" HEAD~1
  check "$label ref moved with update-ref" rebuilt
  git update-ref "refs/heads/$branch" "$before"
  git_q checkout -q -- .
  check "$label ref restored" rebuilt
}

# Normal checkout (its own .git directory).
git clone -q --no-hardlinks "$repo" "$scratch/normal"
git -C "$scratch/normal" checkout -q -B metadata-normal HEAD
mkdir -p "$scratch/normal/deps"
cp -a "$repo/deps/rune" "$scratch/normal/deps/rune"
cd "$scratch/normal" && bash bootstrap.sh --prepare-only && scenario normal && cd "$repo"

# Linked worktree (its .git is a file pointing into the common git dir).
git -C "$scratch/normal" worktree add -q -b metadata-linked "$scratch/linked" HEAD
mkdir -p "$scratch/linked/deps"
cp -a "$repo/deps/rune" "$scratch/linked/deps/rune"
cd "$scratch/linked" && bash bootstrap.sh --prepare-only && scenario linked && cd "$repo"

# Source archive without any Git metadata.
mkdir -p "$scratch/nogit/deps"
git -C "$repo" archive HEAD | tar -x -C "$scratch/nogit"
cp -a "$repo/deps/rune" "$scratch/nogit/deps/rune"
# `git archive` stamps files with the commit time, which can be older than the
# artifacts built above in the shared target; Cargo would then treat the
# different sources as fresh. Build the source archive in its own target dir.
target="${target}-nogit"
cd "$scratch/nogit" && bash bootstrap.sh --prepare-only && check "no .git fallback" rebuilt && check "no .git unchanged rebuild" fresh && cd "$repo"

if ((failures)); then
  printf '%d build metadata check(s) failed\n' "$failures" >&2
  exit 1
fi
printf 'all build metadata checks passed\n'
