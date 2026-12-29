#![forbid(unsafe_code)]
//! Memory-compact packed relative-path storage shareable via `Arc<PackedPaths>`.
//!
//! All paths and their pre-folded lowercase forms live in two flat contiguous UTF-8
//! buffers indexed by fixed-size `PackedEntry` descriptors, avoiding per-entry heap
//! allocations and enabling exact retained-byte accounting and clean `Weak` drop.

use std::mem::size_of;

use crate::search::{
    DEFAULT_MAX_BYTES, DEFAULT_MAX_ENTRIES,
    case_fold::fold_str_into,
    file_rank::path_depth,
};

/// Resource budget enforced while building a `PackedPaths` snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuildBudget {
    pub max_entries: usize,
    pub max_bytes: usize,
}

impl Default for BuildBudget {
    fn default() -> Self {
        Self {
            max_entries: DEFAULT_MAX_ENTRIES,
            max_bytes: DEFAULT_MAX_BYTES,
        }
    }
}

/// Reason a candidate path was rejected by strict relative-path confinement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathReject {
    Empty,
    NulByte,
    Absolute,
    ParentTraversal,
    ReservedGit,
}

/// Normalize and strictly confine a workspace-relative path to forward-slash form.
///
/// Rejects empty paths, NUL bytes, leading slashes, Windows drive prefixes (`C:`),
/// `..` parent traversal segments, and `.git` segments.
pub fn normalize_confined_rel_path(raw: &str) -> Result<String, PathReject> {
    if raw.is_empty() {
        return Err(PathReject::Empty);
    }
    if raw.bytes().any(|b| b == 0) {
        return Err(PathReject::NulByte);
    }
    if raw.starts_with('/') || raw.starts_with('\\') {
        return Err(PathReject::Absolute);
    }
    // Reject Windows drive-letter prefix such as "C:/foo" or "C:foo".
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(PathReject::Absolute);
    }

    let mut out = String::with_capacity(raw.len());
    for part in raw.split(['/', '\\']) {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return Err(PathReject::ParentTraversal);
        }
        if part.eq_ignore_ascii_case(".git") {
            return Err(PathReject::ReservedGit);
        }
        if !out.is_empty() {
            out.push('/');
        }
        out.push_str(part);
    }

    if out.is_empty() {
        return Err(PathReject::Empty);
    }
    Ok(out)
}

/// Fixed-size metadata for one path stored inside `PackedPaths`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackedEntry {
    pub path_start: u32,
    pub path_len: u32,
    pub name_offset: u32,
    pub folded_start: u32,
    pub folded_len: u32,
    pub folded_name_offset: u32,
    pub depth: u16,
}

/// Compact path index entry must stay within one cache line half (#203).
const _: () = assert!(std::mem::size_of::<PackedEntry>() <= 32);

/// Borrowed view of one packed path entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackedEntryRef<'a> {
    pub index: usize,
    pub path: &'a str,
    pub folded: &'a str,
    pub name_offset: usize,
    pub folded_name_offset: usize,
    pub depth: u16,
}

/// Immutable, memory-compact collection of workspace-relative paths.
#[derive(Debug)]
pub struct PackedPaths {
    paths: Box<str>,
    folded: Box<str>,
    entries: Box<[PackedEntry]>,
    truncated: bool,
}

impl PackedPaths {
    /// Number of packed entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when the snapshot has zero entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// True when construction stopped early due to `BuildBudget`.
    pub fn is_truncated(&self) -> bool {
        self.truncated
    }

    /// Approximate heap bytes retained by this snapshot.
    pub fn estimated_bytes(&self) -> usize {
        self.paths.len()
            + self.folded.len()
            + self.entries.len() * size_of::<PackedEntry>()
    }

    /// Borrow entry `index`, if in bounds.
    pub fn get(&self, index: usize) -> Option<PackedEntryRef<'_>> {
        let e = *self.entries.get(index)?;
        let ps = e.path_start as usize;
        let pe = ps + e.path_len as usize;
        let fs = e.folded_start as usize;
        let fe = fs + e.folded_len as usize;
        Some(PackedEntryRef {
            index,
            path: &self.paths[ps..pe],
            folded: &self.folded[fs..fe],
            name_offset: e.name_offset as usize,
            folded_name_offset: e.folded_name_offset as usize,
            depth: e.depth,
        })
    }

    /// Iterate over all packed entries in deterministic sorted order.
    pub fn iter(&self) -> impl Iterator<Item = PackedEntryRef<'_>> {
        (0..self.entries.len()).filter_map(|i| self.get(i))
    }
}

/// Bounded builder that validates, deduplicates, sorts, and packs relative paths.
#[derive(Debug)]
pub struct PackedPathsBuilder {
    budget: BuildBudget,
    staged: Vec<String>,
    staged_bytes: usize,
    truncated: bool,
}

impl PackedPathsBuilder {
    pub fn new(budget: BuildBudget) -> Self {
        Self {
            budget,
            staged: Vec::new(),
            staged_bytes: 0,
            truncated: false,
        }
    }

    /// Validate and stage a relative path. Returns `Ok(true)` if added, `Ok(false)` if
    /// skipped because the budget was reached, or `Err(PathReject)` if unconfined.
    pub fn push(&mut self, raw_rel_path: &str) -> Result<bool, PathReject> {
        let normalized = normalize_confined_rel_path(raw_rel_path)?;
        if self.staged.len() >= self.budget.max_entries {
            self.truncated = true;
            return Ok(false);
        }
        // Account for both raw + folded bytes + entry descriptor.
        let added_bytes = normalized.len().saturating_mul(2).saturating_add(size_of::<PackedEntry>());
        if self.staged_bytes.saturating_add(added_bytes) > self.budget.max_bytes {
            self.truncated = true;
            return Ok(false);
        }
        self.staged_bytes = self.staged_bytes.saturating_add(added_bytes);
        self.staged.push(normalized);
        Ok(true)
    }

    /// True if any path was omitted because `BuildBudget` was reached.
    pub fn is_truncated(&self) -> bool {
        self.truncated
    }

    /// Sort, deduplicate, and freeze into a compact `PackedPaths`.
    pub fn build(mut self) -> PackedPaths {
        self.staged.sort();
        self.staged.dedup();

        let total_raw: usize = self.staged.iter().map(String::len).sum();
        let mut paths = String::with_capacity(total_raw);
        let mut folded = String::with_capacity(total_raw);
        let mut entries = Vec::with_capacity(self.staged.len());
        let mut fold_buf = String::new();

        for rel in &self.staged {
            fold_str_into(rel, &mut fold_buf);
            let Ok(path_start) = u32::try_from(paths.len()) else {
                self.truncated = true;
                break;
            };
            let Ok(path_len) = u32::try_from(rel.len()) else {
                self.truncated = true;
                break;
            };
            let Ok(folded_start) = u32::try_from(folded.len()) else {
                self.truncated = true;
                break;
            };
            let Ok(folded_len) = u32::try_from(fold_buf.len()) else {
                self.truncated = true;
                break;
            };

            let name_offset = rel.rfind('/').map_or(0, |i| i + 1) as u32;
            let folded_name_offset = fold_buf.rfind('/').map_or(0, |i| i + 1) as u32;
            let depth = path_depth(rel);

            paths.push_str(rel);
            folded.push_str(&fold_buf);
            entries.push(PackedEntry {
                path_start,
                path_len,
                name_offset,
                folded_start,
                folded_len,
                folded_name_offset,
                depth,
            });
        }

        PackedPaths {
            paths: paths.into_boxed_str(),
            folded: folded.into_boxed_str(),
            entries: entries.into_boxed_slice(),
            truncated: self.truncated,
        }
    }
}
