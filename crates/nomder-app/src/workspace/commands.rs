use super::{Close, Document, Mode, State};
use nomder_core::files::{canonical_destination, save_disk};
use rune::{FileDialogOptions, Tx};
use std::path::PathBuf;

const READ_ONLY: &str =
    "This large file is open read-only. Editing and saving are limited to 16 MiB.";

impl State {
    pub(crate) fn go_to_page(&mut self, requested: Option<usize>, tx: &mut Tx) {
        let Some(d) = self.active_doc_mut() else {
            return;
        };
        let Some(r) = &mut d.large else { return };
        let Some(page) = requested.or_else(|| r.jump.text.trim().parse().ok()) else {
            self.status = "Type a page number and press Enter.".into();
            return;
        };
        if !(1..=r.pages.len()).contains(&page) {
            self.status = format!("Choose a page between 1 and {}.", r.pages.len());
            return;
        }
        if let Err(error) = d.load_reader_page(page - 1) {
            self.status = error;
            return;
        }
        d.reading_position.session = None;
        let id = d.id;
        self.status.clear();
        self.search_index = None;
        tx.scroll_to_instant(format!("scroll-{id}"), 0., 0.);
    }

    pub(crate) fn show_recent(&mut self, tx: &mut Tx) {
        self.menu = false;
        self.tab_context = None;
        self.recent_menu = true;
        if !self.recent.paths().is_empty() {
            tx.focus("recent-item-0", true);
        }
    }

    pub(crate) fn persist_recent(&mut self) {
        if let Err(err) = self.recent.save() {
            if self.status.is_empty() {
                self.status = format!("Recent files could not be saved: {err}");
            }
        }
    }

    pub(crate) fn open_recent(&mut self, path: PathBuf, tx: &mut Tx) {
        self.recent_menu = false;
        if let Some(i) = self
            .docs
            .iter()
            .position(|d| d.path.as_deref() == Some(&path))
        {
            self.active = i;
            self.search_index = None;
            self.status.clear();
            if self.recent.remember(&path) {
                self.persist_recent();
            }
            tx.scroll_into_view(format!("tab-{}", self.docs[i].id));
        } else if path.try_exists().is_ok_and(|exists| !exists) {
            self.recent.remove(&path);
            self.status = format!("File no longer exists: {}", path.display());
            self.persist_recent();
        } else {
            self.open(&[path]);
            self.reveal_active_tab(tx);
        }
    }

    pub(crate) fn clear_recent(&mut self) {
        self.recent_menu = false;
        self.recent.clear();
        self.status.clear();
        self.persist_recent();
    }

    pub(crate) fn defer_exit_if_dirty(&mut self) -> bool {
        self.persist_session();
        self.menu = false;
        self.recent_menu = false;
        self.tab_context = None;
        if self.autosave && self.flush_autosave() {
            return false;
        }
        if self.docs.iter().any(Document::dirty) {
            self.pending_close = Some(Close::Window);
            true
        } else {
            false
        }
    }

    /// App-owned Exit and titlebar Close both make the same decision immediately. Do
    /// not round-trip through host quit consent for an action we already handle here.
    pub(crate) fn request_exit(&mut self, tx: &mut Tx) {
        if !self.defer_exit_if_dirty() {
            tx.quit();
        }
    }

    pub(crate) fn save_at(&mut self, i: usize, path: PathBuf) -> Result<(), String> {
        if self.docs[i].large.is_some() {
            return Err(READ_ONLY.into());
        }
        let path = canonical_destination(&path)?;
        if self
            .docs
            .iter()
            .enumerate()
            .any(|(j, d)| j != i && d.path.as_ref() == Some(&path))
        {
            return Err("That file is already open in another tab".into());
        }
        let d = &mut self.docs[i];
        let same_file = d.path.as_ref() == Some(&path);
        let baseline = same_file.then_some((d.saved.as_str(), d.bom));
        let (modified, len) = save_disk(&path, &d.edit.text, d.bom, baseline)?;
        d.saved.clone_from(&d.edit.text);
        d.modified = modified;
        d.len = len;
        d.path = Some(path.clone());
        d.recovered_title = None;
        d.untitled = None;
        d.autosave_due = None;
        d.autosave_note = None;
        d.disk_changed = false;
        self.remove_draft_at(i);
        self.image_handles.borrow_mut().clear();
        if !same_file {
            self.sync_file_watch();
        }
        if !same_file && self.recent.remember(&path) {
            // Do not turn a successful document save into a failed save when
            // the local history directory is unwritable.
            if let Err(err) = self.recent.save() {
                eprintln!("nomder: could not store recent files: {err}");
            }
        }
        Ok(())
    }

    pub(crate) fn export_pdf(&mut self, tx: &mut Tx) {
        self.start_pdf(tx, false);
    }

    pub(crate) fn print_pdf(&mut self, tx: &mut Tx) {
        self.start_pdf(tx, true);
    }

    fn start_pdf(&mut self, tx: &mut Tx, print: bool) {
        self.menu = false;
        let Some(d) = self.active_doc() else { return };
        if d.large.is_some() {
            self.status = "PDF export is limited to documents of 16 MiB or less.".into();
            return;
        }
        if self.pdf_job.is_some() {
            self.status = "A PDF job is already running.".into();
            return;
        }
        let markdown = if d.mode.editor() && d.large.is_none() {
            d.edit.text.clone()
        } else {
            d.preview_source().to_owned()
        };
        let export_name = d
            .path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| format!("{}.pdf", s.to_string_lossy()))
            .unwrap_or_else(|| "Untitled.pdf".into());
        let base = d.path.as_ref().and_then(|p| p.parent()).map(PathBuf::from);
        let mut remote = std::collections::HashMap::new();
        for image in nomder_core::typst_md::from_markdown(&markdown).images {
            if image.source.starts_with("https://")
                && let Some(bytes) = self.remote_images.borrow().cached_bytes(&image.source)
            {
                remote.insert(image.source, bytes);
            }
        }
        let request = crate::pdf::Request {
            markdown,
            base,
            remote,
            style: self.preview_style.selected(),
        };
        let (tx_pdf, inbox) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx_pdf.send(crate::pdf::render(&request));
        });
        self.pdf_job = Some(crate::pdf::Job {
            print,
            path: None,
            bytes: None,
            inbox,
        });
        self.status = if print {
            "Preparing PDF for printing…".into()
        } else {
            "Preparing PDF…".into()
        };
        if !print {
            tx.save_file(
                FileDialogOptions {
                    title: "Export PDF".into(),
                    file_name: Some(export_name),
                    ..Default::default()
                },
                move |s: &mut State, result, _| match result {
                    Ok(Some(mut path)) => {
                        if path.extension().is_none() {
                            path.set_extension("pdf");
                        }
                        if let Some(job) = s.pdf_job.as_mut() {
                            job.path = Some(path.clone());
                        }
                        if let Some(bytes) = s.pdf_job.as_ref().and_then(|job| job.bytes.clone()) {
                            s.pdf_job = None;
                            s.status = crate::pdf::save_pdf(&path, &bytes)
                                .err()
                                .unwrap_or_else(|| "Exported PDF.".into());
                        }
                    }
                    Ok(None) => {
                        s.pdf_job = None;
                        s.status.clear();
                    }
                    Err(error) => {
                        s.pdf_job = None;
                        s.status = error.to_string();
                    }
                },
            );
        }
    }

    pub(crate) fn poll_pdf(&mut self) -> bool {
        let Some(job) = self.pdf_job.as_mut() else {
            return false;
        };
        if job.bytes.is_none() {
            match job.inbox.try_recv() {
                Ok(Ok(bytes)) => job.bytes = Some(bytes),
                Ok(Err(error)) => {
                    self.pdf_job = None;
                    self.status = format!("Could not create PDF: {error}");
                    return true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return false,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.pdf_job = None;
                    self.status = "PDF job was interrupted.".into();
                    return true;
                }
            }
        }
        let print = job.print;
        let path = job.path.clone();
        let Some(bytes) = job.bytes.clone() else {
            return false;
        };
        if print {
            self.pdf_job = None;
            match rune::PrintJob::pdf(bytes)
                .job_name("Nomder")
                .paper_size(rune::PaperSize::A4)
                .print()
            {
                Ok(rune::PrintOutcome::Submitted) => self.status = "Print job submitted.".into(),
                Ok(rune::PrintOutcome::Cancelled) => self.status = "Print cancelled.".into(),
                Ok(rune::PrintOutcome::Unsupported) => {
                    self.status =
                        "Printing is unavailable, or no PDF print handler is installed.".into();
                }
                Err(error) => self.status = format!("Could not print PDF: {error}"),
            }
            return true;
        }
        let Some(path) = path else {
            self.status = "Choose a PDF file to export.".into();
            return false;
        };
        self.pdf_job = None;
        self.status = crate::pdf::save_pdf(&path, &bytes)
            .err()
            .unwrap_or_else(|| "Exported PDF.".into());
        true
    }

    pub(crate) fn save(&mut self, tx: &mut Tx, copy: bool) {
        self.menu = false;
        let Some(d) = self.active_doc() else { return };
        let id = d.id;
        if d.large.is_some() {
            self.status = READ_ONLY.into();
            return;
        }
        if let Some(path) = d.path.clone().filter(|_| !copy) {
            if !d.dirty() {
                return;
            }
            self.status = self.save_at(self.active, path).err().unwrap_or_default();
            return;
        }
        let file_name = if let Some(tab) = d.untitled {
            super::untitled::name(tab)
        } else if copy {
            "Untitled.md".into()
        } else {
            d.title()
        };
        tx.save_file(
            FileDialogOptions {
                title: "Save Markdown".into(),
                file_name: Some(file_name),
                ..Default::default()
            },
            move |s: &mut State, result, _| {
                if let Some(i) = s.docs.iter().position(|d| d.id == id) {
                    match result {
                        Ok(Some(mut path)) => {
                            if path.extension().is_none() {
                                path.set_extension("md");
                            }
                            s.status = s.save_at(i, path).err().unwrap_or_default();
                        }
                        Err(e) => s.status = e.to_string(),
                        _ => {}
                    }
                }
            },
        );
    }
    pub(crate) fn set_mode(&mut self, mode: Mode, tx: &mut Tx) {
        let Some(d) = self.active_doc_mut() else {
            return;
        };
        if d.large.is_some() && mode.editor() {
            self.status = READ_ONLY.into();
            return;
        }
        d.sync_mode(mode);
        self.search_index = None;
        if mode.editor() {
            tx.focus("input", false);
        }
    }
    pub(crate) fn request_close(&mut self, i: usize) {
        let Some(doc) = self.docs.get(i) else { return };
        if doc.dirty() && !(self.autosave && self.auto_commit(i)) {
            self.pending_close = Some(Close::Tab(self.docs[i].id));
        } else {
            self.close(i);
        }
    }
    pub(crate) fn new_tab(&mut self, tx: &mut Tx) {
        self.tab_drag.cancel();
        self.add_untitled(None);
        self.menu = false;
        self.set_mode(Mode::Editor, tx);
        self.reveal_active_tab(tx);
    }
}
pub(crate) fn open_dialog(s: &mut State, tx: &mut Tx) {
    s.menu = false;
    let opts = FileDialogOptions {
        title: "Open Markdown".into(),
        filters: vec![(
            "Markdown".into(),
            vec!["md".into(), "markdown".into(), "mdown".into(), "txt".into()],
        )],
        ..Default::default()
    };
    tx.open_files(opts, |s: &mut State, result, tx| match result {
        Ok(Some(paths)) => {
            s.open(&paths);
            s.reveal_active_tab(tx);
        }
        Ok(None) => {}
        Err(e) => s.status = format!("Could not open the file picker: {e}. Drag a Markdown file into Nomder to open it instead."),
    });
}

impl State {
    pub(crate) fn cycle_tab(&mut self, back: bool, tx: &mut Tx) {
        let count = self.docs.len();
        if count < 2 {
            return;
        }
        self.active = (self.active + if back { count - 1 } else { 1 }) % count;
        self.search_index = None;
        self.status.clear();
        self.reveal_active_tab(tx);
    }
}
