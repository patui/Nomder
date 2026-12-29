#![forbid(unsafe_code)]
// An explicitly enabled Cargo example, not linked or packaged by --bin nomder.
mod app;
mod cjk_font;
#[path = "../examples/continuous_replay/continuous_harness.rs"]
mod continuous_harness;
mod app_log;
mod op_log;
mod diagnostics;
mod local_images;
mod remote_images;
mod ui;
mod workspace;
mod state_slots;
mod poll_cadence;
mod keymap;

fn main() {
    app::run();
}
