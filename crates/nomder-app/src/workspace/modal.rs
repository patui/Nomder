//! Unified modal/popup management layer (Issue #6 Framework 3).
//!
//! Provides one authoritative contract over active modals (Insert/Edit link &
//! image dialogs, Math/Mermaid body drafts, Diagram viewer, Image viewer, and
//! Files dialogs): active-modal detection, background keyboard/shortcut
//! isolation, deterministic Escape/Close/focus restoration, and privacy-safe
//! structured lifecycle diagnostics.
use super::{Mode, State};
use crate::app_log::{Level, Value, app_log};
use nomder_core::formatting::insert::Kind as InsertKind;
use nomder_core::live_edit::BodyClass;
use rune::{Key, KeyEvent, Tx};
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ModalKind {
    InsertLink,
    InsertImage,
    EditImage,
    MathDraft,
    MermaidDraft,
    DiagramViewer,
    ImageViewer,
    FilesCreate,
    FilesTrash,
    QuickOpen,
}

impl ModalKind {
    pub(crate) const fn as_code(self) -> &'static str {
        match self {
            Self::InsertLink => "insert_link",
            Self::InsertImage => "insert_image",
            Self::EditImage => "edit_image",
            Self::MathDraft => "math_draft",
            Self::MermaidDraft => "mermaid_draft",
            Self::DiagramViewer => "diagram_viewer",
            Self::ImageViewer => "image_viewer",
            Self::FilesCreate => "files_create",
            Self::FilesTrash => "files_trash",
            Self::QuickOpen => "quick_open",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ModalCloseReason {
    Escape,
    CloseButton,
    Backdrop,
    CancelButton,
    Confirm,
    StaleDismiss,
    Superseded,
}

impl ModalCloseReason {
    pub(crate) const fn as_code(self) -> &'static str {
        match self {
            Self::Escape => "escape",
            Self::CloseButton => "close_button",
            Self::Backdrop => "backdrop",
            Self::CancelButton => "cancel_button",
            Self::Confirm => "confirm",
            Self::StaleDismiss => "stale_dismiss",
            Self::Superseded => "superseded",
        }
    }
}

#[derive(Default)]
pub(crate) struct ModalHost {
    opened: Option<(ModalKind, Instant)>,
    diagram_focus_return: Option<String>,
}

fn key_class(ev: &KeyEvent) -> &'static str {
    match &ev.key {
        Key::Escape => "escape",
        Key::Text(_) | Key::Enter | Key::Backspace | Key::Delete | Key::Tab => "text",
        Key::Left | Key::Right | Key::Up | Key::Down | Key::Home | Key::End | Key::PageUp | Key::PageDown => "navigation",
        Key::Command(_) => "shortcut",
        _ => "other",
    }
}

impl State {
    /// Returns the single currently active modal, if any.
    pub(crate) fn active_modal(&self) -> Option<ModalKind> {
        if let Some(dialog) = self.insertion_dialog() {
            return Some(if dialog.editing_live_image() {
                ModalKind::EditImage
            } else {
                match dialog.kind {
                    InsertKind::Link => ModalKind::InsertLink,
                    InsertKind::Image => ModalKind::InsertImage,
                }
            });
        }
        if let Some(draft) = self.body_draft() {
            return Some(match draft.class() {
                BodyClass::Math => ModalKind::MathDraft,
                BodyClass::Mermaid => ModalKind::MermaidDraft,
            });
        }
        if self.viewing_diagram.is_some() {
            return Some(ModalKind::DiagramViewer);
        }
        if self.viewing_image.is_some() {
            return Some(ModalKind::ImageViewer);
        }
        if self.folders.create_dialog_open() {
            return Some(ModalKind::FilesCreate);
        }
        if self.folders.trash.is_some() {
            return Some(ModalKind::FilesTrash);
        }
        if self.search_host().is_open() {
            return Some(ModalKind::QuickOpen);
        }
        None
    }

    #[allow(dead_code)]
    pub(crate) fn has_active_modal(&self) -> bool {
        self.active_modal().is_some()
    }

    fn modal_mode_code(&self) -> &'static str {
        match self.active_doc().map(|d| d.mode) {
            Some(Mode::Preview) => "preview",
            Some(Mode::Editor) => "editor",
            Some(Mode::Split) => "split",
            Some(Mode::Live) => "live",
            None => "none",
        }
    }

    pub(crate) fn modal_note_open(&mut self, kind: ModalKind, serial: u64, focus_target: &'static str) {
        self.collapse_active_multi_carets("modal_open");
        self.menu.close("modal");
        if let Some((prev, started)) = self.modal.opened.replace((kind, Instant::now()))
            && prev != kind
        {
            app_log!(
                Level::Info,
                "modal",
                "modal_close",
                "modal_kind" => Value::Code(prev.as_code()),
                "reason" => Value::Code(ModalCloseReason::Superseded.as_code()),
                "focus_return" => Value::Code("none"),
                "elapsed_ms" => Value::Count(started.elapsed().as_millis() as u64)
            );
        }
        app_log!(
            Level::Info,
            "modal",
            "modal_open",
            "modal_kind" => Value::Code(kind.as_code()),
            "mode" => Value::Code(self.modal_mode_code()),
            "doc_id" => Value::Count(self.active_id().unwrap_or(0)),
            "serial" => Value::Count(serial),
            "focus_target" => Value::Code(focus_target)
        );
    }

    pub(crate) fn modal_note_close(
        &mut self,
        kind: ModalKind,
        reason: ModalCloseReason,
        focus_return: &'static str,
    ) {
        let elapsed_ms = self
            .modal
            .opened
            .take()
            .filter(|(k, _)| *k == kind)
            .map_or(0, |(_, started)| started.elapsed().as_millis() as u64);
        app_log!(
            Level::Info,
            "modal",
            "modal_close",
            "modal_kind" => Value::Code(kind.as_code()),
            "reason" => Value::Code(reason.as_code()),
            "focus_return" => Value::Code(focus_return),
            "elapsed_ms" => Value::Count(elapsed_ms)
        );
    }

    pub(crate) fn modal_note_blocked_input(
        &self,
        kind: ModalKind,
        source: &'static str,
        ev: &KeyEvent,
    ) {
        app_log!(
            Level::Info,
            "modal",
            "modal_blocked_input",
            "modal_kind" => Value::Code(kind.as_code()),
            "source" => Value::Code(source),
            "key_class" => Value::Code(key_class(ev))
        );
    }

    pub(crate) fn modal_note_stale(&self, kind: ModalKind, serial: u64, preserved: bool) {
        app_log!(
            Level::Warn,
            "modal",
            "modal_stale_draft",
            "modal_kind" => Value::Code(kind.as_code()),
            "serial" => Value::Count(serial),
            "preserved" => Value::Flag(preserved)
        );
    }

    pub(crate) fn diagram_focus_return(&self) -> Option<&str> {
        self.modal.diagram_focus_return.as_deref()
    }

    /// Opens the expanded diagram viewer under the shared modal contract.
    /// Does not call `tx.live_only()` so the modal mounts on the next normal commit.
    pub(crate) fn open_diagram_viewer(&mut self, source: String, trigger_key: String, tx: &mut Tx) {
        self.viewing_image = None;
        self.diagram_zoom = rune_kit::ZoomPan::new();
        self.diagram_size = [0., 0.];
        self.viewing_diagram = Some(source);
        let focus_return = if self
            .active_doc()
            .is_some_and(|d| d.editable() && d.mode.editor())
        {
            "input".to_owned()
        } else {
            trigger_key
        };
        self.modal.diagram_focus_return = Some(focus_return);
        self.modal_note_open(ModalKind::DiagramViewer, 0, "diagram-close");
        tx.focus("diagram-close", false);
    }

    /// Closes the expanded diagram viewer and restores focus deterministically.
    pub(crate) fn close_diagram_viewer(&mut self, reason: ModalCloseReason, tx: &mut Tx) {
        if self.viewing_diagram.take().is_none() {
            return;
        }
        self.diagram_zoom = rune_kit::ZoomPan::new();
        self.diagram_size = [0., 0.];
        let return_target = self.modal.diagram_focus_return.take();
        let focus_code = match return_target.as_deref() {
            Some("input") => {
                if self
                    .active_doc()
                    .is_some_and(|d| d.editable() && d.mode.editor())
                {
                    tx.focus("input", false);
                    "input"
                } else {
                    "none"
                }
            }
            Some(key) if !key.is_empty() => {
                tx.focus(key, false);
                "trigger"
            }
            _ => "none",
        };
        self.modal_note_close(ModalKind::DiagramViewer, reason, focus_code);
    }

    /// App-level keyboard gate while any modal is active.
    /// Returns `Some(handled)` when a modal owns the keyboard so background
    /// shortcuts and document commands cannot fire.
    pub(crate) fn handle_modal_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> Option<bool> {
        let modal = self.active_modal()?;
        match modal {
            ModalKind::DiagramViewer => {
                if ev.key == Key::Escape {
                    self.close_diagram_viewer(ModalCloseReason::Escape, tx);
                    return Some(true);
                }
                self.modal_note_blocked_input(modal, "app_keyboard", ev);
                Some(true)
            }
            ModalKind::ImageViewer => {
                if ev.key == Key::Escape {
                    self.viewing_image = None;
                    self.image_zoom = rune_kit::ImageZoom::new();
                    self.modal_note_close(ModalKind::ImageViewer, ModalCloseReason::Escape, "none");
                    return Some(true);
                }
                self.modal_note_blocked_input(modal, "app_keyboard", ev);
                Some(false)
            }
            ModalKind::InsertLink
            | ModalKind::InsertImage
            | ModalKind::EditImage
            | ModalKind::MathDraft
            | ModalKind::MermaidDraft
            | ModalKind::FilesCreate
            | ModalKind::FilesTrash => Some(false),
            ModalKind::QuickOpen => {
                if crate::ui::quick_open::on_key(self, ev, tx) {
                    return Some(true);
                }
                Some(false)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu_tests::{Fixture, key, runtime, settle};
    use rune::{Key, KeyEvent, Mods};

    #[test]
    fn insert_link_and_image_focus_label_and_keep_spaces_inside_dialog() {
        let f = Fixture::new();
        let src = "Before\n\nAfter\n";
        let path = f.file("insert-focus.md", src);
        let mut rt = runtime(&[path.clone()]);
        rt.click("mode-live");
        settle(&mut rt);

        // Place caret at end of "Before"
        rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(6));
        settle(&mut rt);

        // Test Insert link
        rt.click("format-link");
        settle(&mut rt);
        assert_eq!(rt.state.active_modal(), Some(ModalKind::InsertLink));
        assert!(rt.find("format-insert-dialog").is_some());

        // Type text containing a space + Backspace without clicking the field first
        key(&mut rt, Key::Text("a b".into()));
        key(&mut rt, Key::Text("c".into()));
        key(&mut rt, Key::Backspace);
        settle(&mut rt);

        assert!(
            rt.state.insertion_dialog().is_some(),
            "Space must not close Insert link dialog"
        );
        assert_eq!(rt.state.formatting.insert.label.text, "a b");
        assert_eq!(
            rt.state.active_doc().unwrap().editor().text,
            src,
            "Zero characters may leak into the document"
        );

        // Escape cancels cleanly without mutating the document
        key(&mut rt, Key::Escape);
        settle(&mut rt);
        assert!(rt.state.insertion_dialog().is_none());
        assert_eq!(rt.state.active_modal(), None);
        assert_eq!(rt.state.active_doc().unwrap().editor().text, src);

        // Test Insert image
        rt.click("format-image");
        settle(&mut rt);
        assert_eq!(rt.state.active_modal(), Some(ModalKind::InsertImage));
        key(&mut rt, Key::Text(" ".into()));
        key(&mut rt, Key::Text("XYZ".into()));
        settle(&mut rt);
        assert!(
            rt.state.insertion_dialog().is_some(),
            "Leading Space must not close Insert image dialog"
        );
        assert_eq!(rt.state.formatting.insert.label.text, " XYZ");
        assert_eq!(rt.state.active_doc().unwrap().editor().text, src);
        key(&mut rt, Key::Escape);
        settle(&mut rt);
        assert!(rt.state.insertion_dialog().is_none());
    }

    #[test]
    fn edit_live_image_dialog_focuses_alt_and_keeps_space_inside_dialog() {
        let f = Fixture::new();
        let src = "Before\n\n![Alt text](assets/a.png \"Title\")\n\nAfter\n";
        let path = f.file("edit-image.md", src);
        let mut rt = runtime(&[path]);
        rt.click("mode-live");
        settle(&mut rt);

        let start = src.find("![").unwrap();
        let edit_btn = format!("live-image-edit-{start}");
        assert!(rt.find(&edit_btn).is_some(), "missing {edit_btn}");
        rt.click(&edit_btn);
        settle(&mut rt);
        assert_eq!(rt.state.active_modal(), Some(ModalKind::EditImage));

        // Type text with space immediately without clicking Alt field
        key(&mut rt, Key::Text(" New alt".into()));
        settle(&mut rt);
        assert!(
            rt.state.insertion_dialog().is_some(),
            "Space must not close Edit image dialog"
        );
        assert!(
            rt.state.formatting.insert.label.text.contains("New alt"),
            "Typed text must land in Alt field, got: {:?}",
            rt.state.formatting.insert.label.text
        );
        assert_eq!(
            rt.state.active_doc().unwrap().editor().text,
            src,
            "Document must remain unchanged while editing dialog"
        );

        key(&mut rt, Key::Escape);
        settle(&mut rt);
        assert!(rt.state.insertion_dialog().is_none());
        assert_eq!(rt.state.active_doc().unwrap().editor().text, src);
    }

    #[test]
    fn stale_insert_dialog_preserves_draft_and_blocks_commit_on_external_change() {
        let f = Fixture::new();
        let src = "Before\n\nAfter\n";
        let path = f.file("stale-insert.md", src);
        let mut rt = runtime(&[path]);
        rt.click("mode-split");
        settle(&mut rt);

        rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(6));
        settle(&mut rt);
        rt.click("format-link");
        settle(&mut rt);
        let serial = rt.state.insertion_dialog().unwrap().serial;

        key(&mut rt, Key::Text("My Draft Link".into()));
        rt.update(|s, _| {
            s.formatting.insert.destination = rune::TextEdit::new("https://example.test/draft");
        });
        settle(&mut rt);

        // Simulate external atomic replacement / disk change on the same active doc
        rt.update(|s, _| {
            s.active_doc_mut().unwrap().disk_changed = true;
        });
        settle(&mut rt);

        assert!(
            rt.state.insertion_dialog().is_some(),
            "Stale insert dialog must stay visible to preserve user draft"
        );
        assert!(rt.state.stale_insert_form(serial));
        assert_eq!(rt.state.formatting.insert.label.text, "My Draft Link");
        assert_eq!(rt.state.formatting.insert.destination.text, "https://example.test/draft");
        assert!(rt.find("format-insert-stale").is_some());

        // Attempting submit while stale must refuse and leave document untouched
        rt.update(|s, tx| s.submit_insert(serial, tx));
        settle(&mut rt);
        assert!(rt.state.insertion_dialog().is_some());
        assert_eq!(rt.state.active_doc().unwrap().editor().text, src);

        // Cancel dismisses cleanly
        rt.click("format-insert-cancel");
        settle(&mut rt);
        assert!(rt.state.insertion_dialog().is_none());
        assert_eq!(rt.state.active_doc().unwrap().editor().text, src);
    }

    #[test]
    fn stale_insert_image_dialog_ignores_late_file_picker_receipt_across_modes() {
        use nomder_core::formatting::insert::Kind;
        let png: &[u8] = b"\x89PNG\r\n\x1a\n-fake-late-png-bytes";
        for mode in ["mode-editor", "mode-split", "mode-live"] {
            let f = Fixture::new();
            let src = "Before\r\n\r\nAfter\r\n";
            let path = f.file("Actual.md", src);
            let doc_dir = path.parent().unwrap().to_path_buf();
            let assets = doc_dir.join("assets");
            std::fs::create_dir_all(&assets).unwrap();
            std::fs::write(assets.join("a.png"), png).unwrap();
            let other = Fixture::new();
            let late_png = other.file("late.png", "not-text");
            std::fs::write(&late_png, png).unwrap();

            let mut rt = runtime(&[path.clone()]);
            rt.click(mode);
            settle(&mut rt);
            rt.update(|s, _| {
                let d = s.active_doc_mut().unwrap();
                d.editor_mut().set_caret(6);
                d.sync_live();
            });
            settle(&mut rt);
            rt.click("format-image");
            settle(&mut rt);
            let serial = rt.state.insertion_dialog().expect(mode).serial;
            rt.update(|s, _| {
                s.formatting.insert.label = rune::TextEdit::new("Original draft");
                s.formatting.insert.destination = rune::TextEdit::new("assets/a.png");
            });
            settle(&mut rt);
            let picker_gen = rt.state.insert_picker_generation();

            // External atomic replacement makes the open modal stale. The
            // replacement is real and the open buffer holds an unsaved local
            // edit, so every disk refresh (periodic poll, file-watch notice or
            // an explicit refresh) re-derives the same conflict instead of
            // clearing a simulated `disk_changed` flag or reloading a clean
            // buffer from disk (#236). The local edit only changes the saved
            // baseline, so the visible source bytes stay exactly `src`.
            let external = "Before\r\n\r\nAfter (external replacement)\r\n";
            rt.update(|s, _| {
                let d = s.active_doc_mut().unwrap();
                d.saved = format!("{src}<!-- unsaved local edit baseline -->\n");
                assert!(d.dirty(), "{mode}: buffer must hold an unsaved local edit");
            });
            let swap = path.with_extension("tmp_external");
            std::fs::write(&swap, external).unwrap();
            #[cfg(windows)]
            std::fs::remove_file(&path).unwrap();
            std::fs::rename(&swap, &path).unwrap();
            assert_eq!(std::fs::read(&path).unwrap(), external.as_bytes(), "{mode}");
            rt.update(|s, _| {
                s.refresh_watched(&std::collections::HashSet::from([path.clone()]));
            });
            settle(&mut rt);
            // Delayed delivery: keep refreshing across several poll intervals
            // and confirm the stale precondition still holds at delivery.
            for _ in 0..3 {
                rt.update(|s, _| {
                    s.refresh(false);
                });
                settle(&mut rt);
                assert!(rt.state.active_doc().unwrap().disk_changed, "{mode}: conflict must survive refresh");
                assert!(rt.state.stale_insert_form(serial), "{mode}");
            }
            assert_eq!(rt.state.active_doc().unwrap().editor().text, src, "{mode}");

            // A late file-picker receipt from before the external replacement must NOT mutate the stale draft.
            rt.update(|s, _| {
                s.apply_insert_file_picker_result(serial, picker_gen, Kind::Image, Ok(Some(late_png.clone())));
            });
            settle(&mut rt);
            assert_eq!(rt.state.formatting.insert.label.text, "Original draft", "{mode}");
            assert_eq!(rt.state.formatting.insert.destination.text, "assets/a.png", "{mode}");
            assert!(rt.state.formatting.insert.error.is_none(), "{mode}");
            assert_eq!(rt.state.active_doc().unwrap().editor().text, src, "{mode}");
            let asset_names: Vec<String> = std::fs::read_dir(&assets).unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            assert_eq!(asset_names, vec!["a.png".to_owned()], "{mode}: no late asset written");

            // Cancel closes cleanly without mutating the document.
            rt.click("format-insert-cancel");
            settle(&mut rt);
            assert!(rt.state.insertion_dialog().is_none(), "{mode}");
            assert_eq!(rt.state.active_doc().unwrap().editor().text, src, "{mode}");

            // Positive control: unchanged, non-stale dialog still accepts a matching picker receipt,
            // while an old picker_gen from a prior dialog is ignored.
            // Resolve the external change by restoring the original disk bytes,
            // then let the real refresh clear the conflict.
            std::fs::write(&swap, src).unwrap();
            #[cfg(windows)]
            std::fs::remove_file(&path).unwrap();
            std::fs::rename(&swap, &path).unwrap();
            rt.update(|s, _| {
                let d = s.active_doc_mut().unwrap();
                d.saved = src.to_owned();
                s.refresh_watched(&std::collections::HashSet::from([path.clone()]));
            });
            settle(&mut rt);
            assert!(!rt.state.active_doc().unwrap().disk_changed, "{mode}: restored disk must clear the conflict");
            rt.update(|s, _| {
                let d = s.active_doc_mut().unwrap();
                d.editor_mut().set_caret(6);
                d.sync_live();
            });
            settle(&mut rt);
            rt.click("format-image");
            settle(&mut rt);
            let serial2 = rt.state.insertion_dialog().expect(mode).serial;
            let picker_gen2 = rt.state.insert_picker_generation();
            rt.update(|s, _| {
                s.formatting.insert.destination = rune::TextEdit::new("assets/keep.png");
                // Stale generation from closed dialog must be ignored:
                s.apply_insert_file_picker_result(serial2, picker_gen, Kind::Image, Ok(Some(late_png.clone())));
            });
            assert_eq!(rt.state.formatting.insert.destination.text, "assets/keep.png", "{mode}");
            // Matching generation on current dialog applies normally:
            rt.update(|s, _| {
                s.apply_insert_file_picker_result(serial2, picker_gen2, Kind::Image, Ok(Some(assets.join("a.png"))));
            });
            assert_eq!(rt.state.formatting.insert.destination.text, "assets/a.png", "{mode}");
        }
    }

    #[test]
    fn diagram_viewer_mounts_immediately_blocks_background_input_and_closes_on_escape() {
        let f = Fixture::new();
        let src = "$$x^2$$\n\n```mermaid\nflowchart TD\n  A --> B\n```\n";
        let path = f.file("diagram-modal.md", src);
        let mut rt = runtime(&[path]);
        rt.click("mode-split");
        settle(&mut rt);

        // Make an unsaved edit before opening the diagram viewer to verify dirty state is preserved
        rt.update(|s, _| {
            let d = s.active_doc_mut().unwrap();
            d.editor_mut().set_caret(0);
            d.editor_mut().insert("Draft ");
            d.refresh_markdown();
        });
        settle(&mut rt);
        let before_open = rt.state.active_doc().unwrap().editor().text.clone();
        assert!(rt.state.active_doc().unwrap().dirty());

        // Open expanded diagram viewer from Split preview
        rt.click("zoom-diagram-1-0");
        settle(&mut rt);
        assert_eq!(rt.state.active_modal(), Some(ModalKind::DiagramViewer));
        assert!(rt.find("diagram-preview").is_some(), "diagram overlay must mount immediately");
        assert!(rt.find("diagram-close").is_some(), "prominent Close button must be present");

        // Verify prominent Close button geometry
        let close_rect = rt.find_by_role("button", "Close diagram").expect("accessible Close diagram button").rect;
        assert!(
            close_rect[2] >= 84. && close_rect[3] >= 30.,
            "Close button must have prominent hit target, got: {close_rect:?}"
        );

        // Typing text, Backspace, and app shortcuts while viewer is open must NOT leak to document
        key(&mut rt, Key::Text("SHOULD_NOT_LEAK".into()));
        key(&mut rt, Key::Backspace);
        let mut ctrl_f = KeyEvent::from(Key::Command('f'));
        ctrl_f.mods = Mods { ctrl: true, ..Mods::default() };
        rt.key(ctrl_f);
        settle(&mut rt);
        assert!(!rt.state.find_open, "Ctrl+F must not open find behind diagram modal");
        assert_eq!(
            rt.state.active_doc().unwrap().editor().text,
            before_open,
            "Typing while diagram viewer is open must not mutate background document"
        );

        // Escape dismisses the diagram viewer cleanly and preserves mode & unsaved edits
        key(&mut rt, Key::Escape);
        settle(&mut rt);
        assert_eq!(rt.state.active_modal(), None);
        assert!(rt.state.viewing_diagram.is_none());
        assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Split);
        assert_eq!(rt.state.active_doc().unwrap().editor().text, before_open);
        assert!(rt.state.active_doc().unwrap().dirty());

        // Also test Dark theme & Close button dismissal
        rt.update(|s, _| s.set_dark(true));
        settle(&mut rt);
        rt.click("zoom-diagram-1-0");
        settle(&mut rt);
        assert!(rt.find("diagram-close").is_some());
        rt.click("diagram-close");
        settle(&mut rt);
        assert!(rt.state.viewing_diagram.is_none());
        assert_eq!(rt.state.active_doc().unwrap().editor().text, before_open);
    }
}
