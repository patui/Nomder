//! Revision-bound background rendered-text Find. The renderer never owns this
//! worker's results; only the exact active request may consume a landing.
use super::{Hits, whole_word_hit};
use nomder_core::find_options::FindOptions;
use rune::{Latest, Waker};
use rune_kit::markdown::{Case, Dialect, Rendered, StreamSourceKey};
use std::{sync::{Arc, atomic::{AtomicU64, Ordering}}, time::{Duration, Instant}};

// Keep typing responsive while allowing the final exact match to land sooner
// on warm indexes. Cached AST extraction runs only in bounded native polls.
const SMALL_MATCH_DEBOUNCE: Duration = Duration::from_millis(75);
const LARGE_MATCH_DEBOUNCE: Duration = Duration::from_millis(100);
const ACTIVE_SLICE: Duration = Duration::from_millis(4);
const IDLE_SLICE: Duration = Duration::from_millis(8);
const INPUT_IDLE: Duration = Duration::from_millis(80);

fn match_debounce(source_bytes: usize) -> Duration {
    if source_bytes < 1024 * 1024 { SMALL_MATCH_DEBOUNCE } else { LARGE_MATCH_DEBOUNCE }
}

fn slice_budget(query_empty: bool, since_input: Duration) -> Duration {
    if query_empty || since_input >= INPUT_IDLE { IDLE_SLICE } else { ACTIVE_SLICE }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DocumentKey {
    pub doc: u64,
    pub identity: u64,
    pub preview_revision: u64,
    pub content_revision: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct QueryKey {
    pub document: DocumentKey,
    pub query: String,
    pub options: FindOptions,
}

struct Projection {
    key: DocumentKey,
    source: Arc<str>,
    rest: usize,
    rendered: Rendered,
}

impl Projection {
    fn build(key: DocumentKey, source: Arc<str>, dialect: Dialect) -> Self {
        let fm = nomder_core::frontmatter::split(&source);
        let rest = fm.rest_offset;
        let rendered = Rendered::new_with(fm.body, dialect);
        Self { key, source, rest, rendered }
    }

    fn find(&self, query: &QueryKey) -> Hits {
        debug_assert_eq!(self.key, query.document);
        let case = if query.options.match_case { Case::Sensitive } else { Case::Insensitive };
        let mut hits = self.rendered.find(&self.source[self.rest..], &query.query, case);
        if self.rest != 0 {
            for fragments in &mut hits {
                for range in fragments {
                    range.start += self.rest;
                    range.end += self.rest;
                }
            }
        }
        if query.options.whole_word {
            hits.retain(|ranges| whole_word_hit(&self.source, ranges, &query.query));
        }
        hits
    }
}

/// Incremental copy of the already-presented exact Rune parse. Only the
/// owned projection survives each bounded UI slice; no Rc AST is retained.
struct CachedBuild {
    key: DocumentKey,
    source: Arc<str>,
    rest: usize,
    stream: StreamSourceKey,
    dialect: Dialect,
    rendered: Rendered,
    block: usize,
    source_index: usize,
    started: Instant,
    cpu_us: u64,
    misses: u8,
}

struct Answer {
    epoch: u64,
    key: QueryKey,
    hits: Hits,
    scan_us: u64,
}

/// One index request and one match request, each with Rune's bounded latest-job
/// scheduling. A new query supersedes the previous match, not the projection.
/// An already-running computation may finish; its answer is not authoritative.
pub(super) struct Worker {
    indexer: Latest<(Arc<Projection>, u64)>,
    matcher: Latest<Answer>,
    desired: Option<QueryKey>,
    epoch: u64,
    projection: Option<Arc<Projection>>,
    cached_build: Option<CachedBuild>,
    matching: Option<u64>,
    started: Option<Instant>,
    scans_started: Arc<AtomicU64>,
    indexes_started: Arc<AtomicU64>,
}

impl Default for Worker {
    fn default() -> Self {
        Self {
            indexer: Latest::default().debounce(Duration::from_millis(35)),
            matcher: Latest::default(),
            desired: None,
            epoch: 0,
            projection: None,
            cached_build: None,
            matching: None,
            started: None,
            scans_started: Arc::default(),
            indexes_started: Arc::default(),
        }
    }
}

impl Worker {
    pub(super) fn set_waker(&self, wake: Waker) {
        self.indexer.set_waker(wake.clone());
        self.matcher.set_waker(wake);
    }

    /// Returns true when the desired query changed. Snapshot copies occur only
    /// for a new document revision; no snapshot copy on every keystroke.
    #[cfg(test)]
    pub(super) fn request(&mut self, key: QueryKey, source: &str, dialect: Dialect) -> bool {
        self.request_cached(key, source, dialect, None)
    }

    pub(super) fn request_cached(&mut self, key: QueryKey, source: &str, dialect: Dialect, stream: Option<StreamSourceKey>) -> bool {
        if self.desired.as_ref() == Some(&key) { return false; }
        let same_document = self.desired.as_ref().is_some_and(|old| old.document == key.document);
        if let Some(old) = self.desired.as_ref() { log(old, self.epoch, "superseded", &[]); }
        self.matcher.cancel();
        self.matching = None;
        self.epoch = self.epoch.wrapping_add(1);
        self.started = Some(Instant::now());
        let rebuild = !same_document || (self.projection.is_none() && self.cached_build.is_none() && !self.indexer.is_busy());
        if rebuild {
            self.indexer.cancel();
            self.retire_projection();
            self.retire_cached();
            let snapshot = Arc::<str>::from(source);
            if let Some(stream) = stream {
                let rest = nomder_core::frontmatter::split(&snapshot).rest_offset;
                self.cached_build = Some(CachedBuild {
                    key: key.document, source: snapshot, rest, stream, dialect,
                    rendered: Rendered::default(), block: 0, source_index: 0,
                    started: Instant::now(), cpu_us: 0, misses: 0,
                });
            } else {
                self.start_owned_index(key.document, snapshot, dialect);
            }
        }
        log(&key, self.epoch, "requested", &[
            ("source_bytes", crate::app_log::Value::Count(source.len() as u64)),
            ("reuses_projection", crate::app_log::Value::Flag(!rebuild)),
        ]);
        self.desired = Some(key);
        self.start_matching();
        true
    }

    fn start_owned_index(&self, key: DocumentKey, source: Arc<str>, dialect: Dialect) {
        let started = Arc::clone(&self.indexes_started);
        self.indexer.request((key, source), move |(key, source)| {
            started.fetch_add(1, Ordering::Relaxed);
            let t = Instant::now();
            // Missing exact cached parse or a pathological monolithic block:
            // never parse on the UI thread. Don't retain parser TLS on the pool.
            let p = std::thread::scope(|scope| scope.spawn(move ||
                Arc::new(Projection::build(key, source, dialect))).join())
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
            (p, micros(t.elapsed()))
        });
    }

    fn retire_cached(&mut self) {
        if let Some(retired) = self.cached_build.take() {
            crate::workspace::large_jobs::enqueue_dispose(move || drop(retired));
        }
    }

    /// Called on successive native polls; strict per-slice budget and no parsing.
    /// Retry a missing cache briefly to let the first Preview/Split frame present.
    fn advance_cached(&mut self) {
        let budget = slice_budget(
            self.desired.as_ref().is_none_or(|k| k.query.is_empty()),
            self.started.map_or(Duration::ZERO, |t| t.elapsed()),
        );
        let Some(b) = self.cached_build.as_mut() else { return };
        let now = Instant::now();
        let done = b.rendered.append_cached_preview_chunk(&b.source[b.rest..], b.stream, b.dialect,
            &mut b.block, &mut b.source_index, budget);
        b.cpu_us = b.cpu_us.saturating_add(micros(now.elapsed()));
        match done {
            Some(true) => {
                let b = self.cached_build.take().unwrap();
                self.indexes_started.fetch_add(1, Ordering::Relaxed);
                if let Some(key) = self.desired.as_ref().filter(|k| k.document == b.key) {
                    log(key, self.epoch, "indexed_cached", &[
                        ("build_us", crate::app_log::Value::Count(micros(b.started.elapsed()))),
                        ("slice_cpu_us", crate::app_log::Value::Count(b.cpu_us)),
                        ("blocks", crate::app_log::Value::Count(b.block as u64)),
                        ("index_heap_bytes", crate::app_log::Value::Count(b.rendered.heap_bytes() as u64)),
                    ]);
                    self.projection = Some(Arc::new(Projection { key: b.key, source: b.source, rest: b.rest, rendered: b.rendered }));
                }
            }
            Some(false) => { b.misses = 0; }
            None if b.block == 0 && b.misses < 2 => { b.misses += 1; }
            None => {
                let b = self.cached_build.take().unwrap();
                if let Some(key) = self.desired.as_ref() { log(key, self.epoch, "index_fallback", &[]); }
                self.start_owned_index(b.key, Arc::clone(&b.source), b.dialect);
                crate::workspace::large_jobs::enqueue_dispose(move || drop(b));
            }
        }
    }

    pub(super) fn poll_delay(&self) -> Option<Duration> {
        if self.cached_build.is_some() { return Some(Duration::from_millis(1)); }
        if let Some(index) = self.projection.as_ref()
            && self.desired.as_ref().is_some_and(|k| !k.query.is_empty())
            && self.matching != Some(self.epoch) {
            let debounce = match_debounce(index.source.len());
            return Some(self.started.map_or(Duration::ZERO, |t| debounce.saturating_sub(t.elapsed())).max(Duration::from_millis(1)));
        }
        None
    }

    pub(super) fn needs_poll(&self) -> bool { self.poll_delay().is_some() }

    fn retire_projection(&mut self) {
        if let Some(retired) = self.projection.take() {
            crate::workspace::large_jobs::enqueue_dispose(move || drop(retired));
        }
    }

    fn start_matching(&mut self) {
        let Some(key) = self.desired.as_ref().filter(|key| !key.query.is_empty()) else { return };
        let Some(index) = self.projection.as_ref().filter(|p| p.key == key.document) else { return };
        if self.matching == Some(self.epoch) { return; }
        // Debounce from the last INPUT, not from the time indexing finished.
        if self.started.is_some_and(|t| t.elapsed() < match_debounce(index.source.len())) { return; }
        let input = (self.epoch, key.clone(), Arc::clone(index));
        let scans = Arc::clone(&self.scans_started);
        self.matcher.request(input, move |(epoch, key, index)| {
            scans.fetch_add(1, Ordering::Relaxed);
            let t = Instant::now();
            let hits = index.find(&key);
            Answer { epoch, key, hits, scan_us: micros(t.elapsed()) }
        });
        self.matching = Some(self.epoch);
    }

    /// Polling also warms the index for an empty Find field.
    pub(super) fn poll(&mut self) -> Landing {
        self.advance_cached();
        if let Some((index, build_us)) = self.indexer.take() {
            if let Some(key) = self.desired.as_ref().filter(|key| key.document == index.key) {
                log(key, self.epoch, "indexed", &[("build_us", crate::app_log::Value::Count(build_us)),
                    ("index_heap_bytes", crate::app_log::Value::Count(index.rendered.heap_bytes() as u64))]);
                self.projection = Some(index);
                self.start_matching();
            }
        }
        self.start_matching();
        if let Some(answer) = self.matcher.take() {
            // Latest rejects superseded requests itself. Check the full semantic key
            // and our generation too, so the UI boundary cannot publish stale hits.
            if self.epoch == answer.epoch && self.desired.as_ref() == Some(&answer.key) {
                log(&answer.key, self.epoch, "landed", &[
                    ("matches", crate::app_log::Value::Count(answer.hits.len() as u64)),
                    ("scans_started", crate::app_log::Value::Count(self.scans_started.load(Ordering::Relaxed))),
                    ("indexes_started", crate::app_log::Value::Count(self.indexes_started.load(Ordering::Relaxed))),
                    ("scan_us", crate::app_log::Value::Count(answer.scan_us)),
                    ("elapsed_us", crate::app_log::Value::Count(self.started.map_or(0, |t| micros(t.elapsed())))),
                ]);
                return Landing::Ready(answer.hits);
            }
            log(&answer.key, answer.epoch, "stale", &[]);
        }
        if let Some(key) = self.desired.as_ref().filter(|key| !key.query.is_empty())
            && !self.needs_poll() && !self.indexer.is_busy() && !self.matcher.is_busy()
        {
            // A failed worker can settle without waking. The app's ordinary poll
            // catches it; never publish an invented zero count or sync fallback.
            log(key, self.epoch, "failed", &[]);
            return Landing::Failed;
        }
        Landing::Pending
    }

    pub(super) fn clear(&mut self) {
        if let Some(key) = self.desired.as_ref() { log(key, self.epoch, "cleared", &[]); }
        self.indexer.cancel();
        self.matcher.cancel();
        self.desired = None;
        self.epoch = self.epoch.wrapping_add(1);
        self.retire_projection();
        self.retire_cached();
        self.matching = None;
        self.started = None;
    }
}

pub(super) enum Landing {
    Pending,
    Ready(Hits),
    Failed,
}

fn micros(d: Duration) -> u64 { d.as_micros().min(u64::MAX as u128) as u64 }

fn log(key: &QueryKey, epoch: u64, event: &'static str, extra: &[(&'static str, crate::app_log::Value)]) {
    use crate::app_log::{Level, Value};
    let mut fields = vec![
        ("phase", Value::Code(event)),
        ("doc", Value::Count(key.document.doc)),
        ("revision", Value::Count(key.document.preview_revision)),
        ("content_revision", Value::Count(key.document.content_revision)),
        ("epoch", Value::Count(epoch)),
        ("query_len", Value::Count(key.query.chars().count() as u64)),
        ("match_case", Value::Flag(key.options.match_case)),
        ("whole_word", Value::Flag(key.options.whole_word)),
    ];
    fields.extend_from_slice(extra);
    crate::op_log::operation(Level::Info, "async_find", &fields);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(query: &str, options: FindOptions) -> QueryKey {
        QueryKey {
            document: DocumentKey { doc: 1, identity: 2, preview_revision: 3, content_revision: 4 },
            query: query.into(),
            options,
        }
    }

    #[test]
    fn poll_budget_distinguishes_typing_from_idle_and_debounce_is_size_bounded() {
        assert_eq!(slice_budget(false, Duration::ZERO), ACTIVE_SLICE);
        assert_eq!(slice_budget(false, INPUT_IDLE - Duration::from_millis(1)), ACTIVE_SLICE);
        assert_eq!(slice_budget(false, INPUT_IDLE), IDLE_SLICE);
        assert_eq!(slice_budget(true, Duration::ZERO), IDLE_SLICE);
        assert_eq!(match_debounce(1024 * 1024 - 1), SMALL_MATCH_DEBOUNCE);
        assert_eq!(match_debounce(1024 * 1024), LARGE_MATCH_DEBOUNCE);
    }

    #[test]
    fn cached_projection_chunks_keep_exact_source_mapping_and_reject_stale_revision() {
        use rune_kit::{Markdown, markdown::MarkdownStyle};
        let source = "# 中文 Hello\r\n\r\n> quote **bar**\r\n\r\n- list bar\r\n\r\n```text\r\nbar\r\n```\r\n\r\n| A | B |\r\n| --- | --- |\r\n| café | `bar` |\r\n\r\n[link](https://invalid.test/secret)\r\n";
        let dialect = crate::ui::preview::dialect();
        let stream = StreamSourceKey::new(12345, 9, source.len());
        let _preview = Markdown::borrowed().stream_key(stream).dialect(dialect).windowed(true)
            .render_str_with_table_width(&MarkdownStyle::neutral(false), source, Some(600.));
        let mut projection = Rendered::default();
        let (mut b, mut c) = (0, 0);
        let mut slices = 0;
        loop {
            slices += 1;
            let done = projection.append_cached_preview_chunk(source, stream, dialect, &mut b, &mut c, Duration::ZERO)
                .expect("exact previously presented cache");
            if done { break; }
            assert!(slices < 100);
        }
        assert!(slices > 1);
        for query in ["bar", "中文", "quote bar", "café", "link", "secret", "Hello"] {
            for case in [Case::Insensitive, Case::Sensitive] {
                assert_eq!(projection.find(source, query, case),
                    Markdown::find_with_preview_key_and_dialect(source, query, case, stream, dialect));
            }
        }
        let mut stale = Rendered::default();
        assert!(stale.append_cached_preview_chunk(source, StreamSourceKey::new(12345, 10, source.len()), dialect,
            &mut 0, &mut 0, Duration::ZERO).is_none());
    }

    #[test]
    fn pooled_projection_preserves_text_order_maps_and_many_matches_across_arenas() {
        let text = "alpha **βeta** and &amp; [link](https://invalid.test)\n\n";
        let source = text.repeat(12000);
        let dialect = crate::ui::preview::dialect();
        let projection = Rendered::new_with(&source, dialect);
        assert_eq!(projection.texts().count(), 12000);
        assert!(projection.texts().all(|text| text == "alpha βeta and & link"));
        for index in [0, 17, 4095, 8193, 11999] {
            let start = index * text.len();
            assert_eq!(projection.source_ranges(&source, index, 6..11), vec![start+8..start+13]);
        }
        for query in ["alpha", "βeta", "&", "link", "alpha βeta", "secret"] {
            for case in [Case::Sensitive, Case::Insensitive] {
                assert_eq!(projection.find(&source, query, case),
                    rune_kit::markdown::find_with(&source, query, case, dialect));
            }
        }
        assert_eq!(projection.find(&source, "alpha", Case::Sensitive).len(), 12000);
        assert!(projection.heap_bytes() < source.len() * 8, "unexpected arena amplification");
    }

    #[test]
    fn unicode_negative_probe_preserves_exact_boundary_and_case_semantics() {
        // The optimized owned search must agree with the independent stock
        // Unicode mapping path even when a folded substring is not a valid
        // original character boundary (İ), or has a different UTF-8 length (K).
        let paragraph = "İstanbul **Σίσυφος** Kelvin 中文 ẞß Café finalς &amp; [link](https://invalid.test)\n\n";
        let source = paragraph.repeat(300);
        let dialect = crate::ui::preview::dialect();
        let projection = Rendered::new_with(&source, dialect);
        for query in ["notfound", "中文", "istanbul", "i\u{307}stanbul", "kelvin", "Σίσυφος",
                      "finalσ", "café", "ẞß", "link", "invalid", "İsta", "amp;"] {
            for case in [Case::Insensitive, Case::Sensitive] {
                assert_eq!(projection.find(&source, query, case),
                    rune_kit::markdown::find_with(&source, query, case, dialect),
                    "query {query:?}, case {case:?}");
            }
        }
    }

    #[test]
    fn compact_linear_runs_keep_every_utf8_substring_mapping() {
        let source = r#"plain 中文 **bold** café &amp; \* [link](https://invalid.test) `a|b` İ Σς

| Header | Text |
| --- | --- |
| **甲乙** &amp; | a\|b |
"#;
        let dialect = crate::ui::preview::dialect();
        let projection = Rendered::new_with(source, dialect);
        for text in projection.texts() {
            let offsets: Vec<_> = text.char_indices().map(|(i, _)| i).chain([text.len()]).collect();
            for (i, &start) in offsets.iter().enumerate() {
                for &end in &offsets[i+1..] {
                    let q = &text[start..end];
                    for case in [Case::Sensitive, Case::Insensitive] {
                        assert_eq!(projection.find(source, q, case),
                            rune_kit::markdown::find_with(source, q, case, dialect), "substring parity: {q:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn projection_matches_verified_find_semantics() {
        let source = "---\ntitle: secret\n---\n# 中文 Hello\r\n\r\nfoo **bar** café İ Σς\r\n\r\n| A | B |\r\n| --- | --- |\r\n| foo | `bar` |\r\n\r\n[link](https://invalid.test/secret)\n";
        let dialect = Dialect::new().html_as_text(true).autolink_code(true);
        let p = Projection::build(key("", FindOptions::default()).document, Arc::from(source), dialect);
        for query in ["中文", "hello", "foo bar", "bar", "café", "İ", "σ", "link", "secret", ""] {
            for match_case in [false, true] {
                for whole_word in [false, true] {
                    let k = key(query, FindOptions { match_case, whole_word });
                    let fm = nomder_core::frontmatter::split(source);
                    let case = if match_case { Case::Sensitive } else { Case::Insensitive };
                    let mut expected = rune_kit::markdown::find_with(fm.body, query, case, dialect);
                    for ranges in &mut expected {
                        for r in ranges {
                            r.start += fm.rest_offset;
                            r.end += fm.rest_offset;
                        }
                    }
                    if whole_word {
                        expected.retain(|ranges| whole_word_hit(source, ranges, query));
                    }
                    assert_eq!(p.find(&k), expected, "{query:?}, {match_case}, {whole_word}");
                }
            }
        }
    }

    fn wait_ready(worker: &mut Worker) -> Hits {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match worker.poll() {
                Landing::Ready(hits) => return hits,
                Landing::Failed => panic!("worker failed"),
                Landing::Pending => {},
            }
            assert!(Instant::now() < deadline, "Find worker deadline");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn rapid_query_and_switch_coalesce_and_land_only_current_source() {
        let source = "A foo bar 中文. bar.

".repeat(1000);
        let second = "Final unique bar.
";
        let dialect = Dialect::new().html_as_text(true).autolink_code(true);
        let mut worker = Worker::default();
        for q in ["f", "fo", "foo", "foo ", "foo b", "bar"] {
            worker.request(key(q, FindOptions::default()), &source, dialect);
        }
        let found = wait_ready(&mut worker);
        assert_eq!(found.len(), 2000);
        assert_eq!(worker.indexes_started.load(Ordering::Relaxed), 1);
        assert_eq!(worker.scans_started.load(Ordering::Relaxed), 1);
        worker.request(key("foo", FindOptions::default()), &source, dialect);
        let mut next = key("bar", FindOptions::default());
        next.document.doc = 999;
        worker.request(next, second, dialect);
        assert_eq!(wait_ready(&mut worker), vec![vec![13..16]]);
        assert_eq!(worker.indexes_started.load(Ordering::Relaxed), 2);
        worker.request(key("中文", FindOptions::default()), &source, dialect);
        worker.clear();
        assert!(matches!(worker.poll(), Landing::Pending));
    }

    #[test]
    fn query_identity_includes_source_and_options() {
        let original = key("foo", FindOptions::default());
        let mut changed = original.clone();
        changed.document.content_revision += 1;
        assert_ne!(original, changed);
        changed = original.clone();
        changed.document.preview_revision += 1;
        assert_ne!(original, changed);
        changed = original.clone();
        changed.document.identity += 1;
        assert_ne!(original, changed);
        changed = original.clone();
        changed.options.whole_word = true;
        assert_ne!(original, changed);
    }
}
