use std::{env, fs, path::PathBuf};

#[path = "../nomder-app/build_support.rs"]
mod build_support;

const ICON_PATH: &str = "../../assets/nomder.ico";

/// The thin host's own version. Raise it only when this crate's launch contract
/// changes. The application build version lives in `nomder.dll`.
const THIN_VERSION: &str = "1.0.0";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../nomder-app/build_support.rs");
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

    // Keep the packaged host byte-stable across application builds so Windows
    // can treat a later nomder.exe as an already-seen file.
    println!("cargo:rustc-link-arg-bin=nomder-host=/Brepro");
    println!("cargo:rustc-link-arg-bin=nomder-host=/DEBUG:NONE");

    println!("cargo:rerun-if-changed={ICON_PATH}");
    let ico = fs::read(ICON_PATH).expect("read Nomder's Windows icon");
    let res = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo OUT_DIR")).join("nomder-icon.res");
    let mut resources = build_support::icon_resource(&ico).expect("invalid Nomder ICO");
    build_support::push_version_resource(&mut resources, THIN_VERSION, THIN_VERSION);
    fs::write(&res, resources).expect("write Nomder's Windows icon resource");
    println!("cargo:rustc-link-arg-bin=nomder-host={}", res.display());
}
