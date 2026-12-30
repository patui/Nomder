#![deny(unsafe_code)]
mod app;
mod cjk_font;
mod continuous_harness;
mod app_log;
mod diag_bundle;
mod op_log;
mod diagnostics;
mod animated_images;
mod local_images;
mod remote_images;
mod ui;
mod workspace;
mod state_slots;
mod poll_cadence;
mod startup;
mod keymap;

/// C ABI version expected by the Windows thin host.
pub const NOMDER_ABI_VERSION: u32 = 1;

/// Start the native Nomder application on the current thread.
pub fn run() {
    app::run();
}

/// Windows packaged builds load this library from the thin host and call
/// [`nomder_run`] on the process main thread.
#[cfg(windows)]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn nomder_run() -> i32 {
    run();
    0
}

/// Returns [`NOMDER_ABI_VERSION`] so the thin host can refuse a mismatched library.
#[cfg(windows)]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn nomder_abi_version() -> u32 {
    NOMDER_ABI_VERSION
}

/// NUL-terminated application build version for diagnostics. The thin host does
/// not pair on this string. The pointer remains valid for the life of the library.
#[cfg(windows)]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn nomder_build_version() -> *const u8 {
    concat!(env!("NOMDER_BUILD_VERSION"), "\0").as_ptr()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod menu_tests;

#[cfg(test)]
mod animated_placement_tests;
#[cfg(test)]
mod reduced_motion_image_tests;

#[cfg(test)]
mod feature_tests;
#[cfg(test)]
mod code_fold_tests;

#[cfg(test)]
mod preview_style_tests;
#[cfg(test)]
mod preview_table_tests;

#[cfg(test)]
mod preview_readonly_tests;

#[cfg(test)]
mod session_tests;

#[cfg(test)]
mod outline_tests;

#[cfg(test)]
mod conflict_tests;

#[cfg(test)]
mod link_tests;

#[cfg(test)]
mod status_bar_tests;

#[cfg(test)]
mod image_assets_tests;

#[cfg(test)]
mod find_replace_tests;

#[cfg(test)]
mod diagnostics_tests;
#[cfg(test)]
mod diag_bundle_tests;

#[cfg(test)]
mod frontmatter_tests;

#[cfg(test)]
mod live_edit_tests;
#[cfg(test)]
mod live_all_widgets_delete_tests;
#[cfg(test)]
mod live_inline_image_tests;
#[cfg(test)]
mod version_tests;

#[cfg(test)]
mod editor_scrollbar_tests;

#[cfg(test)]
mod view_anchor_tests;

#[cfg(test)]
mod view_mode_tests;

#[cfg(test)]
mod live_reload_tests;
#[cfg(test)]
mod literal_input_tests;
#[cfg(test)]
mod inline_exit_tests;

#[cfg(test)]
mod live_inline_last_char_tests;
#[cfg(test)]
mod live_selection_delete_110_tests;
#[cfg(test)]
mod live_source_fallback_delete_tests;
#[cfg(test)]
mod live_table_cursor_tests;
#[cfg(test)]
mod multi_caret_tests;
