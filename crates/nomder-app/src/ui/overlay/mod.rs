//! Standardized overlay portals, dialog size presets, and shared chrome widgets (#200).
//!
//! Coordinates with #227 by consuming existing `rune_kit::Kit` and `ui::theme::Palette`
//! tokens rather than expanding competing theme fields in `ui/theme.rs`.
pub(crate) mod dialog;
pub(crate) mod focus;
pub(crate) mod portal;
pub(crate) mod toast;
pub(crate) mod tooltip;

#[cfg(test)]
mod tests;

pub(crate) use dialog::{DialogSize, dialog};
pub(crate) use focus::configure_window as configure_focus;
pub(crate) use portal::mount_root;
pub(crate) use toast::{register_slots as register_toast_slots, render as render_toasts};
pub(crate) use tooltip::configure_help_look;
