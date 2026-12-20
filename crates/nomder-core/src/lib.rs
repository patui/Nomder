#![forbid(unsafe_code)]
//! Filesystem and Markdown policies shared by front ends. This crate has no GUI dependencies.
pub mod code_copy;
pub mod drafts;
pub mod disk_pages;
pub mod files;
pub mod html;
pub mod typst_md;
pub mod outline;
pub mod paging;
pub mod preview_style;
pub mod recent;
pub mod session;
pub mod window_geometry;
