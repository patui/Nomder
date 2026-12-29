#![forbid(unsafe_code)]

use std::sync::Arc;

use crate::search::{
    MAX_QUERY_CHARS,
    case_fold::fold_str,
    file_rank::{rank_titled_paths, score_file_path},
    fuzzysort::{PreparedQuery, rank_texts, score_text},
    packed_paths::{BuildBudget, PackedPathsBuilder, PathReject, normalize_confined_rel_path},
    path_index::{CancelToken, GitIgnoreRules, PathIndex, RootId},
};

#[test]
fn case_folding_handles_ascii_and_unicode_deterministically() {
    assert_eq!(fold_str("README.MD"), "readme.md");
    assert_eq!(fold_str("MixedCase_123/File-Name.md"), "mixedcase_123/file-name.md");
    // Unicode: accents, Greek, Cyrillic, German capital sharp S, Turkish dotted I, CJK.
    assert_eq!(fold_str("Café ÜBER"), "café über");
    assert_eq!(fold_str("ẞ"), "ß");
    assert_eq!(fold_str("İstanbul"), "i\u{307}stanbul");
    assert_eq!(fold_str("中文标题 Heading"), "中文标题 heading");
}

#[test]
fn fuzzy_ranking_prefers_exact_prefix_word_boundary_and_breaks_ties_deterministically() {
    let items = [
        "some/deep/a_l_p_h_a_sparse.md",
        "docs/alpha-guide.md",
        "alpha",
        "alpha_notes.md",
        "other/beta.md",
    ];
    let ranked = rank_texts(items.len(), "alpha", |i| items[i]);
    // Exact ("alpha") > prefix ("alpha_notes.md") > word-boundary ("docs/alpha-guide.md") > sparse.
    assert_eq!(ranked, vec![2, 3, 1, 0]);

    // Tie-breaking: identical scores preserve original index order deterministically.
    let tied = ["Target 007", "Target 017", "Target 027"];
    let ranked_tied = rank_texts(tied.len(), "target", |i| tied[i]);
    assert_eq!(ranked_tied, vec![0, 1, 2]);
}

#[test]
fn file_rank_rewards_filename_stem_and_shallower_depth() {
    let q = PreparedQuery::new("readme");
    let root_readme = score_file_path(&q, "README.md", 0).unwrap();
    let nested_readme = score_file_path(&q, "docs/sub/README.md", 0).unwrap();
    let dir_match_only = score_file_path(&q, "readme-archive/notes.md", 0).unwrap();
    assert!(root_readme > nested_readme, "{root_readme} vs {nested_readme}");
    assert!(nested_readme > dir_match_only, "{nested_readme} vs {dir_match_only}");

    let tabs = [
        ("Notes", "docs/notes.md"),
        ("README.md", "workspace/README.md"),
        ("Architecture", "docs/readme-notes/architecture.md"),
    ];
    let order = rank_titled_paths(tabs.len(), "readme", |i| tabs[i]);
    assert_eq!(order[0], 1);
    assert_eq!(order.len(), 2);
}

#[test]
fn empty_and_huge_queries_behave_safely() {
    let items = ["Alpha.md", "Beta.md", "Gamma.md"];
    assert_eq!(rank_texts(items.len(), "", |i| items[i]), vec![0, 1, 2]);
    assert_eq!(rank_texts(items.len(), "   \t  ", |i| items[i]), vec![0, 1, 2]);

    let huge = "a".repeat(MAX_QUERY_CHARS + 10_000);
    let pq = PreparedQuery::new(&huge);
    assert!(pq.is_oversized());
    assert!(score_text(&pq, "Alpha.md").is_none());
    assert!(rank_texts(items.len(), &huge, |i| items[i]).is_empty());

    // Multi-token Unicode query.
    let cjk = ["架构设计/索引方案.md", "日记/2026.md", "索引/快速跳转.md"];
    let matched = rank_texts(cjk.len(), "架构 索引", |i| cjk[i]);
    assert_eq!(matched, vec![0]);
}

#[test]
fn packed_paths_enforces_strict_confinement_and_budgets() {
    assert_eq!(normalize_confined_rel_path(""), Err(PathReject::Empty));
    assert_eq!(normalize_confined_rel_path("/etc/passwd"), Err(PathReject::Absolute));
    assert_eq!(normalize_confined_rel_path("\\\\server\\share\\a.md"), Err(PathReject::Absolute));
    assert_eq!(normalize_confined_rel_path("C:/Users/a.md"), Err(PathReject::Absolute));
    assert_eq!(normalize_confined_rel_path("../secret.md"), Err(PathReject::ParentTraversal));
    assert_eq!(normalize_confined_rel_path("docs/../../secret.md"), Err(PathReject::ParentTraversal));
    assert_eq!(normalize_confined_rel_path(".git/config"), Err(PathReject::ReservedGit));
    assert_eq!(normalize_confined_rel_path("sub/.GIT/HEAD"), Err(PathReject::ReservedGit));
    assert_eq!(normalize_confined_rel_path("docs/\0bad.md"), Err(PathReject::NulByte));
    assert_eq!(normalize_confined_rel_path("./docs\\\\sub/Guide.md").unwrap(), "docs/sub/Guide.md");

    // Entry cap enforcement.
    let mut b = PackedPathsBuilder::new(BuildBudget {
        max_entries: 2,
        max_bytes: 64 * 1024,
    });
    assert_eq!(b.push("b.md"), Ok(true));
    assert_eq!(b.push("a.md"), Ok(true));
    assert_eq!(b.push("c.md"), Ok(false));
    let packed = b.build();
    assert!(packed.is_truncated());
    assert_eq!(packed.len(), 2);
    assert_eq!(packed.get(0).unwrap().path, "a.md");
    assert_eq!(packed.get(1).unwrap().path, "b.md");
    assert!(packed.estimated_bytes() > 0);

    // Byte cap enforcement.
    let mut b2 = PackedPathsBuilder::new(BuildBudget {
        max_entries: 100,
        max_bytes: 64,
    });
    assert_eq!(b2.push("short.md"), Ok(true));
    assert_eq!(
        b2.push("this-is-a-much-longer-path-that-exceeds-the-byte-budget.md"),
        Ok(false)
    );
    let packed2 = b2.build();
    assert!(packed2.is_truncated());
    assert_eq!(packed2.len(), 1);
}

#[test]
fn multi_root_path_index_drops_weak_on_root_remove_and_supports_cancellation() {
    let mut index = PathIndex::new();

    let mut b1 = PackedPathsBuilder::new(BuildBudget::default());
    b1.push("docs/intro.md").unwrap();
    b1.push("README.md").unwrap();
    let gen1 = index.upsert_root(RootId(1), Arc::new(b1.build()));
    assert_eq!(gen1, 1);

    let mut b2 = PackedPathsBuilder::new(BuildBudget::default());
    b2.push("notes/plan.md").unwrap();
    b2.push("notes/readme-draft.md").unwrap();
    let gen2 = index.upsert_root(RootId(2), Arc::new(b2.build()));
    assert_eq!(gen2, 2);

    let weak1 = index.root_weak(RootId(1)).expect("root 1 weak");
    let weak2 = index.root_weak(RootId(2)).expect("root 2 weak");
    assert!(weak1.upgrade().is_some());
    assert!(weak2.upgrade().is_some());

    let stats = index.stats();
    assert_eq!(stats.roots, 2);
    assert_eq!(stats.entries, 4);
    assert!(stats.retained_bytes > 0);

    let cancel = CancelToken::new();
    let out = index.query("readme", 10, &cancel);
    assert!(!out.cancelled);
    assert_eq!(out.hits.len(), 2);
    assert_eq!(out.hits[0].root_id, RootId(1));
    assert_eq!(out.hits[0].rel_path, "README.md");

    // Pre-cancelled query aborts immediately without returning results.
    let cancelled = CancelToken::new();
    cancelled.cancel();
    let out_cancelled = index.query("readme", 10, &cancelled);
    assert!(out_cancelled.cancelled);
    assert!(out_cancelled.hits.is_empty());

    // Removing root 1 drops its Arc<PackedPaths> so Weak::upgrade() becomes None.
    assert!(index.remove_root(RootId(1)));
    assert!(weak1.upgrade().is_none(), "removed root PackedPaths must be freed");
    assert!(weak2.upgrade().is_some(), "remaining root must stay live");
    assert_eq!(index.stats().roots, 1);
    assert_eq!(index.stats().entries, 2);

    // Replacing root 2 drops the old generation's Arc<PackedPaths>.
    let mut b2_new = PackedPathsBuilder::new(BuildBudget::default());
    b2_new.push("notes/updated.md").unwrap();
    let gen3 = index.upsert_root(RootId(2), Arc::new(b2_new.build()));
    assert!(gen3 > gen2);
    assert!(weak2.upgrade().is_none(), "replaced root PackedPaths must be freed");
}

#[test]
fn gitignore_rules_respect_globs_negation_dirs_and_dot_git() {
    let mut rules = GitIgnoreRules::new();
    rules.push_gitignore(
        "",
        "# comment\n*.tmp\nbuild/\n!keep.tmp\n/root-only.md\ndocs/**/draft-*.md\n",
    );
    assert!(rules.is_ignored(".git/HEAD", false));
    assert!(rules.is_ignored("sub/.git/config", false));
    assert!(rules.is_ignored("foo.tmp", false));
    assert!(rules.is_ignored("sub/foo.tmp", false));
    assert!(!rules.is_ignored("keep.tmp", false));
    assert!(rules.is_ignored("build", true));
    assert!(!rules.is_ignored("build", false));
    assert!(rules.is_ignored("root-only.md", false));
    assert!(!rules.is_ignored("sub/root-only.md", false));
    assert!(rules.is_ignored("docs/a/b/draft-1.md", false));
    assert!(rules.is_ignored("docs/draft-0.md", false));
    assert!(!rules.is_ignored("docs/final.md", false));
}
