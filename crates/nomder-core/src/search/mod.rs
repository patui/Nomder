#![forbid(unsafe_code)]
//! Headless, zero-UI-dependency fuzzy search and compact path-indexing engine (#201).
//!
//! Provides deterministic ASCII/Unicode case folding, fuzzy matching and file ranking,
//! memory-compact `PackedPaths` shareable via `Arc`/`Weak`, bounded multi-root
//! `PathIndex` with cooperative cancellation, and pure-Rust `.gitignore` matching.

pub mod case_fold;
pub mod file_rank;
pub mod fuzzysort;
pub mod packed_paths;
pub mod path_index;

#[cfg(test)]
mod tests;

/// Maximum query characters processed by the fuzzy matcher to guarantee bounded CPU
/// even on adversarial or pasted multi-kilobyte input.
pub const MAX_QUERY_CHARS: usize = 256;

/// Default maximum indexed entries per workspace root.
pub const DEFAULT_MAX_ENTRIES: usize = 16_384;

/// Default maximum retained UTF-8 path bytes per workspace root (4 MiB).
pub const DEFAULT_MAX_BYTES: usize = 4 * 1024 * 1024;
