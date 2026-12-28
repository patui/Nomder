//! Build-time version metadata, Windows resources and binary link settings.
//!
//! This file is shared by `build.rs` (which computes `NOMDER_BUILD_VERSION` and
//! embeds the Windows `VS_VERSIONINFO` resource) and by the crate's unit tests
//! (`#[path = "../build_support.rs"]`), so the exact bytes that ship are tested.

#![allow(dead_code)]

/// Cargo reports "debug" for dev and profiles inheriting dev, including dev-fast.
/// Keep the larger reserve local to unoptimized Windows ARM64 MSVC app builds.
pub fn app_stack_arg(target: &str, profile: &str, opt_level: &str) -> Option<&'static str> {
    match (target, profile, opt_level) {
        ("aarch64-pc-windows-msvc", "debug", "0") => Some("/STACK:16777216"),
        _ => None,
    }
}

/// Formats the build version shown in logs, diagnostics and the Windows version resource.
///
/// - `pkg`: `CARGO_PKG_VERSION`.
/// - `sha`: short commit hash, or `None` when git or repository metadata is unavailable.
/// - `dirty`: tracked files differ from `HEAD`.
/// - `release_tag`: an exact `v<pkg>` tag points at `HEAD`.
pub fn format_build_version(
    pkg: &str,
    sha: Option<&str>,
    dirty: bool,
    release_tag: bool,
) -> String {
    match sha {
        Some(_) if release_tag && !dirty => pkg.to_owned(),
        Some(sha) if dirty => format!("{pkg}+dev.{sha}.dirty"),
        Some(sha) => format!("{pkg}+dev.{sha}"),
        None => format!("{pkg}+dev"),
    }
}

/// Parses the numeric `MAJOR.MINOR.PATCH` core of a SemVer string, ignoring any
/// `-prerelease` and `+build` suffix. Returns `None` for anything else.
pub fn parse_semver_core(version: &str) -> Option<(u16, u16, u16)> {
    let core = version.split('+').next()?;
    let core = core.split('-').next()?;
    let mut parts = core.split('.');
    let mut number = || -> Option<u16> {
        let part = parts.next()?;
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        if part.len() > 1 && part.starts_with('0') {
            return None;
        }
        part.parse().ok()
    };
    let parsed = (number()?, number()?, number()?);
    parts.next().is_none().then_some(parsed)
}

const RT_VERSION: u16 = 16;
const VS_FFI_SIGNATURE: u32 = 0xFEEF_04BD;
const VS_FFI_STRUC_VERSION: u32 = 0x0001_0000;
const VOS_NT_WINDOWS32: u32 = 0x0004_0004;
const VFT_APP: u32 = 0x0000_0001;
/// US English.
pub const VERSION_LANGUAGE: u16 = 0x0409;
/// Unicode code page.
const VERSION_CODEPAGE: u16 = 0x04B0;

fn push_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_utf16z(out: &mut Vec<u8>, text: &str) {
    for unit in text.encode_utf16() {
        push_u16(out, unit);
    }
    push_u16(out, 0);
}

fn pad_dword(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(4), 0);
}

/// Starts a version-info block header. The caller pads to a DWORD boundary before
/// each sibling block. Returns the header offset.
fn begin_block(out: &mut Vec<u8>, value_length: u16, kind: u16, key: &str) -> usize {
    debug_assert_eq!(out.len() % 4, 0);
    let start = out.len();
    push_u16(out, 0); // wLength, patched by end_block.
    push_u16(out, value_length);
    push_u16(out, kind);
    push_utf16z(out, key);
    pad_dword(out);
    start
}

/// Patches `wLength`. Trailing padding that aligns the next sibling is not part of the block.
fn end_block(out: &mut Vec<u8>, start: usize) {
    let length = u16::try_from(out.len() - start).expect("version block length fits WORD");
    out[start..start + 2].copy_from_slice(&length.to_le_bytes());
}

/// Builds a standard `VS_VERSIONINFO` block. Numeric file/product versions come from
/// the `MAJOR.MINOR.PATCH` core of `pkg_version` (fourth component 0); the string
/// `FileVersion`/`ProductVersion` values carry the full `build_version`.
pub fn version_info(pkg_version: &str, build_version: &str) -> Vec<u8> {
    let (major, minor, patch) =
        parse_semver_core(pkg_version).expect("CARGO_PKG_VERSION must be MAJOR.MINOR.PATCH SemVer");
    let mut out = Vec::new();
    let root = begin_block(&mut out, 52, 0, "VS_VERSION_INFO");
    for value in [
        VS_FFI_SIGNATURE,
        VS_FFI_STRUC_VERSION,
        (u32::from(major) << 16) | u32::from(minor),
        u32::from(patch) << 16,
        (u32::from(major) << 16) | u32::from(minor),
        u32::from(patch) << 16,
        0x3f, // dwFileFlagsMask: VS_FFI_FILEFLAGSMASK
        0,    // dwFileFlags
        VOS_NT_WINDOWS32,
        VFT_APP,
        0, // dwFileSubtype
        0, // dwFileDateMS
        0, // dwFileDateLS
    ] {
        push_u32(&mut out, value);
    }

    pad_dword(&mut out);
    let strings = begin_block(&mut out, 0, 1, "StringFileInfo");
    let table = begin_block(
        &mut out,
        0,
        1,
        &format!("{VERSION_LANGUAGE:04X}{VERSION_CODEPAGE:04X}"),
    );
    for (key, value) in [
        ("FileDescription", "Nomder"),
        ("FileVersion", build_version),
        ("InternalName", "nomder"),
        ("OriginalFilename", "nomder.exe"),
        ("ProductName", "Nomder"),
        ("ProductVersion", build_version),
    ] {
        pad_dword(&mut out);
        let words = value.encode_utf16().count() + 1;
        let entry = begin_block(&mut out, words as u16, 1, key);
        push_utf16z(&mut out, value);
        end_block(&mut out, entry);
    }
    end_block(&mut out, table);
    end_block(&mut out, strings);

    pad_dword(&mut out);
    let vars = begin_block(&mut out, 0, 1, "VarFileInfo");
    let translation = begin_block(&mut out, 4, 0, "Translation");
    push_u16(&mut out, VERSION_LANGUAGE);
    push_u16(&mut out, VERSION_CODEPAGE);
    end_block(&mut out, translation);
    end_block(&mut out, vars);
    end_block(&mut out, root);
    out
}

/// Appends a DWORD-aligned binary `.res` record with numeric type/name.
pub fn push_resource(out: &mut Vec<u8>, kind: u16, name: u16, language: u16, data: &[u8]) {
    debug_assert_eq!(out.len() % 4, 0);
    for value in [u32::try_from(data.len()).expect("resource size"), 32] {
        push_u32(out, value);
    }
    for value in [0xffff, kind, 0xffff, name] {
        push_u16(out, value);
    }
    // Data version, flags, language ID, version, characteristics.
    push_u32(out, 0);
    push_u16(out, 0);
    push_u16(out, language);
    push_u32(out, 0);
    push_u32(out, 0);
    out.extend_from_slice(data);
    pad_dword(out);
}

/// Appends the `RT_VERSION` resource (type 16, id 1, US English).
pub fn push_version_resource(out: &mut Vec<u8>, pkg_version: &str, build_version: &str) {
    push_resource(
        out,
        RT_VERSION,
        1,
        VERSION_LANGUAGE,
        &version_info(pkg_version, build_version),
    );
}

use std::path::{Path, PathBuf};

/// Resolves a path reported by git (`rev-parse --git-path`) or `git ls-files`
/// against the workspace root.
///
/// Git runs with `-C <workspace root>`, so relative results such as `.git/HEAD`
/// are relative to that root. Linked worktrees report absolute git metadata
/// paths, which are returned unchanged. The result must be joined exactly once;
/// joining twice produced non-existent paths that Cargo never watched (#90).
pub fn resolve_git_reported_path(workspace_root: &Path, path: &str) -> PathBuf {
    let path = Path::new(path.trim());
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        workspace_root.join(path)
    }
}

/// Chooses what to watch for the ref that `HEAD` points at.
///
/// Returns the loose ref file when it exists. When the ref is packed, returns
/// the nearest existing ancestor directory so that creating the loose ref is
/// noticed. Returns `None` when nothing suitable exists, so a missing path is
/// never emitted (Cargo reruns the build script on every build for missing
/// watched paths).
pub fn ref_watch_target(
    ref_path: &Path,
    is_file: &dyn Fn(&Path) -> bool,
    is_dir: &dyn Fn(&Path) -> bool,
) -> Option<PathBuf> {
    if ref_path.as_os_str().is_empty() {
        return None;
    }
    if is_file(ref_path) {
        return Some(ref_path.to_path_buf());
    }
    let mut parent = ref_path.parent();
    while let Some(dir) = parent {
        if dir.as_os_str().is_empty() {
            return None;
        }
        if is_dir(dir) {
            return Some(dir.to_path_buf());
        }
        parent = dir.parent();
    }
    None
}
