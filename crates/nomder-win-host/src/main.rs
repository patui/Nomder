//! Windows packaged host. Loads `nomder.dll` from the same directory as this
//! executable and runs the existing Nomder application on the process main thread.
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use std::path::{Path, PathBuf};

#[cfg_attr(not(windows), allow(dead_code))]
const ABI_VERSION: u32 = 1;
#[cfg_attr(not(windows), allow(dead_code))]
const EXPECTED_BUILD: &str = env!("NOMDER_BUILD_VERSION");
#[cfg_attr(not(windows), allow(dead_code))]
const LIBRARY_NAME: &str = "nomder.dll";

#[cfg_attr(not(windows), allow(dead_code))]
fn sibling_library(exe: &Path) -> Option<PathBuf> {
    if !exe.is_absolute() {
        return None;
    }
    let parent = exe.parent()?;
    Some(parent.join(LIBRARY_NAME))
}

#[cfg_attr(not(windows), allow(dead_code))]
fn validate_pairing(
    actual_abi: u32,
    expected_abi: u32,
    actual_build: Option<&str>,
    expected_build: &str,
) -> Result<(), String> {
    if actual_abi != expected_abi {
        return Err(format!(
            "nomder.dll uses an incompatible ABI (expected {expected_abi}, found {actual_abi}). Unpack a matching Nomder package."
        ));
    }
    match actual_build {
        Some(version) if version == expected_build => Ok(()),
        Some(version) => Err(format!(
            "nomder.dll ({version}) does not match this nomder.exe ({expected_build}). Unpack a matching Nomder package."
        )),
        None => Err(format!(
            "nomder.dll reported an unreadable build version (expected {expected_build}). Unpack a matching Nomder package."
        )),
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn format_load_failure(error_code: u32) -> String {
    if error_code == 0 {
        "nomder.dll could not be loaded. Unpack or reinstall the complete Nomder package."
            .to_owned()
    } else {
        format!(
            "nomder.dll could not be loaded (Win32 error {error_code}). Unpack or reinstall the complete Nomder package."
        )
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("nomder-win-host is only used by Windows packaged builds.");
    std::process::exit(2);
}

#[cfg(windows)]
fn main() {
    std::process::exit(win::run());
}

#[cfg(windows)]
mod win {
    use super::{
        ABI_VERSION, EXPECTED_BUILD, format_load_failure, sibling_library, validate_pairing,
    };
    use std::ffi::{CStr, OsStr, c_void};
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    const LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR: u32 = 0x0000_0100;
    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;
    const STD_ERROR_HANDLE: u32 = -12i32 as u32;
    const FILE_TYPE_DISK: u32 = 1;
    const FILE_TYPE_CHAR: u32 = 2;
    const FILE_TYPE_PIPE: u32 = 3;
    const MB_ICONERROR: u32 = 0x10;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
        fn FreeLibrary(module: *mut c_void) -> i32;
        fn GetLastError() -> u32;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
        fn GetStdHandle(which: u32) -> *mut c_void;
        fn GetFileType(file: *mut c_void) -> u32;
        fn GetConsoleMode(console: *mut c_void, mode: *mut u32) -> i32;
    }

    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain([0]).collect()
    }

    fn load_library(path: &Path) -> Result<*mut c_void, u32> {
        let wide_path = wide(path.as_os_str());
        // SAFETY: `wide_path` is a NUL-terminated absolute path that lives for the call.
        // Search is strictly limited to the DLL's own directory and System32.
        let module = unsafe {
            LoadLibraryExW(
                wide_path.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if module.is_null() {
            // SAFETY: queries the calling thread's last Win32 error immediately after failure.
            Err(unsafe { GetLastError() })
        } else {
            Ok(module)
        }
    }

    fn unload_library(module: *mut c_void) {
        // SAFETY: `module` was returned by `LoadLibraryExW` and is not used again.
        unsafe {
            let _ = FreeLibrary(module);
        }
    }

    fn proc(module: *mut c_void, name: &[u8]) -> Option<*mut c_void> {
        // SAFETY: `module` is a loaded library and `name` is a NUL-terminated export name.
        let symbol = unsafe { GetProcAddress(module, name.as_ptr()) };
        (!symbol.is_null()).then_some(symbol)
    }

    fn read_c_string(ptr: *const u8) -> Option<String> {
        if ptr.is_null() {
            return None;
        }
        // SAFETY: the library export returns a NUL-terminated static string.
        let text = unsafe { CStr::from_ptr(ptr.cast()) };
        text.to_str().ok().map(str::to_owned)
    }

    pub fn run() -> i32 {
        let Ok(exe) = std::env::current_exe() else {
            return fail("Windows did not report the Nomder executable path.");
        };
        let Some(library) = sibling_library(&exe) else {
            return fail("Nomder could not resolve nomder.dll beside the executable.");
        };
        if !library.is_file() {
            return fail(
                "nomder.dll is missing. Unpack or reinstall the complete Nomder package.",
            );
        }
        let module = match load_library(&library) {
            Ok(module) => module,
            Err(code) => return fail(&format_load_failure(code)),
        };
        let Some(abi_ptr) = proc(module, b"nomder_abi_version\0") else {
            unload_library(module);
            return fail("nomder.dll is not a compatible Nomder library.");
        };
        let Some(build_ptr) = proc(module, b"nomder_build_version\0") else {
            unload_library(module);
            return fail("nomder.dll is not a compatible Nomder library.");
        };
        let Some(run_ptr) = proc(module, b"nomder_run\0") else {
            unload_library(module);
            return fail("nomder.dll is not a compatible Nomder library.");
        };
        // SAFETY: the export signatures match the companion library built with this host.
        let abi: extern "C" fn() -> u32 = unsafe { std::mem::transmute(abi_ptr) };
        let build: extern "C" fn() -> *const u8 = unsafe { std::mem::transmute(build_ptr) };
        let run: extern "C" fn() -> i32 = unsafe { std::mem::transmute(run_ptr) };
        let actual_build = read_c_string(build());
        if let Err(message) = validate_pairing(
            abi(),
            ABI_VERSION,
            actual_build.as_deref(),
            EXPECTED_BUILD,
        ) {
            unload_library(module);
            return fail(&message);
        }
        // The application reads this once at startup for privacy-safe diagnostics.
        unsafe { std::env::set_var("NOMDER_HOST_KIND", "thin") };
        run()
    }

    fn fail(message: &str) -> i32 {
        // SAFETY: asks for this process's own standard error handle.
        let stream = unsafe { GetStdHandle(STD_ERROR_HANDLE) };
        let visible_stderr = !stream.is_null() && stream as isize != -1 && {
            // SAFETY: `stream` is the process stderr handle.
            match unsafe { GetFileType(stream) } {
                FILE_TYPE_PIPE | FILE_TYPE_DISK => true,
                FILE_TYPE_CHAR => {
                    let mut mode = 0u32;
                    unsafe { GetConsoleMode(stream, &mut mode) != 0 }
                }
                _ => false,
            }
        };
        if visible_stderr {
            eprintln!("nomder: {message}");
            return 1;
        }
        let user32 = wide(OsStr::new("user32.dll"));
        // SAFETY: loads the system user32 library strictly from System32 (never CWD/app dir).
        let module = unsafe {
            LoadLibraryExW(
                user32.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if !module.is_null() {
            if let Some(show_ptr) = proc(module, b"MessageBoxW\0") {
                // SAFETY: MessageBoxW signature is the documented Win32 API.
                let show: extern "system" fn(*mut c_void, *const u16, *const u16, u32) -> i32 =
                    unsafe { std::mem::transmute(show_ptr) };
                let text = wide(OsStr::new(message));
                let title = wide(OsStr::new("Nomder"));
                show(
                    std::ptr::null_mut(),
                    text.as_ptr(),
                    title.as_ptr(),
                    MB_ICONERROR,
                );
            }
            unload_library(module);
        }
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sibling_library_stays_beside_absolute_executable() {
        #[cfg(windows)]
        let (exe, expected) = (
            PathBuf::from(r"C:\Nomder\nomder.exe"),
            PathBuf::from(r"C:\Nomder\nomder.dll"),
        );
        #[cfg(not(windows))]
        let (exe, expected) = (
            PathBuf::from("/opt/nomder/nomder.exe"),
            PathBuf::from("/opt/nomder/nomder.dll"),
        );
        assert_eq!(sibling_library(&exe), Some(expected));
    }

    #[test]
    fn sibling_library_rejects_relative_executable_path() {
        assert_eq!(sibling_library(Path::new("nomder.exe")), None);
        assert_eq!(sibling_library(Path::new("bin/nomder.exe")), None);
    }

    #[test]
    fn pairing_accepts_matching_abi_and_build() {
        assert_eq!(
            validate_pairing(1, 1, Some("0.2.24+dev.abc1234"), "0.2.24+dev.abc1234"),
            Ok(())
        );
    }

    #[test]
    fn pairing_rejects_abi_and_build_mismatches() {
        let abi_err = validate_pairing(2, 1, Some("0.2.24"), "0.2.24").unwrap_err();
        assert!(abi_err.contains("expected 1, found 2"), "{abi_err}");

        let ver_err =
            validate_pairing(1, 1, Some("0.2.23"), "0.2.24").unwrap_err();
        assert!(ver_err.contains("0.2.23") && ver_err.contains("0.2.24"), "{ver_err}");

        let missing_err = validate_pairing(1, 1, None, "0.2.24").unwrap_err();
        assert!(missing_err.contains("0.2.24"), "{missing_err}");
    }

    #[test]
    fn load_failure_includes_nonzero_win32_code() {
        assert!(format_load_failure(126).contains("Win32 error 126"));
        assert!(!format_load_failure(0).contains("Win32 error"));
    }

    #[test]
    fn build_version_env_is_populated() {
        assert!(!EXPECTED_BUILD.is_empty());
    }
}
