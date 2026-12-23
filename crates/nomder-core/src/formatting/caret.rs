//! Safe inline starter when there is a caret but no selected/native word.
//! The existing planner proves the wrapper against an injected placeholder;
//! the returned edit is an insertion into the original bytes only.
use super::{Action, Patch, Rejection, boundary, line_start, line_end, mark_matches, options, plan, insert};
use pulldown_cmark::{Event, Parser, Tag};

const PLACEHOLDER: &str = "text";

fn ambiguous_neighbor(c: char) -> bool {
    matches!(c, '*' | '_' | '~' | '`' | '\\' | '[' | ']' | '(' | ')' | '<' | '>' | '$' | '!' | '#' | '|')
}

fn plain_slot(source: &str, at: usize) -> bool {
    // Do not transform an existing delimiter/escape run into different markup.
    if source[..at].chars().next_back().is_some_and(ambiguous_neighbor)
        || source[at..].chars().next().is_some_and(ambiguous_neighbor) { return false; }
    let line = &source[line_start(source, at)..line_end(source, at)];
    if line.bytes().all(|b| b == b' ') {
        // Same bounded, top-level blank-line proof as native block insertion.
        return insert::rule(source, [at; 2]).is_ok();
    }
    let mut text_slot = false;
    for (event, span) in Parser::new_ext(source, options()).into_offset_iter() {
        if span.start <= at && at < span.end && matches!(event,
            Event::Start(Tag::CodeBlock(_) | Tag::Table(_) | Tag::Link { .. } | Tag::Image { .. }
                | Tag::HtmlBlock | Tag::Strong | Tag::Emphasis | Tag::Strikethrough)
            | Event::Code(_) | Event::InlineMath(_) | Event::DisplayMath(_) | Event::Html(_) | Event::InlineHtml(_)) {
            return false;
        }
        if span.start <= at && at <= span.end && matches!(event, Event::Text(_)) {
            text_slot = true;
        }
    }
    text_slot
}

pub fn plan_caret(source: &str, at: usize, action: Action) -> Result<Option<Patch>, Rejection> {
    use Rejection::*;
    if !matches!(action, Action::Bold | Action::Italic | Action::Strike | Action::Code) {
        return plan(source, [at; 2], action);
    }
    if !boundary(source, at) { return Err(Unsupported); }
    if source.len().saturating_add(PLACEHOLDER.len()) > insert::MAX_COMMAND_SOURCE_BYTES { return Err(TooLarge); }
    if !plain_slot(source, at) { return Err(Unsupported); }
    let probe = [&source[..at], PLACEHOLDER, &source[at..]].concat();
    let Some(mut patch) = plan(&probe, [at, at + PLACEHOLDER.len()], action)? else { return Err(Unsupported); };
    if patch.range != (at..at + PLACEHOLDER.len()) { return Err(Unsupported); }
    let local = patch.selection[0].checked_sub(at).zip(patch.selection[1].checked_sub(at)).ok_or(Unsupported)?;
    if patch.replacement.get(local.0..local.1) != Some(PLACEHOLDER) { return Err(Unsupported); }
    // The existing inline planner proves a local line. Also prove that the new
    // marker really exists at this exact insertion in the complete document.
    let result = [&source[..at], &patch.replacement, &source[at..]].concat();
    let inserted = at..at + patch.replacement.len();
    let confirmed = Parser::new_ext(&result, options()).into_offset_iter().any(|(event, span)| {
        span == inserted && match event {
            Event::Code(_) => action == Action::Code,
            Event::Start(tag) => mark_matches(&tag, action),
            _ => false,
        }
    });
    if !confirmed { return Err(Unsupported); }
    patch.range = at..at;
    Ok(Some(patch))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_insertion_and_selected_placeholder() {
        for (action, wrapper) in [(Action::Bold,"**text**"), (Action::Italic,"*text*"),
            (Action::Strike,"~~text~~"),(Action::Code,"`text`")] {
            for (source, at) in [("",0),("\n",0),("Alpha Bravo",5),("# Heading",2),("你好 世界",6),("First\r\n\r\nLast",7)] {
                let patch = plan_caret(source,at,action).unwrap().unwrap();
                assert_eq!(patch.range,at..at);
                assert_eq!(patch.replacement,wrapper);
                let result = [&source[..at],&patch.replacement,&source[at..]].concat();
                assert_eq!(&result[patch.selection[0]..patch.selection[1]],PLACEHOLDER);
            }
        }
    }

    #[test]
    fn ambiguous_or_unproven_contexts_are_not_edited() {
        for (source,at) in [("# Heading",0),("**bold**",3),("`literal`",3),("[link](https://example.com)",3),
            ("```text\nInside\n```",10),("    code",5),("x\\*y",2),("a\r\nb",2),("你好",1)] {
            assert_eq!(plan_caret(source,at,Action::Bold),Err(Rejection::Unsupported),"source {source:?}, caret {at}");
        }
        assert_eq!(plan_caret(&"x".repeat(insert::MAX_COMMAND_SOURCE_BYTES),0,Action::Bold),Err(Rejection::TooLarge));
    }
}
