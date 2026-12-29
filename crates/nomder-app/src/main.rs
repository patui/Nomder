#![forbid(unsafe_code)]
// Explorer should launch this GUI without allocating a console, in Debug and Release.
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

fn main() {
    nomder::run();
}
