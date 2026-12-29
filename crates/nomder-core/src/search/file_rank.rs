#![forbid(unsafe_code)]
//! Deterministic workspace file and path ranking.
//!
//! Combines filename-stem, filename, and full relative path fuzzy scoring so exact
//! and prefix filename matches outrank incidental directory substring matches.

use std::cmp::Reverse;

use crate::search::{
    case_fold::fold_str,
    fuzzysort::{PreparedQuery, score_folded},
};

const STEM_EXACT_BONUS: i32 = 3_200;
const FILENAME_EXACT_BONUS: i32 = 2_800;
const FILENAME_PREFIX_BONUS: i32 = 1_400;
const FILENAME_MATCH_BONUS: i32 = 900;
const DEPTH_PENALTY: i32 = 12;

/// Split a normalized relative path into `(file_name, stem)`.
pub fn split_name_and_stem(path: &str) -> (&str, &str) {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let stem = match name.rfind('.') {
        Some(dot) if dot > 0 => &name[..dot],
        _ => name,
    };
    (name, stem)
}

/// Count directory nesting depth of a normalized relative path (`0` for root-level files).
pub fn path_depth(path: &str) -> u16 {
    path.bytes().filter(|&b| b == b'/' || b == b'\\').count().min(u16::MAX as usize) as u16
}

/// Score a file path given both its raw display form and pre-folded lowercase form.
///
/// `name_byte_offset` and `folded_name_offset` point to the start of the filename
/// segment within `raw_path` and `folded_path` respectively.
pub fn score_packed_file(
    query: &PreparedQuery,
    raw_path: &str,
    folded_path: &str,
    name_byte_offset: usize,
    folded_name_offset: usize,
    depth: u16,
    boost: i32,
) -> Option<i32> {
    if query.is_oversized() {
        return None;
    }
    if query.is_empty() {
        return Some(boost.saturating_sub((depth as i32) * DEPTH_PENALTY));
    }

    let raw_name = raw_path.get(name_byte_offset..).unwrap_or(raw_path);
    let folded_name = folded_path.get(folded_name_offset..).unwrap_or(folded_path);
    let (_, raw_stem) = split_name_and_stem(raw_name);
    let (_, folded_stem) = split_name_and_stem(folded_name);

    let name_match = score_folded(query, raw_name, folded_name);
    let path_match = score_folded(query, raw_path, folded_path);

    let mut best = match (name_match, path_match) {
        (Some(nm), Some(pm)) => {
            let mut s = nm.score.saturating_add(FILENAME_MATCH_BONUS);
            if nm.exact {
                s = s.saturating_add(FILENAME_EXACT_BONUS);
            } else if nm.prefix {
                s = s.saturating_add(FILENAME_PREFIX_BONUS);
            }
            // Also reward exact/prefix stem matches (e.g. querying "readme" for "README.md").
            if let Some(sm) = score_folded(query, raw_stem, folded_stem) {
                if sm.exact {
                    s = s.saturating_add(STEM_EXACT_BONUS);
                } else if sm.prefix {
                    s = s.saturating_add(FILENAME_PREFIX_BONUS / 2);
                }
            }
            s.max(pm.score)
        }
        (Some(nm), None) => {
            let mut s = nm.score.saturating_add(FILENAME_MATCH_BONUS);
            if nm.exact {
                s = s.saturating_add(FILENAME_EXACT_BONUS);
            } else if nm.prefix {
                s = s.saturating_add(FILENAME_PREFIX_BONUS);
            }
            if folded_stem == query.folded() {
                s = s.saturating_add(STEM_EXACT_BONUS);
            }
            s
        }
        (None, Some(pm)) => pm.score,
        (None, None) => return None,
    };

    best = best.saturating_sub((depth as i32).saturating_mul(DEPTH_PENALTY));
    best = best.saturating_add(boost);
    Some(best)
}

/// Score an unpacked file path (computing case folding on the fly).
pub fn score_file_path(query: &PreparedQuery, path: &str, boost: i32) -> Option<i32> {
    if query.is_oversized() {
        return None;
    }
    let depth = path_depth(path);
    if query.is_empty() {
        return Some(boost.saturating_sub((depth as i32) * DEPTH_PENALTY));
    }
    let folded = fold_str(path);
    let name_off = path.rfind(['/', '\\']).map_or(0, |i| i + 1);
    let folded_name_off = folded.rfind(['/', '\\']).map_or(0, |i| i + 1);
    score_packed_file(query, path, &folded, name_off, folded_name_off, depth, boost)
}

/// Rank a list of `(title, detail_path)` items (such as Open Tabs or Recent Files)
/// against `raw_query`, returning original indices in deterministic ranked order.
///
/// Empty queries preserve original order `0..count`.
pub fn rank_titled_paths<'a, F>(count: usize, raw_query: &str, item_at: F) -> Vec<usize>
where
    F: Fn(usize) -> (&'a str, &'a str),
{
    let query = PreparedQuery::new(raw_query);
    if query.is_empty() {
        return (0..count).collect();
    }
    if query.is_oversized() {
        return Vec::new();
    }
    let mut scored: Vec<(i32, usize)> = Vec::new();
    for idx in 0..count {
        let (title, detail) = item_at(idx);
        let title_score = score_file_path(&query, title, FILENAME_MATCH_BONUS);
        let detail_score = if detail.is_empty() {
            None
        } else {
            score_file_path(&query, detail, 0)
        };
        let combined = match (title_score, detail_score) {
            (Some(t), Some(d)) => Some(t.max(d)),
            (Some(t), None) => Some(t),
            (None, Some(d)) => Some(d),
            (None, None) => {
                // Allow multi-token queries spanning title + detail (e.g. "docs readme").
                if query.token_count() > 1 && !detail.is_empty() {
                    let joined = format!("{detail}/{title}");
                    score_file_path(&query, &joined, 0)
                } else {
                    None
                }
            }
        };
        if let Some(score) = combined {
            scored.push((score, idx));
        }
    }
    scored.sort_by_key(|&(score, idx)| (Reverse(score), idx));
    scored.into_iter().map(|(_, idx)| idx).collect()
}
