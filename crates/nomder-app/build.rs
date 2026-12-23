use std::{env, fs, io, path::PathBuf};

const ICON_PATH: &str = "../../assets/nomder.ico";
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    verify_rune_patch();
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }

    println!("cargo:rerun-if-changed={ICON_PATH}");
    let ico = fs::read(ICON_PATH).expect("read Nomder's Windows icon");
    let res = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo OUT_DIR")).join("nomder-icon.res");
    fs::write(&res, icon_resource(&ico).expect("invalid Nomder ICO"))
        .expect("write Nomder's Windows icon resource");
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
    resource(&mut res, 0, 0, &[]);
    for (i, entry) in (1..=count).zip(directory.chunks_exact(16)) {
        let size = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
        let offset = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
        if size == 0 || offset < dir_end {
            return Err(invalid());
        }
        let end = offset.checked_add(size).ok_or_else(invalid)?;
        let image = ico.get(offset..end).ok_or_else(invalid)?;
        resource(&mut res, RT_ICON, i, image);
        group.extend_from_slice(&entry[..12]);
        group.extend_from_slice(&i.to_le_bytes());
    }
    resource(&mut res, RT_GROUP_ICON, 1, &group);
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
    let mut expected = BTreeSet::new();
    for (source, patched) in blobs {
        println!("cargo:rerun-if-changed={RUNE}/{source}");
        let metadata = fs::symlink_metadata(Path::new(RUNE).join(source)).expect(HINT);
        assert!(metadata.is_file(), "{HINT}");
        assert_eq!(git(&["hash-object", &format!("--path={source}"), source]).trim(), patched, "{HINT}");
        expected.insert(format!("{} {source}", if source == TABLE_NEW { "??" } else { " M" }));
    }
    let status = git(&["status", "--porcelain=v1", "--untracked-files=all"]);
    assert_eq!(status.lines().collect::<BTreeSet<_>>(),
        expected.iter().map(String::as_str).collect::<BTreeSet<_>>(), "{HINT}");
}

// DWORD-aligned RESOURCEHEADER with numeric type/name and neutral language.
fn resource(out: &mut Vec<u8>, kind: u16, name: u16, data: &[u8]) {
    for value in [u32::try_from(data.len()).expect("resource size"), 32] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    for value in [0xffff, kind, 0xffff, name] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    // Data version, flags, language ID, version, characteristics.
    out.extend_from_slice(&[0; 16]);
    out.extend_from_slice(data);
    out.resize(out.len().next_multiple_of(4), 0);
}
