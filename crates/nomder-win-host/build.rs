use std::{env, fs, path::{Path, PathBuf}};

#[path = "../nomder-app/build_support.rs"]
mod build_support;

const ICON_PATH: &str = "../../assets/nomder.ico";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../nomder-app/build_support.rs");
    let pkg = env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
    let build = build_support::emit_build_version(Path::new("../.."), &pkg);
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
    let mut resources = build_support::icon_resource(&ico).expect("invalid Nomder ICO");
    build_support::push_version_resource(&mut resources, &pkg, &build);
    fs::write(&res, resources).expect("write Nomder's Windows icon resource");
    println!("cargo:rustc-link-arg-bin=nomder-host={}", res.display());
}
