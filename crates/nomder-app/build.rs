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
    let bidi = "../../deps/rune/crates/rune-kit-core/src/markdown/bidi.rs";
    let patch = "../../patches/rune-leading-ascii-bidi.patch";
    println!("cargo:rerun-if-changed={bidi}");
    println!("cargo:rerun-if-changed={patch}");
    let expected = include_str!("../../patches/rune-leading-ascii-bidi.patch")
        .lines()
        .filter(|line| !line.starts_with("+++ "))
        .filter_map(|line| line.strip_prefix('+'))
        .collect::<Vec<_>>()
        .join("\n");
    let present = fs::read_to_string(bidi)
        .is_ok_and(|source| source.replace("\r\n", "\n").contains(&expected));
    assert!(
        !expected.is_empty() && present,
        "Nomder's Rune patch is missing. Run bootstrap.ps1 -PrepareOnly or bash bootstrap.sh --prepare-only, then retry Cargo."
    );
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
