//! Manual remote image import. Only the window owning the original source can
//! publish files or consume the batch. Network workers never mutate a document.
use super::{
    ASSETS, MAX_BYTES, MAX_COLLISIONS, State, Tx, assets_dir, candidate, sanitize_stem, store_new,
};
use crate::app_log::{Level, Value, app_log};
use crate::remote_images::localize::{Batch, Target};
use crate::workspace::Mode;
use std::ops::Range;
use std::sync::mpsc::TryRecvError;
use std::time::Duration;

fn refuse(state: &mut State, code: &'static str, message: &str) {
    state.status = message.into();
    app_log!(Level::Info, "image_localize", "refused", "reason" => Value::Code(code));
}

fn target(state: &State) -> Option<Target> {
    let doc = state.active_doc()?;
    if !state.remote_images_enabled
        || !doc.editable()
        || doc.disk_changed
        || doc.live_guarded()
        || !state.live_image_command_context()
        || doc.editor().is_composing()
        || doc.editor().is_secure()
        || doc.editor().is_rich()
        || doc.editor().has_extra_carets()
    {
        return None;
    }
    Some(Target {
        selection: state.selection(),
        path: doc.path.clone()?,
        mode: doc.mode,
        model: doc.editor().model_id(),
        revision: doc.editor().content_revision(),
    })
}

impl State {
    pub(crate) fn localize_images(&mut self, tx: &mut Tx) {
        if self.remote_images.borrow().localizing.is_some() {
            return refuse(self, "busy", "Image localization is already running.");
        }
        if !self.remote_images_enabled {
            return refuse(self, "disabled", "Remote images are disabled.");
        }
        let Some(mut stamp) = target(self) else {
            return refuse(
                self,
                "unavailable",
                "Save the document and finish pending edits before localizing images.",
            );
        };
        // Match Replace: make the native source and its Undo history visible.
        if !matches!(stamp.mode, Mode::Editor | Mode::Split) {
            let preferred = if stamp.mode == Mode::Preview {
                Mode::Split
            } else {
                Mode::Editor
            };
            self.request_mode(preferred, tx);
            let Some(next) = target(self).filter(|t| matches!(t.mode, Mode::Editor | Mode::Split))
            else {
                return refuse(self, "mode", "Open in Source or Split to localize images.");
            };
            stamp = next;
        }
        let source = self.active_doc().unwrap().editor().text.clone();
        let revision = stamp.revision;
        if self
            .remote_images
            .borrow_mut()
            .start_localization(stamp, source)
            .is_err()
        {
            return refuse(self, "worker", "Could not start image localization.");
        }
        app_log!(Level::Info, "image_localize", "started", "revision" => Value::Count(revision));
        self.status = "Localizing images…".into();
        tx.wake_after(Duration::from_millis(100));
    }

    pub(crate) fn poll_localization(&mut self, tx: &mut Tx) -> bool {
        let (job, batch) = {
            let mut images = self.remote_images.borrow_mut();
            let Some(job) = &images.localizing else {
                return false;
            };
            if self.selection() != job.target.selection
                || self.active_doc().is_none_or(|doc| {
                    doc.mode != job.target.mode
                        || doc.editor().model_id() != job.target.model
                        || doc.editor().content_revision() != job.target.revision
                })
            {
                job.cancelled
                    .store(true, std::sync::atomic::Ordering::Release);
            }
            match job.result.try_recv() {
                Err(TryRecvError::Empty) => {
                    tx.wake_after(Duration::from_millis(100));
                    return false;
                }
                result => (images.localizing.take().unwrap(), result),
            }
        };
        if job.cancelled.load(std::sync::atomic::Ordering::Acquire) {
            refuse(self, "stale", "Document changed. No images were localized.");
            return true;
        }
        match batch {
            Ok(batch) => self.apply_localization(&job.target, batch, job.started, tx),
            Err(_) => refuse(self, "worker", "Image localization stopped. Try again."),
        }
        true
    }

    fn apply_localization(
        &mut self,
        stamp: &Target,
        batch: Batch,
        started: std::time::Instant,
        tx: &mut Tx,
    ) {
        if target(self).as_ref() != Some(stamp) {
            return refuse(self, "stale", "Document changed. No images were localized.");
        }
        let doc = self.active_doc().unwrap();
        let id = doc.id;
        let mut failed = batch.failed;
        let skipped = batch.skipped;
        let mut edits = Vec::new();
        if !batch.assets.is_empty() {
            if !nomder_core::files::read_disk(&stamp.path)
                .is_ok_and(|disk| disk.bom == doc.bom && disk.text == doc.saved)
            {
                return refuse(
                    self,
                    "disk_changed",
                    "File changed on disk. No images were localized.",
                );
            }
            let mut size = doc.editor().text.len() + usize::from(doc.bom) * 3;
            let Some(parent) = stamp.path.parent() else {
                return;
            };
            for asset in batch.assets {
                let stem = sanitize_stem(&asset.stem.replace(
                    |c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_',
                    "-",
                ));
                let ext = asset.extension;
                // Bound even the longest collision suffix before creating a file.
                let max_len =
                    ASSETS.len() + 1 + candidate(&stem, "00000000", ext, MAX_COLLISIONS - 1).len();
                let base = size - asset.spans.iter().map(Range::len).sum::<usize>();
                if base + max_len * asset.spans.len() > MAX_BYTES as usize {
                    failed += asset.spans.len();
                    continue;
                }
                let Ok(name) =
                    assets_dir(parent).and_then(|dir| store_new(&dir, &stem, ext, &asset.bytes))
                else {
                    failed += asset.spans.len();
                    continue;
                };
                let relative = format!("{ASSETS}/{name}");
                size = base + relative.len() * asset.spans.len();
                edits.extend(asset.spans.into_iter().map(|span| (span, relative.clone())));
            }
        }

        let count = edits.len();
        if count != 0 {
            edits.sort_unstable_by_key(|(span, _)| span.start);
            let editor = self.active_doc_mut().unwrap().editor_mut();
            let (next, anchor, focus) = rewrite(&editor.text, &edits, editor.anchor, editor.focus);
            editor.undo_group(|edit| {
                edit.replace_text_recorded(next);
                edit.set_selection(anchor, focus);
            });
            if editor.content_revision() == stamp.revision {
                return refuse(
                    self,
                    "not_applied",
                    "The editor did not apply the local image links.",
                );
            }
            self.search_index = None;
            self.note_source_change(id, tx);
        }
        self.status = format!("Images: {count} localized, {skipped} skipped, {failed} failed.");
        app_log!(Level::Info, "image_localize", "finished",
            "localized" => Value::Count(count as u64), "skipped" => Value::Count(skipped as u64),
            "failed" => Value::Count(failed as u64), "elapsed_ms" => Value::Count(started.elapsed().as_millis() as u64));
    }
}

// One forward pass over disjoint destinations. Preserve a reversed selection
// and place an endpoint inside a replaced URL at the end of its new path.
fn rewrite(
    source: &str,
    edits: &[(Range<usize>, String)],
    anchor: usize,
    focus: usize,
) -> (String, usize, usize) {
    let mut out = String::with_capacity(source.len());
    let mut last = 0;
    let mut caret = [anchor, focus];
    for (span, path) in edits {
        out.push_str(&source[last..span.start]);
        out.push_str(path);
        for (offset, original) in caret.iter_mut().zip([anchor, focus]) {
            if original > span.start {
                *offset = out.len() + original.saturating_sub(span.end);
            }
        }
        last = span.end;
    }
    out.push_str(&source[last..]);
    (out, caret[0], caret[1])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu_tests::{Fixture, runtime, settle};
    use crate::remote_images::localize::Asset;
    use std::{fs, time::Instant};

    fn fixture() -> Batch {
        Batch {
            assets: vec![Asset {
                stem: "image".into(),
                bytes: include_bytes!("../../../../../assets/nomder.png")
                    .as_slice()
                    .into(),
                extension: "png",
                spans: vec![4..25],
            }],
            ..Batch::default()
        }
    }

    #[test]
    fn localize_remaps_reversed_selection_without_touching_neighbors() {
        let raw = "甲ABC 123456尾";
        let (out, anchor, focus) = rewrite(raw, &[(3..6, "x".into()), (7..13, "yy".into())], 13, 4);
        assert_eq!((out.as_str(), anchor, focus), ("甲x yy尾", 7, 4));
    }

    #[test]
    fn localize_discards_late_receipts_before_writing_any_assets() {
        let temp = Fixture::new();
        let raw = "![](https://img.example/a)";
        let a = temp.file("one.md", raw);
        let b = temp.file("two.md", raw);
        let mut rt = runtime(&[b, a.clone()]);
        rt.click("mode-editor");
        settle(&mut rt);
        let old = target(&rt.state).unwrap();
        rt.update(|s, tx| {
            assert!(s.activate_tab(1));
            assert!(s.activate_tab(2));
            s.apply_localization(&old, fixture(), Instant::now(), tx);
        });
        assert!(rt.state.status.contains("Document changed"));
        let old = target(&rt.state).unwrap();
        rt.update(|s, tx| {
            s.active_doc_mut().unwrap().editor_mut().insert("x");
            s.apply_localization(&old, fixture(), Instant::now(), tx);
        });
        assert!(rt.state.status.contains("Document changed"));
        let current = target(&rt.state).unwrap();
        fs::write(&a, "External").unwrap();
        rt.update(|s, tx| s.apply_localization(&current, fixture(), Instant::now(), tx));
        assert!(rt.state.status.contains("on disk"));
        assert!(!temp.0.join("assets").exists());
        assert_eq!(fs::read_to_string(&a).unwrap(), "External");
    }

    #[test]
    fn localize_storage_failure_keeps_document_and_existing_file() {
        let temp = Fixture::new();
        let raw = "![](https://img.example/a)";
        let doc = temp.file("one.md", raw);
        let existing = temp.file("assets", "keep");
        let mut rt = runtime(&[doc]);
        rt.click("mode-editor");
        settle(&mut rt);
        let current = target(&rt.state).unwrap();
        rt.update(|s, tx| s.apply_localization(&current, fixture(), Instant::now(), tx));
        assert_eq!(rt.state.active_doc().unwrap().editor().text, raw);
        assert_eq!(fs::read_to_string(existing).unwrap(), "keep");
        assert_eq!(rt.state.status, "Images: 0 localized, 0 skipped, 1 failed.");
    }
}
