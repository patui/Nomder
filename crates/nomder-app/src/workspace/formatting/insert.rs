//! Modal inputs are private drafts. Only the reviewed, current source can be changed.
use super::{State, Target, slash::Slot};
use crate::workspace::modal::{ModalCloseReason, ModalKind};
use crate::workspace::live_edit::{ImageTarget,image_diag};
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
    picker_generation: u64,
    pub(crate) label: TextEdit,
    pub(crate) destination: TextEdit,
    pub(crate) error: Option<String>,
    /// External image chosen in Insert image. It is copied into `assets/` only
    /// when the user confirms Insert, and only while the destination still shows
    /// the staged preview spelling (manual edits win).
    external_image: Option<StagedImage>,
    /// Alt text last auto-filled from a chosen image's original file stem (#38).
    /// The label is only replaced by another auto-fill while it still equals
    /// this value, so pre-selected or user-typed Alt text is never overwritten.
    auto_label: Option<String>,
}

struct StagedImage {
    source: PathBuf,
    shown: String,
}

pub(crate) struct InsertDialog {
    pub(crate) serial: u64,
    pub(crate) kind: Kind,
    target: Target,
    source_identity: u64,
    model_id: u64,
    path: Option<PathBuf>,
    slash: Option<Slot>,
    live_image:Option<ImageTarget>,
}

impl InsertDialog {
    pub(crate) fn has_directory(&self) -> bool {
        self.path.as_deref().and_then(Path::parent).is_some()
    }

    pub(crate) fn editing_live_image(&self)->bool{self.live_image.is_some()}
    pub(crate) fn modal_kind(&self) -> ModalKind {
        if self.live_image.is_some() {
            ModalKind::EditImage
        } else {
            match self.kind {
                Kind::Link => ModalKind::InsertLink,
                Kind::Image => ModalKind::InsertImage,
            }
        }
    }
    fn current(&self, state: &State) -> bool {
        let Some(doc) = state.active_doc() else { return false };
        doc.editable() && !doc.disk_changed && !doc.editor().is_secure() && !doc.editor().is_rich()
            && doc.preview_identity() == self.source_identity
            && doc.editor().model_id() == self.model_id
            && doc.path == self.path
            && state.source_selection_stamp().is_some_and(|now| now.same_source(self.target))
            && self.slash.is_none_or(|slot| slot.still_literal(&doc.editor().text))
            && self.live_image.is_none_or(|target|target.current(doc))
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
        self.formatting.insert.dialog.as_ref().filter(|draft| {
            draft.current(self)
                || self.active_doc().is_some_and(|d| d.id == draft.target.id)
                || draft.live_image.is_some_and(|t| self.active_doc().is_some_and(|d| d.id == t.input.doc))
        })
    }

    /// Any stale insert/edit draft stays visible and copyable in the same
    /// active document with commit disabled. It never becomes authority for
    /// mutating the replacement source.
    pub(crate) fn stale_insert_form(&self, serial: u64) -> bool {
        self.formatting.insert.dialog.as_ref().is_some_and(|d| d.serial == serial && !d.current(self))
    }

    #[cfg(test)]
    pub(crate) fn stale_live_image_form(&self, serial: u64) -> bool {
        self.formatting.insert.dialog.as_ref().is_some_and(|d| d.serial == serial && d.live_image.is_some() && !d.current(self))
    }
    pub(crate) fn begin_live_image_form(&mut self,image:ImageTarget,tx:&mut Tx){
        if !self.live_image_command_context(){return}
        let Some(doc)=self.active_doc().filter(|d|image.current(d))else{return};
        let Some(object)=image.image(doc)else{return};
        let Some(target)=self.source_selection_stamp()else{return};
        let label=TextEdit::new(&object.alt).with_input_budget(InputBudget::chars(1024));
        let destination=TextEdit::new(&object.destination).with_input_budget(InputBudget::chars(2048));
        let mut dialog=InsertDialog{serial:0,kind:Kind::Image,target,source_identity:doc.preview_identity(),model_id:doc.editor().model_id(),path:doc.path.clone(),slash:None,live_image:Some(image)};
        #[cfg(feature = "table-structure-edit")]
        self.dismiss_table_edit();
        let form=&mut self.formatting.insert;
        form.next=form.next.wrapping_add(1);form.picker_generation=form.picker_generation.wrapping_add(1);dialog.serial=form.next;
        let serial = dialog.serial;
        form.label=label;form.destination=destination;form.error=None;form.external_image=None;form.auto_label=None;form.dialog=Some(dialog);
        self.formatting.menu=None;self.formatting.notice=None;
        self.modal_note_open(ModalKind::EditImage, serial, "format-insert-label");
        tx.focus("format-insert-label", false);
    }
    pub(crate) fn dismiss_source_insert(&mut self) {
        self.dismiss_live_body_draft();
        self.open_picker_pending.cancel_insert();
        let form = &mut self.formatting.insert;
        if form.dialog.take().is_some() {
            form.picker_generation = form.picker_generation.wrapping_add(1);
            form.label = TextEdit::default();
            form.destination = TextEdit::default();
            form.error = None;
            form.external_image = None;
            form.auto_label = None;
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
            model_id: editor.model_id(), path: doc.path.clone(), slash,live_image:None,
        };
        #[cfg(feature = "table-structure-edit")]
        self.dismiss_table_edit();
        let form = &mut self.formatting.insert;
        form.next = form.next.wrapping_add(1);
        form.picker_generation = form.picker_generation.wrapping_add(1);
        dialog.serial = form.next;
        form.label = label;
        form.destination = TextEdit::new("").with_input_budget(InputBudget::chars(2048));
        form.error = None;
        form.external_image = None;
        form.auto_label = None;
        let serial = dialog.serial;
        let modal_kind = dialog.modal_kind();
        form.dialog = Some(dialog);
        self.formatting.notice = None;
        self.modal_note_open(modal_kind, serial, "format-insert-label");
        tx.focus("format-insert-label", false);
    }

    pub(crate) fn cancel_insert(&mut self, serial: u64, tx: &mut Tx) {
        self.cancel_insert_with_reason(serial, ModalCloseReason::CancelButton, tx);
    }

    pub(crate) fn cancel_insert_with_reason(&mut self, serial: u64, reason: ModalCloseReason, tx: &mut Tx) {
        let Some((modal_kind, live_image, stale)) = self
            .formatting
            .insert
            .dialog
            .as_ref()
            .filter(|d| d.serial == serial)
            .map(|d| (d.modal_kind(), d.live_image, !d.current(self)))
        else {
            return;
        };
        let restore = self.insertion_dialog().is_some()
            && self.active_doc().is_some_and(|d| d.editable() && d.mode.editor());
        if let Some(target) = live_image {
            image_diag::command(target, image_diag::Command::Cancel, image_diag::Outcome::Noop, target.revision, std::time::Instant::now());
        }
        let effective_reason = if stale && matches!(reason, ModalCloseReason::CancelButton) {
            ModalCloseReason::StaleDismiss
        } else {
            reason
        };
        self.dismiss_source_insert();
        self.modal_note_close(modal_kind, effective_reason, if restore { "input" } else { "none" });
        if restore { tx.focus("input", false); }
    }

    pub(crate) fn insert_template(&mut self,target:Target,kind:insert::BlockTemplate,tx:&mut Tx){
        self.formatting.menu=None;
        if self.format_target()!=Some(target){return}
        let doc=self.active_doc().expect("verified editor");
        let editor=doc.editor();
        if doc.disk_changed{self.formatting.notice=Some((target.id,"Resolve this document's disk change before inserting."));tx.focus("input",false);return}
        if editor.is_secure()||editor.is_rich(){return}
        if doc.mode==crate::workspace::Mode::Live {
            let class=match kind {
                insert::BlockTemplate::Math=>Some(nomder_core::live_edit::BodyClass::Math),
                insert::BlockTemplate::Mermaid=>Some(nomder_core::live_edit::BodyClass::Mermaid),
                _=>None,
            };
            if let Some(class)=class{self.begin_live_body_insert(class,tx);return}
        }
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
        if self.formatting.insert.dialog.as_ref().is_some_and(|d|d.serial==serial&&d.live_image.is_some()){
            self.submit_live_image_form(serial,tx);return
        }
        let Some((modal_kind, is_current)) = self
            .insertion_dialog()
            .filter(|d| d.serial == serial)
            .map(|d| (d.modal_kind(), d.current(self)))
        else {
            return;
        };
        if !is_current {
            self.modal_note_stale(modal_kind, serial, true);
            self.formatting.insert.error = Some(
                "The document changed. Copy your draft if needed, cancel, then reopen the dialog.".into(),
            );
            return;
        }
        if !self.format_surface() { return; }
        let Some(dialog) = self.insertion_dialog().filter(|d| d.serial == serial) else { return };
        let form = &self.formatting.insert;
        if form.label.is_composing() || form.destination.is_composing() {
            self.formatting.insert.error = Some("Finish text composition before inserting.".into());
            return;
        }
        let target = self.source_selection_stamp().expect("verified source draft");
        let kind = dialog.kind;
        let staged = (kind == Kind::Image)
            .then(|| form.external_image.as_ref())
            .flatten()
            .filter(|staged| staged.shown == form.destination.text)
            .map(|staged| staged.source.clone());
        if let Some(source) = staged {
            self.submit_staged_image(serial, source, target, tx);
            return;
        }
        let parsed = if kind == Kind::Link {
            Destination::parse_link(&form.destination.text)
        } else {
            Destination::parse(&form.destination.text)
        };
        let destination = match parsed {
            Ok(value) => value,
            Err(error) => { self.formatting.insert.error = Some(message(error).into()); return; }
        };
        if let Some(local) = destination.local()
            && let Err(error) = local_file(dialog.path.as_deref(), local, kind)
        {
            self.formatting.insert.error = Some(error.into());
            return;
        }
        let patch = match self.plan_reference(dialog.slash, target.caret, kind, &destination) {
            Ok(plan) => plan,
            Err(error) => { self.formatting.insert.error = Some(message(error).into()); return; }
        };
        // Nothing above opens a URL, fetches an image, imports a file or writes
        // source. Existing preview policy still applies once the user inserts.
        if !self.embedded_safe_format_patch(&patch){
            self.formatting.insert.error=Some("This command would change an embedded image or formula boundary. Use Source; your Markdown is unchanged.".into());return
        }
        self.dismiss_source_insert();
        self.modal_note_close(modal_kind, ModalCloseReason::Confirm, "input");
        self.apply_format_patch(target, patch, tx);
    }

    fn submit_live_image_form(&mut self,serial:u64,tx:&mut Tx){
        use image_diag::{Command,Outcome};
        let start=std::time::Instant::now();
        let Some(dialog)=self.formatting.insert.dialog.as_ref().filter(|d|d.serial==serial)else{return};
        let Some(target)=dialog.live_image else{return};
        let refusal=|s:&mut State,outcome:Outcome,reason:&str|{
            image_diag::command(target,Command::Edit,outcome,target.revision,start);
            s.formatting.insert.error=Some(reason.into());
        };
        if !dialog.current(self){
            self.modal_note_stale(ModalKind::EditImage, serial, true);
            refusal(self,Outcome::Stale,"The document changed. Copy your draft if needed, cancel, then reopen the image.");return
        }
        let form=&self.formatting.insert;
        if form.label.is_composing()||form.destination.is_composing(){
            refusal(self,Outcome::Guarded,"Finish text composition before applying.");return
        }
        let Some(object)=self.active_doc().and_then(|d|target.image(d))else{return};
        let (alt,dest)=(form.label.text.clone(),form.destination.text.clone());
        // Existing blocked/missing destination is preserved verbatim when only
        // alt changes. A new destination must pass current insertion policy.
        if dest!=object.destination{
            let checked=match Destination::parse(&dest){
                Ok(value)=>value,Err(e)=>{refusal(self,Outcome::Structural,message(e));return}
            };
            if let Some(local)=checked.local()&&let Err(e)=local_file(dialog.path.as_deref(),local,Kind::Image){
                refusal(self,Outcome::Structural,e);return
            }
        }
        match self.apply_live_image_edit(target,&alt,&dest,tx){
            Ok(_)=>{
                self.dismiss_source_insert();
                self.modal_note_close(ModalKind::EditImage, ModalCloseReason::Confirm, "input");
                tx.focus("input",false);
            }
            Err(_)=>self.formatting.insert.error=Some("This image change cannot be applied safely. Your Markdown is unchanged.".into()),
        }
    }

    fn plan_reference(
        &self,
        slash: Option<Slot>,
        caret: [usize; 2],
        kind: Kind,
        destination: &Destination,
    ) -> Result<nomder_core::formatting::Patch, Error> {
        let form = &self.formatting.insert;
        let editor = self.active_doc().expect("verified editor").editor();
        if let Some(slot) = slash {
            slot.source_without_slash(&editor.text).ok_or(Error::Context).and_then(|plain| {
                insert::reference(&plain, [slot.byte; 2], kind, &form.label.text, destination)
                    .and_then(|patch| slot.replacing_slash(patch).ok_or(Error::Context))
            })
        } else if kind==Kind::Image&&self.active_doc().is_some_and(|d|d.mode==crate::workspace::Mode::Live){
            insert::live_image_reference(&editor.text,caret,&form.label.text,destination)
        } else {
            insert::reference(&editor.text, caret, kind, &form.label.text, destination)
        }
    }

    /// Insert image with an external file staged: prove the insertion first, then
    /// copy the file into `<doc_dir>/assets/` (never overwriting) and insert the
    /// actual stored relative path as one undoable edit.
    fn submit_staged_image(&mut self, serial: u64, source: PathBuf, target: Target, tx: &mut Tx) {
        let Some(dialog) = self.insertion_dialog().filter(|d| d.serial == serial) else { return };
        let slash = dialog.slash;
        let shown = self.formatting.insert.destination.text.clone();
        let preview = match Destination::parse(&shown) {
            Ok(value) => value,
            Err(error) => { self.formatting.insert.error = Some(message(error).into()); return; }
        };
        // Nothing is written to disk if the caret context or label is invalid.
        let preflight=match self.plan_reference(slash,target.caret,Kind::Image,&preview){
            Ok(plan)=>plan,Err(error)=>{self.formatting.insert.error=Some(message(error).into());return;}
        };
        if !self.embedded_safe_format_patch(&preflight){
            self.formatting.insert.error=Some("This command would change an embedded image or formula boundary. Use Source; your Markdown is unchanged.".into());return
        }
        let Some(dir) = dialog.path.as_deref().and_then(Path::parent).map(Path::to_owned) else {
            self.formatting.insert.error = Some("Save this document first to use a local file.".into());
            return;
        };
        let relative = match super::super::image_assets::store_dropped_image(&dir, &source) {
            Ok(relative) => relative,
            Err(error) => {
                self.formatting.insert.error = Some(format!("Could not copy the image to assets: {error}"));
                return;
            }
        };
        let planned = Destination::parse(&relative)
            .map_err(message)
            .and_then(|destination| self.plan_reference(slash, target.caret, Kind::Image, &destination).map_err(message));
        let patch = match planned {
            Ok(plan) => plan,
            Err(error) => {
                // The copy exists but is not linked; report it instead of editing.
                self.formatting.insert.destination =
                    TextEdit::new(relative.clone()).with_input_budget(InputBudget::chars(2048));
                self.formatting.insert.external_image = None;
                self.formatting.insert.error =
                    Some(format!("The image was copied to {relative}, but it could not be inserted: {error}"));
                return;
            }
        };
        if !self.embedded_safe_format_patch(&patch){
            self.formatting.insert.destination=TextEdit::new(relative).with_input_budget(InputBudget::chars(2048));
            self.formatting.insert.external_image=None;
            self.formatting.insert.error=Some("Image was copied, but a protected image or formula boundary would change. Your Markdown is unchanged.".into());return
        }
        self.dismiss_source_insert();
        self.modal_note_close(ModalKind::InsertImage, ModalCloseReason::Confirm, "input");
        self.apply_format_patch(target, patch, tx);
    }

    pub(crate) fn browse_insert_file(&mut self, serial: u64, tx: &mut Tx) {
        if !self.format_surface() { return; }
        let Some(dialog) = self.insertion_dialog().filter(|d| d.serial == serial && !d.editing_live_image() && d.current(self)) else { return };
        let Some(base) = dialog.path.as_deref().and_then(Path::parent).map(Path::to_owned) else { return };
        let kind = dialog.kind;
        let filters = match kind {
            Kind::Link => vec![],
            Kind::Image => vec![("Images".into(), ["png","jpg","jpeg","gif","webp","svg"].map(String::from).to_vec())],
        };
        let form = &mut self.formatting.insert;
        form.picker_generation = form.picker_generation.wrapping_add(1);
        let picker_gen = form.picker_generation;
        let destination = self.formatting.insert.destination.text.clone();
        self.open_picker_pending.issue_insert(serial, picker_gen, destination);
        tx.open_file(FileDialogOptions {
            directory: Some(base), title: "Choose a local file".into(), add_to_recent: false,
            filters, ..Default::default()
        }, move |s: &mut State, result, _tx| {
            s.apply_insert_file_picker_result(serial, picker_gen, kind, result.map_err(|_| ()));
        });
    }

    /// Apply an asynchronous file-picker receipt only when it matches the
    /// active modal serial, latest picker generation, and an unbroken,
    /// non-stale target document revision (#118). Stale drafts remain untouched
    /// for Copy/Cancel recovery.
    pub(crate) fn apply_insert_file_picker_result(
        &mut self,
        serial: u64,
        picker_gen: u64,
        kind: Kind,
        result: Result<Option<PathBuf>, ()>,
    ) {
        use super::super::picker_receipt::{PickerReceipt, PickerRoute};
        if self.formatting.insert.picker_generation != picker_gen {
            // Keep the previous behavior: an older generation never clears a
            // newer outstanding picker, and never reaches the receipt slot.
            let _ = self.open_picker_pending.consume_insert(picker_gen, self.formatting.insert.picker_generation, None);
            return;
        }
        let current = self.insertion_dialog()
            .filter(|d| d.serial == serial && !d.editing_live_image() && d.current(self))
            .map(|_| PickerRoute::Insert {
                serial,
                generation: picker_gen,
                destination: self.formatting.insert.destination.text.clone(),
            });
        // Consume before any field, staging or asset effect. A matching reply
        // is consumed even when its owner changed, so a duplicate cannot apply.
        if self.open_picker_pending.consume_insert(picker_gen, picker_gen, current) != PickerReceipt::Accepted {
            return;
        }
        let Some(d) = self.insertion_dialog().filter(|d| d.serial == serial && !d.editing_live_image() && d.current(self)) else { return };
        let Some(base) = d.path.as_deref().and_then(Path::parent) else { return };
        let mut chosen_image = None;
        let form_error;
        let mut staged = None;
        let plan = match result {
            Ok(Some(chosen)) if kind == Kind::Image => {
                chosen_image = Some(chosen.clone());
                match picker_path(base, &chosen) {
                    Ok(relative) => local_file(d.path.as_deref(), &relative, kind).map(|()| relative),
                    Err(outside) => {
                        if outside_document_folder(base, &chosen) {
                            match super::super::image_assets::planned_asset_destination(base, &chosen) {
                                Ok(shown) => {
                                    staged = Some(StagedImage { source: chosen.clone(), shown: shown.clone() });
                                    Ok(shown)
                                }
                                Err(error) => Err(error),
                            }
                        } else {
                            Err(outside)
                        }
                    }
                }
            }
            Ok(Some(chosen)) => picker_path(base, &chosen)
                .and_then(|relative| local_file(d.path.as_deref(), &relative, kind).map(|()| relative)),
            Ok(None) => return,
            Err(()) => Err("Could not open the file picker. You can type a relative path instead."),
        };
        form_error = plan.as_ref().err().copied();
        let form = &mut self.formatting.insert;
        match plan {
            Ok(relative) => {
                form.destination = TextEdit::new(relative).with_input_budget(InputBudget::chars(2048));
                form.error = None;
                form.external_image = staged;
                if let Some(chosen) = chosen_image {
                    let auto = super::super::image_assets::default_image_alt(&chosen);
                    let current = form.label.text.as_str();
                    if current.is_empty() || form.auto_label.as_deref() == Some(current) {
                        form.label = TextEdit::new(auto.clone()).with_input_budget(InputBudget::chars(1024));
                        form.auto_label = Some(auto);
                    }
                }
            }
            Err(_) => {
                form.error = form_error.map(str::to_owned);
                form.external_image = None;
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn insert_picker_generation(&self) -> u64 {
        self.formatting.insert.picker_generation
    }

    pub(super) fn insert_notice(&mut self, id: u64, error: Error, tx: &mut Tx) {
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

/// True when `chosen` exists and resolves outside the document folder.
fn outside_document_folder(base: &Path, chosen: &Path) -> bool {
    let (Ok(base_real), Ok(chosen_real)) = (base.canonicalize(), chosen.canonicalize()) else {
        return false;
    };
    if chosen_real.starts_with(&base_real) {
        return false;
    }
    // An entry that itself lives inside the document folder but resolves outside
    // is a symlink escape; keep rejecting it instead of copying its target.
    let entry_dir = chosen
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map_or_else(|| std::env::current_dir().ok(), |p| p.canonicalize().ok());
    !entry_dir.is_some_and(|dir| dir.starts_with(&base_real))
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
