#![forbid(unsafe_code)]
//! Multi-root path index with stable root IDs/generations, `Arc`/`Weak` lifecycle,
//! cooperative cancellation, and pure-Rust `.gitignore` matching.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::sync::{
    Arc, Weak,
    atomic::{AtomicBool, Ordering},
};

use crate::search::{
    file_rank::score_packed_file,
    fuzzysort::PreparedQuery,
    packed_paths::PackedPaths,
};

/// Stable identifier for an indexed workspace root.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RootId(pub u64);

/// Cooperative cancellation token shared between the UI thread and background indexers.
#[derive(Clone, Debug, Default)]
pub struct CancelToken {
    cancelled: Arc<AtomicBool>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self {
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

/// Snapshot metadata for one indexed root.
#[derive(Clone, Debug)]
pub struct RootSnapshot {
    pub root_id: RootId,
    pub generation: u64,
    pub paths: Arc<PackedPaths>,
}

/// Aggregate privacy-safe statistics for the entire multi-root index.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IndexStats {
    pub roots: usize,
    pub entries: usize,
    pub retained_bytes: usize,
    pub truncated_roots: usize,
}

/// One ranked hit returned by `PathIndex::query`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexHit {
    pub root_id: RootId,
    pub generation: u64,
    pub entry_index: usize,
    pub score: i32,
    pub rel_path: String,
}

/// Output of `PathIndex::query`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QueryOutput {
    pub hits: Vec<IndexHit>,
    pub candidates_scanned: usize,
    pub cancelled: bool,
}

/// Multi-root headless path index.
///
/// Each root owns an `Arc<PackedPaths>`. Removing or replacing a root drops its `Arc`
/// immediately so any `Weak<PackedPaths>` observer releases memory cleanly.
#[derive(Debug, Default)]
pub struct PathIndex {
    next_generation: u64,
    roots: BTreeMap<RootId, RootSnapshot>,
}

impl PathIndex {
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert or replace the packed snapshot for `root_id`, returning its new generation.
    pub fn upsert_root(&mut self, root_id: RootId, paths: Arc<PackedPaths>) -> u64 {
        self.next_generation = self.next_generation.saturating_add(1);
        let generation = self.next_generation;
        self.roots.insert(
            root_id,
            RootSnapshot {
                root_id,
                generation,
                paths,
            },
        );
        generation
    }

    /// Remove `root_id` from the index, dropping its `Arc<PackedPaths>`.
    /// Returns `true` if a snapshot was evicted.
    pub fn remove_root(&mut self, root_id: RootId) -> bool {
        self.roots.remove(&root_id).is_some()
    }

    /// Return a `Weak` handle to `root_id`'s current `PackedPaths` snapshot.
    pub fn root_weak(&self, root_id: RootId) -> Option<Weak<PackedPaths>> {
        self.roots.get(&root_id).map(|s| Arc::downgrade(&s.paths))
    }

    /// Return the current `RootSnapshot` for `root_id`.
    pub fn root(&self, root_id: RootId) -> Option<&RootSnapshot> {
        self.roots.get(&root_id)
    }

    /// Privacy-safe aggregate stats across all active roots.
    pub fn stats(&self) -> IndexStats {
        let mut stats = IndexStats {
            roots: self.roots.len(),
            ..IndexStats::default()
        };
        for snap in self.roots.values() {
            stats.entries = stats.entries.saturating_add(snap.paths.len());
            stats.retained_bytes = stats
                .retained_bytes
                .saturating_add(snap.paths.estimated_bytes());
            if snap.paths.is_truncated() {
                stats.truncated_roots += 1;
            }
        }
        stats
    }

    /// Query all active roots with deterministic ranking and cooperative cancellation.
    pub fn query(&self, raw_query: &str, limit: usize, cancel: &CancelToken) -> QueryOutput {
        if limit == 0 {
            return QueryOutput::default();
        }
        let prepared = PreparedQuery::new(raw_query);
        if prepared.is_oversized() {
            return QueryOutput::default();
        }

        let mut scored: Vec<(i32, u16, &str, RootId, u64, usize)> = Vec::new();
        let mut scanned = 0usize;

        for snap in self.roots.values() {
            for entry in snap.paths.iter() {
                if (scanned & 255) == 0 && cancel.is_cancelled() {
                    return QueryOutput {
                        hits: Vec::new(),
                        candidates_scanned: scanned,
                        cancelled: true,
                    };
                }
                scanned += 1;
                if let Some(score) = score_packed_file(
                    &prepared,
                    entry.path,
                    entry.folded,
                    entry.name_offset,
                    entry.folded_name_offset,
                    entry.depth,
                    0,
                ) {
                    scored.push((
                        score,
                        entry.depth,
                        entry.folded,
                        snap.root_id,
                        snap.generation,
                        entry.index,
                    ));
                }
            }
        }

        scored.sort_by(|a, b| {
            (Reverse(a.0), a.1, a.2, a.3, a.5).cmp(&(Reverse(b.0), b.1, b.2, b.3, b.5))
        });
        scored.truncate(limit);

        let hits = scored
            .into_iter()
            .filter_map(|(score, _, _, root_id, generation, entry_index)| {
                let snap = self.roots.get(&root_id)?;
                let entry = snap.paths.get(entry_index)?;
                Some(IndexHit {
                    root_id,
                    generation,
                    entry_index,
                    score,
                    rel_path: entry.path.to_owned(),
                })
            })
            .collect();

        QueryOutput {
            hits,
            candidates_scanned: scanned,
            cancelled: false,
        }
    }
}

/// Pure-Rust `.gitignore` rule set scoped to a directory prefix.
#[derive(Clone, Debug, Default)]
pub struct GitIgnoreRules {
    rules: Vec<IgnoreRule>,
}

#[derive(Clone, Debug)]
struct IgnoreRule {
    /// Directory prefix (normalized, no trailing slash; empty for root `.gitignore`).
    base_dir: String,
    pattern: String,
    negated: bool,
    dir_only: bool,
    anchored: bool,
}

impl GitIgnoreRules {
    pub fn new() -> Self {
        Self::default()
    }

    /// Parse lines from a `.gitignore` file located at `base_dir` (relative to root,
    /// using `""` for the root directory).
    pub fn push_gitignore(&mut self, base_dir: &str, content: &str) {
        let base = base_dir.trim_matches('/').to_owned();
        for raw_line in content.lines() {
            let line = raw_line.trim_end_matches('\r');
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (negated, rest) = if let Some(stripped) = line.strip_prefix('!') {
                (true, stripped)
            } else {
                (false, line)
            };
            let rest = rest.trim_end_matches(' ');
            if rest.is_empty() {
                continue;
            }
            let (dir_only, rest) = if let Some(stripped) = rest.strip_suffix('/') {
                (true, stripped)
            } else {
                (false, rest)
            };
            if rest.is_empty() {
                continue;
            }
            let has_leading_slash = rest.starts_with('/');
            let pattern = rest.trim_start_matches('/').to_owned();
            let anchored = has_leading_slash || pattern.contains('/');
            self.rules.push(IgnoreRule {
                base_dir: base.clone(),
                pattern,
                negated,
                dir_only,
                anchored,
            });
        }
    }

    /// Return `true` if `rel_path` (forward-slash normalized, relative to workspace root)
    /// is ignored. Always ignores `.git`.
    pub fn is_ignored(&self, rel_path: &str, is_dir: bool) -> bool {
        let rel = rel_path.trim_matches('/');
        if rel.is_empty() {
            return false;
        }
        if rel.split('/').any(|seg| seg.eq_ignore_ascii_case(".git")) {
            return true;
        }
        let mut ignored = false;
        for rule in &self.rules {
            if rule.dir_only && !is_dir {
                continue;
            }
            let sub = if rule.base_dir.is_empty() {
                rel
            } else if let Some(rest) = rel.strip_prefix(&rule.base_dir) {
                if let Some(after_slash) = rest.strip_prefix('/') {
                    after_slash
                } else {
                    continue;
                }
            } else {
                continue;
            };
            let matched = if rule.anchored {
                glob_match(&rule.pattern, sub)
            } else {
                let name = sub.rsplit('/').next().unwrap_or(sub);
                glob_match(&rule.pattern, name) || glob_match(&rule.pattern, sub)
            };
            if matched {
                ignored = !rule.negated;
            }
        }
        ignored
    }
}

/// Pure-Rust glob matcher supporting `*`, `?`, and `**`.
fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    glob_match_slice(&p, &t)
}

fn glob_match_slice(p: &[char], t: &[char]) -> bool {
    let mut pi = 0usize;
    let mut ti = 0usize;
    let mut star_pi: Option<usize> = None;
    let mut star_ti: usize = 0;

    while ti < t.len() {
        if pi + 1 < p.len() && p[pi] == '*' && p[pi + 1] == '*' {
            // Skip consecutive '*' and optional following '/'.
            while pi < p.len() && p[pi] == '*' {
                pi += 1;
            }
            if pi < p.len() && p[pi] == '/' {
                // Match zero or more directory prefixes.
                let next_p = &p[pi + 1..];
                if glob_match_slice(next_p, &t[ti..]) {
                    return true;
                }
                for k in ti..t.len() {
                    if t[k] == '/' && glob_match_slice(next_p, &t[k + 1..]) {
                        return true;
                    }
                }
                return false;
            }
            // Trailing '**' matches everything.
            if pi == p.len() {
                return true;
            }
            for k in ti..=t.len() {
                if glob_match_slice(&p[pi..], &t[k..]) {
                    return true;
                }
            }
            return false;
        } else if pi < p.len() && p[pi] == '*' {
            star_pi = Some(pi);
            star_ti = ti;
            pi += 1;
        } else if pi < p.len() && (p[pi] == '?' && t[ti] != '/' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if let Some(sp) = star_pi {
            // Single '*' does not cross '/'.
            if t[star_ti] == '/' {
                return false;
            }
            star_ti += 1;
            ti = star_ti;
            pi = sp + 1;
        } else {
            return false;
        }
    }

    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}
