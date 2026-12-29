use std::{env, fs, path::PathBuf};

#[path = "../nomder-app/build_support.rs"]
mod build_support;

const ICON_PATH: &str = "../../assets/nomder.ico";
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../nomder-app/build_support.rs");
    let build = emit_build_version();
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }

    if let Some(arg) = build_support::app_stack_arg(
        &env::var("TARGET").expect("Cargo TARGET"),
        &env::var("PROFILE").expect("Cargo PROFILE"),
        &env::var("OPT_LEVEL").expect("Cargo OPT_LEVEL"),
    ) {
        println!("cargo:rustc-link-arg-bin=nomder-host={arg}");
    }

    println!("cargo:rerun-if-changed={ICON_PATH}");
    let ico = fs::read(ICON_PATH).expect("read Nomder's Windows icon");
    let res = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo OUT_DIR")).join("nomder-icon.res");
    let mut resources = icon_resource(&ico).expect("invalid Nomder ICO");
    build_support::push_version_resource(&mut resources, &pkg_version(), &build);
    fs::write(&res, resources).expect("write Nomder's Windows icon resource");
    println!("cargo:rustc-link-arg-bin=nomder-host={}", res.display());
}

fn pkg_version() -> String {
    env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION")
}

fn emit_build_version() -> String {
    let pkg = pkg_version();
    let sha = git_short_sha();
    let dirty = git_dirty();
    let release_tag = sha.is_some() && git_release_tag(&pkg);
    let build = build_support::format_build_version(&pkg, sha.as_deref(), dirty, release_tag);
    println!("cargo:rustc-env=NOMDER_BUILD_VERSION={build}");
    build
}

fn git_short_sha() -> Option<String> {
    git(&["rev-parse", "--short=7", "HEAD"])
        .map(|s| s.trim().to_owned())
        .filter(|s| (7..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn git_dirty() -> bool {
    git(&["status", "--porcelain", "--untracked-files=no"]).is_none_or(|status| !status.trim().is_empty())
}

fn git_release_tag(pkg: &str) -> bool {
    let tag = format!("v{pkg}");
    git(&["tag", "--points-at", "HEAD"]).is_some_and(|tags| tags.lines().any(|line| line.trim() == tag))
}

fn git(args: &[&str]) -> Option<String> {
    let output = std::process::Command::new("git").args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn icon_resource(ico: &[u8]) -> std::io::Result<Vec<u8>> {
    let invalid = || std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid ICO header or image range");
    let header = ico.get(..6).ok_or_else(invalid)?;
    let count = u16::from_le_bytes([header[4], header[5]]);
    if header[..4] != [0, 0, 1, 0] || count == 0 {
        return Err(invalid());
    }
    let dir_end = 6 + usize::from(count) * 16;
    let directory = ico.get(6..dir_end).ok_or_else(invalid)?;
    let mut group = Vec::from(header);
    let mut res = Vec::new();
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
