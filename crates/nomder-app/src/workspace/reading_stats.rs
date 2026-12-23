//! Status bar reading statistics, cached per document and content revision.
//!
//! Small resident documents are counted synchronously (microseconds to a few
//! milliseconds). Larger resident documents and read-only paged documents are
//! counted on the background disk-index lane from an immutable snapshot, and the
//! previous result stays visible until the new one arrives, so typing and tab
//! switches never block the UI thread on a full scan.

use super::State;
use nomder_core::disk_pages::Source;
use nomder_core::reading_stats::{Counter, ReadingStats};
use std::{
    collections::HashMap,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

/// Resident documents above this size are counted in the background.
const BACKGROUND_BYTES: usize = 256 * 1024;
/// Background recounts of an edited large document wait for this much idle time.
const EDIT_DEBOUNCE: Duration = Duration::from_millis(250);

#[derive(Clone, PartialEq, Eq)]
enum Key {
    /// Resident editor: model identity, content revision and byte length.
    Editor(u64, u64, usize),
    /// Read-only paged document: identity of its immutable disk snapshot.
    Disk(usize),
}

impl Key {
    fn is_disk(&self) -> bool {
        matches!(self, Key::Disk(_))
    }
}

enum JobSource {
    Text(String),
    Disk(Arc<Source>),
}

struct Pending {
    key: Key,
    rx: mpsc::Receiver<Option<ReadingStats>>,
}

struct Entry {
    /// Revision the cached result belongs to (may be older than the document).
    done_key: Option<Key>,
    stats: Option<ReadingStats>,
    label: Option<String>,
    pending: Option<Pending>,
    /// Large resident document changed; recount after the debounce window.
    deferred_since: Option<Instant>,
    failed: Option<Key>,
}

impl Default for Entry {
    fn default() -> Self {
        Self {
            done_key: None,
            stats: None,
            label: None,
            pending: None,
            deferred_since: None,
            failed: None,
        }
    }
}

#[derive(Default)]
pub(crate) struct Cache {
    entries: HashMap<u64, Entry>,
    #[cfg(test)]
    pub(crate) sync_counts: usize,
    #[cfg(test)]
    pub(crate) background_jobs: usize,
}

fn count_disk(source: &Source) -> Option<ReadingStats> {
    let mut scan = source.scan().ok()?;
    let mut counter = Counter::new();
    while let Some((_, text)) = scan.next_page().ok()? {
        counter.push_str(&text);
    }
    Some(counter.finish())
}

fn spawn(source: JobSource) -> Option<mpsc::Receiver<Option<ReadingStats>>> {
    let (send, rx) = mpsc::channel();
    super::large_jobs::enqueue_index(move || {
        let stats = match source {
            JobSource::Text(text) => Some(nomder_core::reading_stats::count(&text)),
            JobSource::Disk(source) => count_disk(&source),
        };
        let _ = send.send(stats);
    })
    .ok()?;
    Some(rx)
}

impl State {
    /// Status bar summary for the active document, or None when there is no
    /// active document, the document is empty, or a first background count is
    /// still running.
    pub(crate) fn reading_stats_label(&self) -> Option<String> {
        let d = self.active_doc()?;
        let mut cache = self.reading_stats.borrow_mut();
        cache.entries.retain(|id, _| self.docs.iter().any(|d| d.id == *id));
        let entry = cache.entries.entry(d.id).or_default();

        let (key, job_source) = if let Some(large) = &d.large {
            let source = Arc::clone(&large.source);
            (Key::Disk(Arc::as_ptr(&source) as usize), JobSource::Disk(source))
        } else {
            let editor = d.editor();
            let text = editor.text.as_str();
            let key = Key::Editor(editor.model_id(), editor.content_revision(), text.len());
            // The snapshot for a background count is taken below, only when needed.
            let _ = text;
            (key, JobSource::Text(String::new()))
        };

        if entry.done_key.as_ref() == Some(&key) {
            return entry.label.clone();
        }

        let resident_len = if d.large.is_none() { d.editor().text.len() } else { 0 };
        if d.large.is_none() && resident_len <= BACKGROUND_BYTES {
            #[cfg(test)]
            {
                cache.sync_counts += 1;
            }
            let stats = nomder_core::reading_stats::count(&d.editor().text);
            let entry = cache.entries.get_mut(&d.id).expect("entry inserted above");
            entry.done_key = Some(key);
            entry.label = stats.status_label();
            entry.stats = Some(stats);
            entry.deferred_since = None;
            return entry.label.clone();
        }

        // Background path.
        let now = Instant::now();
        let stale_result = entry.label.clone();
        if entry.pending.as_ref().is_some_and(|p| p.key == key) {
            return stale_result;
        }
        if entry.failed.as_ref() == Some(&key) {
            return stale_result;
        }
        // Edited large resident documents: keep showing the previous result and
        // recount once typing pauses. A first count or a disk snapshot starts at once.
        let debounce = !key.is_disk() && entry.done_key.is_some();
        if debounce {
            let since = *entry.deferred_since.get_or_insert(now);
            if now.duration_since(since) < EDIT_DEBOUNCE {
                return stale_result;
            }
        }
        if entry.pending.is_some() {
            // An older job is still running; its result will be dropped and the
            // current revision recounted on the next refresh.
            return stale_result;
        }
        let job_source = if d.large.is_none() {
            JobSource::Text(d.editor().text.clone())
        } else {
            job_source
        };
        if let Some(rx) = spawn(job_source) {
            #[cfg(test)]
            {
                cache.background_jobs += 1;
            }
            let entry = cache.entries.get_mut(&d.id).expect("entry inserted above");
            entry.pending = Some(Pending { key, rx });
            entry.deferred_since = None;
        }
        stale_result
    }

    /// Collect finished background counts. Returns true when the display changed.
    pub(crate) fn poll_reading_stats(&mut self, tx: &mut rune::Tx) -> bool {
        let active = self.active_id();
        let mut changed = false;
        let cache = self.reading_stats.get_mut();
        for (id, entry) in cache.entries.iter_mut() {
            if let Some(pending) = &entry.pending {
                match pending.rx.try_recv() {
                    Ok(result) => {
                        let key = pending.key.clone();
                        entry.pending = None;
                        match result {
                            Some(stats) => {
                                let label = stats.status_label();
                                if Some(*id) == active && label != entry.label {
                                    changed = true;
                                }
                                entry.label = label;
                                entry.stats = Some(stats);
                                entry.done_key = Some(key);
                            }
                            None => entry.failed = Some(key),
                        }
                        if Some(*id) == active {
                            changed = true;
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => {
                        tx.wake_after(Duration::from_millis(40));
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        entry.pending = None;
                    }
                }
            }
            if let Some(since) = entry.deferred_since {
                let elapsed = since.elapsed();
                if elapsed >= EDIT_DEBOUNCE {
                    changed = true;
                } else {
                    tx.wake_after(EDIT_DEBOUNCE - elapsed);
                }
            }
        }
        changed
    }

    #[cfg(test)]
    pub(crate) fn reading_stats_cached(&self) -> Option<ReadingStats> {
        let id = self.active_doc()?.id;
        self.reading_stats.borrow().entries.get(&id).and_then(|e| e.stats)
    }
}
