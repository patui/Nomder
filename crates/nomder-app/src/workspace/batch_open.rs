//! Bulk user-selected paths are checked but avoid loading their contents
//! synchronously. Ordinary Open keeps its existing immediate feedback.
use super::{Document, State};
use nomder_core::{files::markdown_path, session::EXPANDED_TAB_CAPACITY};
use std::{collections::HashMap, fs, path::PathBuf};

const LARGE_BATCH: usize = 96;

impl State {
    pub(super) fn should_stage_large_batch(&self, paths: &[PathBuf]) -> bool {
        paths.len() >= LARGE_BATCH && !self.has_unavailable_tabs()
    }

    pub(super) fn open_many_named(&mut self, paths: &[PathBuf]) {
        let mut known: HashMap<_, _> = self
            .docs
            .iter()
            .filter_map(|doc| doc.path.clone().map(|path| (path, doc.id)))
            .collect();
        let mut selected = None;
        let mut recent_changed = false;
        let mut rejected = 0;
        let mut last_error = None;
        self.status.clear();
        self.tab_drag.cancel();

        for requested in paths {
            let resolved: Result<PathBuf, String> = (|| {
                let path = fs::canonicalize(requested).map_err(|e| e.to_string())?;
                if !markdown_path(&path) {
                    return Err("Choose a Markdown or text file".into());
                }
                if !fs::metadata(&path).is_ok_and(|m| m.is_file()) {
                    return Err("Path is not a regular file".into());
                }
                Ok(path)
            })();
            let path = match resolved {
                Ok(path) => path,
                Err(e) => {
                    rejected += 1;
                    last_error = Some(format!("{}: {e}", requested.display()));
                    continue;
                }
            };
            let id = if let Some(id) = known.get(&path).copied() {
                id
            } else if self.docs.len() < EXPANDED_TAB_CAPACITY {
                let id = self.next_id;
                self.next_id += 1;
                self.docs.push(Document::dormant(id, path.clone()));
                known.insert(path.clone(), id);
                id
            } else {
                rejected += 1;
                last_error = Some(format!(
                    "Close tabs before opening more ({EXPANDED_TAB_CAPACITY} maximum in a batch)."
                ));
                continue;
            };
            selected = Some(id);
            recent_changed |= self.recent.remember(&path);
        }

        if let Some(id) = selected {
            self.select_existing(Some(id));
            self.hydrate_active();
            self.search_index = None;
        }
        if let Some(error) = last_error {
            if self.status.is_empty() {
                self.status = if rejected > 1 {
                    format!("{rejected} paths were skipped. Last error: {error}")
                } else {
                    error
                };
            }
        }
        if recent_changed {
            self.persist_recent();
        }
        self.sync_file_watch();
    }
}
