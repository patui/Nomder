//! Regression coverage for deleting fenced code blocks in Live Edit (#145).
use super::{Projection, StructuralEdit};

const DOC: &str = "## 3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n\n```\n→ Nosub 任务层：输入快照、排队、取消、进度、提交与撤销\n→ AudioCppBackend：加载模块、模型加载、会话、请求、结果复制、错误映射\n→ audiocpp.dll：上游 C ABI 与推理。\n```\n\n### 3.1 Nosub 任务层\n\n负责媒体解码。\n";

fn code_span(raw: &str, nth: usize) -> (usize, usize) {
    let p = Projection::parse(raw).unwrap();
    let c = &p.code_blocks[nth];
    (c.visible.start, c.visible.end)
}

/// Delete/Backspace/Cut, forward and reverse, all produce `want`; the visible
/// result is exactly the visible text minus the selection.
fn check(raw: &str, a: usize, b: usize, want: &str) {
    let p = Projection::parse(raw).unwrap();
    for original in [(a, b), (b, a)] {
        for command in [StructuralEdit::Delete, StructuralEdit::Backspace, StructuralEdit::Cut] {
            let ch = p
                .delete_intent(raw, original, a..b, command, false)
                .unwrap_or_else(|e| panic!("{raw:?} {:?} {original:?} {command:?}: {e:?}", &p.visible[a..b]))
                .unwrap_or_else(|| panic!("{raw:?} {original:?} {command:?}: None"));
            assert_eq!(ch.expected, raw);
            assert_eq!(ch.candidate, want, "{raw:?} {:?} {command:?}", &p.visible[a..b]);
            assert_eq!(ch.source_before, p.source_selection(original.0, original.1).unwrap());
            assert_eq!(ch.source_after.0, ch.source_after.1);
            assert_eq!(ch.next.to_display(ch.source_after.0), a);
            assert_eq!(ch.next.visible, format!("{}{}", &p.visible[..a], &p.visible[b..]));
        }
    }
}

fn refused(raw: &str, a: usize, b: usize) {
    let p = Projection::parse(raw).unwrap();
    for original in [(a, b), (b, a)] {
        for command in [StructuralEdit::Delete, StructuralEdit::Backspace, StructuralEdit::Cut] {
            let r = p.delete_intent(raw, original, a..b, command, false);
            assert!(!matches!(r, Ok(Some(_))), "{raw:?} {:?} {command:?} unexpectedly deleted", &p.visible[a..b]);
        }
    }
}

#[test]
fn screenshot_blank_line_above_through_code_block() {
    let (cs, ce) = code_span(DOC, 0);
    check(DOC, cs - 1, ce, "## 3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n\n\n### 3.1 Nosub 任务层\n\n负责媒体解码。\n");
    check(DOC, cs - 1, ce + 1, "## 3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n\n### 3.1 Nosub 任务层\n\n负责媒体解码。\n");
    check(DOC, cs, ce + 1, "## 3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n\n\n### 3.1 Nosub 任务层\n\n负责媒体解码。\n");
}

#[test]
fn whole_visible_code_body_removes_the_fence() {
    let (cs, ce) = code_span(DOC, 0);
    check(DOC, cs, ce, "## 3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n\n\n\n### 3.1 Nosub 任务层\n\n负责媒体解码。\n");
    let raw = "Para\n\n```\ncode\n```\n\nTail\n";
    let (cs, ce) = code_span(raw, 0);
    check(raw, cs, ce, "Para\n\n\n\nTail\n");
    let raw = "Para\n\n```rust\nlet a = 1;\nlet b = 2;\n```\n\nTail\n";
    let (cs, ce) = code_span(raw, 0);
    check(raw, cs, ce, "Para\n\n\n\nTail\n");
    let raw = "Para\n\n~~~\ncode\n~~~\n\nTail\n";
    let (cs, ce) = code_span(raw, 0);
    check(raw, cs, ce, "Para\n\n\n\nTail\n");
    let raw = "```\ncode\n```";
    check(raw, 0, 4, "");
    let raw = "Para\n\n```\ncode\n```";
    let (cs, ce) = code_span(raw, 0);
    check(raw, cs, ce, "Para\n\n");
}

#[test]
fn code_block_with_adjacent_blocks() {
    let p = Projection::parse(DOC).unwrap();
    let (cs, ce) = code_span(DOC, 0);
    let para = p.visible.find("现有").unwrap();
    let sub = p.visible.find("3.1").unwrap();
    check(DOC, para, ce, "## 3. 模块边界\n\n\n\n### 3.1 Nosub 任务层\n\n负责媒体解码。\n");
    check(DOC, cs, sub + "3.1 Nosub 任务层".len(), "## 3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n\n\n\n负责媒体解码。\n");
    check(DOC, cs, p.visible.len(), "## 3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n\n");
    check(DOC, 0, ce, "\n\n### 3.1 Nosub 任务层\n\n负责媒体解码。\n");
    check(DOC, 0, p.visible.len(), "");
    let raw = "**Bold para**\n\n```\ncode\n```\n\n- item\n";
    let (cs, ce) = code_span(raw, 0);
    check(raw, 0, ce, "\n\n- item\n");
    check(raw, cs, Projection::parse(raw).unwrap().visible.len(), "**Bold para**\n\n");
    // Two code blocks selected together.
    let raw = "Para\n\n```\none\n```\n\n```\ntwo\n```\n\nTail\n";
    let (cs, _) = code_span(raw, 0);
    let (_, ce) = code_span(raw, 1);
    check(raw, cs, ce, "Para\n\n\n\nTail\n");
    // One of two code blocks.
    let (_, ce0) = code_span(raw, 0);
    check(raw, cs, ce0, "Para\n\n\n\n```\ntwo\n```\n\nTail\n");
}

#[test]
fn crlf_code_blocks() {
    let raw = "Para\r\n\r\n```\r\na\r\nb\r\n```\r\n\r\nTail\r\n";
    let (cs, ce) = code_span(raw, 0);
    check(raw, cs, ce, "Para\r\n\r\n\r\n\r\nTail\r\n");
    check(raw, cs - 2, ce, "Para\r\n\r\n\r\nTail\r\n");
    check(raw, cs, ce + 2, "Para\r\n\r\n\r\nTail\r\n");
    check(raw, cs, Projection::parse(raw).unwrap().visible.len(), "Para\r\n\r\n");
}

#[test]
fn partial_code_selections_keep_existing_behavior() {
    let p = Projection::parse(DOC).unwrap();
    let (cs, ce) = code_span(DOC, 0);
    let para = p.visible.find("现有").unwrap();
    let sub = p.visible.find("3.1").unwrap();
    refused(DOC, ce - 3, sub + 3);
    refused(DOC, para, cs + 6);
    // Partial body selection stays an in-body edit and keeps the fence.
    let raw = "Para\n\n```\nabc def\n```\n\nTail\n";
    let (cs, ce) = code_span(raw, 0);
    let p = Projection::parse(raw).unwrap();
    let ch = p.delete_intent(raw, (cs + 1, ce - 1), cs + 1..ce - 1, StructuralEdit::Delete, false).unwrap().unwrap();
    assert_eq!(ch.candidate, "Para\n\n```\naf\n```\n\nTail\n");
}

#[test]
fn empty_code_block_collapsed_delete_removes_fence() {
    for (raw, want) in [
        ("Para\n\n```\n\n```\n\nTail\n", "Para\n\n\n\nTail\n"),
        ("```\n\n```\n", "\n"),
        ("Para\n\n```\n\n```\n", "Para\n\n\n"),
    ] {
        let p = Projection::parse(raw).unwrap();
        let at = p.code_blocks[0].visible.start;
        let prev = p.visible[..at].char_indices().next_back().map(|(i, _)| i).unwrap_or(at);
        let next = p.visible[at..].char_indices().nth(1).map(|(i, _)| at + i).unwrap_or(p.visible.len());
        for (command, range) in [
            (StructuralEdit::Backspace, prev..at),
            (StructuralEdit::Delete, at..next),
            (StructuralEdit::Backspace, at..at),
        ] {
            let ch = p
                .delete_intent(raw, (at, at), range.clone(), command, true)
                .unwrap_or_else(|e| panic!("{raw:?} {command:?} {range:?}: {e:?}"))
                .unwrap_or_else(|| panic!("{raw:?} {command:?} {range:?}: None"));
            assert_eq!(ch.candidate, want, "{raw:?} {command:?}");
            assert!(ch.next.code_blocks.is_empty());
            assert_eq!(ch.next.visible, p.visible);
        }
    }
    // Selecting the blank rows around an empty fence removes it too.
    let raw = "Para\n\n```\n\n```\n\nTail\n";
    let p = Projection::parse(raw).unwrap();
    let at = p.code_blocks[0].visible.start;
    let ch = p.delete_intent(raw, (at - 1, at + 1), at - 1..at + 1, StructuralEdit::Delete, false).unwrap().unwrap();
    assert_eq!(ch.candidate, "Para\n\nTail\n");
}
