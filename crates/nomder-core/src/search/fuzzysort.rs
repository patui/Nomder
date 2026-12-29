#![forbid(unsafe_code)]
//! Deterministic fuzzy subsequence matching and scoring.
//!
//! Rewards exact matches, prefix matches, contiguous runs, and word/path-boundary
//! hits while breaking ties deterministically.

use std::cmp::Reverse;

use crate::search::{
    MAX_QUERY_CHARS,
    case_fold::{fold_str, is_path_separator, is_separator, is_word_boundary},
};

const EXACT_BONUS: i32 = 4_000;
const PREFIX_BONUS: i32 = 1_200;
const START_BONUS: i32 = 240;
const PATH_BOUNDARY_BONUS: i32 = 260;
const WORD_BOUNDARY_BONUS: i32 = 180;
const BASE_CHAR_SCORE: i32 = 40;
const CONSECUTIVE_BONUS: i32 = 120;
const MAX_CONSECUTIVE_STREAK: i32 = 8;
const GAP_START_PENALTY: i32 = 18;
const GAP_EXTEND_PENALTY: i32 = 4;
const UNMATCHED_LEN_PENALTY: i32 = 1;

/// Maximum candidate characters evaluated in a single fuzzy alignment pass.
/// Longer candidates still match via prefix/substring fallback without unbounded work.
const MAX_CANDIDATE_CHARS: usize = 512;

/// Pre-folded, whitespace-tokenized query ready for repeated scoring.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedQuery {
    folded_full: String,
    tokens: Vec<Vec<char>>,
    oversized: bool,
}

impl PreparedQuery {
    /// Prepare a raw user query string.
    ///
    /// Whitespace-only queries produce `is_empty() == true`. Queries exceeding
    /// `MAX_QUERY_CHARS` are marked oversized and safely match nothing in O(1).
    pub fn new(raw: &str) -> Self {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Self {
                folded_full: String::new(),
                tokens: Vec::new(),
                oversized: false,
            };
        }
        if trimmed.chars().count() > MAX_QUERY_CHARS {
            return Self {
                folded_full: String::new(),
                tokens: Vec::new(),
                oversized: true,
            };
        }
        let folded_full = fold_str(trimmed);
        let tokens = folded_full
            .split_whitespace()
            .filter(|t| !t.is_empty())
            .map(|t| t.chars().collect::<Vec<char>>())
            .collect::<Vec<_>>();
        Self {
            folded_full,
            tokens,
            oversized: false,
        }
    }

    /// True when the query has no non-whitespace characters.
    pub fn is_empty(&self) -> bool {
        !self.oversized && self.tokens.is_empty()
    }

    /// True when the raw query exceeded `MAX_QUERY_CHARS`.
    pub fn is_oversized(&self) -> bool {
        self.oversized
    }

    /// The trimmed, case-folded query string.
    pub fn folded(&self) -> &str {
        &self.folded_full
    }

    /// Number of whitespace-separated query tokens.
    pub fn token_count(&self) -> usize {
        self.tokens.len()
    }
}

/// Score result for a single candidate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MatchScore {
    pub score: i32,
    pub exact: bool,
    pub prefix: bool,
}

/// Score `raw_candidate` against `query` using its pre-folded lowercase representation
/// `folded_candidate`.
///
/// `raw_candidate` is used only for camelCase boundary detection; passing the same slice
/// for both is valid when camelCase boundaries are not needed.
pub fn score_folded(
    query: &PreparedQuery,
    raw_candidate: &str,
    folded_candidate: &str,
) -> Option<MatchScore> {
    if query.oversized {
        return None;
    }
    if query.tokens.is_empty() {
        return Some(MatchScore {
            score: 0,
            exact: false,
            prefix: false,
        });
    }
    if folded_candidate.is_empty() {
        return None;
    }

    let exact = folded_candidate == query.folded_full;
    let prefix = !exact && folded_candidate.starts_with(query.folded_full.as_str());

    let cand_chars: Vec<char> = folded_candidate.chars().take(MAX_CANDIDATE_CHARS).collect();
    let raw_chars: Vec<char> = raw_candidate.chars().take(MAX_CANDIDATE_CHARS).collect();

    let mut total: i32 = 0;
    if exact {
        total += EXACT_BONUS;
    } else if prefix {
        total += PREFIX_BONUS;
    }

    for token in &query.tokens {
        let token_score = score_single_token(token, &raw_chars, &cand_chars)?;
        total = total.saturating_add(token_score);
    }

    // Prefer tighter / shorter candidates on otherwise equal matches.
    let extra = cand_chars.len().saturating_sub(query.folded_full.chars().count()) as i32;
    total = total.saturating_sub(extra.saturating_mul(UNMATCHED_LEN_PENALTY));

    Some(MatchScore {
        score: total,
        exact,
        prefix,
    })
}

/// Convenience wrapper that folds `candidate` on the fly.
pub fn score_text(query: &PreparedQuery, candidate: &str) -> Option<MatchScore> {
    if query.oversized {
        return None;
    }
    if query.tokens.is_empty() {
        return Some(MatchScore {
            score: 0,
            exact: false,
            prefix: false,
        });
    }
    let folded = fold_str(candidate);
    score_folded(query, candidate, &folded)
}

/// Rank a slice of text items against `raw_query`, returning original indices in
/// deterministic descending score order (ties broken by original index).
///
/// Empty queries return `0..count` in original order.
pub fn rank_texts<'a, F>(count: usize, raw_query: &str, text_at: F) -> Vec<usize>
where
    F: Fn(usize) -> &'a str,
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
        if let Some(m) = score_text(&query, text_at(idx)) {
            scored.push((m.score, idx));
        }
    }
    scored.sort_by_key(|&(score, idx)| (Reverse(score), idx));
    scored.into_iter().map(|(_, idx)| idx).collect()
}

fn score_single_token(token: &[char], raw: &[char], cand: &[char]) -> Option<i32> {
    let m = token.len();
    let n = cand.len();
    if m == 0 || m > n {
        return None;
    }

    // Fast subsequence existence check before computing optimal alignment.
    let mut ti = 0usize;
    for &c in cand {
        if c == token[ti] {
            ti += 1;
            if ti == m {
                break;
            }
        }
    }
    if ti < m {
        return None;
    }

    // Precompute boundary bonuses for each candidate position.
    let mut pos_bonus = vec![0i32; n];
    for i in 0..n {
        let prev = if i == 0 { None } else { raw.get(i - 1).copied().or_else(|| cand.get(i - 1).copied()) };
        let curr = raw.get(i).copied().unwrap_or(cand[i]);
        let mut bonus = BASE_CHAR_SCORE;
        if i == 0 {
            bonus += START_BONUS;
        } else if let Some(p) = prev {
            if is_path_separator(p) {
                bonus += PATH_BOUNDARY_BONUS;
            } else if is_word_boundary(Some(p), curr) {
                bonus += WORD_BOUNDARY_BONUS;
            } else if is_separator(p) {
                bonus += WORD_BOUNDARY_BONUS;
            }
        }
        pos_bonus[i] = bonus;
    }

    // Find best alignment using bounded dynamic programming (Smith-Waterman-style
    // subsequence alignment). Tracks best score ending at candidate position j for
    // token prefix 0..=i, along with consecutive streak length.
    const NEG_INF: i32 = i32::MIN / 4;
    let mut prev_dp = vec![NEG_INF; n];
    let mut prev_streak = vec![0i32; n];
    let mut curr_dp = vec![NEG_INF; n];
    let mut curr_streak = vec![0i32; n];

    // First token char.
    for j in 0..n {
        if cand[j] == token[0] {
            // Small penalty for starting deep into the string.
            prev_dp[j] = pos_bonus[j] - (j as i32).min(40);
            prev_streak[j] = 1;
        }
    }

    for &t_ch in &token[1..] {
        curr_dp.fill(NEG_INF);
        curr_streak.fill(0);

        // Best non-adjacent predecessor score adjusted for gap extension.
        let mut best_gap_score = NEG_INF;
        for j in 1..n {
            // Candidate j-1 could start a new gap for j+1..
            if prev_dp[j - 1] > NEG_INF {
                let start_gap = prev_dp[j - 1] - GAP_START_PENALTY;
                if start_gap > best_gap_score {
                    best_gap_score = start_gap;
                }
            }
            if cand[j] == t_ch {
                let mut best = NEG_INF;
                let mut best_s = 1;

                // Option 1: consecutive match from j - 1.
                if prev_dp[j - 1] > NEG_INF {
                    let next_streak = (prev_streak[j - 1] + 1).min(MAX_CONSECUTIVE_STREAK);
                    let consec = prev_dp[j - 1]
                        + pos_bonus[j]
                        + CONSECUTIVE_BONUS
                        + (next_streak - 1) * 16;
                    if consec > best {
                        best = consec;
                        best_s = next_streak;
                    }
                }

                // Option 2: gapped match from some k < j - 1.
                if best_gap_score > NEG_INF {
                    let gapped = best_gap_score + pos_bonus[j];
                    if gapped > best {
                        best = gapped;
                        best_s = 1;
                    }
                }

                curr_dp[j] = best;
                curr_streak[j] = best_s;
            }
            if best_gap_score > NEG_INF {
                best_gap_score -= GAP_EXTEND_PENALTY;
            }
        }

        std::mem::swap(&mut prev_dp, &mut curr_dp);
        std::mem::swap(&mut prev_streak, &mut curr_streak);
    }

    prev_dp.into_iter().filter(|&s| s > NEG_INF).max()
}
