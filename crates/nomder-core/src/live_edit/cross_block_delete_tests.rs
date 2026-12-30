//! Regression coverage for Live Edit cross-block selection deletion
//! (follow-up to #110) and empty task item Backspace/Enter.
use super::{Projection, StructuralEdit};

fn vis_range(p: &Projection, from: &str, to: &str) -> (usize, usize) {
    let a = p.visible.find(from).unwrap_or_else(|| panic!("{from:?} in {:?}", p.visible));
    let b = p.visible[a..].find(to).unwrap() + a + to.len();
    (a, b)
}

/// Delete/Backspace/Cut, forward and reverse, all produce `want`, keep the
/// original directed selection as the Undo owner and put the caret at the
/// deletion start.
fn check(raw: &str, from: &str, to: &str, want: &str) {
    let p = Projection::parse(raw).unwrap();
    let (a, b) = vis_range(&p, from, to);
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
            // Single-step Undo restores the exact prior source.
            assert_eq!(Projection::parse(&ch.expected).unwrap().visible, p.visible);
        }
    }
}

fn refused(raw: &str, from: &str, to: &str) {
    let p = Projection::parse(raw).unwrap();
    let (a, b) = vis_range(&p, from, to);
    for original in [(a, b), (b, a)] {
        for command in [StructuralEdit::Delete, StructuralEdit::Backspace, StructuralEdit::Cut] {
            let r = p.delete_intent(raw, original, a..b, command, false);
            assert!(!matches!(r, Ok(Some(_))), "{raw:?} {:?} {command:?} unexpectedly deleted", &p.visible[a..b]);
        }
    }
}

const USER_DOC: &str = "Intro\n\n**这三套是验收组合，不是模型上限。**\n\n- 同家族的兼容权重，通过新增清单项和回归测试接入。\n- 新家族若未编入运行库，先升级或重编运行库，再补清单、能力映射和实测。\n- 个别模型需要参考音频、额外组件或不同选项时，只扩对应能力的适配，不复制整套 Nosub 工作流。\n- 不同引擎的 GGUF 转换不假定可互换。\n\n## 3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n\n```\ncode\n```\n";

#[test]
fn user_report_bold_paragraph_plus_four_list_items() {
    check(
        USER_DOC,
        "这三套",
        "不假定可互换。",
        "Intro\n\n\n\n## 3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n\n```\ncode\n```\n",
    );
    // Including the list's trailing line break.
    check(
        USER_DOC,
        "这三套",
        "不假定可互换。\n",
        "Intro\n\n\n## 3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n\n```\ncode\n```\n",
    );
}

#[test]
fn complete_adjacent_blocks_in_middle_of_document() {
    check("# Head\n\nPara one\n\nTail\n", "Head", "Para one", "\n\nTail\n");
    check("> quote\n> more\n\nPara\n\nTail\n", "quote", "Para", "\n\nTail\n");
    check("- a\n- b\n\nPara\n\nTail\n", "a", "Para", "\n\nTail\n");
    check("Para\n\n- a\n- b\n\nTail\n", "Para", "b", "\n\nTail\n");
    check("Para\r\n\r\n- a\r\n- b\r\n\r\nTail\r\n", "Para", "b", "\r\n\r\nTail\r\n");
    check("Top\n\n## H\n\nPara\n\n- x\n\nEnd\n", "H", "x", "Top\n\n\n\nEnd\n");
}

#[test]
fn partial_cross_block_selections() {
    // Middle of bold paragraph to middle of a list item.
    check(
        USER_DOC,
        "组合",
        "个别模型",
        "Intro\n\n**这三套是验收**需要参考音频、额外组件或不同选项时，只扩对应能力的适配，不复制整套 Nosub 工作流。\n- 不同引擎的 GGUF 转换不假定可互换。\n\n## 3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n\n```\ncode\n```\n",
    );
    // Start of document through middle list item.
    check(USER_DOC, "Intro", "新家族", "若未编入运行库，先升级或重编运行库，再补清单、能力映射和实测。\n- 个别模型需要参考音频、额外组件或不同选项时，只扩对应能力的适配，不复制整套 Nosub 工作流。\n- 不同引擎的 GGUF 转换不假定可互换。\n\n## 3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n\n```\ncode\n```\n");
    // Middle of bold paragraph through middle of following heading.
    check(USER_DOC, "组合", "3. 模块", "Intro\n\n**这三套是验收**边界\n\n现有本地识别 / 对齐 / 配音入口\n\n```\ncode\n```\n");
    check("Alpha one\n\nBeta two\n\nGamma\n", "one", "Beta", "Alpha  two\n\nGamma\n");
    check("- a\n- b\n\nPara tail\n\nTail\n", "b", "Para", "a\n tail\n\nTail\n");
    check("- a\n- bb\n\nPara tail\n\nTail\n", "bb\n", "Pa", "- a\n- ra tail\n\nTail\n");
    check("> quote\n> more tail\n\nPara\n\nTail\n", "ote", "Pa", "> qura\n\nTail\n");
    check("Para end\r\n\r\n## Head two\r\n\r\nTail\r\n", "end", "Head", "Para  two\r\n\r\nTail\r\n");
    check("1. one\n2. two\n3. three\n\nAfter\n", "two", "After", "1. one\n\n");
    check("- [ ] Alpha\n- [x] Beta", "pha\nBe", "pha\nBe", "- [ ] Alta");
}

#[test]
fn partial_embedded_objects_stay_refused() {
    refused("Para\n\n```\ncode\n```\n\nTail\n", "Para", "cod");
    refused("Para\n\n```\ncode\n```\n\nTail end\n", "ode", "end");
}

/// #110 (2026-12-30): a selection crossing a rich run's edge keeps the
/// delimiters of the partially selected runs (previously refused).
#[test]
fn partial_rich_run_edges_keep_unselected_delimiters() {
    check("Alpha **word** tail", "ha wo", "ha wo", "Alp**rd** tail");
    check("[one](./a.md) and [two](./b.md)", "ne and tw", "ne and tw", "[o](./a.md)[o](./b.md)");
}

fn backspace(raw: &str, at: usize) -> String {
    let p = Projection::parse(raw).unwrap();
    let c = p
        .delete_intent(raw, (at, at), at..at, StructuralEdit::Backspace, true)
        .unwrap_or_else(|e| panic!("{raw:?} at {at}: {e:?}"))
        .unwrap_or_else(|| panic!("{raw:?} at {at}: None"));
    assert_eq!(c.expected, raw);
    c.candidate
}
fn enter(raw: &str, at: usize) -> String {
    let p = Projection::parse(raw).unwrap();
    p.line_break(raw, (at, at), false)
        .unwrap_or_else(|e| panic!("{raw:?} at {at}: {e:?}"))
        .change
        .candidate
}
fn empty_task_at(raw: &str, nth: usize) -> usize {
    let p = Projection::parse(raw).unwrap();
    p.lines
        .iter()
        .filter(|l| matches!(l.kind, super::LineKind::Task { .. }) && l.body_start == l.body_end)
        .map(|l| l.body_start)
        .nth(nth)
        .unwrap()
}

#[test]
fn empty_task_items_backspace_and_enter() {
    let cases: &[(&str, &str, &str)] = &[
        ("- [ ] \n", "\n", "\n"),
        ("- [x] \n", "\n", "\n"),
        ("- [ ] \n\nPara\n", "\n\nPara\n", "\n\nPara\n"),
        ("- [x] \n\nPara\n", "\n\nPara\n", "\n\nPara\n"),
        ("- [ ] \n- b\n", "\n- b\n", "\n- b\n"),
        ("- a\n- [ ] \n", "- a\n\n", "- a\n\n"),
        ("- a\n- [x] \n", "- a\n\n", "- a\n\n"),
        ("- [x] item\n- [ ] \n- [ ] next\n", "- [x] item\n\n- [ ] next\n", "- [x] item\n\n\n- [ ] next\n"),
        ("- a\r\n- [x] \r\n", "- a\r\n\r\n", "- a\r\n\r\n"),
        // Nested: outdent first.
        ("- a\n  - [x] \n", "- a\n- [x] \n", "- a\n\n"),
        ("- a\n  - [ ] \n", "- a\n- [ ] \n", "- a\n\n"),
        // Nested where outdent is not certified: drop the empty marker.
        ("1. a\n   - [ ] \n", "1. a\n\n", "1. a\n\n"),
        ("- a\n  - [ ] \n  - b\n", "- a\n\n  - b\n", "- a\n  - b\n"),
        ("1. a\n   - [ ] \n   - b\n", "1. a\n\n   - b\n", "1. a\n   - b\n"),
    ];
    for (raw, want_bs, want_enter) in cases {
        let at = empty_task_at(raw, 0);
        assert_eq!(backspace(raw, at), *want_bs, "Backspace {raw:?}");
        assert_eq!(enter(raw, at), *want_enter, "Enter {raw:?}");
    }
    // Nested empty task that owns children: outdent first on Backspace.
    let raw = "- a\n  - [x] \n    - [ ] \n";
    assert_eq!(backspace(raw, empty_task_at(raw, 0)), "- a\n- [x] \n  - [ ] \n");
    // Empty task owning children where outdent is impossible: lift children.
    for raw in ["- [ ] \n  - b\n", "- a\n- [ ] \n  - b\n", "- [ ] \n  - b\n  - c\n"] {
        let at = empty_task_at(raw, 0);
        let want = raw.replacen("- [ ] \n  - ", "- ", 1).replace("\n  - c", "\n- c");
        assert_eq!(backspace(raw, at), want, "Backspace {raw:?}");
        assert_eq!(enter(raw, at), want, "Enter {raw:?}");
    }
}
