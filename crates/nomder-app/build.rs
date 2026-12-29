use std::{env, fs, io, path::PathBuf};

#[path = "build_support.rs"]
mod build_support;

const ICON_PATH: &str = "../../assets/nomder.ico";
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=build_support.rs");
    let build = emit_build_version();
    verify_rune_patch();
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }

    // #194: opening a document overflows the default main-thread stack in dev.
    if let Some(arg) = build_support::app_stack_arg(
        &env::var("TARGET").expect("Cargo TARGET"),
        &env::var("PROFILE").expect("Cargo PROFILE"),
        &env::var("OPT_LEVEL").expect("Cargo OPT_LEVEL"),
    ) {
        println!("cargo:rustc-link-arg-bin=nomder={arg}");
    }

    println!("cargo:rerun-if-changed={ICON_PATH}");
    let ico = fs::read(ICON_PATH).expect("read Nomder's Windows icon");
    let res = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo OUT_DIR")).join("nomder-icon.res");
    let mut resources = icon_resource(&ico).expect("invalid Nomder ICO");
    build_support::push_version_resource(&mut resources, &pkg_version(), &build);
    fs::write(&res, resources).expect("write Nomder's Windows icon resource");
    println!("cargo:rustc-link-arg-bin=nomder={}", res.display());
}

// An ICO directory refers to byte offsets in the source file. An RT_GROUP_ICON
// directory instead refers to numbered RT_ICON resources inside the executable.
// Preserve all images and let Windows pick the size it needs.
fn icon_resource(ico: &[u8]) -> io::Result<Vec<u8>> {
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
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
    // The binary .res format starts with an empty null resource.
    build_support::push_resource(&mut res, 0, 0, 0, &[]);
    for (i, entry) in (1..=count).zip(directory.chunks_exact(16)) {
        let size = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
        let offset = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
        if size == 0 || offset < dir_end {
            return Err(invalid());
        }
        let end = offset.checked_add(size).ok_or_else(invalid)?;
        let image = ico.get(offset..end).ok_or_else(invalid)?;
        build_support::push_resource(&mut res, RT_ICON, i, 0, image);
        group.extend_from_slice(&entry[..12]);
        group.extend_from_slice(&i.to_le_bytes());
    }
    build_support::push_resource(&mut res, RT_GROUP_ICON, 1, 0, &group);
    Ok(res)
}

// A direct Cargo build after a pull must not quietly compile the unpatched dependency.
fn verify_rune_patch() {
    use std::{collections::{BTreeMap, BTreeSet}, path::Path, process::Command};

    const LOCK: &str = "../../patches/rune.lock";
    const TABLE_LOCK: &str = "../../patches/rune-table-structure.lock";
    const TABLE_PATCH: &str = "../../patches/rune-table-structure.patch";
    const TABLE_NEW: &str = "crates/rune-markdown/src/blocks/table_source.rs";
    const RUNE: &str = "../../deps/rune";
    const HINT: &str = "Nomder's Rune patches are missing or different. Run bootstrap.ps1 -PrepareOnly or bash bootstrap.sh --prepare-only, then retry Cargo.";
    println!("cargo:rerun-if-changed={LOCK}");
    println!("cargo:rerun-if-changed={TABLE_LOCK}");
    println!("cargo:rerun-if-changed={TABLE_PATCH}");
    println!("cargo:rerun-if-changed=../../patches/rune-preview-empty-table-cells.patch");
    println!("cargo:rerun-if-changed=../../patches/rune-preview-image-placement.patch");
    let lock = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../patches/rune.lock"));
    let mut rows = lock.lines();
    let pin = rows.next().expect(HINT);
    let git = |args: &[&str]| {
        let output = Command::new("git").arg("-C").arg(RUNE).args(args).output().expect(HINT);
        assert!(output.status.success(), "{HINT}");
        String::from_utf8(output.stdout).expect(HINT)
    };
    let is_hash = |value: &str| value.len() == 40
        && value.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    assert_eq!(git(&["rev-parse", "HEAD"]).trim(), pin, "{HINT}");
    let mut blobs = BTreeMap::new();
    for row in rows {
        let fields: Vec<_> = row.split('\t').collect();
        let [patch, source, _base, patched] = fields.as_slice() else { panic!("{HINT}") };
        println!("cargo:rerun-if-changed=../../patches/{patch}");
        assert!(blobs.insert(*source, *patched).is_none(), "{HINT}");
    }
    let table = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../patches/rune-table-structure.lock"));
    let mut table_paths = BTreeSet::new();
    for row in table.lines() {
        let fields: Vec<_> = row.split('\t').collect();
        let [source, before, after] = fields.as_slice() else { panic!("{HINT}") };
        let (source, before, after) = (*source, *before, *after);
        assert!(source.starts_with("crates/rune-") && source.ends_with(".rs")
            && source.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_/.-".contains(&byte))
            && source.split('/').all(|part| !part.is_empty() && part != "." && part != "..")
            && is_hash(after) && table_paths.insert(source) && before != after, "{HINT}");
        if source == TABLE_NEW {
            assert_eq!(before, "absent", "{HINT}");
            assert!(!blobs.contains_key(source), "{HINT}");
            assert!(git(&["ls-tree", "HEAD", "--", source]).is_empty(), "{HINT}");
            assert!(git(&["ls-files", "--stage", "--", source]).is_empty(), "{HINT}");
        } else {
            assert!(is_hash(before), "{HINT}");
            if let Some(patched) = blobs.get(source) {
                assert_eq!(*patched, before, "{HINT}");
            } else {
                assert_eq!(git(&["rev-parse", &format!("HEAD:{source}")]).trim(), before, "{HINT}");
            }
        }
        blobs.insert(source, after);
    }
    assert!(table_paths.len() > 1 && table_paths.contains(TABLE_NEW), "{HINT}");
    let preview_borders = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../patches/rune-preview-table-borders.lock"));
    println!("cargo:rerun-if-changed=../../patches/rune-preview-table-borders.lock");
    println!("cargo:rerun-if-changed=../../patches/rune-preview-table-borders.patch");
    let mut preview_border_blobs = BTreeMap::new();
    for row in preview_borders.lines() {
        let fields: Vec<_> = row.split('\t').collect();
        let [source, before, after] = fields.as_slice() else { panic!("{HINT}") };
        assert!(is_hash(before) && is_hash(after), "{HINT}");
        let prior = match blobs.get(source) {
            Some(value) => (*value).to_owned(),
            None => git(&["rev-parse", &format!("HEAD:{source}")]).trim().to_owned(),
        };
        let prior = if *source == "crates/rune-kit-core/src/markdown/table.rs"
            && prior == "781e0a963ca0814325551e2ede377feadad1eae1"
        {
            "b00fbeb5d96ee74942e459d380f6c1720718b246".to_owned()
        } else { prior };
        assert_eq!(&prior, before, "{HINT}");
        blobs.insert(*source, *after);
        preview_border_blobs.insert(*source, *after);
    }
    let mut expected = BTreeSet::new();
    for (source, patched) in blobs {
        println!("cargo:rerun-if-changed={RUNE}/{source}");
        let metadata = fs::symlink_metadata(Path::new(RUNE).join(source)).expect(HINT);
        assert!(metadata.is_file(), "{HINT}");
        let actual = git(&["hash-object", &format!("--path={source}"), source]);
        // Preview empty table cells: the shipped table renderer blob may carry the
        // follow-up patch that keeps every row's empty cells mounted.
        // Preview empty table cells (#158): only the upgraded renderer blob is accepted.
        // The previously shipped sparse renderer (781e0a9) is a missing follow-up patch.
        let expected_blob = if source == "crates/rune-kit-core/src/markdown/table.rs"
            && patched == "781e0a963ca0814325551e2ede377feadad1eae1"
        {
            "b00fbeb5d96ee74942e459d380f6c1720718b246"
        } else if source == "crates/rune-kit-core/src/markdown/render/blocks/window.rs"
            && patched == "018106a0ab5cf3941684926994c9451a9a1653a2"
        {
            // Preview image placement identity (#162) is applied over the windowed rows.
            "223f88877e6b0ee5d212695aa0564030d6132537"
        } else {
            patched
        };
        let expected_blob = preview_border_blobs.get(source).copied().unwrap_or(expected_blob);
        assert!(actual.trim() == expected_blob, "{HINT}");
        expected.insert(format!("{} {source}", if source == TABLE_NEW { "??" } else { " M" }));
    }
    let status = git(&["status", "--porcelain=v1", "--untracked-files=all"]);
    assert_eq!(status.lines().collect::<BTreeSet<_>>(),
        expected.iter().map(String::as_str).collect::<BTreeSet<_>>(), "{HINT}");
}


fn pkg_version() -> String {
    env::var("CARGO_PKG_VERSION").expect("Cargo CARGO_PKG_VERSION")
}

/// Runs git in the workspace root. Any failure (no git binary, no repository,
/// source archive) yields `None` instead of failing the build.
fn git(args: &[&str]) -> Option<String> {
    use std::process::Command;
    let output = Command::new("git")
        .arg("-C")
        .arg("../..")
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Workspace root; Cargo runs build scripts with the package directory as cwd.
fn workspace_root() -> PathBuf {
    PathBuf::from("../..")
}

/// Resolves a path reported by git (`rev-parse --git-path`) or `git ls-files`.
///
/// Relative paths are relative to the workspace root because git runs with
/// `-C ../..`; linked worktrees report absolute git metadata paths instead.
/// Resolved exactly once, so a relative `.git/HEAD` is never joined twice.
fn resolve_git_reported_path(path: &str) -> PathBuf {
    build_support::resolve_git_reported_path(&workspace_root(), path)
}

fn emit_rerun_if_changed(path: &std::path::Path) {
    if let Some(path) = path.to_str().filter(|p| !p.is_empty()) {
        println!("cargo:rerun-if-changed={path}");
    }
}

/// Watches a git metadata file only when it exists, so builds without `.git`
/// (source archives) never rerun the build script on every invocation.
fn watch_git_file(path: &str) {
    let path = resolve_git_reported_path(path);
    if path.is_file() {
        emit_rerun_if_changed(&path);
    }
}

/// Watches an existing directory (for example `refs/tags`).
fn watch_git_dir(path: &str) {
    let path = resolve_git_reported_path(path);
    if path.is_dir() {
        emit_rerun_if_changed(&path);
    }
}

/// Watches the branch (or other ref) that `HEAD` symbolically points at.
///
/// A new commit on the current branch rewrites that ref, not `HEAD` itself.
/// When the ref is packed (no loose file), watch the nearest existing parent
/// directory instead: creating the loose ref then changes that directory.
fn watch_selected_ref() {
    let Some(reference) = git(&["symbolic-ref", "-q", "HEAD"]) else {
        return; // Detached HEAD: the commit id lives in HEAD itself.
    };
    let reference = reference.trim();
    if reference.is_empty() {
        return;
    }
    let Some(path) = git(&["rev-parse", "--git-path", reference]) else {
        return;
    };
    let path = resolve_git_reported_path(&path);
    let target = build_support::ref_watch_target(&path, &|p| p.is_file(), &|p| p.is_dir());
    if let Some(target) = target {
        emit_rerun_if_changed(&target);
    }
}

/// Computes `NOMDER_BUILD_VERSION` (see AGENTS.md, "Versioning & Releases"):
/// `<version>` on a clean checkout of the exact `v<version>` tag,
/// `<version>+dev.<short-sha>[.dirty]` otherwise, `<version>+dev` without git.
fn emit_build_version() -> String {
    let pkg = pkg_version();
    let sha = git(&["rev-parse", "--short=7", "HEAD"])
        .map(|s| s.trim().to_owned())
        .filter(|s| (7..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit()));
    let (dirty, release_tag) = if sha.is_some() {
        let dirty = git(&["status", "--porcelain", "--untracked-files=no"])
            .is_none_or(|status| !status.trim().is_empty());
        let tag = format!("v{pkg}");
        let release_tag = git(&["tag", "--points-at", "HEAD"])
            .is_some_and(|tags| tags.lines().any(|line| line.trim() == tag));
        // Rerun when the commit, index, tags or any tracked file changes.
        // Tag refs live in the common git dir; watch them so adding or removing a
        // release tag on an otherwise unchanged checkout recomputes the version.
        if let Some(path) = git(&["rev-parse", "--git-path", "refs/tags"]) {
            watch_git_dir(path.trim());
        }
        for spec in ["HEAD", "index", "packed-refs"] {
            if let Some(path) = git(&["rev-parse", "--git-path", spec]) {
                watch_git_file(path.trim());
            }
        }
        // The checked-out branch ref moves on commits, resets and ref updates.
        watch_selected_ref();
        if let Some(files) = git(&["ls-files", "-z"]) {
            for file in files.split('\0').filter(|f| !f.is_empty()) {
                watch_git_file(file);
            }
        }
        (dirty, release_tag)
    } else {
        (false, false)
    };
    let build = build_support::format_build_version(&pkg, sha.as_deref(), dirty, release_tag);
    println!("cargo:rustc-env=NOMDER_BUILD_VERSION={build}");
    println!(
        "cargo:rustc-env=NOMDER_GIT_SHA={}",
        sha.as_deref().unwrap_or("unknown")
    );
    build
}
