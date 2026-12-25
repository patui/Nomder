//! A single private native draft for any certified editable-source body.
//! The canonical document remains the only persistent save/history/undo owner.
use super::{diagram_diag, math_diag::{self, Command, Outcome}, AnchorPermission, Document, InputTarget, State};
use nomder_core::live_edit::{BodyClass, DiagramObject, MathObject, Refusal, MAX_DIAGRAM_BODY, MAX_MATH_BODY};
use rune::{InputBudget, TextEdit, Tx};
use std::{ops::Range, time::Instant};

pub(crate) type MathTarget = BodyTarget;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct BodyTarget {
    pub(crate) input: InputTarget,
    pub(crate) start: usize,
    pub(crate) model: u64,
    pub(crate) revision: u64,
    pub(crate) class: BodyClass,
}

enum BodyRef<'a> {
    Math(&'a MathObject),
    Mermaid(&'a DiagramObject),
}
impl BodyRef<'_> {
    fn source(&self) -> &Range<usize> {
        match self {
            Self::Math(m) => &m.source,
            Self::Mermaid(m) => &m.source,
        }
    }
    fn body_text(&self) -> &str {
        match self {
            Self::Math(m) => m.body_text(),
            Self::Mermaid(m) => m.body_text(),
        }
    }
    fn multiline(&self) -> bool {
        match self {
            Self::Math(m) => m.kind.multiline(),
            Self::Mermaid(_) => true,
        }
    }
}

impl BodyTarget {
    fn attach(d: &Document, start: usize, class: BodyClass) -> Option<Self> {
        let l = d.live.as_ref()?;
        if !l.current(d.editor()) {
            return None;
        }
        Some(Self {
            input: InputTarget::bind(d)?,
            start,
            model: d.editor().model_id(),
            revision: d.editor().content_revision(),
            class,
        })
    }

    /// Retain the old MathTarget::bind entry for its certified source.
    pub(crate) fn bind(d: &Document, m: &MathObject) -> Option<Self> {
        if d.live.as_ref()?.view.math(m.source.start) != Some(m) { return None; }
        Self::attach(d, m.source.start, BodyClass::Math)
    }

    pub(crate) fn bind_diagram(d: &Document, m: &DiagramObject) -> Option<Self> {
        if d.live.as_ref()?.view.diagram(m.source.start) != Some(m) { return None; }
        Self::attach(d, m.source.start, BodyClass::Mermaid)
    }

    fn object(self, d: &Document) -> Option<BodyRef<'_>> {
        if !d.editable()
            || !self.input.matches(d)
            || d.editor().model_id() != self.model
            || d.editor().content_revision() != self.revision
        {
            return None;
        }
        let l = d.live.as_ref()?;
        if !l.current(d.editor())
            || l.field_revision != l.field.content_revision()
            || l.field.text != l.view.visible
        {
            return None;
        }
        match self.class {
            BodyClass::Math => l.view.math(self.start).map(BodyRef::Math),
            BodyClass::Mermaid => l.view.diagram(self.start).map(BodyRef::Mermaid),
        }
    }
    fn current(self, d: &Document) -> bool { self.object(d).is_some() && writable(d) }
    fn log(self, c: Command, o: Outcome, after: u64, t: Instant) {
        log(self.class, self.model, self.revision, self.start, c, o, after, t)
    }
}

fn writable(d: &Document) -> bool {
    d.editable() && !d.disk_changed && !d.live_guarded()
        && d.live.as_ref().is_some_and(|l| l.cell.is_none() && !l.field.has_extra_carets())
        && !d.editor().is_composing() && !d.editor().has_extra_carets()
}

pub(crate) fn draft_body_key(class: BodyClass) -> &'static str {
    match class {
        BodyClass::Math => "live-math-draft-body",
        BodyClass::Mermaid => "live-mermaid-draft-body",
    }
}

fn default_body(class: BodyClass) -> &'static str {
    match class {
        BodyClass::Math => "x^2",
        BodyClass::Mermaid => "flowchart TD\n  A[Start] --> B[End]",
    }
}

fn log(class: BodyClass, model: u64, rev: u64, offset: usize, c: Command, o: Outcome, after: u64, t: Instant) {
    match class {
        BodyClass::Math => math_diag::command(model, rev, offset, c, o, after, t),
        BodyClass::Mermaid => diagram_diag::command(model, rev, offset, c, o, after, t),
    }
}

#[derive(Clone, Copy)]
enum Origin {
    Edit(BodyTarget),
    Insert { target: InputTarget, model: u64, revision: u64, caret: usize, class: BodyClass },
}
impl Origin {
    fn doc(self) -> u64 { match self { Self::Edit(t)=>t.input.doc, Self::Insert{target,..}=>target.doc } }
    fn model(self) -> u64 { match self { Self::Edit(t)=>t.model, Self::Insert{model,..}=>model } }
    fn rev(self) -> u64 { match self { Self::Edit(t)=>t.revision, Self::Insert{revision,..}=>revision } }
    fn offset(self) -> usize { match self { Self::Edit(t)=>t.start, Self::Insert{caret,..}=>caret } }
    fn class(self) -> BodyClass { match self { Self::Edit(t)=>t.class, Self::Insert{class,..}=>class } }
    fn command(self) -> Command { match self { Self::Edit(_)=>Command::Edit, Self::Insert{..}=>Command::Insert } }
    fn log(self, c: Command, o: Outcome, after: u64, t: Instant) {
        log(self.class(), self.model(), self.rev(), self.offset(), c, o, after, t)
    }
    fn current(self, d: &Document, before: (usize, usize)) -> bool {
        if !writable(d) || d.id!=self.doc() || (d.editor().anchor,d.editor().focus)!=before {
            return false;
        }
        match self {
            Self::Edit(t) => t.current(d),
            Self::Insert{target,model,revision,caret,..} => target.matches(d)
                && d.editor().model_id()==model && d.editor().content_revision()==revision
                && before==(caret,caret) && d.mapped_live_selection(),
        }
    }
}

pub(crate) struct BodyDraft {
    pub(crate) serial: u64,
    pub(crate) body: TextEdit,
    pub(crate) error: Option<&'static str>,
    origin: Origin,
    before: (usize, usize),
}
impl BodyDraft {
    pub(crate) fn class(&self) -> BodyClass { self.origin.class() }
    pub(crate) fn inserting(&self) -> bool { matches!(self.origin, Origin::Insert{..}) }
    pub(crate) fn multiline(&self, state: &State) -> bool {
        match self.origin {
            Origin::Insert{..} => true,
            Origin::Edit(t) => state.active_doc().and_then(|d|t.object(d)).is_none_or(|m|m.multiline()),
        }
    }
    fn current(&self, state: &State) -> bool {
        state.active_doc().is_some_and(|d|self.origin.current(d,self.before))
    }
}
#[derive(Default)]
pub(crate) struct BodyDraftState {
    active: Option<BodyDraft>,
    next: u64,
}

impl State {
    pub(crate) fn body_draft(&self) -> Option<&BodyDraft> {
        self.formatting.body_draft.active.as_ref().filter(|d|self.active_id()==Some(d.origin.doc()))
    }
    pub(crate) fn stale_body_draft(&self,serial:u64)->bool {
        self.body_draft().is_some_and(|d|d.serial==serial&&!d.current(self))
    }
    pub(crate) fn body_draft_input(&mut self,serial:u64)->Option<&mut TextEdit> {
        let active=self.active_id();
        // A stale draft remains independently copyable; it can never write source.
        self.formatting.body_draft.active.as_mut().filter(|d|d.serial==serial&&active==Some(d.origin.doc())).map(|d|&mut d.body)
    }
    pub(crate) fn dismiss_live_body_draft(&mut self) { self.formatting.body_draft.active=None; }

    // Preserve the exact old math test entry points; application ownership
    // checks use the shared body_draft above, not a formula-only guard.
    #[cfg(test)]
    pub(crate) fn math_draft(&self)->Option<&BodyDraft>{
        self.body_draft().filter(|d|d.class()==BodyClass::Math)
    }
    #[cfg(test)]
    pub(crate) fn math_draft_input(&mut self,serial:u64)->Option<&mut TextEdit>{
        if self.math_draft().is_none(){return None}
        self.body_draft_input(serial)
    }
    #[cfg(test)]
    pub(crate) fn stale_math_draft(&self,serial:u64)->bool{
        self.math_draft().is_some_and(|d|d.serial==serial&&!d.current(self))
    }
    #[cfg(test)]
    pub(crate) fn submit_live_math(&mut self,serial:u64,tx:&mut Tx){
        if self.math_draft().is_some(){self.submit_live_body(serial,tx)}
    }

    fn open_body_draft(&mut self,origin:Origin,body:String,before:(usize,usize),tx:&mut Tx) {
        let form=&mut self.formatting.body_draft;
        form.next=form.next.wrapping_add(1);
        let limit = match origin.class() { BodyClass::Math=>MAX_MATH_BODY, BodyClass::Mermaid=>MAX_DIAGRAM_BODY };
        let mut draft=TextEdit::new(&body).with_input_budget(InputBudget::chars(limit*4));
        if matches!(origin,Origin::Insert{..}) { draft.set_selection(0,body.len()); }
        form.active=Some(BodyDraft{serial:form.next,body:draft,error:None,origin,before});
        self.formatting.menu=None;self.formatting.notice=None;
        tx.focus(draft_body_key(origin.class()),false);
    }
    fn prepare_body_command(&mut self,t:BodyTarget,c:Command,tx:&mut Tx)->bool {
        let now=Instant::now();
        let Some(d)=self.active_doc().filter(|d|t.object(d).is_some())else{t.log(c,Outcome::Stale,t.revision,now);return false};
        if !self.live_image_command_context() || d.disk_changed || d.live_guarded() || d.editor().is_composing() {
            let outcome=if d.disk_changed{Outcome::Conflict}else{Outcome::Guarded};
            self.status=match t.class{
                BodyClass::Math=>"Finish current input or resolve the disk change before editing this formula.",
                BodyClass::Mermaid=>"Finish current input or resolve the disk change before editing this diagram.",
            }.into();
            t.log(c,outcome,t.revision,now);return false
        }
        if d.live.as_ref().is_some_and(|l|l.cell.is_some()){self.leave_live_cell(t.input,None,tx);}
        let valid=self.active_doc().is_some_and(|d|t.current(d));
        if !valid{t.log(c,Outcome::Stale,t.revision,now)}
        valid
    }

    pub(crate) fn begin_live_body_edit(&mut self,t:BodyTarget,tx:&mut Tx) {
        if !self.prepare_body_command(t,Command::Open,tx){return}
        let Some(d)=self.active_doc().filter(|d|t.current(d))else{return};
        let Some(m)=t.object(d)else{return};
        let before=(d.editor().anchor,d.editor().focus);
        let body=m.body_text().to_owned();
        #[cfg(feature="table-structure-edit")]
        self.dismiss_table_edit();
        self.open_body_draft(Origin::Edit(t),body,before,tx);
        t.log(Command::Open,Outcome::Accepted,t.revision,Instant::now());
    }

    pub(crate) fn begin_live_body_insert(&mut self,class:BodyClass,tx:&mut Tx) {
        let now=Instant::now();
        if !self.live_image_command_context(){return}
        let Some(d)=self.active_doc().filter(|d|writable(d)&&d.mapped_live_selection())else{return};
        let Some(l)=d.live.as_ref()else{return};
        let Some(target)=InputTarget::bind(d)else{return};
        let before=(d.editor().anchor,d.editor().focus);
        let origin=Origin::Insert{target,model:d.editor().model_id(),revision:d.editor().content_revision(),caret:before.0,class};
        let template=default_body(class);
        let proof=match class{
            BodyClass::Math=>l.view.plan_math_insert(&d.editor().text,before,template),
            BodyClass::Mermaid=>l.view.plan_diagram_insert(&d.editor().text,before,template),
        };
        if let Err(e)=proof{
            origin.log(Command::BeginInsert,Outcome::from(&e),origin.rev(),now);
            self.formatting.notice=Some((origin.doc(),match class{
                BodyClass::Math=>"Place one caret on an empty top-level line to insert a formula.",
                BodyClass::Mermaid=>"Place one caret on an empty top-level line to insert a Mermaid diagram.",
            }));
            tx.focus("input",false);return
        }
        #[cfg(feature="table-structure-edit")]
        self.dismiss_table_edit();
        self.open_body_draft(origin,template.to_owned(),before,tx);
        origin.log(Command::BeginInsert,Outcome::Accepted,origin.rev(),now);
    }

    pub(crate) fn cancel_live_body(&mut self,serial:u64,tx:&mut Tx) {
        let Some(d)=self.body_draft().filter(|d|d.serial==serial)else{return};
        let origin=d.origin;
        origin.log(Command::Cancel,Outcome::Accepted,origin.rev(),Instant::now());
        self.dismiss_live_body_draft();tx.focus("input",false);
    }

    pub(crate) fn submit_live_body(&mut self,serial:u64,tx:&mut Tx) {
        let now=Instant::now();
        let Some(form)=self.body_draft().filter(|d|d.serial==serial)else{return};
        let origin=form.origin;let before=form.before;
        let refusal=|s:&mut State,outcome:Outcome,msg:&'static str|{
            origin.log(origin.command(),outcome,origin.rev(),now);
            if let Some(d)=s.formatting.body_draft.active.as_mut().filter(|d|d.serial==serial){d.error=Some(msg)}
        };
        if !form.current(self) {
            refusal(self,Outcome::Stale,match origin.class(){
                BodyClass::Math=>"The document changed. Copy your draft, cancel, then reopen the formula.",
                BodyClass::Mermaid=>"The document changed. Copy your draft, cancel, then reopen the diagram.",
            });return
        }
        if form.body.is_composing(){refusal(self,Outcome::Guarded,"Finish text composition before applying.");return}
        let body=form.body.text.clone();
        match self.apply_body(origin,before,&body,false,tx){
            Ok(_)=>{self.dismiss_live_body_draft();tx.focus("input",false);}
            Err(e)=>{
                let msg=match (origin.class(),e==Refusal::Limit){
                    (BodyClass::Math,true)=>"The formula or document is too large. Your Markdown is unchanged.",
                    (BodyClass::Mermaid,true)=>"The diagram or document is too large. Your Markdown is unchanged.",
                    (BodyClass::Math,false)=>"This formula boundary cannot be edited safely. Use nonempty TeX without changing its delimiter or open in Source. Your Markdown is unchanged.",
                    (BodyClass::Mermaid,false)=>"This diagram boundary cannot be edited safely. Use nonempty Mermaid source without changing its fence or open in Source. Your Markdown is unchanged.",
                };
                if let Some(d)=self.formatting.body_draft.active.as_mut().filter(|d|d.serial==serial){d.error=Some(msg)}
            },
        }
    }

    pub(crate) fn open_live_body_source(&mut self,t:BodyTarget,tx:&mut Tx) {
        if !self.prepare_body_command(t,Command::Source,tx){return}
        if let Some(d)=self.active_doc_mut().filter(|d|t.current(d)){
            let span=t.object(d).expect("certified body object").source().clone();
            d.editor_mut().set_selection(span.start,span.end);
        }
        t.log(Command::Source,Outcome::Accepted,t.revision,Instant::now());self.open_in_source(tx);
    }

    pub(crate) fn remove_live_body(&mut self,t:BodyTarget,tx:&mut Tx) {
        if !self.prepare_body_command(t,Command::Remove,tx){return}
        let Some(d)=self.active_doc().filter(|d|t.current(d))else{return};
        let before=(d.editor().anchor,d.editor().focus);
        if self.apply_body(Origin::Edit(t),before,"",true,tx).is_err(){
            self.status=match t.class{
                BodyClass::Math=>"Cannot remove this formula safely. Your Markdown is unchanged.",
                BodyClass::Mermaid=>"Cannot remove this diagram safely. Your Markdown is unchanged.",
            }.into();
        }
    }

    fn apply_body(&mut self,origin:Origin,before:(usize,usize),body:&str,remove:bool,tx:&mut Tx)->Result<bool,Refusal> {
        let now=Instant::now();let cmd=if remove{Command::Remove}else{origin.command()};
        let Some(d)=self.active_doc_mut().filter(|d|origin.current(d,before))else{
            origin.log(cmd,Outcome::Stale,origin.rev(),now);return Err(Refusal::Stale)
        };
        let mut l=d.live.take().ok_or(Refusal::Stale)?;
        let raw=&d.editor().text;
        let plan=match (origin,origin.class(),remove){
            (Origin::Edit(t),BodyClass::Math,true)=>l.view.plan_math_remove(raw,t.start,before).map(Some),
            (Origin::Edit(t),BodyClass::Math,false)=>l.view.plan_math_edit(raw,t.start,before,body),
            (Origin::Edit(t),BodyClass::Mermaid,true)=>l.view.plan_diagram_remove(raw,t.start,before).map(Some),
            (Origin::Edit(t),BodyClass::Mermaid,false)=>l.view.plan_diagram_edit(raw,t.start,before,body),
            (Origin::Insert{..},BodyClass::Math,false)=>l.view.plan_math_insert(raw,before,body).map(Some),
            (Origin::Insert{..},BodyClass::Mermaid,false)=>l.view.plan_diagram_insert(raw,before,body).map(Some),
            _=>Err(Refusal::Structural),
        };
        let result=match plan{
            Ok(None)=>Ok(false),
            Ok(Some(change))=>{
                let permit=if remove{AnchorPermission::Mapped}else{AnchorPermission::Body(origin.class(),change.source_after.0)};
                if l.apply_certified_source(d.editor_mut(),change,permit){Ok(true)}else{Err(Refusal::Stale)}
            }
            Err(e)=>Err(e),
        };
        let after=d.editor().content_revision();
        if result==Ok(true){
            l.rows.invalidate();
            math_diag::projection(&l.view,origin.model(),after,now);
            diagram_diag::projection(&l.view,origin.model(),after,now);
        }
        d.live=Some(l);
        let outcome=match &result{Ok(true)=>Outcome::Accepted,Ok(false)=>Outcome::Noop,Err(e)=>Outcome::from(e)};
        origin.log(cmd,outcome,after,now);
        if result==Ok(true){tx.instant();self.status.clear();self.note_source_change(origin.doc(),tx);tx.focus("input",false);}
        result
    }
}
