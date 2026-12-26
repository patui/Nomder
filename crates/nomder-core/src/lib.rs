#![forbid(unsafe_code)]
//! Filesystem and Markdown policies shared by front ends. This crate has no GUI dependencies.
pub mod appearance;
pub mod code_copy;
pub mod drafts;
pub mod editor_contract;
pub mod continuous_bookmark;
pub mod disk_pages;
pub mod files;
pub mod find_options;
pub mod formatting;
pub mod folder_workspace;
pub mod html;
pub mod history;
pub mod images;
pub mod links;
pub mod outline;
pub mod paging;
pub mod preview_style;
pub mod recent;
pub mod semantic_windows;
pub mod session;
pub mod source_windows;
pub mod table_edit;
pub mod view_modes;
pub mod window_geometry;
pub mod wysiwyg_projection;
pub mod live_edit;
