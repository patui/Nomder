//! Bounded, explicit Markdown insertions. The planner performs no file or network I/O.
use super::{Patch, boundary, escaped, intersects, line_end, line_start, options};
use pulldown_cmark::{CodeBlockKind, Event, LinkType, Parser, Tag};
use std::ops::Range;
use url::Url;

pub const MAX_COMMAND_SOURCE_BYTES: usize = 512 * 1024;
const MAX_LABEL: usize = 1024;
const MAX_DESTINATION: usize = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Link,
    Image,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Context,
    TooLarge,
    Label,
    Destination,
    BlankLine,
}

/// Validated destination spelling. Local names use only document-relative,
/// slash-separated paths and remain literal for Nomder's existing image resolver.
#[derive(Debug, PartialEq, Eq)]
pub struct Destination {
    value: String,
    remote: bool,
    /// Same-document `#fragment` destination, accepted for links only.
    anchor: bool,
}

impl Destination {
    pub fn parse(input: &str) -> Result<Self, Error> {
        if input.len() > MAX_DESTINATION || input.chars().any(disallowed_char) {
            return Err(Error::Destination);
        }
        let value = input.trim();
        if value.is_empty() || value.contains('\\') {
            return Err(Error::Destination);
        }
        if let Some(tail) = value.strip_prefix("https://") {
            let authority = tail.split(['/', '?', '#']).next().unwrap_or("");
            if authority.is_empty() || authority.contains('@') || value.chars().any(char::is_whitespace) {
                return Err(Error::Destination);
            }
            let url = Url::parse(value).map_err(|_| Error::Destination)?;
            if url.scheme() != "https" || url.host().is_none()
                || !url.username().is_empty() || url.password().is_some()
                || url.as_str().len() > MAX_DESTINATION
            {
                return Err(Error::Destination);
            }
            return Ok(Self { value: url.to_string(), remote: true, anchor: false });
        }
        // No on-demand commands, drive roots, network shares, URI schemes or
        // paths that climb above the saved document's directory.
        let portable = value.strip_prefix("./").unwrap_or(value);
        // `#` starts a URL fragment and `%` starts percent-encoding, so a local
        // file name containing either resolves to a different path in Markdown
        // consumers. HTTPS URLs above keep both.
        if portable.contains([':', '?', '*', '<', '>', '"', '|', '#', '%'])
            || portable.split('/').any(|p| p.is_empty() || matches!(p, "." | ".."))
        {
            return Err(Error::Destination);
        }
        Ok(Self { value: value.to_owned(), remote: false, anchor: false })
    }

    /// Link destination that may be a same-document `#fragment` (#124).
    /// Images keep the ordinary file/HTTPS policy.
    pub fn parse_link(input: &str) -> Result<Self, Error> {
        let value = input.trim();
        if let Some(fragment) = value.strip_prefix('#') {
            if input.len() > MAX_DESTINATION
                || value.chars().any(disallowed_char)
                || fragment.is_empty()
                || value.contains('\\')
                || fragment.chars().any(|c| c.is_whitespace() || matches!(c, '<' | '>' | '(' | ')'))
            {
                return Err(Error::Destination);
            }
            return Ok(Self { value: value.to_owned(), remote: false, anchor: true });
        }
        Self::parse(input)
    }

    pub fn local(&self) -> Option<&str> {
        (!self.remote && !self.anchor).then_some(self.value.as_str())
    }

    pub fn as_str(&self) -> &str { &self.value }
}

fn disallowed_char(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn selected(source: &str, [a, b]: [usize; 2]) -> Result<Range<usize>, Error> {
    if source.len() > MAX_COMMAND_SOURCE_BYTES {
        return Err(Error::TooLarge);
    }
    if !boundary(source, a) || !boundary(source, b) {
        return Err(Error::Context);
    }
    Ok(a.min(b)..a.max(b))
}

fn touches(span: &Range<usize>, range: &Range<usize>) -> bool {
    if range.is_empty() {
        // In particular EOF in an unclosed code or HTML block is still unsafe.
        span.start <= range.start && range.start <= span.end
    } else {
        intersects(span, range)
    }
}

/// Prove that the requested range denotes plain, same-line source or an
/// otherwise clear empty line. Insertion may not overwrite any Markdown
/// delimiters, existing link/image, selection inside code or inline HTML host.
pub fn plain_selection(source: &str, selection: [usize; 2]) -> Result<Range<usize>, Error> {
    let range = selected(source, selection)?;
    let raw = &source[range.clone()];
    if raw.len() > MAX_LABEL { return Err(Error::TooLarge); }
    if raw.chars().any(disallowed_char) || escaped(source, range.start) {
        return Err(Error::Context);
    }
    let start = line_start(source, range.start);
    let end = line_end(source, range.end);
    if end < range.end || source[start..end].contains('\n') {
        return Err(Error::Context);
    }
    let blank = range.is_empty() && source[start..end].bytes().all(|b| b == b' ');
    let mut covered = range.start;
    let mut saw_text = false;
    let mut host = None;
    for (event, span) in Parser::new_ext(source, options()).into_offset_iter() {
        match event {
            Event::Start(Tag::Paragraph | Tag::Heading { .. }) if touches(&span, &range) => {
                host = Some(span);
            }
            Event::InlineHtml(_) | Event::Html(_)
                if touches(&span, &range) || host.as_ref().is_some_and(|r| intersects(r, &span)) =>
            {
                return Err(Error::Context);
            }
            Event::Start(Tag::CodeBlock(_) | Tag::HtmlBlock | Tag::MetadataBlock(_) | Tag::Table(_) | Tag::FootnoteDefinition(_)
                | Tag::Link { .. } | Tag::Image { .. } | Tag::Emphasis | Tag::Strong | Tag::Strikethrough)
            | Event::Code(_) | Event::InlineMath(_) | Event::DisplayMath(_) | Event::Rule
                if touches(&span, &range) => return Err(Error::Context),
            Event::Text(_) if span.start <= covered && covered <= span.end && touches(&span, &range) => {
                covered = span.end.max(covered);
                saw_text = true;
            }
            _ => {}
        }
    }
    if blank || (saw_text && covered >= range.end) {
        return Ok(range);
    }
    // #124: an empty list item has no Text event, but the caret right after its
    // marker is a plain content slot.
    if range.is_empty() && empty_list_slot(source, range.start) {
        return Ok(range);
    }
    Err(Error::Context)
}

/// True when `at` is a collapsed caret in the empty content slot of a list
/// item: the item has no inline content, and `at` is on the marker line at or
/// after the content start, with only spaces/tabs between it and the line end.
fn empty_list_slot(source: &str, at: usize) -> bool {
    let start = line_start(source, at);
    let end = line_end(source, at);
    if !source[at..end].bytes().all(|b| matches!(b, b' ' | b'\t')) {
        return false;
    }
    let line = &source[start..end];
    let Some(content) = list_content_offset(line) else {
        return false;
    };
    if at < start + content {
        return false;
    }
    let mut item: Option<std::ops::Range<usize>> = None;
    let mut empty = false;
    let mut blocked = false;
    for (event, span) in Parser::new_ext(source, options()).into_offset_iter() {
        match event {
            Event::Start(Tag::Item) if span.start <= at && at <= span.end => {
                item = Some(span);
                empty = true;
            }
            Event::End(pulldown_cmark::TagEnd::Item) if item.as_ref() == Some(&span) => break,
            Event::Start(
                Tag::CodeBlock(_)
                | Tag::HtmlBlock
                | Tag::MetadataBlock(_)
                | Tag::Table(_)
                | Tag::FootnoteDefinition(_)
                | Tag::Link { .. }
                | Tag::Image { .. },
            )
            | Event::Code(_)
            | Event::Html(_)
            | Event::InlineHtml(_)
            | Event::InlineMath(_)
            | Event::DisplayMath(_) => {
                if span.start <= at && at <= span.end {
                    blocked = true;
                }
                if item.is_some() {
                    empty = false;
                }
            }
            Event::TaskListMarker(_) if item.is_some() => {}
            Event::Start(_) | Event::Text(_) | Event::Rule | Event::SoftBreak | Event::HardBreak
                if item.is_some() =>
            {
                empty = false;
            }
            _ => {}
        }
    }
    if blocked {
        return false;
    }
    if item.is_some() && empty {
        return true;
    }
    // CommonMark parses an empty `- ` line immediately after paragraph text
    // (such as a nested `  - ` under `- parent`) as a Setext H2 underline until
    // content is typed. Probe inserting a single plain character at `at` to
    // certify that the line actually forms an empty list item slot.
    let probe = candidate(source, &(at..at), "x");
    let mut probe_item: Option<std::ops::Range<usize>> = None;
    let mut probe_only_placeholder = false;
    let mut probe_saw_placeholder = false;
    let mut probe_blocked = false;
    for (event, span) in Parser::new_ext(&probe, options()).into_offset_iter() {
        match event {
            Event::Start(Tag::Item) if span.start <= at && at + 1 <= span.end => {
                probe_item = Some(span);
                probe_only_placeholder = true;
                probe_saw_placeholder = false;
            }
            Event::End(pulldown_cmark::TagEnd::Item) if probe_item.as_ref() == Some(&span) => break,
            Event::Start(
                Tag::CodeBlock(_)
                | Tag::HtmlBlock
                | Tag::MetadataBlock(_)
                | Tag::Table(_)
                | Tag::FootnoteDefinition(_)
                | Tag::Heading { .. }
                | Tag::Link { .. }
                | Tag::Image { .. },
            )
            | Event::Code(_)
            | Event::Html(_)
            | Event::InlineHtml(_)
            | Event::InlineMath(_)
            | Event::DisplayMath(_) => {
                if span.start <= at && at + 1 <= span.end {
                    probe_blocked = true;
                }
                if probe_item.is_some() {
                    probe_only_placeholder = false;
                }
            }
            Event::Start(Tag::Paragraph) | Event::End(pulldown_cmark::TagEnd::Paragraph)
                if probe_item.is_some() => {}
            Event::TaskListMarker(_) if probe_item.is_some() => {}
            Event::Text(_) if probe_item.is_some() => {
                if !probe_saw_placeholder
                    && span.start == at
                    && span.end >= at + 1
                    && &probe[at..at + 1] == "x"
                    && probe[at + 1..span.end].bytes().all(|b| matches!(b, b' ' | b'\t'))
                {
                    probe_saw_placeholder = true;
                } else {
                    probe_only_placeholder = false;
                }
            }
            Event::Start(_) | Event::Rule | Event::SoftBreak | Event::HardBreak
                if probe_item.is_some() =>
            {
                probe_only_placeholder = false;
            }
            _ => {}
        }
    }
    probe_item.is_some() && probe_only_placeholder && probe_saw_placeholder && !probe_blocked
}

/// Byte offset within a physical line where an empty list item's content
/// starts, after optional quote markers, indentation, the list marker, spaces
/// and an optional task marker.
fn list_content_offset(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut i = 0;
    loop {
        let mut j = i;
        while j < bytes.len() && bytes[j] == b' ' && j - i < 3 {
            j += 1;
        }
        if bytes.get(j) == Some(&b'>') {
            j += 1;
            if bytes.get(j) == Some(&b' ') {
                j += 1;
            }
            i = j;
        } else {
            break;
        }
    }
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
        i += 1;
    }
    match bytes.get(i)? {
        b'-' | b'*' | b'+' => i += 1,
        b'0'..=b'9' => {
            let digits = bytes[i..].iter().take_while(|b| b.is_ascii_digit()).count();
            if digits > 9 || !matches!(bytes.get(i + digits), Some(b'.' | b')')) {
                return None;
            }
            i += digits + 1;
        }
        _ => return None,
    }
    if i < bytes.len() && !matches!(bytes[i], b' ' | b'\t') {
        return None;
    }
    // One separating space belongs to the marker; further padding is content
    // whitespace, so a caret right after the marker space is in the slot.
    if i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
        i += 1;
    }
    let pad = i;
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
        i += 1;
    }
    if bytes.get(i) == Some(&b'[')
        && matches!(bytes.get(i + 1), Some(b' ' | b'x' | b'X'))
        && bytes.get(i + 2) == Some(&b']')
    {
        i += 3;
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
            i += 1;
        }
    } else {
        i = pad;
    }
    Some(i)
}

fn escape(raw: &str, must_escape: impl Fn(char) -> bool) -> String {
    let mut escaped = String::with_capacity(raw.len());
    for c in raw.chars() {
        if must_escape(c) { escaped.push('\\'); }
        escaped.push(c);
    }
    escaped
}

pub fn reference(
    source: &str,
    selection: [usize; 2],
    kind: Kind,
    label: &str,
    destination: &Destination,
) -> Result<Patch, Error> {
    let range = plain_selection(source, selection)?;
    if label.len() > MAX_LABEL || label.chars().any(disallowed_char)
        || (kind == Kind::Link && label.trim().is_empty())
    {
        return Err(Error::Label);
    }
    let label = escape(label, |c| c.is_ascii_punctuation());
    let dest = escape(destination.as_str(), |c| matches!(c, '&' | '<' | '>' | '\\'));
    let marker = if kind == Kind::Image { "!" } else { "" };
    let replacement = format!("{marker}[{label}](<{dest}>)");
    let probe = candidate(source, &range, &replacement);
    let wanted = range.start..range.start + replacement.len();
    let confirmed = Parser::new_ext(&probe, options()).into_offset_iter().any(|(event, span)| {
        if span != wanted { return false; }
        match (kind, event) {
            (Kind::Link, Event::Start(Tag::Link { link_type: LinkType::Inline, dest_url, title, .. }))
            | (Kind::Image, Event::Start(Tag::Image { link_type: LinkType::Inline, dest_url, title, .. })) => {
                dest_url.as_ref() == destination.as_str() && title.is_empty()
            }
            _ => false,
        }
    });
    if !confirmed { return Err(Error::Context); }
    let left = range.start + marker.len() + 1;
    let right = left + label.len();
    let selection = if selection[0] > selection[1] { [right, left] } else { [left, right] };
    Ok(Patch { range, replacement, selection })
}

#[derive(Clone, Copy,Debug,PartialEq,Eq)]
pub enum BlockTemplate{Code,Math,Mermaid,Table}

// Parser container spans may include trailing blank physical lines. Only
// actual content to the right denotes an interior structural slot. The
// generated block still has to be independently recognized at top level.
// Unclosed code, HTML, metadata and math remain protected even at EOF.
fn protected_blank_context(source:&str,at:&Range<usize>)->bool {
    Parser::new_ext(source,options()).into_offset_iter().any(|(event,span)|{
        if !touches(&span,at){return false}
        match event{
            Event::Start(Tag::List(_)|Tag::BlockQuote(_)|Tag::Table(_)|Tag::FootnoteDefinition(_)|Tag::DefinitionList)|Event::Rule =>
                !source.get(at.start..span.end).is_some_and(|tail|tail.bytes().all(|b|b.is_ascii_whitespace())),
            Event::Start(Tag::CodeBlock(_)|Tag::HtmlBlock|Tag::MetadataBlock(_))|Event::Html(_)|Event::DisplayMath(_)=>true,
            _=>false,
        }
    })
}

fn blank_block_slot(source:&str,selection:[usize;2])->Result<(Range<usize>,&'static str,&'static str),Error>{
    let at=selected(source,selection)?;
    if !at.is_empty(){return Err(Error::BlankLine)}
    let range=line_start(source,at.start)..line_end(source,at.end);
    if range.end<at.end||range.len()>3||!source[range.clone()].bytes().all(|b|b==b' '){return Err(Error::BlankLine)}
    if protected_blank_context(source,&at){
        return Err(Error::Context)
    }
    let before=&source[..range.start];let tail=&source[range.end..];
    let eol=if tail.starts_with("\r\n")||(tail.is_empty()&&before.ends_with("\r\n")){"\r\n"}else{"\n"};
    let previous=before.strip_suffix('\n').map(|s|s.rsplit('\n').next().unwrap_or(""));
    let leading=if previous.is_some_and(|p|!p.trim().is_empty()){eol}else{""};
    Ok((range,eol,leading))
}
/// Live-only image insertion: a blank caret line produces an actual standalone
/// image root, not a mixed prose paragraph. Reuse the ordinary reference
/// serializer and block boundary policy, preserve all outside bytes.
pub fn live_image_reference(source:&str,selection:[usize;2],label:&str,destination:&Destination)->Result<Patch,Error>{
    let (range,eol,leading)=match blank_block_slot(source,selection){
        Ok(slot)=>slot,
        Err(Error::BlankLine)=>return reference(source,selection,Kind::Image,label,destination),
        Err(e)=>return Err(e),
    };
    let token=reference(source,selection,Kind::Image,label,destination)?.replacement;
    let start=range.start+leading.len();
    let replacement=format!("{leading}{token}{eol}");
    let probe=candidate(source,&range,&replacement);
    let view=crate::live_edit::Projection::parse(&probe).map_err(|_|Error::Context)?;
    let obj=view.image(start).ok_or(Error::Context)?;
    if obj.source!=(start..start+token.len())||obj.alt!=label||obj.destination!=destination.as_str(){return Err(Error::Context)}
    let caret=range.start+replacement.len();
    let displayed=view.to_display(caret);
    if view.source_selection(displayed,displayed).ok()!=Some((caret,caret)){return Err(Error::Context)}
    Ok(Patch{range,replacement,selection:[caret;2]})
}

/// Live-only private formula draft insertion. Exact blank slot, original
/// surrounding bytes and local EOL policy; a certified math object is required.
pub(crate) fn live_math_formula(source:&str,selection:[usize;2],draft:&str)->Result<Patch,Error>{
    let (range,eol,leading)=blank_block_slot(source,selection)?;
    let body=crate::live_edit::draft_body("",draft,eol=="\r\n").map_err(|e|
        if e==crate::live_edit::Refusal::Limit{Error::TooLarge}else{Error::Context})?;
    let start=range.start+leading.len();
    let token=format!("$${eol}{body}{eol}$$");
    let replacement=format!("{leading}{token}{eol}");
    let probe=candidate(source,&range,&replacement);
    let view=crate::live_edit::Projection::parse(&probe).map_err(|_|Error::Context)?;
    let obj=view.math(start).ok_or(Error::Context)?;
    if obj.source!=(start..start+token.len())||obj.body_text()!=body{return Err(Error::Context)}
    Ok(Patch{range,replacement,selection:[start;2]})
}

/// Live-only Mermaid insertion with an explicit private draft. Same blank
/// slot and EOL policy as formula objects; prove the entire new fence.
pub(crate) fn live_mermaid_diagram(source:&str, selection:[usize;2], draft:&str) -> Result<Patch,Error> {
    let (range,eol,leading) = blank_block_slot(source,selection)?;
    let body = crate::live_edit::diagram_draft_body("",draft,eol=="\r\n").map_err(|e|
        if e==crate::live_edit::Refusal::Limit {Error::TooLarge} else {Error::Context})?;
    let start=range.start+leading.len();
    let fence=char::from(96).to_string().repeat(3);
    let token=format!("{fence}mermaid{eol}{body}{eol}{fence}");
    let replacement=format!("{leading}{token}{eol}");
    let probe=candidate(source,&range,&replacement);
    let view=crate::live_edit::Projection::parse(&probe).map_err(|_|Error::Context)?;
    let obj=view.diagram(start).ok_or(Error::Context)?;
    if obj.source!=(start..start+token.len())||obj.body_text()!=body{return Err(Error::Context)}
    Ok(Patch{range,replacement,selection:[start;2]})
}

/// Insert a small top-level native Markdown template at a blank cursor line.
/// Never rewrite existing blocks; verify the parser sees the intended node.
pub fn template(source:&str,selection:[usize;2],kind:BlockTemplate)->Result<Patch,Error>{
    use BlockTemplate::*;
    let (range,eol,leading)=blank_block_slot(source,selection)?;
    let (lines,marker,start_offset):(&[&str],&str,usize)=match kind{
        Code=>(&["```text","code","```"],"code",0),
        Math=>(&["$$","x^2","$$"],"x^2",0),
        Mermaid=>(&["```mermaid","flowchart TD","  A[Start] --> B[End]","```"],"Start",0),
        Table=>(&["| Column 1 | Column 2 |","| --- | --- |","| Value |  |"],"Column 1",0),
    };
    let body=lines.join(eol);
    let replacement=format!("{leading}{body}{eol}");
    let probe=candidate(source,&range,&replacement);
    let start=range.start+leading.len();
    let body_end=start+body.len();
    let mut depth=0usize;
    let mut confirmed=false;
    for (event,span) in Parser::new_ext(&probe,options()).into_offset_iter(){
        match event{
            Event::Start(tag)=>{
                let matches=match (&tag,kind){
                    (Tag::CodeBlock(CodeBlockKind::Fenced(info)),Code)=>info.as_ref()=="text",
                    (Tag::CodeBlock(CodeBlockKind::Fenced(info)),Mermaid)=>info.as_ref()=="mermaid",
                    (Tag::Table(_),Table)=>true,
                    _=>false,
                };
                if matches&&depth==0&&span.start==start&&span.end>=body_end&&span.end<=range.start+replacement.len()+eol.len(){confirmed=true;}
                depth+=1;
            },
            Event::End(_)=>depth=depth.saturating_sub(1),
            Event::DisplayMath(value) if kind==Math&&depth<=1&&span.start==start&&span.end>=body_end&&value.trim()=="x^2"=>confirmed=true,
            _=>{}
        }
    }
    if !confirmed{return Err(Error::Context)}
    let at=start+body[start_offset..].find(marker).ok_or(Error::Context)?+start_offset;
    Ok(Patch{range,replacement,selection:[at,at+marker.len()]})
}

pub fn rule(source: &str, selection: [usize; 2]) -> Result<Patch, Error> {
    let at = selected(source, selection)?;
    if !at.is_empty() { return Err(Error::BlankLine); }
    let range = line_start(source, at.start)..line_end(source, at.end);
    if range.end < at.end || range.len() > 3 || !source[range.clone()].bytes().all(|b| b == b' ') {
        return Err(Error::BlankLine);
    }
    if protected_blank_context(source,&at) { return Err(Error::Context); }

    let tail = &source[range.end..];
    let before = &source[..range.start];
    // Use the adjacent physical EOL. No existing EOL or surrounding bytes are rewritten.
    let eol = if tail.starts_with("\r\n") || (tail.is_empty() && before.ends_with("\r\n")) { "\r\n" } else { "\n" };
    let previous = before.strip_suffix('\n').map(|s| s.rsplit('\n').next().unwrap_or(""));
    let next = tail.strip_prefix("\r\n").or_else(|| tail.strip_prefix('\n'));
    let leading = if previous.is_some_and(|p| !p.trim().is_empty()) { eol } else { "" };
    let trailing = if next.is_none_or(|s| !s.split('\n').next().unwrap_or("").trim().is_empty()) { eol } else { "" };
    let replacement = format!("{leading}---{trailing}");
    let probe = candidate(source, &range, &replacement);
    let start = range.start + leading.len();
    let mut depth = 0usize;
    let confirmed = Parser::new_ext(&probe, options()).into_offset_iter().any(|(event, span)| match event {
        Event::Start(_) => { depth += 1; false },
        Event::End(_) => { depth = depth.saturating_sub(1); false },
        Event::Rule => depth == 0 && span.start == start && probe[span].trim_end_matches(['\r', '\n']) == "---",
        _ => false,
    });
    if !confirmed { return Err(Error::Context); }
    let caret = start + 3 + eol.len();
    Ok(Patch { range, replacement, selection: [caret; 2] })
}

fn candidate(source: &str, range: &Range<usize>, replacement: &str) -> String {
    [&source[..range.start], replacement, &source[range.end..]].concat()
}

#[cfg(test)]
mod tests;

/// Largest table the toolbar grid picker offers on either axis.
pub const TABLE_GRID_MAX: usize = 20;

fn line_is_blank(line: &str) -> bool {
    line.trim_matches([' ', '\t', '\r']).is_empty()
}

/// The caret or selection touches code, HTML, metadata, math, a table or a
/// definition, where an inserted table would be literal text or corrupt a block.
fn protected_inline_context(source: &str, at: &Range<usize>) -> bool {
    Parser::new_ext(source, options()).into_offset_iter().any(|(event, span)| {
        if !touches(&span, at) { return false }
        match event {
            Event::Start(Tag::CodeBlock(_) | Tag::HtmlBlock | Tag::MetadataBlock(_) | Tag::Table(_)
                | Tag::TableHead | Tag::TableRow | Tag::TableCell | Tag::FootnoteDefinition(_) | Tag::DefinitionList
                | Tag::List(_) | Tag::Item | Tag::BlockQuote(_))
            | Event::Code(_) | Event::Html(_) | Event::InlineHtml(_) | Event::DisplayMath(_) | Event::InlineMath(_) => true,
            _ => false,
        }
    })
}

/// Plan a \`cols\` x \`rows\` GFM table (one header row, one delimiter row and
/// \`rows - 1\` empty body rows) at the caret or in place of the selection.
///
/// A caret on a blank line reuses that line like the fixed block templates. A
/// caret or selection inside text splits the line at the selection edges and
/// separates the table from neighbouring text with blank lines, so the table is
/// always recognised as its own block. The caret lands inside the first header
/// cell. Protected contexts (code, HTML, math, existing tables) are refused.
pub fn table_grid(source: &str, selection: [usize; 2], cols: usize, rows: usize) -> Result<Patch, Error> {
    if cols == 0 || rows == 0 || cols > TABLE_GRID_MAX || rows > TABLE_GRID_MAX {
        return Err(Error::Context);
    }
    let at = selected(source, selection)?;
    let header = format!("|{}", "  |".repeat(cols));
    let delimiter = format!("|{}", "---|".repeat(cols));
    let caret_in_header = 2;
    if at.is_empty() && let Ok((range, eol, leading)) = blank_block_slot(source, selection) {
        let mut lines = vec![header.clone(), delimiter.clone()];
        lines.extend(std::iter::repeat_n(header.clone(), rows - 1));
        let body = lines.join(eol);
        let replacement = format!("{leading}{body}{eol}");
        let start = range.start + leading.len();
        let probe = candidate(source, &range, &replacement);
        if !table_confirmed(&probe, start, start + body.len()) {
            return Err(Error::Context);
        }
        let caret = start + caret_in_header;
        return Ok(Patch { range, replacement, selection: [caret; 2] });
    }
    if protected_inline_context(source, &at) {
        return Err(Error::Context);
    }
    let first_line = line_start(source, at.start);
    let last_line = line_end(source, at.end);
    // Whitespace-only edges of the selection are absorbed into block boundaries.
    let range = if source[first_line..at.start].trim().is_empty() { first_line } else { at.start }
        ..if source[at.end..last_line].trim().is_empty() { last_line } else { at.end };
    let before = &source[..range.start];
    let tail = &source[range.end..];
    let eol = if tail.starts_with("\r\n") || before.ends_with("\r\n") || (tail.is_empty() && source.contains("\r\n")) {
        "\r\n"
    } else {
        "\n"
    };
    let starts_line = range.start == line_start(source, range.start);
    let ends_line = range.end == line_end(source, range.end);
    let previous = before.strip_suffix('\n').map(|s| s.rsplit('\n').next().unwrap_or(""));
    let leading = if !starts_line {
        format!("{eol}{eol}")
    } else if previous.is_some_and(|p| !line_is_blank(p)) {
        eol.to_owned()
    } else {
        String::new()
    };
    let rest = tail.strip_prefix("\r\n").or_else(|| tail.strip_prefix('\n'));
    let trailing = if !ends_line {
        format!("{eol}{eol}")
    } else if rest.is_none() {
        eol.to_owned()
    } else if rest.is_some_and(|r| !line_is_blank(r.split('\n').next().unwrap_or(""))) {
        eol.to_owned()
    } else {
        String::new()
    };
    let mut lines = vec![header.clone(), delimiter];
    lines.extend(std::iter::repeat_n(header, rows - 1));
    let body = lines.join(eol);
    let replacement = format!("{leading}{body}{trailing}");
    let start = range.start + leading.len();
    let probe = candidate(source, &range, &replacement);
    if !table_confirmed(&probe, start, start + body.len()) {
        return Err(Error::Context);
    }
    let caret = start + caret_in_header;
    Ok(Patch { range, replacement, selection: [caret; 2] })
}

fn table_confirmed(probe: &str, start: usize, body_end: usize) -> bool {
    let mut depth = 0usize;
    for (event, span) in Parser::new_ext(probe, options()).into_offset_iter() {
        match event {
            Event::Start(tag) => {
                if matches!(tag, Tag::Table(_)) && depth == 0 && span.start == start && span.end >= body_end {
                    return true;
                }
                depth += 1;
            }
            Event::End(_) => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    false
}


#[cfg(test)]
mod issue_124_tests {
    use super::*;

    #[test]
    fn nested_and_quoted_empty_list_slots_admit_links_and_preserve_guards() {
        let frag = Destination::parse_link("#target").unwrap();
        let https = Destination::parse_link("https://example.test").unwrap();

        for (src, marker) in [
            ("- parent\n  - \n\nAfter\n", "  - "),
            ("- [First](#first)\n  - \n\nAfter\n", "  - "),
            ("- a\n  - b\n    - \n\nAfter\n", "    - "),
            ("- parent\n  * \n\nAfter\n", "  * "),
            ("- parent\n  + \n\nAfter\n", "  + "),
            ("- parent\n  1. \n\nAfter\n", "  1. "),
            ("- parent\n  - [ ] \n\nAfter\n", "  - [ ] "),
            ("> - parent\n>   - \n\nAfter\n", ">   - "),
        ] {
            let at = src.find(marker).unwrap() + marker.len();
            assert_eq!(plain_selection(src, [at, at]), Ok(at..at), "plain_selection failed for {src:?}");
            for dest in [&frag, &https] {
                let patch = reference(src, [at, at], Kind::Link, "Label", dest)
                    .unwrap_or_else(|e| panic!("reference failed ({e:?}) for {src:?} dest={}", dest.as_str()));
                let mut out = src.to_owned();
                out.replace_range(patch.range, &patch.replacement);
                assert!(out.contains(&format!("{marker}[Label](<{}>)", dest.as_str())), "{out:?}");
            }
        }

        // Negative controls stay rejected
        assert!(plain_selection("    - \n", [6, 6]).is_err());
        assert!(plain_selection("```\n- \n```\n", [6, 6]).is_err());
        assert!(plain_selection("- item\n", [1, 1]).is_err());
        assert!(plain_selection("foo\n---\n", [7, 7]).is_err());
        assert!(plain_selection("| - |\n|---|\n", [4, 4]).is_err());
    }
}
