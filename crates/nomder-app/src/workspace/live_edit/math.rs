//! Standalone formulas use the same single canonical Live transaction.  The
//! explicit native TeX field is a private draft, never a secondary document.
use super::{InputTarget,State,Document,AnchorPermission};
use super::math_diag::{self,Command,Outcome};
use nomder_core::live_edit::{MathObject,Refusal,MAX_MATH_BODY};
use rune::{TextEdit,InputBudget,Tx};
use std::time::Instant;

#[derive(Clone,Copy,PartialEq,Eq)]
pub(crate) struct MathTarget{
    pub(crate) input:InputTarget,
    pub(crate) start:usize,
    pub(crate) model:u64,
    pub(crate) revision:u64,
}
impl MathTarget{
    pub(crate) fn bind(d:&Document,m:&MathObject)->Option<Self>{
        let l=d.live.as_ref()?;
        if !l.current(d.editor())||l.view.math(m.source.start)!=Some(m){return None}
        Some(Self{input:InputTarget::bind(d)?,start:m.source.start,model:d.editor().model_id(),revision:d.editor().content_revision()})
    }
    fn object<'a>(self,d:&'a Document)->Option<&'a MathObject>{
        if !d.editable()||!self.input.matches(d)||d.editor().model_id()!=self.model||d.editor().content_revision()!=self.revision{return None}
        let l=d.live.as_ref()?;
        if !l.current(d.editor())||l.field_revision!=l.field.content_revision()||l.field.text!=l.view.visible{return None}
        l.view.math(self.start)
    }
    fn current(self,d:&Document)->bool{self.object(d).is_some()&&writable(d)}
    fn log(self,c:Command,o:Outcome,after:u64,t:Instant){math_diag::command(self.model,self.revision,self.start,c,o,after,t)}
}
fn writable(d:&Document)->bool{
    d.editable()&&!d.disk_changed&&!d.live_guarded()
        &&d.live.as_ref().is_some_and(|l|l.cell.is_none()&&!l.field.has_extra_carets())
        &&!d.editor().is_composing()&&!d.editor().has_extra_carets()
}
#[derive(Clone,Copy)]
enum Origin{Edit(MathTarget),Insert{target:InputTarget,model:u64,revision:u64,caret:usize}}
impl Origin{
    fn doc(self)->u64{match self{Self::Edit(t)=>t.input.doc,Self::Insert{target,..}=>target.doc}}
    fn model(self)->u64{match self{Self::Edit(t)=>t.model,Self::Insert{model,..}=>model}}
    fn rev(self)->u64{match self{Self::Edit(t)=>t.revision,Self::Insert{revision,..}=>revision}}
    fn offset(self)->usize{match self{Self::Edit(t)=>t.start,Self::Insert{caret,..}=>caret}}
    fn command(self)->Command{match self{Self::Edit(_)=>Command::Edit,Self::Insert{..}=>Command::Insert}}
    fn log(self,c:Command,o:Outcome,after:u64,t:Instant){math_diag::command(self.model(),self.rev(),self.offset(),c,o,after,t)}
    fn current(self,d:&Document,before:(usize,usize))->bool{
        if !writable(d)||d.id!=self.doc()||(d.editor().anchor,d.editor().focus)!=before{return false}
        match self{
            Self::Edit(t)=>t.current(d),
            Self::Insert{target,model,revision,caret}=>target.matches(d)&&d.editor().model_id()==model&&d.editor().content_revision()==revision
                &&before==(caret,caret)&&d.mapped_live_selection(),
        }
    }
}
pub(crate) struct MathDraft{
    pub(crate) serial:u64,
    pub(crate) body:TextEdit,
    pub(crate) error:Option<&'static str>,
    origin:Origin,
    before:(usize,usize),
}
impl MathDraft{
    pub(crate) fn inserting(&self)->bool{matches!(self.origin,Origin::Insert{..})}
    pub(crate) fn multiline(&self,state:&State)->bool{
        match self.origin{
            Origin::Insert{..}=>true,
            Origin::Edit(t)=>state.active_doc().and_then(|d|t.object(d)).is_none_or(|m|m.kind.multiline())
        }
    }
    fn current(&self,state:&State)->bool{
        state.active_doc().is_some_and(|d|self.origin.current(d,self.before))
    }
}
#[derive(Default)]
pub(crate) struct MathDraftState{active:Option<MathDraft>,next:u64}

impl State{
    pub(crate) fn math_draft(&self)->Option<&MathDraft>{
        self.formatting.math.active.as_ref().filter(|draft|self.active_id()==Some(draft.origin.doc()))
    }
    pub(crate) fn stale_math_draft(&self,serial:u64)->bool{
        self.math_draft().is_some_and(|d|d.serial==serial&&!d.current(self))
    }
    pub(crate) fn math_draft_input(&mut self,serial:u64)->Option<&mut TextEdit>{
        let active=self.active_id();
        // A stale draft is still editable/copyable but can never write source.
        self.formatting.math.active.as_mut().filter(|d|d.serial==serial&&active==Some(d.origin.doc())).map(|d|&mut d.body)
    }
    pub(crate) fn dismiss_live_math_draft(&mut self){self.formatting.math.active=None;}
    fn open_formula_draft(&mut self,origin:Origin,body:String,before:(usize,usize),tx:&mut Tx){
        let form=&mut self.formatting.math;
        form.next=form.next.wrapping_add(1);
        let mut draft=TextEdit::new(&body).with_input_budget(InputBudget::chars(MAX_MATH_BODY*4));
        if matches!(origin,Origin::Insert{..}){draft.set_selection(0,body.len());}
        form.active=Some(MathDraft{serial:form.next,body:draft,error:None,origin,before});
        self.formatting.menu=None;self.formatting.notice=None;
        tx.focus("live-math-draft-body",false);
    }
    fn prepare_formula_command(&mut self,t:MathTarget,c:Command,tx:&mut Tx)->bool{
        let now=Instant::now();
        let Some(d)=self.active_doc().filter(|d|t.object(d).is_some())else{t.log(c,Outcome::Stale,t.revision,now);return false};
        if !self.live_image_command_context()||d.disk_changed||d.live_guarded()||d.editor().is_composing(){
            let outcome=if d.disk_changed{Outcome::Conflict}else{Outcome::Guarded};
            self.status="Finish current input or resolve the disk change before editing this formula.".into();
            t.log(c,outcome,t.revision,now);return false
        }
        if d.live.as_ref().is_some_and(|l|l.cell.is_some()){self.leave_live_cell(t.input,None,tx);}
        let valid=self.active_doc().is_some_and(|d|t.current(d));
        if !valid{t.log(c,Outcome::Stale,t.revision,now)}
        valid
    }
    pub(crate) fn begin_live_math_edit(&mut self,t:MathTarget,tx:&mut Tx){
        if !self.prepare_formula_command(t,Command::Open,tx){return}
        let Some(d)=self.active_doc().filter(|d|t.current(d))else{return};
        let Some(m)=t.object(d)else{return};
        let before=(d.editor().anchor,d.editor().focus);
        let body=m.body_text().to_owned();
        #[cfg(feature="table-structure-edit")]
        self.dismiss_table_edit();
        self.open_formula_draft(Origin::Edit(t),body,before,tx);
        t.log(Command::Open,Outcome::Accepted,t.revision,Instant::now());
    }
    pub(crate) fn begin_live_math_insert(&mut self,tx:&mut Tx){
        let now=Instant::now();
        if !self.live_image_command_context(){return}
        let Some(d)=self.active_doc().filter(|d|writable(d)&&d.mapped_live_selection())else{return};
        let Some(l)=d.live.as_ref()else{return};
        let Some(target)=InputTarget::bind(d)else{return};
        let before=(d.editor().anchor,d.editor().focus);
        let origin=Origin::Insert{target,model:d.editor().model_id(),revision:d.editor().content_revision(),caret:before.0};
        if let Err(e)=l.view.plan_math_insert(&d.editor().text,before,"x^2"){
            origin.log(Command::BeginInsert,Outcome::from(&e),origin.rev(),now);
            self.formatting.notice=Some((origin.doc(),"Place one caret on an empty top-level line to insert a formula."));
            tx.focus("input",false);return
        }
        #[cfg(feature="table-structure-edit")]
        self.dismiss_table_edit();
        self.open_formula_draft(origin,"x^2".to_owned(),before,tx);
        origin.log(Command::BeginInsert,Outcome::Accepted,origin.rev(),now);
    }
    pub(crate) fn cancel_live_math(&mut self,serial:u64,tx:&mut Tx){
        let Some(d)=self.math_draft().filter(|d|d.serial==serial)else{return};
        let origin=d.origin;
        origin.log(Command::Cancel,Outcome::Accepted,origin.rev(),Instant::now());
        self.dismiss_live_math_draft();tx.focus("input",false);
    }
    pub(crate) fn submit_live_math(&mut self,serial:u64,tx:&mut Tx){
        let now=Instant::now();
        let Some(form)=self.math_draft().filter(|d|d.serial==serial)else{return};
        let origin=form.origin;let before=form.before;
        let refusal=|s:&mut State,outcome:Outcome,msg:&'static str|{
            origin.log(origin.command(),outcome,origin.rev(),now);
            if let Some(d)=s.formatting.math.active.as_mut().filter(|d|d.serial==serial){d.error=Some(msg)}
        };
        if !form.current(self){
            refusal(self,Outcome::Stale,"The document changed. Copy your draft, cancel, then reopen the formula.");return
        }
        if form.body.is_composing(){refusal(self,Outcome::Guarded,"Finish text composition before applying.");return}
        let body=form.body.text.clone();
        match self.apply_formula(origin,before,&body,false,tx){
            Ok(_)=>{self.dismiss_live_math_draft();tx.focus("input",false);}
            Err(e)=>{
                let msg=if e==Refusal::Limit{"The formula or document is too large. Your Markdown is unchanged."}
                    else{"This formula boundary cannot be edited safely. Use nonempty TeX without changing its delimiter or open in Source. Your Markdown is unchanged."};
                if let Some(d)=self.formatting.math.active.as_mut().filter(|d|d.serial==serial){d.error=Some(msg)}
            },
        }
    }
    pub(crate) fn open_live_math_source(&mut self,t:MathTarget,tx:&mut Tx){
        if !self.prepare_formula_command(t,Command::Source,tx){return}
        if let Some(d)=self.active_doc_mut().filter(|d|t.current(d)){
            let span=t.object(d).expect("certified formula").source.clone();
            d.editor_mut().set_selection(span.start,span.end);
        }
        t.log(Command::Source,Outcome::Accepted,t.revision,Instant::now());self.open_in_source(tx);
    }
    pub(crate) fn remove_live_math(&mut self,t:MathTarget,tx:&mut Tx){
        if !self.prepare_formula_command(t,Command::Remove,tx){return}
        let Some(d)=self.active_doc().filter(|d|t.current(d))else{return};
        let before=(d.editor().anchor,d.editor().focus);
        if self.apply_formula(Origin::Edit(t),before,"",true,tx).is_err(){
            self.status="Cannot remove this formula safely. Your Markdown is unchanged.".into();
        }
    }
    fn apply_formula(&mut self,origin:Origin,before:(usize,usize),body:&str,remove:bool,tx:&mut Tx)->Result<bool,Refusal>{
        let now=Instant::now();let cmd=if remove{Command::Remove}else{origin.command()};
        let Some(d)=self.active_doc_mut().filter(|d|origin.current(d,before))else{
            origin.log(cmd,Outcome::Stale,origin.rev(),now);return Err(Refusal::Stale)
        };
        let mut l=d.live.take().ok_or(Refusal::Stale)?;
        let raw=&d.editor().text;
        let plan=match origin{
            Origin::Edit(t) if remove=>l.view.plan_math_remove(raw,t.start,before).map(Some),
            Origin::Edit(t)=>l.view.plan_math_edit(raw,t.start,before,body),
            Origin::Insert{..} if !remove=>l.view.plan_math_insert(raw,before,body).map(Some),
            _=>Err(Refusal::Structural),
        };
        let result=match plan{
            Ok(None)=>Ok(false),
            Ok(Some(change))=>{
                let permit=if remove{AnchorPermission::Mapped}else{AnchorPermission::Math(change.source_after.0)};
                if l.apply_certified_source(d.editor_mut(),change,permit){Ok(true)}else{Err(Refusal::Stale)}
            }
            Err(e)=>Err(e),
        };
        let after=d.editor().content_revision();
        if result==Ok(true){l.rows.invalidate();math_diag::projection(&l.view,origin.model(),after,now);}
        d.live=Some(l);
        let outcome=match &result{Ok(true)=>Outcome::Accepted,Ok(false)=>Outcome::Noop,Err(e)=>Outcome::from(e)};
        origin.log(cmd,outcome,after,now);
        if result==Ok(true){tx.instant();self.status.clear();self.note_source_change(origin.doc(),tx);tx.focus("input",false);}
        result
    }
}
