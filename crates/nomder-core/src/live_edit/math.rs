//! Lossless certification of complete, top-level display formulas.  The native
//! Markdown renderer receives the original spelling, never regenerated TeX.
use super::{Projection, Refusal};
use super::structures::{SourceLines, Token};
use crate::wysiwyg_projection::editing_options;
use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};
use std::ops::Range;

/// Same bound as the fixed Rune native math sandbox's display input.
pub const MAX_MATH_BODY: usize = 16 * 1024;
pub const MAX_MATH_OBJECTS: usize = 32;
pub const MAX_MATH_DIAGNOSTICS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathKind { DollarLine, DollarBlock, MathFence, LatexFence }
impl MathKind {
    pub fn multiline(self) -> bool { self != Self::DollarLine }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathProjectionReason { Native, Context, Spelling, Limits, Verbatim }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MathDiagnostic { pub offset: usize, pub bytes: usize, pub reason: MathProjectionReason }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MathObject {
    /// Exact addressed source token; offsets only, never formula-text identity.
    pub source: Range<usize>,
    pub kind: MathKind,
    pub anchor: usize,
    pub display_row: usize,
    pub(super) root: Range<usize>,
    pub(super) hidden: Range<usize>,
    pub(super) body: Range<usize>,
    expected: String,
}
impl MathObject {
    pub fn source_snapshot(&self) -> &str { &self.expected }
    pub fn body_text(&self) -> &str {
        &self.expected[self.body.start-self.hidden.start..self.body.end-self.hidden.start]
    }
    pub fn body_source(&self) -> Range<usize> { self.body.clone() }
    pub(super) fn opener(&self) -> &str { &self.expected[..self.body.start-self.hidden.start] }
    pub(super) fn closer(&self) -> &str { &self.expected[self.body.end-self.hidden.start..] }
}

fn horizontal(s: &str) -> bool { s.bytes().all(|b| matches!(b, b' '|b'\t')) }
fn leading(s: &str) -> bool { s.len() <= 3 && s.bytes().all(|b| b == b' ') }
fn valid_chars(s: &str) -> bool {
    !s.chars().any(|c| (c.is_control() && !matches!(c, '\r'|'\n'|'\t')) ||
        matches!(c, '\u{feff}'|'\u{061c}'|'\u{200e}'|'\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        && !s.as_bytes().iter().enumerate().any(|(i,b)| *b==b'\r' && s.as_bytes().get(i+1)!=Some(&b'\n'))
}
fn eol_len_at_end(s: &str) -> usize {
    if s.ends_with("\r\n") {2} else if s.ends_with('\n') {1} else {0}
}
fn ordinary_closer_eol(s: &str) -> bool { matches!(s,""|"\n"|"\r\n") }
fn opens_fence_or_html(s: &str) -> bool {
    let line=s.trim_start_matches(' ');
    let indent=s.len()-line.len();
    if indent>3{return false}
    line.starts_with('<') || line.starts_with("```") || line.starts_with("~~~")
}
fn valid_body(kind:MathKind,body:&str)->Result<(),MathProjectionReason>{
    use MathProjectionReason as Why;
    if body.len()>MAX_MATH_BODY{return Err(Why::Limits)}
    if body.trim().is_empty()||!valid_chars(body){return Err(Why::Spelling)}
    if !kind.multiline() && body.contains(['\r','\n']){return Err(Why::Spelling)}
    if kind==MathKind::DollarBlock && body.split('\n').any(|l|{
        let line=l.strip_suffix('\r').unwrap_or(l);
        line.trim().is_empty()||opens_fence_or_html(line)
    }) {return Err(Why::Context)}
    Ok(())
}
/// Verify the fixed renderer's first unescaped same-line closing pair.
fn exact_inline_display(text:&str)->bool{
    let s=text.as_bytes();
    if s.len()<5||!s.starts_with(b"$$")||s[2]==b'$'{return false}
    let mut at=2;
    while at+1<s.len(){
        if matches!(s[at],b'\n'|b'\r'){return false}
        if s[at]==b'\\'{at+=2;continue}
        if &s[at..at+2]==b"$$"{return at+2==s.len()&&at>2}
        at+=1;
    }
    false
}
fn fence_language(info:&str)->Option<MathKind>{
    let lang=info.split(|c:char|c.is_ascii_whitespace()||c==',').next()?;
    if lang.eq_ignore_ascii_case("math"){Some(MathKind::MathFence)}
    else if lang.eq_ignore_ascii_case("latex"){Some(MathKind::LatexFence)}
    else{None}
}
pub(super) fn formula_token(tokens:&[Token<'_>])->bool{
    tokens.iter().any(|(e,_)|match e {
        Event::DisplayMath(_)|Event::InlineMath(_)=>true,
        Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info)))=>fence_language(info).is_some(),
        _=>false
    })
}

pub(super) fn certified(src:&str,rows:&SourceLines,tokens:&[Token<'_>])->Result<MathObject,MathProjectionReason>{
    use MathProjectionReason as Why;
    let (first,root)=tokens.first().ok_or(Why::Context)?;
    if let Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info)))=first{
        let kind=fence_language(info).ok_or(Why::Context)?;
        let plan=super::code::certified_fence(src,rows,tokens).map_err(|_|Why::Context)?;
        let code=plan.codes.into_iter().next().ok_or(Why::Context)?;
        let line=rows.bounds(src,rows.row(root.start));
        let raw=src.get(line.clone()).ok_or(Why::Spelling)?;
        let first=raw.as_bytes().first().copied().ok_or(Why::Spelling)?;
        let fence=raw.bytes().take_while(|&b|b==first).count();
        let lang=raw.get(fence..).ok_or(Why::Spelling)?.trim_matches([' ','\t']);
        // Do not reinterpret escaped, comma attributes, or title/info spellings.
        if !lang.eq_ignore_ascii_case(match kind {MathKind::MathFence=>"math",MathKind::LatexFence=>"latex",_=>unreachable!()})
            ||!info.as_ref().eq_ignore_ascii_case(lang) {return Err(Why::Spelling)}
        let hidden=root.clone();
        let expected=src.get(hidden.clone()).ok_or(Why::Spelling)?;
        if !valid_chars(expected){return Err(Why::Spelling)}
        valid_body(kind,src.get(code.body.clone()).ok_or(Why::Spelling)?)?;
        return Ok(MathObject{source:root.clone(),root:root.clone(),hidden,body:code.body,expected:expected.to_owned(),kind,anchor:0,display_row:0})
    }
    let [(Event::Start(Tag::Paragraph),r0),(Event::DisplayMath(value),source),(Event::End(TagEnd::Paragraph),r1)]=tokens else{return Err(Why::Context)};
    if r0!=root||r1!=root||root.start!=source.start||source.end>root.end{return Err(Why::Context)}
    let token=src.get(source.clone()).ok_or(Why::Spelling)?;
    let inner=token.strip_prefix("$$").and_then(|s|s.strip_suffix("$$")).ok_or(Why::Spelling)?;
    if value.as_ref()!=inner||!valid_chars(token){return Err(Why::Spelling)}
    let first_row=rows.row(source.start);let last_row=rows.row(source.end.saturating_sub(1));
    let open_line=rows.bounds(src,first_row);let close_line=rows.bounds(src,last_row);
    if !src.get(open_line.start..source.start).is_some_and(leading)
        ||!src.get(source.end..close_line.end).is_some_and(horizontal)
        ||!src.get(close_line.end..root.end).is_some_and(ordinary_closer_eol){return Err(Why::Context)}
    let (kind,body)=if first_row==last_row{
        if !exact_inline_display(token){return Err(Why::Spelling)}
        (MathKind::DollarLine,source.start+2..source.end-2)
    }else{
        if first_row+1>=last_row||source.start+2>open_line.end||source.end<2+close_line.start
            || !src.get(source.start+2..open_line.end).is_some_and(horizontal)
            || !src.get(close_line.start..source.end-2).is_some_and(leading){return Err(Why::Context)}
        let begin=rows.bounds(src,first_row+1).start;
        if !matches!(src.get(open_line.end..begin),Some("\n"|"\r\n")){return Err(Why::Spelling)}
        let all=src.get(begin..close_line.start).ok_or(Why::Spelling)?;
        let eol=eol_len_at_end(all);
        if eol==0{return Err(Why::Spelling)}
        (MathKind::DollarBlock,begin..close_line.start-eol)
    };
    valid_body(kind,src.get(body.clone()).ok_or(Why::Spelling)?)?;
    let hidden=open_line.start..close_line.end;
    let expected=src.get(hidden.clone()).ok_or(Why::Spelling)?;
    if !valid_chars(expected){return Err(Why::Spelling)}
    Ok(MathObject{source:source.clone(),root:root.clone(),hidden,body,expected:expected.to_owned(),kind,anchor:0,display_row:0})
}

/// A conservative *raw-only* quarantine, not a display parser. Rune's Preview
/// masks some display bodies before Markdown parsing; Pulldown can otherwise
/// project list/heading controls inside those unproved formula-shaped ranges.
/// Exclude parser-certified code/HTML, stop at blank/opaque rows. Exact native
/// certificates still come only from the complete global parser root above.
pub(super) fn suspected_display_ranges(src:&str)->Vec<Range<usize>>{
    if !src.contains('$')&&!src.contains("\\["){return Vec::new()}
    let physical=src.split_inclusive('\n').scan(0usize,|at,line|{
        let begin=*at;*at+=line.len();Some((begin..*at,line.trim_end_matches(['\r','\n'])))
    }).collect::<Vec<_>>();
    let delim=|l:&str|->Option<&'static str>{
        let t=l.trim_start_matches(' ');
        if l.len()-t.len()>3{return None}
        match t.trim_end_matches([' ','\t']){"$$"=>Some("$$"),"$"=>Some("$"),"\\["=>Some("\\]"),_=>None}
    };
    if !physical.iter().any(|(_,l)|delim(l).is_some()){return Vec::new()}
    let mut opaque=Parser::new_ext(src,editing_options()).into_offset_iter().filter_map(|(e,r)|{
        matches!(e,Event::Start(Tag::CodeBlock(_)|Tag::HtmlBlock)).then_some(r)
    }).collect::<Vec<_>>();
    opaque.sort_by_key(|r|r.start);
    let mut merged=Vec::<Range<usize>>::new();
    for r in opaque{if let Some(prev)=merged.last_mut()&&r.start<=prev.end{prev.end=prev.end.max(r.end)}else{merged.push(r)}}
    let inside=|r:&Range<usize>|{
        let i=merged.partition_point(|o|o.end<=r.start);
        merged.get(i).is_some_and(|o|o.start<r.end)
    };
    let mut ranges=Vec::new();let mut i=0;
    while i<physical.len(){
        let (row,line)=&physical[i];
        let Some(closer)=delim(line).filter(|_|!inside(row))else{i+=1;continue};
        let mut end=row.end;let mut j=i+1;
        while let Some((r,l))=physical.get(j){
            if l.trim().is_empty()||inside(r)||opens_fence_or_html(l){break}
            end=r.end;j+=1;
            if l.trim_matches([' ','\t'])==closer{break}
        }
        ranges.push(row.start..end);i=j;
    }
    ranges
}

/// Newly authored LF becomes CRLF only when the exact original draft/body
/// and reserved delimiter separators had no lone LF. Mixed spellings remain.
pub fn draft_body(original:&str, draft:&str, prefer_crlf:bool)->Result<String,Refusal>{
    if !valid_chars(draft){return Err(Refusal::Structural)}
    let uniform=original.as_bytes().iter().enumerate().all(|(i,&b)|b!=b'\n'||i>0&&original.as_bytes()[i-1]==b'\r');
    let result=if prefer_crlf&&uniform{
        let mut out=String::with_capacity(draft.len());let mut previous='\0';
        for c in draft.chars(){if c=='\n'&&previous!='\r'{out.push('\r')}out.push(c);previous=c}
        out
    }else{draft.to_owned()};
    if result.len()>MAX_MATH_BODY{return Err(Refusal::Limit)}
    Ok(result)
}
impl MathObject{
    pub fn draft_text(&self,draft:&str)->Result<String,Refusal>{
        let body=draft_body(self.body_text(),draft,self.kind.multiline()&&self.opener().ends_with("\r\n")&&self.closer().starts_with("\r\n"))?;
        valid_body(self.kind,&body).map_err(|r|if r==MathProjectionReason::Limits{Refusal::Limit}else{Refusal::Structural})?;
        Ok(body)
    }
}
impl Projection{
    pub fn math(&self,start:usize)->Option<&MathObject>{
        self.math_objects.binary_search_by_key(&start,|m|m.source.start).ok().map(|n|&self.math_objects[n])
    }
    pub fn touches_math(&self,a:usize,b:usize)->bool{
        let(lo,hi)=(a.min(b),a.max(b));self.math_objects.iter().any(|m|lo<=m.anchor&&m.anchor<=hi)
    }
    pub fn math_anchor_selection(&self,a:(usize,usize))->bool{a.0==a.1&&self.math(a.0).is_some()}
}

// The fixed Rune display parser masks closed formula body rows before parsing
// Markdown. The direct Pulldown witness is preferred; this independent,
// deliberately stricter proof handles standalone TeX lines that otherwise
// look like Markdown list/quote/Setext syntax. No original bytes are changed.
#[derive(Debug)]
struct ParsedRoot<'a>{span:Range<usize>,tokens:Vec<Token<'a>>}
fn parser_roots(src:&str)->Option<Vec<ParsedRoot<'_>>>{
    let mut out=Vec::new();let mut depth=0usize;let mut tokens=Vec::new();
    for (event,r) in Parser::new_ext(src,editing_options()).into_offset_iter(){
        match &event{Event::Start(_)=>depth+=1,Event::End(_)=>depth=depth.checked_sub(1)?,_=>{}}
        tokens.push((event,r));
        if depth==0{out.push(ParsedRoot{span:tokens.first()?.1.clone(),tokens:std::mem::take(&mut tokens)})}
    }
    (depth==0&&tokens.is_empty()).then_some(out)
}
#[derive(Clone)]
struct MaskedCandidate{object:MathObject,affected:Range<usize>,suffix:Option<Range<usize>>}
fn physical_standalone(src:&str,rows:&SourceLines,range:&Range<usize>)->Option<MathObject>{
    let first=rows.row(range.start);let last=rows.row(range.end.checked_sub(1)?);
    if last<first+2{return None}
    let a=rows.bounds(src,first);let z=rows.bounds(src,last);
    let open=src.get(a.clone())?;let close=src.get(z.clone())?;
    let da=open.len()-open.trim_start_matches(' ').len();let dz=close.len()-close.trim_start_matches(' ').len();
    if da>3||dz>3||open.trim_matches([' ','\t'])!="$$"||close.trim_matches([' ','\t'])!="$$"
        ||!open.get(da..)?.starts_with("$$")||!close.get(dz..)?.starts_with("$$"){return None}
    // Unlike Rune's broader mid-paragraph semantics, this proof owns only a
    // standalone top-level physical region, never an adjacent prose/container.
    if first>0&&!src.get(rows.bounds(src,first-1))?.trim().is_empty(){return None}
    if range.end<src.len()&&!src.get(range.end..)?.split('\n').next()?.trim().is_empty(){return None}
    if a.start!=range.start||!ordinary_closer_eol(src.get(z.end..range.end)?){return None}
    let begin=rows.bounds(src,first+1).start;
    let all=src.get(begin..z.start)?;let eol=eol_len_at_end(all);
    if eol==0||!matches!(src.get(a.end..begin),Some("\n"|"\r\n")){return None}
    let body=begin..z.start-eol;
    valid_body(MathKind::DollarBlock,src.get(body.clone())?).ok()?;
    let hidden=a.start..z.end;
    let expected=src.get(hidden.clone())?;
    if !valid_chars(expected){return None}
    let source=a.start+da..z.start+dz+2;
    let root=source.start..range.end;
    Some(MathObject{source,root,hidden,body,expected:expected.to_owned(),kind:MathKind::DollarBlock,anchor:0,display_row:0})
}
fn mask_and_prove(src:&str,original:&[ParsedRoot<'_>],candidates:&[MaskedCandidate])->Option<String>{
    let mut bytes=src.as_bytes().to_vec();
    for candidate in candidates{
        let m=&candidate.object;
        // Same-byte mask as pinned Rune's top-level display block scanning:
        // two opener bytes become a plain paragraph; body/closer preserve EOL.
        bytes.get_mut(m.source.start..m.source.start+2)?.fill(b'a');
        for b in bytes.get_mut(m.body.start..m.hidden.end)?{if !matches!(*b,b'\r'|b'\n'){*b=b' ';}}
    }
    let masked=String::from_utf8(bytes).ok()?;
    let roots=parser_roots(&masked)?;
    let mut previous=0usize;
    let mut old_index=0usize;
    let mut masked_index=0usize;
    for c in candidates{
        if c.affected.start<previous{return None}
        // Compare the entire original outside event stream, not just block
        // lengths or visible strings. This also rejects reference-definition
        // side effects and unrelated adjacent parser reclassification.
        while old_index<c.affected.start{
            if original.get(old_index)?.tokens!=roots.get(masked_index)?.tokens{return None}
            old_index+=1;masked_index+=1;
        }
        let m=&c.object;let r=roots.get(masked_index)?;
        let [(Event::Start(Tag::Paragraph),first),(Event::Text(value),text_range),(Event::End(TagEnd::Paragraph),last)]=r.tokens.as_slice() else{return None};
        if first!=last||r.span.start!=m.source.start||r.span.end>m.body.start
            ||value.as_ref()!="aa"||*text_range!=(m.source.start..m.source.start+2)
            || r.span.end>m.root.end{return None}
        previous=c.affected.end;old_index=c.affected.end;masked_index+=1;
        // If unmasked TeX fabricated a list/quote which included a following
        // genuine block, its nonblank suffix must independently parse exactly
        // as the masked full document does, with translated source endpoints
        // and the same event payloads. No inferred reference resolution.
        if let Some(span)=&c.suffix{
            for expected in parser_roots(src.get(span.clone())?)?{
                let actual=roots.get(masked_index)?;
                if actual.tokens.len()!=expected.tokens.len()
                    ||!expected.tokens.iter().zip(&actual.tokens).all(|((a,ar),(b,br))|
                        a==b&&*br==(span.start+ar.start..span.start+ar.end)){
                    return None
                }
                masked_index+=1;
            }
        }
    }
    while old_index<original.len(){
        if original.get(old_index)?.tokens!=roots.get(masked_index)?.tokens{return None}
        old_index+=1;masked_index+=1;
    }
    if masked_index!=roots.len(){return None}
    Some(masked)
}
pub(super) fn masked_split_formulas<'a>(
    src: &'a str,
    rows: &SourceLines,
    raw_ranges: &[Range<usize>],
    table_context: bool,
) -> (std::borrow::Cow<'a, str>, Vec<MathObject>) {
    use std::borrow::Cow;
    if raw_ranges.is_empty(){return (Cow::Borrowed(src),Vec::new())}
    let Some(original)=parser_roots(src)else{return (Cow::Borrowed(src),Vec::new())};
    // The fixed Rune table-source API intentionally rejects a whole document
    // if math preparation changes ANY byte. For a certified top-level table
    // outside the math, also mask directly parsed standalone display formulas.
    // This is a read-only parser witness; no source, table byte, or math body
    // receives edit authority from the surrogate.
    let direct_for_tables = table_context && original.iter().any(|r| {
        matches!(r.tokens.first().map(|t| &t.0), Some(Event::Start(Tag::Table(_))))
    });
    let mut accepted=Vec::<MaskedCandidate>::new();
    // Bound the number of full masked-parser proofs, including failed attempts.
    let mut attempts=0;
    let mut masked=None;
    for range in raw_ranges{
        let Some(m)=physical_standalone(src,rows,range)else{continue};
        let first=original.partition_point(|r|r.span.end<=range.start);
        let Some(r)=original.get(first)else{continue};
        if r.span.start!=m.source.start||!matches!(r.tokens.first().map(|x|&x.0),Some(Event::Start(Tag::Paragraph|Tag::Heading{..}))){continue}
        // A direct math root normally needs no mask. For a disjoint table
        // proof, the direct and independent physical certificates must agree
        // on *every* byte range, delimiter, body and enclosing root.
        if let Ok(direct) = certified(src, rows, &r.tokens) {
            if !direct_for_tables || direct != m {
                continue;
            }
        }
        let last=original.partition_point(|r|r.span.start<range.end);
        if first>=last||accepted.last().is_some_and(|c|c.affected.end>first){continue}
        // No original root from *before* the opener can be consumed. A
        // fake Markdown list/quote starting *inside* the formula may extend
        // past its closing line into a genuine sibling list. That suffix is
        // admitted only with the independent exact-event proof above.
        if original[first..last].iter().any(|r|r.span.start<m.source.start){continue}
        let tail=&original[last-1];
        let suffix=if tail.span.end>range.end&&!src.get(range.end..tail.span.end).is_some_and(|t|t.trim().is_empty()){
            if tail.span.start<m.body.start||!matches!(tail.tokens.first().map(|x|&x.0),Some(Event::Start(Tag::List(_)|Tag::BlockQuote(_)))){continue}
            Some(range.end..tail.span.end)
        }else{None};
        attempts+=1;
        if attempts>MAX_MATH_OBJECTS{break}
        accepted.push(MaskedCandidate{object:m,affected:first..last,suffix});
        if let Some(next)=mask_and_prove(src,&original,&accepted){masked=Some(next)}
        else{accepted.pop();}
    }
    match masked{Some(text)=>(Cow::Owned(text),accepted.into_iter().map(|c|c.object).collect()),None=>(Cow::Borrowed(src),Vec::new())}
}
