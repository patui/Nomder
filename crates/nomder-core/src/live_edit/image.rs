//! Exact, disposable native image certificates. No decoding, filesystem or network I/O.
use super::{Projection, structures::{SourceLines,Token}};
use pulldown_cmark::{Event,LinkType,Tag,TagEnd};
use std::ops::Range;

pub const MAX_IMAGE_OBJECTS:usize=32;
pub const MAX_IMAGE_DIAGNOSTICS:usize=64;
pub const MAX_INLINE_IMAGES:usize=128;
const MAX_ALT:usize=1024;
const MAX_DEST:usize=2048;
const MAX_TITLE:usize=1024;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum ImageProjectionReason { Native, Context, Spelling, Limits, Verbatim }

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct ImageDiagnostic { pub offset:usize,pub bytes:usize,pub reason:ImageProjectionReason }

/// Only a sole image in a complete top-level paragraph and physical row.
/// Fields are source byte ranges, never coordinates inferred from displayed labels.
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct ImageObject {
    pub source:Range<usize>,
    pub(super) root:Range<usize>,
    pub(super) hidden:Range<usize>,
    pub(super) alt_span:Range<usize>,
    pub(super) dest_span:Range<usize>,
    pub(super) angled:bool,
    expected:String,
    pub alt:String,
    pub destination:String,
    pub title:String,
    pub anchor:usize,
    pub display_row:usize,
}
impl ImageObject {
    pub fn source_snapshot(&self)->&str {&self.expected}
}

fn single_line(c:char)->bool {
    !c.is_control()&&!matches!(c,'\u{2028}'|'\u{2029}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
}
/// Decode only explicit ASCII punctuation escapes, with whole-field semantic
/// verification against parser output below. No entity/normalization guess.
fn punctuation_unescape(raw:&str)->Option<String>{
    let mut it=raw.chars();let mut result=String::with_capacity(raw.len());
    while let Some(c)=it.next(){
        if c=='\\'{
            let n=it.next()?;
            if !n.is_ascii_punctuation(){return None}
            result.push(n);
        }else{
            if !single_line(c){return None}
            result.push(c);
        }
    }
    Some(result)
}
fn spaces(bytes:&[u8],mut at:usize,limit:usize)->usize{
    while at<limit && matches!(bytes[at],b' '|b'\t'){at+=1} at
}
/// Index of a delimiter not hidden by a certified punctuation escape. The
/// grammar reader is byte-oriented but only tests ASCII and slices at ASCII boundaries.
fn closer(bytes:&[u8],mut at:usize,limit:usize,end:u8,forbid:&[u8])->Option<usize>{
    while at<limit{
        let ch=bytes[at];
        if ch==end{return Some(at)}
        if ch==b'\\'{
            if at+1>=limit||!bytes[at+1].is_ascii_punctuation(){return None}
            at+=2;continue
        }
        if forbid.contains(&ch)||ch==b'\n'||ch==b'\r'{return None}
        at+=1;
    }
    None
}

struct Spelling{alt:Range<usize>,dest:Range<usize>,angled:bool,title:Option<Range<usize>>}
fn spelling(raw:&str)->Option<Spelling>{
    if !raw.starts_with("![")||!raw.ends_with(')')||raw.contains(['\r','\n']){return None}
    let bytes=raw.as_bytes();let limit=bytes.len()-1;
    let close=closer(bytes,2,limit,b']',b"[")?;
    if bytes.get(close+1)!=Some(&b'('){return None}
    let at=spaces(bytes,close+2,limit);
    let (dest,end,angled)=if bytes.get(at)==Some(&b'<'){
        let end=closer(bytes,at+1,limit,b'>',b"<")?;
        (at..end+1,end+1,true)
    }else{
        let(mut i,mut depth)=(at,0usize);
        while i<limit{
            let b=bytes[i];
            if matches!(b,b' '|b'\t'){if depth!=0{return None}break}
            if b==b'\\'{if i+1>=limit||!bytes[i+1].is_ascii_punctuation(){return None}i+=2;continue}
            if matches!(b,b'<'|b'>'){return None}
            if b==b'(' {depth+=1;if depth>32{return None}}
            else if b==b')'{depth=depth.checked_sub(1)?;}
            i+=1;
        }
        if depth!=0{return None}(at..i,i,false)
    };
    let rest=spaces(bytes,end,limit);
    let title=if rest==limit{None}else{
        if rest==end{return None}
        let (last,forbid):(_, &[u8])=match bytes[rest]{b'"'=>(b'"',b""),b'\''=>(b'\'',b""),b'('=>(b')',b"("),_=>return None};
        let stop=closer(bytes,rest+1,limit,last,forbid)?;
        if spaces(bytes,stop+1,limit)!=limit{return None}
        Some(rest+1..stop)
    };
    Some(Spelling{alt:2..close,dest,angled,title})
}

pub(super) fn certified(src:&str,rows:&SourceLines,tokens:&[Token<'_>])->Result<ImageObject,ImageProjectionReason>{
    use ImageProjectionReason as Why;
    let (Event::Start(Tag::Paragraph),root)=tokens.first().ok_or(Why::Context)? else{return Err(Why::Context)};
    let (Event::Start(Tag::Image{link_type:LinkType::Inline,dest_url,title,id}),range)=tokens.get(1).ok_or(Why::Context)? else{return Err(Why::Context)};
    if !id.is_empty() || tokens.len()<4
        || !matches!(tokens.last(),Some((Event::End(TagEnd::Paragraph),r))if r==root)
        || !matches!(tokens.get(tokens.len()-2),Some((Event::End(TagEnd::Image),r))if r==range){
        return Err(Why::Context)
    }
    let raw=src.get(range.clone()).ok_or(Why::Spelling)?;
    let row=rows.bounds(src,rows.row(range.start));
    if range.start<row.start||range.end>row.end||root.start!=range.start||root.end<row.end
        || !src.get(row.start..range.start).is_some_and(|s|s.len()<=3&&s.bytes().all(|b|b==b' '))
        || !src.get(range.end..row.end).is_some_and(|s|s.bytes().all(|b|matches!(b,b' '|b'\t')))
        || !matches!(src.get(row.end..root.end),Some(""|"\n"|"\r\n")){
        return Err(Why::Context)
    }
    let spell=spelling(raw).ok_or(Why::Spelling)?;
    let abs=|r:Range<usize>|range.start+r.start..range.start+r.end;
    let alt_span=abs(spell.alt.clone());let dest_span=abs(spell.dest.clone());
    let alt=punctuation_unescape(raw.get(spell.alt).ok_or(Why::Spelling)?).ok_or(Why::Spelling)?;
    let dest_raw=raw.get(spell.dest).ok_or(Why::Spelling)?;
    let dest=punctuation_unescape(if spell.angled{&dest_raw[1..dest_raw.len()-1]}else{dest_raw}).ok_or(Why::Spelling)?;
    let t=if let Some(span)=spell.title{punctuation_unescape(raw.get(span).ok_or(Why::Spelling)?).ok_or(Why::Spelling)?}else{String::new()};
    if alt.len()>MAX_ALT||dest.len()>MAX_DEST||t.len()>MAX_TITLE{return Err(Why::Limits)}
    let mut emitted=String::new();let mut prev=alt_span.start;
    for (e,r) in &tokens[2..tokens.len()-2]{
        let Event::Text(text)=e else{return Err(Why::Spelling)};
        if r.start<prev||r.end>alt_span.end||r.start>r.end{return Err(Why::Spelling)}
        emitted.push_str(text);prev=r.end;
    }
    if emitted!=alt||dest_url.as_ref()!=dest||title.as_ref()!=t{return Err(Why::Spelling)}
    Ok(ImageObject{source:range.clone(),root:root.clone(),hidden:row.clone(),alt_span,dest_span,angled:spell.angled,
        expected:src.get(row).ok_or(Why::Spelling)?.to_owned(),alt,destination:dest,title:t,anchor:0,display_row:0})
}

/// An inline image whose Markdown spelling stays literal visible text in a
/// rich paragraph, list item or block quote. The app paints the decoded
/// picture over `display`; source bytes are never rewritten by presentation.
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct InlineImage {
    /// Exact source spelling range of `![alt](destination)`.
    pub source:Range<usize>,
    /// Same spelling in Projection.visible coordinates.
    pub display:Range<usize>,
    pub alt:String,
    pub destination:String,
}

/// Collect inline images that Preview lifts into pictures inside paragraphs,
/// list items and block quotes. Headings and table cells show only alt text in
/// Preview, raw-source blocks stay literal, and standalone block images keep
/// their native widget, so none of those are reported here.
pub(super) fn inline_images(src:&str,p:&Projection)->Vec<InlineImage>{
    use pulldown_cmark::{LinkType,Parser};
    let mut out=Vec::new();
    for (event,range) in Parser::new_ext(src,crate::wysiwyg_projection::editing_options()).into_offset_iter(){
        let Event::Start(Tag::Image{link_type:LinkType::Inline|LinkType::Reference|LinkType::Collapsed|LinkType::Shortcut,dest_url,..})=event else{continue};
        if out.len()>=MAX_INLINE_IMAGES{break}
        let Some(raw)=src.get(range.clone()) else{continue};
        if !raw.starts_with("![")||raw.contains(['\r','\n'])||dest_url.is_empty(){continue}
        if p.images.iter().any(|i|i.source==range){continue}
        let Some(root)=p.roots.iter().find(|r|r.source.start<=range.start&&range.end<=r.source.end) else{continue};
        if !root.supported||!matches!(root.kind,super::RootKind::Paragraph|super::RootKind::List|super::RootKind::Other(super::RawKind::Quote)){continue}
        let (start,end)=(p.to_display(range.start),p.to_display(range.end));
        if start>=end||p.visible.get(start..end)!=Some(raw){continue}
        if p.raw_blocks.iter().any(|b|b.range.start<end&&start<b.range.end){continue}
        if p.code_blocks.iter().any(|c|c.visible.start<end&&start<c.visible.end){continue}
        let alt={
            if let Some(spell)=spelling(raw){
                raw.get(spell.alt).and_then(punctuation_unescape).unwrap_or_default()
            }else{
                closer(raw.as_bytes(),2,raw.len(),b']',b"[")
                    .and_then(|close|raw.get(2..close))
                    .and_then(punctuation_unescape)
                    .unwrap_or_default()
            }
        };
        out.push(InlineImage{source:range.clone(),display:start..end,alt,destination:dest_url.to_string()});
    }
    out
}

impl Projection {
    pub fn image(&self,start:usize)->Option<&ImageObject>{
        self.images.binary_search_by_key(&start,|i|i.source.start).ok().map(|n|&self.images[n])
    }
    pub fn touches_image(&self,a:usize,b:usize)->bool{
        let(lo,hi)=(a.min(b),a.max(b));self.images.iter().any(|i|lo<=i.anchor&&i.anchor<=hi)
    }
    pub fn touches_embedded_object(&self,a:usize,b:usize)->bool{
        self.touches_image(a,b)||self.touches_table(a,b)||self.touches_math(a,b)||self.touches_diagram(a,b)
    }
    /// A precise source anchor for an explicit image object command only.
    pub fn image_anchor_selection(&self,a:(usize,usize))->bool{a.0==a.1&&self.image(a.0).is_some()}
}

pub(super) fn escape_alt(value:&str)->Option<String>{
    if value.len()>MAX_ALT||!value.chars().all(single_line){return None}
    let mut out=String::with_capacity(value.len());
    for c in value.chars(){if c.is_ascii_punctuation(){out.push('\\')}out.push(c)}
    Some(out)
}
pub(super) fn spell_destination(value:&str,prefer_angle:bool)->Option<String>{
    if value.len()>MAX_DEST||!value.chars().all(single_line){return None}
    let angled=prefer_angle||value.chars().any(|c|c.is_whitespace()||matches!(c,'<'|'>'|'('|')'));
    let mut out=String::with_capacity(value.len()+2);
    if angled{out.push('<')}
    for c in value.chars(){if matches!(c,'&'|'<'|'>'|'\\'){out.push('\\')}out.push(c)}
    if angled{out.push('>')}
    Some(out)
}
