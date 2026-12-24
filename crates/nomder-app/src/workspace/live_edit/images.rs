//! Native picture object commands. The form is a private draft; authorization
//! is tied to the mounted canonical source revision and exact parser object.
use super::{InputTarget,State,Document,AnchorPermission};
use nomder_core::live_edit::{ImageObject,Refusal};
use rune::Tx;
use std::time::Instant;
use super::image_diag::{self,Command,Outcome};

#[derive(Clone,Copy,PartialEq,Eq)]
pub(crate) struct ImageTarget {
    pub(crate) input:InputTarget,
    pub(crate) start:usize,
    pub(crate) model:u64,
    pub(crate) revision:u64,
}
impl ImageTarget {
    pub(crate) fn bind(d:&Document,image:&ImageObject)->Option<Self>{
        let l=d.live.as_ref()?;
        if !l.current(d.editor())||l.view.image(image.source.start)!=Some(image){return None}
        Some(Self{input:InputTarget::bind(d)?,start:image.source.start,model:d.editor().model_id(),revision:d.editor().content_revision()})
    }
    pub(crate) fn image<'a>(self,d:&'a Document)->Option<&'a ImageObject>{
        if !d.editable()||!self.input.matches(d)||d.editor().model_id()!=self.model||d.editor().content_revision()!=self.revision{return None}
        let l=d.live.as_ref()?;
        if !l.current(d.editor())||l.field_revision!=l.field.content_revision()||l.field.text!=l.view.visible{return None}
        l.view.image(self.start)
    }
    pub(crate) fn current(self,d:&Document)->bool{
        self.image(d).is_some()&&d.editable()&&!d.disk_changed&&!d.live_guarded()
            &&d.live.as_ref().is_some_and(|l|l.cell.is_none()&&!l.field.has_extra_carets())
            &&!d.editor().is_composing()&&!d.editor().has_extra_carets()
    }
}
impl State {
    fn prepare_image_command(&mut self,target:ImageTarget,command:Command,tx:&mut Tx)->bool{
        let now=Instant::now();
        let Some(d)=self.active_doc().filter(|d|target.image(d).is_some())else{
            image_diag::command(target,command,Outcome::Stale,target.revision,now);return false
        };
        if !self.live_image_command_context()||!d.editable()||d.disk_changed||d.live_guarded()||d.editor().is_composing(){
            let outcome=if d.disk_changed{Outcome::Conflict}else{Outcome::Guarded};
            self.status="Finish current input or resolve the disk change before editing this image.".into();
            image_diag::command(target,command,outcome,target.revision,now);
            return false
        }
        if d.live.as_ref().is_some_and(|l|l.cell.is_some()){
            // A normal inactive cell may yield focus. Composition and pending
            // recovery were refused above, and no source revision may change.
            self.leave_live_cell(target.input,None,tx);
        }
        let valid=self.active_doc().is_some_and(|d|target.current(d));
        if !valid{image_diag::command(target,command,Outcome::Stale,target.revision,now);}
        valid
    }
    pub(crate) fn begin_live_image_edit(&mut self,target:ImageTarget,tx:&mut Tx){
        if !self.prepare_image_command(target,Command::Open,tx){return}
        self.begin_live_image_form(target,tx);
        image_diag::command(target,Command::Open,Outcome::Accepted,target.revision,Instant::now());
    }
    pub(crate) fn open_live_image_source(&mut self,target:ImageTarget,tx:&mut Tx){
        if !self.prepare_image_command(target,Command::Source,tx){return}
        if let Some(d)=self.active_doc_mut().filter(|d|target.current(d)){
            let span=target.image(d).expect("certified image").source.clone();
            d.editor_mut().set_selection(span.start,span.end);
        }
        image_diag::command(target,Command::Source,Outcome::Accepted,target.revision,Instant::now());
        self.open_in_source(tx);
    }
    pub(crate) fn remove_live_image(&mut self,target:ImageTarget,tx:&mut Tx){
        if !self.prepare_image_command(target,Command::Remove,tx){return}
        if self.apply_live_image_command(target,None,tx).is_err(){
            self.status="Cannot remove this image safely. Your Markdown and image file are unchanged.".into();
        }
    }
    pub(crate) fn apply_live_image_edit(&mut self,target:ImageTarget,alt:&str,dest:&str,tx:&mut Tx)->Result<bool,Refusal>{
        self.apply_live_image_command(target,Some((alt,dest)),tx)
    }
    fn apply_live_image_command(&mut self,target:ImageTarget,edit:Option<(&str,&str)>,tx:&mut Tx)->Result<bool,Refusal>{
        let now=Instant::now();let command=if edit.is_some(){Command::Edit}else{Command::Remove};
        let Some(d)=self.active_doc_mut().filter(|d|target.current(d))else{
            image_diag::command(target,command,Outcome::Stale,target.revision,now);return Err(Refusal::Stale)
        };
        let mut l=d.live.take().ok_or(Refusal::Stale)?;
        let before=(d.editor().anchor,d.editor().focus);
        let plan=if let Some((alt,dest))=edit{l.view.plan_image_edit(&d.editor().text,target.start,before,alt,dest)}
        else{l.view.plan_image_remove(&d.editor().text,target.start,before).map(Some)};
        let result=match plan{
            Ok(None)=>Ok(false),
            Ok(Some(change))=>if l.apply_certified_source(d.editor_mut(),change,AnchorPermission::Image(target.start)){Ok(true)}else{Err(Refusal::Stale)},
            Err(e)=>Err(e),
        };
        let after=d.editor().content_revision();
        if result==Ok(true){l.rows.invalidate();}
        d.live=Some(l);
        let outcome=match &result{Ok(true)=>Outcome::Accepted,Ok(false)=>Outcome::Noop,Err(e)=>Outcome::from(e)};
        image_diag::command(target,command,outcome,after,now);
        if result==Ok(true){
            // The image host topology/geometry changed. Present one coherent
            // layout before new hit tickets and canonical input are available.
            tx.instant();self.status.clear();self.note_source_change(target.input.doc,tx);tx.focus("input",false);
        }
        result
    }
}
