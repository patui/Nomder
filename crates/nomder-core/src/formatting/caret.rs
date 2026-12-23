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
        // Inline text need not occupy a top-level horizontal rule slot. A
        // Markdown container may include its trailing blank lines. Prove the
        // actual placeholder in the complete result below, not an unrelated
        // block insertion. Code/table/HTML and ambiguous contexts still reject.
        return line.len() <= 3;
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
    if text_slot { return true; }
    // An empty container line (`- `, `3. `, `- [ ] `, `  - `, `> `, `# `) has no
    // Text event, and trailing spaces are excluded from Text spans. Both are
    // plain inline positions when the caret is at or after the line's block
    // content start and only spaces follow it. The complete-result proof in
    // plan_caret remains the final gate for code, tables, HTML and the like.
    let start = line_start(source, at);
    let end = line_end(source, at);
    content_start(&source[start..end]).is_some_and(|content| at >= start + content)
        && at <= end && source.as_bytes()[at..end].iter().all(|&b| b == b' ')
        // A thematic break (`---`, `- - -`) or a Setext underline (`===` under a
        // paragraph) has no Text event either; appending there would turn that
        // block into a paragraph, so keep refusing those lines.
        && !(source[start..end].trim().bytes().all(|b| matches!(b, b'-' | b'=' | b' '))
            && Parser::new_ext(source, options()).into_offset_iter().any(|(event, span)| {
                span.start <= end && start <= span.end && matches!(event,
                    Event::Rule | Event::Start(Tag::Heading { .. }))
            }))
}

/// Byte offset within `line` where its inline content begins, or None when the
/// line's container prefix is not recognized (nested quotes, indented code...).
fn content_start(line: &str) -> Option<usize> {
    let (indent, len, kind) = super::prefix(line);
    if kind != super::Prefix::Invalid { return Some(indent + len); }
    // prefix() rejects indentation beyond three spaces, but a nested list item
    // such as `    - ` is still a list item. Recognize that marker only.
    let indent = line.bytes().take_while(|&b| b == b' ').count();
    if indent <= 3 { return None; }
    let rest = &line[indent..];
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let marker_end = if matches!(rest.as_bytes().first(), Some(b'-' | b'+' | b'*')) {
        1
    } else if (1..=9).contains(&digits) && matches!(rest.as_bytes().get(digits), Some(b'.' | b')')) {
        digits + 1
    } else { return None; };
    let separator = rest[marker_end..].bytes().take_while(|&b| b == b' ').count();
    if separator == 0 || separator > 4 { return None; }
    let mut body = marker_end + separator;
    for check in ["[ ]", "[x]", "[X]", "[~]"] {
        if rest[body..].strip_prefix(check).is_some_and(|tail| tail.is_empty() || tail.starts_with(' ')) {
            body += check.len();
            body += rest[body..].bytes().take_while(|&b| b == b' ').count();
            break;
        }
    }
    Some(indent + body)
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
    fn inline_caret_matrix_across_surrounding_markdown_blocks() {
        let eof=["", "\n", " ", "  ", "   ", "Plain\n\n", "- One\n- Two\n", "- One\n- Two\n\n", "- One\n- Two\n\n\n",
            "3. One\n4. Two\n\n", "- [x] Done\n- [ ] Next\n\n", "- Root\n  - Leaf\n\n",
            "> Quote\n\n", "```md\ntext\n```\n\n", "|a|b|\n|---|---|\n|1|2|\n\n", "---\n", "你好\r\n\r\n",
            "<div>\ntext\n</div>\n\n", "---\na: b\n---\n\n"];
        let interior=[("- One\n\n## Next\n",6),("- One\n\n- Two\n",6),("Plain\n\nNext\n",6)];
        for (source,at) in eof.into_iter().map(|s|(s,s.len())).chain(interior) {
            for action in [Action::Bold,Action::Italic,Action::Strike,Action::Code] {
                let p=plan_caret(source,at,action).unwrap_or_else(|e|panic!("{source:?} at {at}, {action:?}: {e:?}")).unwrap();
                assert_eq!(p.range,at..at);
                let result=[&source[..at],&p.replacement,&source[at..]].concat();
                assert_eq!(&result[p.selection[0]..p.selection[1]],PLACEHOLDER);
                assert_eq!(&result[..at],&source[..at]);
                assert_eq!(&result[at+p.replacement.len()..],&source[at..]);
            }
        }
    }

    #[test]
    fn inline_caret_matrix_rejects_unsafe_or_ambiguous_blocks() {
        let cases=[("```md\ninside\n\n",None),("~~~md\ninside\n\n",None),("    ",None),("\t",None),("    code\n    ",None),
            ("|a|b|\n|---|---|\n|1|2|\n",None),("# Heading",Some(0)),("**bold**",Some(3)),("a `code`",Some(4)),
            ("[link](https://example.com)",Some(3)),("![alt](image.png)",Some(3)),("x\\*y",Some(2)),("a\r\nb",Some(2)),("你好",Some(1)),("$x+y$",Some(2)),
            ("<script>\ninside\n\n",None),("<!--\ninside\n\n",None)];
        for (source,at) in cases {
            let at=at.unwrap_or(source.len());
            for action in [Action::Bold,Action::Italic,Action::Strike,Action::Code] {
                assert!(plan_caret(source,at,action).is_err(),"{source:?}, {at}, {action:?}");
            }
        }
    }

    #[test]
    fn list_tail_cross_product_including_crlf_and_selected_text() {
        let list_families=[("- 天气", "- 你好"),("+ One","+ Two"),("* One","* Two"),
            ("7. One","8. Two"),("7) One","8) Two"),("- [x] One","- [ ] Two"),
            ("- Root","  - Leaf")];
        for (first,last) in list_families {
            for eol in ["\n","\r\n"] {
                for blanks in 1..=3 {
                    let source=format!("{first}{eol}{last}{}",eol.repeat(blanks));
                    let at=source.len();
                    for action in [Action::Bold,Action::Italic,Action::Strike,Action::Code] {
                        let p=plan_caret(&source,at,action).unwrap_or_else(|e|panic!("{source:?}, {action:?}: {e:?}")).unwrap();
                        assert_eq!(p.range,at..at);
                        assert_eq!(&p.replacement[p.selection[0]-at..p.selection[1]-at],PLACEHOLDER);
                    }
                }
                let source=format!("{first}{eol}{last}{eol}普通 plain{eol}");
                let start=source.find("普通").unwrap();let end=start+"普通".len();
                for action in [Action::Bold,Action::Italic,Action::Strike,Action::Code] {
                    for selection in [[start,end],[end,start]] {
                        let p=plan(&source,selection,action).unwrap().unwrap();
                        assert_eq!(p.range,start..end);
                        let next=[&source[..start],&p.replacement,&source[end..]].concat();
                        assert_eq!(&next[..start],&source[..start]);
                        assert_eq!(&next[start+p.replacement.len()..],&source[end..]);
                        let [a,b]=p.selection;assert_eq!(&next[a.min(b)..a.max(b)],"普通");
                    }
                }
            }
        }
    }

    #[test]
    fn top_level_block_commands_share_safe_trailing_container_boundaries() {
        let positives=["", "- One\n- Two\n", "- One\n- Two\n\n", "3. One\n4. Two\n\n",
            "- [x] Done\n- [ ] Still\n\n", "- Root\n  - Leaf\n\n", "> Quote\n\n",
            "|a|b|\n|---|---|\n|1|2|\n", "```md\ntext\n```\n\n", "- 一\r\n- 二\r\n\r\n"];
        for source in positives {
            let at=source.len();
            let patch=insert::rule(source,[at;2]).unwrap_or_else(|e|panic!("rule {source:?}: {e:?}"));
            assert_eq!(patch.range,at..at);
            for kind in [insert::BlockTemplate::Code,insert::BlockTemplate::Table,insert::BlockTemplate::Math,insert::BlockTemplate::Mermaid] {
                let patch=insert::template(source,[at;2],kind).unwrap_or_else(|e|panic!("{kind:?} {source:?}: {e:?}"));
                assert_eq!(patch.range,at..at);
            }
        }
        // The same block-level command must not silently break a still-open
        // fenced block or split the interior of a list around a following item.
        for (source,at) in [("```md\ninside\n\n",13),("- One\n\n- Two\n",6),("- Root\n  - Leaf\n\n  - Next\n",16)] {
            assert!(insert::rule(source,[at;2]).is_err(),"{source:?}");
            for kind in [insert::BlockTemplate::Code,insert::BlockTemplate::Table,insert::BlockTemplate::Math,insert::BlockTemplate::Mermaid] {
                assert!(insert::template(source,[at;2],kind).is_err(),"{kind:?}, {source:?}");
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


    fn apply_caret(source: &str, at: usize, action: Action) -> Result<String, Rejection> {
        let patch = plan_caret(source, at, action)?.unwrap();
        assert_eq!(patch.range, at..at);
        let result = [&source[..at], &patch.replacement, &source[at..]].concat();
        let [x, y] = patch.selection; assert_eq!(&result[x.min(y)..x.max(y)], PLACEHOLDER);
        Ok(result)
    }

    #[test]
    fn caret_on_empty_continued_items_and_after_trailing_spaces_inserts_inline_markup() {
        const ACTIONS: [(Action, &str); 4] = [(Action::Bold, "**text**"), (Action::Italic, "*text*"),
            (Action::Strike, "~~text~~"), (Action::Code, "`text`")];
        // Empty items as Enter continuation creates them, plus manually typed ones.
        for item in ["- ", "+ ", "* ", "3. ", "3) ", "- [ ] ", "- [x] ", "- [~] ", "  - ", "  - [ ] ", "> ", "# "] {
            for eol in ["\n", "\r\n"] {
                for source in [item.to_owned(), format!("- One{eol}  - Leaf{eol}{item}"), format!("> Quote{eol}{item}"),
                    format!("{item}{eol}")] {
                    let at = source.rfind(item).unwrap() + item.len();
                    for (action, wrapper) in ACTIONS {
                        let result = apply_caret(&source, at, action)
                            .unwrap_or_else(|e| panic!("{source:?} at {at}, {action:?}: {e:?}"));
                        assert_eq!(result, format!("{}{wrapper}{}", &source[..at], &source[at..]), "{source:?}");
                    }
                }
            }
        }
        // Caret right after trailing spaces, on plain and container lines.
        for line in ["Plain text ", "Plain text  ", "- Two ", "1. Two ", "- [ ] todo ", "> Quote ", "# Heading ", "  - Leaf "] {
            for eol in ["", "\n", "\r\n"] {
                let source = format!("- One\n{line}{eol}");
                let at = "- One\n".len() + line.len();
                for (action, wrapper) in ACTIONS {
                    let result = apply_caret(&source, at, action)
                        .unwrap_or_else(|e| panic!("{source:?} at {at}, {action:?}: {e:?}"));
                    assert_eq!(result, format!("{}{wrapper}{}", &source[..at], &source[at..]), "{source:?}");
                }
            }
        }
        // Caret before the trailing spaces is also a plain slot.
        assert_eq!(apply_caret("text  ", 5, Action::Bold).unwrap(), "text **text** ");
    }

    #[test]
    fn caret_inside_markers_rules_and_unsafe_blocks_stays_rejected() {
        for (source, at) in [("- ", 0), ("- ", 1), ("1. ", 1), ("1. ", 2), ("> ", 1), ("# ", 1),
            ("- [ ] ", 3), ("- Two", 0), ("- Two", 1), ("  - ", 2), ("> > ", 4), ("\t- ", 3),
            ("---", 3), ("- - -", 5), ("- One\n---", 9), ("Para\n===", 8), ("***", 3),
            ("```md\n- \n", 8), ("```\n\n- ", 8), ("```md\ninside \n", 14), ("    - code", 10),
            ("- One\n\n    code ", 16), ("    code ", 9),             ("| a | b |\n| - | - |\n| c | ", 25), ("<div>\n ", 6), ("- **b**", 4), ("- `c` ", 5),
            ("- [link](x) ", 7), ("$x$ ", 2)] {
            for action in [Action::Bold, Action::Italic, Action::Strike, Action::Code] {
                assert!(plan_caret(source, at, action).is_err(), "{source:?}, {at}, {action:?}");
            }
        }
    }
}
