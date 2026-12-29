#![forbid(unsafe_code)]
// Explorer should launch this GUI without allocating a console, in Debug and Release.
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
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

fn main() {
    app::run();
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
#[cfg(test)] mod literal_input_tests;
#[cfg(test)] mod inline_exit_tests;

#[cfg(test)] mod live_inline_last_char_tests;
#[cfg(test)] mod live_source_fallback_delete_tests;
#[cfg(test)] mod live_table_cursor_tests;
#[cfg(test)] mod multi_caret_tests;
