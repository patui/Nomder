use std::{env, fs, path::{Path, PathBuf}};

#[path = "build_support.rs"]
mod build_support;

const ICON_PATH: &str = "../../assets/nomder.ico";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=build_support.rs");
    let pkg = env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
    let build = build_support::emit_build_version(Path::new("../.."), &pkg);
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
    let mut resources = build_support::icon_resource(&ico).expect("invalid Nomder ICO");
    build_support::push_version_resource(&mut resources, &pkg, &build);
    fs::write(&res, resources).expect("write Nomder's Windows icon resource");
    println!("cargo:rustc-link-arg-bin=nomder={}", res.display());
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
    let find_highlights = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../patches/rune-find-highlight-index.lock"));
    println!("cargo:rerun-if-changed=../../patches/rune-find-highlight-index.lock");
    println!("cargo:rerun-if-changed=../../patches/rune-find-highlight-index.patch");
    let mut find_paths = BTreeSet::new();
    for row in find_highlights.lines() {
        let fields: Vec<_> = row.split('\t').collect();
        let [source, before, after] = fields.as_slice() else { panic!("{HINT}") };
        assert!(source.starts_with("crates/rune-") && source.ends_with(".rs")
            && source.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
            && is_hash(before) && is_hash(after) && before != after && find_paths.insert(*source), "{HINT}");
        let prior = match blobs.get(source) {
            Some(value) => (*value).to_owned(),
            None => git(&["rev-parse", &format!("HEAD:{source}")]).trim().to_owned(),
        };
        assert_eq!(&prior, before, "{HINT}");
        blobs.insert(*source, *after);
    }
    assert!(!find_paths.is_empty(), "{HINT}");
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


