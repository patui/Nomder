//! Modal inputs are private drafts. Only the reviewed, current source can be changed.
use super::{State, Target, slash::Slot};
use nomder_core::{
    files::linked_image_in,
    formatting::insert::{self, Destination, Error, Kind},
};
use rune::{FileDialogOptions, InputBudget, TextEdit, Tx};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(crate) struct Insertion {
    dialog: Option<InsertDialog>,
    next: u64,
    pub(crate) label: TextEdit,
    pub(crate) destination: TextEdit,
    pub(crate) error: Option<&'static str>,
}

pub(crate) struct InsertDialog {
    pub(crate) serial: u64,
    pub(crate) kind: Kind,
    target: Target,
    source_identity: u64,
    model_id: u64,
    path: Option<PathBuf>,
    slash: Option<Slot>,
}

impl InsertDialog {
    pub(crate) fn has_directory(&self) -> bool {
        self.path.as_deref().and_then(Path::parent).is_some()
    }

    fn current(&self, state: &State) -> bool {
        let Some(doc) = state.active_doc() else { return false };
        !doc.disk_changed && !doc.editor().is_secure() && !doc.editor().is_rich()
            && doc.preview_identity() == self.source_identity
            && doc.editor().model_id() == self.model_id
            && doc.path == self.path
            && state.source_selection_stamp().is_some_and(|now| now.same_source(self.target))
            && self.slash.is_none_or(|slot| slot.still_literal(&doc.editor().text))
    }
}

fn message(error: Error) -> &'static str {
    match error {
        Error::Context => "Use plain text outside code, tables, HTML and existing links or images.",
        Error::TooLarge => "This command is available for documents up to 512 KiB and short selections.",
        Error::Label => "Enter a short, single-line label. Link text cannot be empty.",
        Error::Destination => "Use an explicit HTTPS address or a file path relative to this document.",
        Error::BlankLine => "Place one caret on an empty line outside lists, quotes or code.",
    }
}

impl State {
    pub(crate) fn insertion_dialog(&self) -> Option<&InsertDialog> {
        self.formatting.insert.dialog.as_ref().filter(|d| d.current(self))
    }

    pub(crate) fn dismiss_source_insert(&mut self) {
        let form = &mut self.formatting.insert;
        if form.dialog.take().is_some() {
            form.label = TextEdit::default();
            form.destination = TextEdit::default();
            form.error = None;
        }
    }

    pub(crate) fn begin_insert(&mut self, target: Target, kind: Kind, tx: &mut Tx) {
        self.begin_insert_at(target, kind, None, tx);
    }

    pub(super) fn begin_insert_from_slash(&mut self, target: Target, kind: Kind, slot: Slot, tx: &mut Tx) {
        self.begin_insert_at(target, kind, Some(slot), tx);
    }

    fn begin_insert_at(&mut self, target: Target, kind: Kind, slash: Option<Slot>, tx: &mut Tx) {
        self.formatting.menu = None;
        if self.format_target() != Some(target) { return; }
        let doc = self.active_doc().expect("verified editor");
        let editor = doc.editor();
        if doc.disk_changed {
            self.formatting.notice = Some((target.id, "Resolve this document's disk change before inserting."));
            tx.focus("input", false);
            return;
        }
        if editor.is_secure() || editor.is_rich() { return; }
        let raw_label = if let Some(slot) = slash {
            if !slot.still_literal(&editor.text) || target.caret != [slot.byte + 1; 2] {
                return;
            }
            ""
        } else {
            let range = match insert::plain_selection(&editor.text, target.caret) {
                Ok(range) => range,
                Err(error) => { self.insert_notice(target.id, error, tx); return; }
            };
            &editor.text[range]
        };
        let label = TextEdit::new(raw_label).with_input_budget(InputBudget::chars(1024));
        let mut dialog = InsertDialog {
            serial: 0, kind, target, source_identity: doc.preview_identity(),
            model_id: editor.model_id(), path: doc.path.clone(), slash,
        };
        #[cfg(feature = "table-structure-edit")]
        self.dismiss_table_edit();
        let form = &mut self.formatting.insert;
        form.next = form.next.wrapping_add(1);
        dialog.serial = form.next;
        form.label = label;
        form.destination = TextEdit::new("").with_input_budget(InputBudget::chars(2048));
        form.error = None;
        form.dialog = Some(dialog);
        self.formatting.notice = None;
    }

    pub(crate) fn cancel_insert(&mut self, serial: u64, tx: &mut Tx) {
        if !self.formatting.insert.dialog.as_ref().is_some_and(|d| d.serial == serial) { return; }
        let restore = self.insertion_dialog().is_some();
        self.dismiss_source_insert();
        if restore { tx.focus("input", false); }
    }

    pub(crate) fn insert_template(&mut self,target:Target,kind:insert::BlockTemplate,tx:&mut Tx){
        self.formatting.menu=None;
        if self.format_target()!=Some(target){return}
        let doc=self.active_doc().expect("verified editor");
        let editor=doc.editor();
        if doc.disk_changed{self.formatting.notice=Some((target.id,"Resolve this document's disk change before inserting."));tx.focus("input",false);return}
        if editor.is_secure()||editor.is_rich(){return}
        match insert::template(&editor.text,target.caret,kind){
            Ok(patch)=>self.apply_format_patch(target,patch,tx),
            Err(error)=>self.insert_notice(target.id,error,tx),
        }
    }

    pub(crate) fn insert_rule(&mut self, target: Target, tx: &mut Tx) {
        self.formatting.menu = None;
        if self.format_target() != Some(target) { return; }
        let doc = self.active_doc().expect("verified editor");
        let editor = doc.editor();
        if doc.disk_changed {
            self.formatting.notice = Some((target.id, "Resolve this document's disk change before inserting."));
            tx.focus("input", false);
            return;
        }
        if editor.is_secure() || editor.is_rich() { return; }
        match insert::rule(&editor.text, target.caret) {
            Ok(patch) => self.apply_format_patch(target, patch, tx),
            Err(error) => self.insert_notice(target.id, error, tx),
        }
    }

    pub(crate) fn submit_insert(&mut self, serial: u64, tx: &mut Tx) {
        if !self.format_surface() { return; }
        let Some(dialog) = self.insertion_dialog().filter(|d| d.serial == serial) else { return };
        let form = &self.formatting.insert;
        if form.label.is_composing() || form.destination.is_composing() {
            self.formatting.insert.error = Some("Finish text composition before inserting.");
            return;
        }
        let target = self.source_selection_stamp().expect("verified source draft");
        let kind = dialog.kind;
        let destination = match Destination::parse(&form.destination.text) {
            Ok(value) => value,
            Err(error) => { self.formatting.insert.error = Some(message(error)); return; }
        };
        if let Some(local) = destination.local()
            && let Err(error) = local_file(dialog.path.as_deref(), local, kind)
        {
            self.formatting.insert.error = Some(error);
            return;
        }
        let editor = self.active_doc().expect("verified editor").editor();
        let planned = if let Some(slot) = dialog.slash {
            slot.source_without_slash(&editor.text).ok_or(Error::Context).and_then(|plain| {
                insert::reference(&plain, [slot.byte; 2], kind, &form.label.text, &destination)
                    .and_then(|patch| slot.replacing_slash(patch).ok_or(Error::Context))
            })
        } else {
            insert::reference(&editor.text, target.caret, kind, &form.label.text, &destination)
        };
        let patch = match planned {
            Ok(plan) => plan,
            Err(error) => { self.formatting.insert.error = Some(message(error)); return; }
        };
        // Nothing above opens a URL, fetches an image, imports a file or writes
        // source. Existing preview policy still applies once the user inserts.
        self.dismiss_source_insert();
        self.apply_format_patch(target, patch, tx);
    }

    pub(crate) fn browse_insert_file(&mut self, serial: u64, tx: &mut Tx) {
        if !self.format_surface() { return; }
        let Some(dialog) = self.insertion_dialog().filter(|d| d.serial == serial) else { return };
        let Some(base) = dialog.path.as_deref().and_then(Path::parent).map(Path::to_owned) else { return };
        let kind = dialog.kind;
        let filters = match kind {
            Kind::Link => vec![],
            Kind::Image => vec![("Images".into(), ["png","jpg","jpeg","gif","webp","svg"].map(String::from).to_vec())],
        };
        self.open_picker_pending = true;
        tx.open_file(FileDialogOptions {
            directory: Some(base), title: "Choose a local file".into(), add_to_recent: false,
            filters, ..Default::default()
        }, move |s: &mut State, result, _tx| {
            s.open_picker_pending = false;
            let Some(d) = s.insertion_dialog().filter(|d| d.serial == serial) else { return };
            let Some(base) = d.path.as_deref().and_then(Path::parent) else { return };
            let plan = match result {
                Ok(Some(chosen)) => picker_path(base, &chosen)
                    .and_then(|relative| local_file(d.path.as_deref(), &relative, kind).map(|()| relative)),
                Ok(None) => return,
                Err(_) => Err("Could not open the file picker. You can type a relative path instead."),
            };
            let form = &mut s.formatting.insert;
            match plan {
                Ok(relative) => {
                    form.destination = TextEdit::new(relative).with_input_budget(InputBudget::chars(2048));
                    form.error = None;
                }
                Err(error) => form.error = Some(error),
            }
        });
    }

    fn insert_notice(&mut self, id: u64, error: Error, tx: &mut Tx) {
        self.formatting.notice = Some((id, message(error)));
        tx.focus("input", false);
    }
}

fn local_file(doc: Option<&Path>, relative: &str, kind: Kind) -> Result<(), &'static str> {
    let base = doc.and_then(Path::parent).ok_or("Save the document first to use a local file.")?;
    // The inserted spelling has to work with the ordinary preview, not a
    // second resolver or a hidden absolute path.
    if kind == Kind::Image {
        return linked_image_in(base, relative).map(|_| ()).ok_or(
            "Choose a supported local image inside this document's folder (up to 16 MiB).",
        );
    }
    let base = base.canonicalize().map_err(|_| "Could not open this document's folder.")?;
    let path = base.join(relative).canonicalize().map_err(|_| "The local link file does not exist.")?;
    if path.starts_with(&base) && path.is_file() {
        Ok(())
    } else {
        Err("Choose a file inside this document's folder.")
    }
}

fn picker_path(base: &Path, chosen: &Path) -> Result<String, &'static str> {
    const OUTSIDE: &str = "Choose a file inside this document's folder.";
    let base_real = base.canonicalize().map_err(|_| OUTSIDE)?;
    let chosen_real = chosen.canonicalize().map_err(|_| OUTSIDE)?;
    let safe_relative = chosen_real.strip_prefix(&base_real).map_err(|_| OUTSIDE)?;
    // Prefer the user's chosen relative spelling when it already sits under
    // the document folder; keep the canonical path only for mount aliases.
    let relative = chosen.strip_prefix(base).unwrap_or(safe_relative);
    let spelling = relative.iter().map(|segment| segment.to_str().ok_or(OUTSIDE))
        .collect::<Result<Vec<_>, _>>()?.join("/");
    Destination::parse(&spelling).ok().and_then(|d| d.local().map(str::to_owned))
        .ok_or("Choose a file with a portable, document-relative path.")
}

#[cfg(test)]
mod tests;
