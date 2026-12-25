//! Direct inline map over actual TableCell event spans. No standalone parser.
//! Coordinates within a map are relative to its exact source window.
use super::{Run, Style, structures::Token};
use crate::wysiwyg_projection::has_unmapped_spelling;
use pulldown_cmark::{Event, LinkType, Tag, TagEnd};
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct InlineHidden {
    pub source: Range<usize>,
    pub at: usize,
    pub open: bool,
    /// Backslash consumed by a Markdown escape; belongs to the next visible character.
    pub escape: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct InlineMark {
    pub source: Range<usize>,
    pub open: Range<usize>,
    pub close: Range<usize>,
    pub style: Style,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct InlineMap {
    pub visible: String,
    pub hidden: Vec<InlineHidden>,
    pub marks: Vec<InlineMark>,
    pub runs: Vec<Run>,
    pub source_len: usize,
    pub verbatim: bool,
}
impl InlineMap {
    pub fn plain(text: &str, verbatim: bool) -> Self {
        Self { visible: text.to_owned(), hidden: vec![], marks: vec![], runs: vec![],
            source_len: text.len(), verbatim }
    }
    pub fn certified(src: &str, trim: Range<usize>, tokens: &[Token<'_>]) -> Result<Self, super::TableProjectionReason> {
        use super::TableProjectionReason as Why;
        let text = src.get(trim.clone()).ok_or(Why::Offsets)?;
        if text.contains(['\r','\n']) || has_entity_spelling(text) {
            return Err(Why::InlineSpelling);
        }
        let escapes = escape_backslashes(text, tokens, trim.start);
        if escapes.is_empty() && has_unmapped_spelling(text) {
            return Err(Why::InlineSpelling);
        }
        if text.bytes().enumerate().any(|(i, b)| b == b'|' && (i == 0 || escapes.binary_search(&(i - 1)).is_err())) {
            return Err(Why::InlineSpelling);
        }
        let mut cursor = trim.start;
        let mut stack: Vec<(TagEnd, Range<usize>, Range<usize>)> = vec![];
        let mut hidden: Vec<(Range<usize>, bool, bool)> = vec![];
        let mut marks = vec![];
        let relative = |r: &Range<usize>| r.start-trim.start..r.end-trim.start;
        // Parser events omit consumed escape backslashes, leaving gaps.
        // Every gap byte must be one certified escape backslash.
        let gap = |from: usize, to: usize| -> bool {
            from <= to && (from..to).all(|i| escapes.binary_search(&(i - trim.start)).is_ok())
        };
        for (event, range) in tokens {
            if range.start < trim.start || range.end > trim.end || range.start > range.end {
                return Err(Why::Offsets);
            }
            let raw = src.get(range.clone()).ok_or(Why::Offsets)?;
            match event {
                Event::Text(t) if gap(cursor, range.start) && unescape_matches(raw, t.as_ref(), range.start - trim.start, &escapes) => {
                    cursor=range.end
                }
                Event::Start(tag @ (Tag::Strong | Tag::Emphasis | Tag::Strikethrough | Tag::Link{link_type:LinkType::Inline,..})) => {
                    if !gap(cursor, range.start) { return Err(Why::Offsets) }
                    let (start,end,style) = match tag {
                        Tag::Strong | Tag::Emphasis | Tag::Strikethrough => {
                            let (choices,style):(&[&str],_) = match tag {
                                Tag::Strong => (&["**","__"],Style::Strong),
                                Tag::Emphasis => (&["*","_"],Style::Emphasis),
                                _ => (&["~~"],Style::Strike),
                            };
                            let m=choices.iter().find(|&&m|raw.len()>2*m.len()&&raw.starts_with(m)&&raw.ends_with(m)).ok_or(Why::Delimiter)?;
                            (m.len(),raw.len()-m.len(),style)
                        }
                        Tag::Link{..} => {
                            let split=raw.find("](").ok_or(Why::Delimiter)?;
                            if !raw.starts_with('[')||!raw.ends_with(')')||split<=1||raw[1..split].contains(['[',']']) {return Err(Why::Delimiter)}
                            (1,split,Style::Link)
                        }
                        _ => return Err(Why::InlineEvent)
                    };
                    let open=range.start..range.start+start;
                    let close=range.start+end..range.end;
                    if open.end>=close.start {return Err(Why::Delimiter)}
                    hidden.push((relative(&open),true,false));
                    marks.push(InlineMark{source:relative(range),open:relative(&open),close:relative(&close),style});
                    cursor=open.end;
                    stack.push((tag.to_end(),range.clone(),close));
                }
                Event::End(end) => {
                    let (expected,whole,close)=stack.pop().ok_or(Why::InlineEvent)?;
                    if *end!=expected||*range!=whole||close.start!=cursor {return Err(Why::Offsets)}
                    hidden.push((relative(&close),false,false));
                    cursor=close.end;
                }
                Event::Code(value) => {
                    if !gap(cursor, range.start) {return Err(Why::Offsets)}
                    let n=raw.bytes().take_while(|&b|b==b'`').count();
                    if n==0||raw.len()<=2*n||!raw.as_bytes()[raw.len()-n..].iter().all(|&b|b==b'`')
                        || !unescape_matches(raw.get(n..raw.len()-n).ok_or(Why::Offsets)?, value.as_ref(), range.start + n - trim.start, &escapes) {return Err(Why::Delimiter)}
                    let open=range.start..range.start+n;
                    let close=range.end-n..range.end;
                    hidden.push((relative(&open),true,false));
                    hidden.push((relative(&close),false,false));
                    marks.push(InlineMark{source:relative(range),open:relative(&open),close:relative(&close),style:Style::Code});
                    cursor=range.end;
                }
                Event::Text(_) => return Err(Why::InlineSpelling),
                _ => return Err(Why::InlineEvent),
            }
        }
        if !gap(cursor, trim.end)||!stack.is_empty() {return Err(Why::Offsets)}
        for &i in &escapes {
            hidden.push((i..i+1, false, true));
        }
        hidden.sort_by_key(|(r, _, _)| r.start);
        let mut map=Self::plain("",false);
        map.source_len=text.len();
        map.marks=marks;
        let mut at=0;
        for (r,open,escape) in hidden {
            if r.start<at||r.start>=r.end {return Err(Why::Delimiter)}
            map.visible.push_str(text.get(at..r.start).ok_or(Why::Offsets)?);
            at=r.end;
            map.hidden.push(InlineHidden{source:r,at:map.visible.len(),open,escape});
        }
        map.visible.push_str(text.get(at..).ok_or(Why::Offsets)?);
        for m in &map.marks {
            let a=map.display(m.source.start).ok_or(Why::Offsets)?;
            let b=map.display(m.source.end).ok_or(Why::Offsets)?;
            if a>=b{return Err(Why::Delimiter)}
            map.runs.push(Run{range:a..b,style:m.style});
        }
        Ok(map)
    }
    pub fn padded(&self, prefix:&str,suffix:&str)->Self {
        let n=prefix.len();
        let shift=|r:&Range<usize>|r.start+n..r.end+n;
        Self{
            visible:format!("{prefix}{}{suffix}",self.visible),
            hidden:self.hidden.iter().map(|h|InlineHidden{source:shift(&h.source),at:h.at+n,open:h.open,escape:h.escape}).collect(),
            marks:self.marks.iter().map(|m|InlineMark{source:shift(&m.source),open:shift(&m.open),close:shift(&m.close),style:m.style}).collect(),
            runs:self.runs.iter().map(|r|Run{range:shift(&r.range),style:r.style}).collect(),
            source_len:self.source_len+n+suffix.len(),
            verbatim:self.verbatim
        }
    }
    pub fn display(&self, off:usize)->Option<usize>{
        if off>self.source_len{return None}
        let i=self.hidden.partition_point(|h|h.source.start<off);
        let v=if i==0{off}else{let h=&self.hidden[i-1];h.at+off.saturating_sub(h.source.end)};
        self.visible.is_char_boundary(v).then_some(v)
    }
    fn edges(&self,v:usize)->Option<(usize,usize,usize,usize)>{
        if !self.visible.is_char_boundary(v){return None}
        let i=self.hidden.partition_point(|h|h.at<v);
        let j=self.hidden.partition_point(|h|h.at<=v);
        if i!=j {Some((self.hidden[i].source.start,self.hidden[j-1].source.end,i,j))}
        else {let x=if i==0{v}else{let h=&self.hidden[i-1];h.source.end+v-h.at};Some((x,x,i,j))}
    }
    pub fn caret(&self,v:usize)->Option<usize>{
        let(a,b,i,j)=self.edges(v)?;
        let h=&self.hidden[i..j];
        if h.iter().any(|h|h.escape) {
            // Insert before the escape backslash so typed text never lands
            // between the backslash and the character it escapes.
            return Some(h.iter().filter(|h|h.escape).map(|h|h.source.start).min()?.min(a));
        }
        if h.iter().all(|h|h.open){return Some(b)}
        if h.iter().all(|h|!h.open){return Some(a)}
        // Adjacent close/open runs have one proven neutral source boundary.
        let split=h.iter().position(|h|h.open)?;
        (split>0&&h[..split].iter().all(|h|!h.open)&&h[split..].iter().all(|h|h.open)
            &&h[split-1].source.end==h[split].source.start).then_some(h[split].source.start)
    }
    pub fn selection(&self,a:usize,b:usize)->Option<(usize,usize)>{
        if a==b{let x=self.caret(a)?;return Some((x,x))}
        let mut l=self.edges(a.min(b))?.1;
        // The escape backslash of the first selected character is part of it.
        let lo=a.min(b);
        while let Some(h)=self.hidden.iter().find(|h|h.escape&&h.at==lo&&h.source.end==l) {
            l=h.source.start;
        }
        let r=self.edges(a.max(b))?.0;
        (l<=r).then_some(if a<b{(l,r)}else{(r,l)})
    }
}


fn has_entity_spelling(source: &str) -> bool {
    source.as_bytes().split(|b| *b == b'&').skip(1).any(|piece| {
        let count = piece.iter().take_while(|b| b.is_ascii_alphanumeric() || **b == b'#').count();
        count != 0 && piece.get(count) == Some(&b';')
    })
}

/// Relative offsets of backslashes that the parser consumed as escapes inside
/// one cell. Outside code spans the parser omits consumed backslashes from its
/// event spans, so every uncovered backslash is an escape (including both
/// backslashes of the table spelling backslash-backslash-pipe, which renders
/// as a literal pipe). Inside a code span only a backslash directly before a
/// pipe is consumed.
fn escape_backslashes(text: &str, tokens: &[Token<'_>], base: usize) -> Vec<usize> {
    let bytes = text.as_bytes();
    let mut covered = vec![false; bytes.len()];
    let mut code = Vec::new();
    for (event, range) in tokens {
        let a = range.start.saturating_sub(base).min(bytes.len());
        let b = range.end.saturating_sub(base).min(bytes.len());
        // Container spans (emphasis, links) cover their children, including
        // consumed escapes; only leaf text and code spans prove coverage.
        if matches!(event, Event::Text(_)) {
            for c in covered.iter_mut().take(b).skip(a) {
                *c = true;
            }
        }
        if matches!(event, Event::Code(_)) {
            code.push(a..b);
        }
    }
    let mut out = Vec::new();
    for i in 0..bytes.len() {
        if bytes[i] != b'\\' {
            continue;
        }
        if code.iter().any(|r| r.start <= i && i < r.end) {
            if bytes.get(i + 1) == Some(&b'|') {
                out.push(i);
            }
            continue;
        }
        if !covered[i] {
            out.push(i);
        }
    }
    out
}

/// `raw` decoded by dropping certified escape backslashes equals `value`.
fn unescape_matches(raw: &str, value: &str, offset: usize, escapes: &[usize]) -> bool {
    if escapes.is_empty() {
        return raw == value;
    }
    let mut decoded = Vec::with_capacity(raw.len());
    for (i, b) in raw.bytes().enumerate() {
        if escapes.binary_search(&(offset + i)).is_err() {
            decoded.push(b);
        }
    }
    decoded == value.as_bytes()
}
