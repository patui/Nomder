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

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;

/// Converts an ICO file into a Windows binary `.res` payload containing all
/// `RT_ICON` images and the `RT_GROUP_ICON` directory.
pub fn icon_resource(ico: &[u8]) -> std::io::Result<Vec<u8>> {
    let invalid = || {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "invalid ICO header or image range",
        )
    };
    let header = ico.get(..6).ok_or_else(invalid)?;
    let count = u16::from_le_bytes([header[4], header[5]]);
    if header[..4] != [0, 0, 1, 0] || count == 0 {
        return Err(invalid());
    }
    let dir_end = 6 + usize::from(count) * 16;
    let directory = ico.get(6..dir_end).ok_or_else(invalid)?;
    let mut group = Vec::from(header);
    let mut res = Vec::new();
    push_resource(&mut res, 0, 0, 0, &[]);
    for (i, entry) in (1..=count).zip(directory.chunks_exact(16)) {
        let size = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
        let offset = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
        if size == 0 || offset < dir_end {
            return Err(invalid());
        }
        let end = offset.checked_add(size).ok_or_else(invalid)?;
        let image = ico.get(offset..end).ok_or_else(invalid)?;
        push_resource(&mut res, RT_ICON, i, 0, image);
        group.extend_from_slice(&entry[..12]);
        group.extend_from_slice(&i.to_le_bytes());
    }
    push_resource(&mut res, RT_GROUP_ICON, 1, 0, &group);
    Ok(res)
}

fn run_git(workspace_root: &Path, args: &[&str]) -> Option<String> {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(workspace_root)
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn emit_rerun_if_changed(path: &Path) {
    if let Some(path) = path.to_str().filter(|p| !p.is_empty()) {
        println!("cargo:rerun-if-changed={path}");
    }
}

fn watch_git_file(workspace_root: &Path, path: &str) {
    let path = resolve_git_reported_path(workspace_root, path);
    if path.is_file() {
        emit_rerun_if_changed(&path);
    }
}

fn watch_git_dir(workspace_root: &Path, path: &str) {
    let path = resolve_git_reported_path(workspace_root, path);
    if path.is_dir() {
        emit_rerun_if_changed(&path);
    }
}

fn watch_selected_ref(workspace_root: &Path) {
    let Some(reference) = run_git(workspace_root, &["symbolic-ref", "-q", "HEAD"]) else {
        return; // Detached HEAD: the commit id lives in HEAD itself.
    };
    let reference = reference.trim();
    if reference.is_empty() {
        return;
    }
    let Some(path) = run_git(workspace_root, &["rev-parse", "--git-path", reference]) else {
        return;
    };
    let path = resolve_git_reported_path(workspace_root, &path);
    let target = ref_watch_target(&path, &|p| p.is_file(), &|p| p.is_dir());
    if let Some(target) = target {
        emit_rerun_if_changed(&target);
    }
}

/// Computes `NOMDER_BUILD_VERSION` (see AGENTS.md, "Versioning & Releases") and
/// emits Cargo `rerun-if-changed` directives for git metadata and tracked files
/// for the single-file executable and `nomder.dll`. The Windows thin host does
/// not consume this value.
pub fn emit_build_version(workspace_root: &Path, pkg: &str) -> String {
    let sha = run_git(workspace_root, &["rev-parse", "--short=7", "HEAD"])
        .map(|s| s.trim().to_owned())
        .filter(|s| (7..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit()));
    let (dirty, release_tag) = if sha.is_some() {
        let dirty = run_git(workspace_root, &["status", "--porcelain", "--untracked-files=no"])
            .is_none_or(|status| !status.trim().is_empty());
        let tag = format!("v{pkg}");
        let release_tag = run_git(workspace_root, &["tag", "--points-at", "HEAD"])
            .is_some_and(|tags| tags.lines().any(|line| line.trim() == tag));
        if let Some(path) = run_git(workspace_root, &["rev-parse", "--git-path", "refs/tags"]) {
            watch_git_dir(workspace_root, path.trim());
        }
        for spec in ["HEAD", "index", "packed-refs"] {
            if let Some(path) = run_git(workspace_root, &["rev-parse", "--git-path", spec]) {
                watch_git_file(workspace_root, path.trim());
            }
        }
        watch_selected_ref(workspace_root);
        if let Some(files) = run_git(workspace_root, &["ls-files", "-z"]) {
            for file in files.split('\0').filter(|f| !f.is_empty()) {
                watch_git_file(workspace_root, file);
            }
        }
        (dirty, release_tag)
    } else {
        (false, false)
    };
    let build = format_build_version(pkg, sha.as_deref(), dirty, release_tag);
    println!("cargo:rustc-env=NOMDER_BUILD_VERSION={build}");
    println!(
        "cargo:rustc-env=NOMDER_GIT_SHA={}",
        sha.as_deref().unwrap_or("unknown")
    );
    build
}
