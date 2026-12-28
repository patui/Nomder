//! Versioning metadata and Windows `VS_VERSIONINFO` layout (#49).

#[path = "../build_support.rs"]
mod build_support;

use build_support::{
    format_build_version, parse_semver_core, push_version_resource, ref_watch_target,
    resolve_git_reported_path, version_info,
};
use std::path::{Path, PathBuf};

#[test]
fn extra_stack_is_limited_to_unoptimized_windows_arm64_development() {
    use build_support::app_stack_arg;
    let target = "aarch64-pc-windows-msvc";
    assert_eq!(app_stack_arg(target, "debug", "0"), Some("/STACK:16777216"));
    for (triple, profile, opt) in [
        (target, "release", "3"),
        (target, "release", "0"),
        (target, "debug", "1"),
        ("x86_64-pc-windows-msvc", "debug", "0"),
        ("aarch64-pc-windows-gnullvm", "debug", "0"),
        ("aarch64-unknown-linux-gnu", "debug", "0"),
        ("aarch64-apple-darwin", "debug", "0"),
    ] {
        assert_eq!(app_stack_arg(triple, profile, opt), None);
    }
}

#[test]
fn semver_core_parses_releases_and_prereleases() {
    assert_eq!(parse_semver_core("0.2.23"), Some((0, 2, 23)));
    assert_eq!(parse_semver_core("1.0.0"), Some((1, 0, 0)));
    assert_eq!(parse_semver_core("0.3.0-rc.1"), Some((0, 3, 0)));
    assert_eq!(parse_semver_core("0.3.0-beta.2"), Some((0, 3, 0)));
    assert_eq!(
        parse_semver_core("1.2.3-alpha.1+dev.abc1234"),
        Some((1, 2, 3))
    );
    assert_eq!(
        parse_semver_core("0.2.23+dev.abc1234.dirty"),
        Some((0, 2, 23))
    );
    assert_eq!(
        parse_semver_core("65535.65535.65535"),
        Some((65535, 65535, 65535))
    );
    // The repository version itself must stay parseable for the PE resource.
    assert!(parse_semver_core(env!("CARGO_PKG_VERSION")).is_some());
}

#[test]
fn semver_core_rejects_malformed_versions() {
    for bad in [
        "",
        "1",
        "1.2",
        "1.2.3.4",
        "v1.2.3",
        "1.2.x",
        "01.2.3",
        "1..3",
        "65536.0.0",
        "-1.2.3",
    ] {
        assert_eq!(parse_semver_core(bad), None, "{bad:?}");
    }
}

#[test]
fn build_version_formatting_covers_tag_dev_dirty_and_no_git() {
    // Clean checkout of the exact release tag.
    assert_eq!(
        format_build_version("0.2.23", Some("abc1234"), false, true),
        "0.2.23"
    );
    // Development build on a clean tree.
    assert_eq!(
        format_build_version("0.2.23", Some("abc1234"), false, false),
        "0.2.23+dev.abc1234"
    );
    // Development build with modified tracked files.
    assert_eq!(
        format_build_version("0.2.23", Some("abc1234"), true, false),
        "0.2.23+dev.abc1234.dirty"
    );
    // Tagged but dirty is not a release build.
    assert_eq!(
        format_build_version("0.2.23", Some("abc1234"), true, true),
        "0.2.23+dev.abc1234.dirty"
    );
    // No git metadata.
    assert_eq!(
        format_build_version("0.2.23", None, false, false),
        "0.2.23+dev"
    );
    assert_eq!(
        format_build_version("0.2.23", None, false, true),
        "0.2.23+dev"
    );
    // Pre-release versions keep their suffix.
    assert_eq!(
        format_build_version("0.3.0-rc.1", Some("abc1234"), false, false),
        "0.3.0-rc.1+dev.abc1234"
    );
}

#[test]
fn compiled_build_version_matches_the_package_version() {
    let build = crate::app_log::BUILD_VERSION;
    let pkg = env!("CARGO_PKG_VERSION");
    assert!(
        build == pkg || build.starts_with(&format!("{pkg}+dev")),
        "{build}"
    );
    assert!(!build.contains(char::is_whitespace));
}

fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(b[o..o + 2].try_into().unwrap())
}
fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

#[derive(Debug)]
struct Block {
    start: usize,
    length: usize,
    value_length: u16,
    kind: u16,
    key: String,
    value_start: usize,
}

/// Reads one version-info block header and checks DWORD alignment.
fn block(b: &[u8], start: usize) -> Block {
    assert_eq!(start % 4, 0, "block at {start} is not DWORD aligned");
    let length = usize::from(u16_at(b, start));
    let mut o = start + 6;
    let mut key = Vec::new();
    loop {
        let unit = u16_at(b, o);
        o += 2;
        if unit == 0 {
            break;
        }
        key.push(unit);
    }
    let value_start = o.next_multiple_of(4);
    Block {
        start,
        length,
        value_length: u16_at(b, start + 2),
        kind: u16_at(b, start + 4),
        key: String::from_utf16(&key).unwrap(),
        value_start,
    }
}

fn utf16z_at(b: &[u8], o: usize) -> String {
    let mut units = Vec::new();
    let mut o = o;
    loop {
        let unit = u16_at(b, o);
        o += 2;
        if unit == 0 {
            break;
        }
        units.push(unit);
    }
    String::from_utf16(&units).unwrap()
}

/// Iterates the children that follow a block's value (`value_bytes` long).
fn children(b: &[u8], parent: &Block, value_bytes: usize) -> Vec<Block> {
    let end = parent.start + parent.length;
    let mut o = (parent.value_start + value_bytes).next_multiple_of(4);
    let mut out = Vec::new();
    while o < end {
        let child = block(b, o);
        assert!(
            child.length >= 6 && o + child.length <= end,
            "child overruns parent"
        );
        o += child.length;
        out.push(child);
        if o >= end {
            break;
        }
        o = o.next_multiple_of(4); // padding before the next sibling
    }
    assert_eq!(o, end, "children must fill the parent block");
    out
}

fn check_version_info(pkg: &str, build: &str) {
    let b = version_info(pkg, build);
    assert_eq!(b.len() % 4, 0);
    let root = block(&b, 0);
    assert_eq!(root.key, "VS_VERSION_INFO");
    assert_eq!(root.length, b.len());
    assert_eq!(root.value_length, 52);
    assert_eq!(root.kind, 0);
    let fixed: Vec<u32> = (0..13)
        .map(|i| u32_at(&b, root.value_start + i * 4))
        .collect();
    let (major, minor, patch) = parse_semver_core(pkg).unwrap();
    let ms = (u32::from(major) << 16) | u32::from(minor);
    let ls = u32::from(patch) << 16;
    assert_eq!(fixed[0], 0xFEEF_04BD, "dwSignature");
    assert_eq!(fixed[1], 0x0001_0000, "dwStrucVersion");
    assert_eq!((fixed[2], fixed[3]), (ms, ls), "dwFileVersion");
    assert_eq!((fixed[4], fixed[5]), (ms, ls), "dwProductVersion");
    assert_eq!(fixed[8], 0x0004_0004, "dwFileOS");
    assert_eq!(fixed[9], 0x0000_0001, "dwFileType");

    let top = children(&b, &root, 52);
    assert_eq!(
        top.iter().map(|c| c.key.as_str()).collect::<Vec<_>>(),
        ["StringFileInfo", "VarFileInfo"]
    );

    let tables = children(&b, &top[0], 0);
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].key, "040904B0");
    let strings = children(&b, &tables[0], 0);
    let pairs: Vec<(String, String)> = strings
        .iter()
        .map(|s| {
            assert_eq!(s.kind, 1, "string entries are text");
            let value = utf16z_at(&b, s.value_start);
            assert_eq!(
                usize::from(s.value_length),
                value.encode_utf16().count() + 1
            );
            (s.key.clone(), value)
        })
        .collect();
    let expected = [
        ("FileDescription", "Nomder"),
        ("FileVersion", build),
        ("InternalName", "nomder"),
        ("OriginalFilename", "nomder.exe"),
        ("ProductName", "Nomder"),
        ("ProductVersion", build),
    ];
    assert_eq!(
        pairs,
        expected
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect::<Vec<_>>()
    );

    let vars = children(&b, &top[1], 0);
    assert_eq!(vars.len(), 1);
    assert_eq!(vars[0].key, "Translation");
    assert_eq!(vars[0].kind, 0);
    assert_eq!(vars[0].value_length, 4);
    assert_eq!(u16_at(&b, vars[0].value_start), 0x0409);
    assert_eq!(u16_at(&b, vars[0].value_start + 2), 0x04B0);
}

#[test]
fn version_info_layout_signature_and_strings_are_valid() {
    check_version_info("0.2.23", "0.2.23+dev.abc1234.dirty");
    check_version_info("0.3.0-rc.1", "0.3.0-rc.1");
    check_version_info("1.4.2-beta.2", "1.4.2-beta.2+dev");
}

#[test]
fn version_resource_record_header_is_rt_version() {
    let mut res = Vec::new();
    // Existing icon records use neutral language; the version record follows them.
    build_support::push_resource(&mut res, 14, 1, 0, &[1, 2, 3]);
    let offset = res.len();
    push_version_resource(&mut res, "0.2.23", "0.2.23+dev.abc1234");
    assert_eq!(offset % 4, 0);
    assert_eq!(res.len() % 4, 0);
    let data = version_info("0.2.23", "0.2.23+dev.abc1234");
    assert_eq!(u32_at(&res, offset) as usize, data.len(), "DataSize");
    assert_eq!(u32_at(&res, offset + 4), 32, "HeaderSize");
    assert_eq!(
        (u16_at(&res, offset + 8), u16_at(&res, offset + 10)),
        (0xffff, 16),
        "RT_VERSION"
    );
    assert_eq!(
        (u16_at(&res, offset + 12), u16_at(&res, offset + 14)),
        (0xffff, 1),
        "id 1"
    );
    assert_eq!(u16_at(&res, offset + 22), 0x0409, "language");
    assert_eq!(&res[offset + 32..offset + 32 + data.len()], &data[..]);
}

// #90: git metadata paths must be resolved against the workspace root exactly once.

#[test]
fn relative_git_metadata_paths_resolve_once_against_the_workspace_root() {
    let root = Path::new("/ws/nomder/crates/nomder-app/../..");
    for relative in [
        ".git/HEAD",
        ".git/index",
        ".git/packed-refs",
        ".git/refs/tags",
        "README.md",
    ] {
        assert_eq!(
            resolve_git_reported_path(root, relative),
            root.join(relative),
            "{relative}"
        );
    }
    // Surrounding whitespace/newlines from git output are ignored.
    assert_eq!(
        resolve_git_reported_path(root, ".git/HEAD\n"),
        root.join(".git/HEAD")
    );
}

#[test]
fn absolute_worktree_git_metadata_paths_are_kept_unchanged() {
    let root = Path::new("../..");
    for absolute in [
        "/ws/nomder/.git/worktrees/task/HEAD",
        "/ws/nomder/.git/worktrees/task/index",
        "/ws/nomder/.git/packed-refs",
        "/ws/nomder/.git/refs/heads/grok/issue-90",
    ] {
        assert_eq!(
            resolve_git_reported_path(root, absolute),
            PathBuf::from(absolute)
        );
    }
}

#[test]
fn selected_ref_watch_prefers_the_loose_ref_file() {
    let target = ref_watch_target(
        Path::new("/g/.git/refs/heads/master"),
        &|p| p == Path::new("/g/.git/refs/heads/master"),
        &|_| true,
    );
    assert_eq!(target, Some(PathBuf::from("/g/.git/refs/heads/master")));
}

#[test]
fn packed_selected_ref_watches_the_nearest_existing_directory() {
    // refs/heads/grok does not exist yet: fall back to refs/heads.
    let dirs = ["/g/.git/refs/heads", "/g/.git/refs", "/g/.git"];
    let target = ref_watch_target(
        Path::new("/g/.git/refs/heads/grok/issue-90"),
        &|_| false,
        &|p| dirs.iter().any(|d| p == Path::new(d)),
    );
    assert_eq!(target, Some(PathBuf::from("/g/.git/refs/heads")));
}

#[test]
fn missing_ref_without_any_directory_is_not_watched() {
    assert_eq!(
        ref_watch_target(Path::new("/g/.git/refs/heads/master"), &|_| false, &|_| {
            false
        }),
        None
    );
    assert_eq!(ref_watch_target(Path::new(""), &|_| true, &|_| true), None);
}
