#!/usr/bin/env bash
# Build and package a Linux or macOS Nomder release archive.
set -euo pipefail
cd "$(dirname "$0")/.."

skip_build=0
case "${1-}" in
  '') ;;
  --skip-build) skip_build=1 ;;
  *) printf 'Usage: %s [--skip-build]\n' "$0" >&2; exit 2 ;;
esac

if ! command -v cargo >/dev/null 2>&1; then
  if [[ -x "${HOME}/.cargo/bin/cargo" ]]; then
    PATH="${HOME}/.cargo/bin:${PATH}"
  else
    printf 'cargo was not found. Install Rust with rustup, then rerun this script.\n' >&2
    exit 1
  fi
fi

version="$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -n 1)"
if [[ -z "$version" ]]; then
  printf 'Missing workspace version in Cargo.toml\n' >&2
  exit 1
fi

host="$(rustc -vV | sed -n 's/^host: //p')"
os=''
arch=''
bin='nomder'
case "$host" in
  x86_64-unknown-linux-gnu|x86_64-unknown-linux-musl) os='Linux'; arch='x64' ;;
  aarch64-unknown-linux-gnu|aarch64-unknown-linux-musl) os='Linux'; arch='arm64' ;;
  x86_64-apple-darwin) os='macOS'; arch='x64' ;;
  aarch64-apple-darwin) os='macOS'; arch='arm64' ;;
  *) printf 'Unsupported host for packaging: %s\n' "$host" >&2; exit 1 ;;
esac

package="Nomder-${version}-${os}-${arch}"
dist='dist'
stage="${dist}/${package}"
archive="${dist}/${package}.tar.gz"

printf 'Packaging %s\n' "$package"
if [[ "$skip_build" -eq 0 ]]; then
  bash bootstrap.sh
fi
if [[ ! -x "target/release/${bin}" ]]; then
  printf 'Release executable was not found: target/release/%s\n' "$bin" >&2
  exit 1
fi

rm -rf "$stage"
mkdir -p "$stage"
cp "target/release/${bin}" README.md "$stage/"
if [[ -f LICENSE ]]; then
  cp LICENSE "$stage/"
fi
tar -C "$dist" -czf "$archive" "$package"
hash="$(sha256sum "$archive" | awk '{print $1}')"
printf '%s  %s\n' "$hash" "$(basename "$archive")" > "${archive}.sha256"
bytes="$(wc -c < "$archive" | tr -d ' ')"
printf '%s: %s bytes, SHA256 %s\n' "$(basename "$archive")" "$bytes" "$hash"
printf 'Staged folder: %s\n' "$stage"
printf 'Package: %s\n' "$archive"
printf 'Checksum: %s.sha256\n' "$archive"
