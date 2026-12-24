//! Independent source witnesses for explicit selected rich Delete/Cut.
//! Inputs are synthetic real physical table rows. Expected source is built
//! from literal authored fixtures, never reserialized from the projection.
use super::{resolve as resolver, exact_selected_delete};
use nomder_core::{
    live_edit::{CellAddress, CellLens, Projection, Refusal, Style},
    table_edit::Row,
};

fn projection(raw: &str) -> Projection {
    Projection::parse_with_tables(raw, resolver).unwrap()
}
fn address(v: &Projection, t: usize, r: usize, c: usize) -> CellAddress {
    CellAddress { table_start: v.tables[t].source.start, row: Row::Body(r), column: c }
}
fn fixture(body: &str) -> String {
    format!("Before\r\n\r\n| A | B |\r\n| :--- | ---: |\r\n| {body} | Same |\r\n\r\n- [ ] Same task\r\n- [ ] Same task\r\n")
}
fn lens(v: &Projection) -> CellLens {
    assert_eq!(v.tables.len(), 1);
    v.cell_lens(address(v, 0, 0, 0)).unwrap()
}
fn both(a: usize, b: usize) -> [(usize, usize); 2] {
    [(a, b), (b, a)]
}

#[test]
fn certified_whole_delete_generated_672_exact_cases() {
    let wrappers = [
        ("**", "**", Style::Strong), ("__", "__", Style::Strong),
        ("*", "*", Style::Emphasis), ("_", "_", Style::Emphasis),
        ("~~", "~~", Style::Strike), ("`", "`", Style::Code),
        ("[", "](https://example.invalid \"T\")", Style::Link),
    ];
    let mut tested = 0;
    for (open, close, style) in wrappers {
        for payload in ["Word", "中文", "😀🙂", "A中😀z"] {
            let token = format!("{open}{payload}{close}");
            let value = format!("pre {payload} tail");
            let authored = format!("pre {token} tail");
            for (head_eol, delim_eol, body_eol, end_eol) in [
                ("\n", "\n", "\n", "\n"),
                ("\r\n", "\r\n", "\r\n", "\r\n"),
                ("\r\n", "\n", "\r\n", ""),
            ] {
                for (lead, trail) in [("| ", " |"), ("", " |"), ("| ", ""), ("", "")] {
                    let row = |a: &str, b: &str| format!("{lead}{a} | {b}{trail}");
                    let header = row("A", "B");
                    let delim = row(":---", "---:");
                    let r = row(&authored, "Peer");
                    let raw = format!("{header}{head_eol}{delim}{delim_eol}{r}{body_eol}{r}{end_eol}");
                    let v = projection(&raw);
                    assert_eq!(v.tables.len(), 1, "{raw:?}");
                    let addr = address(&v, 0, 1, 0);
                    let l = v.cell_lens(addr).unwrap();
                    assert_eq!(l.visible(), value);
                    assert!(l.runs().iter().any(|r| r.style == style && r.range == (4..4 + payload.len())));
                    let at = raw.rfind(&token).unwrap();
                    let mut expected = raw.clone();
                    expected.replace_range(at..at + token.len(), "");
                    for selection in both(4, 4 + payload.len()) {
                        let before = if selection.0 < selection.1 {
                            (at + open.len(), at + open.len() + payload.len())
                        } else {
                            (at + open.len() + payload.len(), at + open.len())
                        };
                        assert_eq!(v.cell_selection(&raw, &l, selection), Ok(before));
                        // Arbitrary replacement with a shorter string is not
                        // an explicit deletion of hidden source markers.
                        assert!(v.plan_cell(&raw, &l, selection, "pre  tail", (4,4)).is_err());
                        let ch = v.plan_cell_delete(&raw, &l, selection).unwrap().unwrap();
                        assert_eq!(ch.candidate, expected, "{raw:?} {selection:?}");
                        assert_eq!(ch.lens.address, addr);
                        assert_eq!(ch.lens.visible(), "pre  tail");
                        assert!(ch.lens.runs().is_empty());
                        assert_eq!(ch.source_before, before);
                        assert_eq!(ch.source_after, (at, at));
                        assert_eq!(ch.local_after, (4,4));
                        assert_eq!(ch.next.cell_local_selection(&ch.candidate, &ch.lens, ch.source_after), Ok((4,4)));
                        assert_eq!(ch.next.visible, v.visible);
                        assert_eq!(ch.next.tables[0].raw.alignment, v.tables[0].raw.alignment);
                        tested += 1;
                    }
                }
            }
        }
    }
    assert_eq!(tested, 672);
    println!("exact generated whole-rich Delete/Cut plans: {tested}");
}

fn exact_body_delete(body: &str, visible: &str, selected: (usize, usize), expected_body: &str, expected_visible: &str) {
    let raw = fixture(body);
    let v = projection(&raw);
    let l = lens(&v);
    assert_eq!(l.visible(), visible, "{body:?}");
    let expected = fixture(expected_body);
    for selection in both(selected.0, selected.1) {
        let before = v.cell_selection(&raw, &l, selection).unwrap();
        let ch = v.plan_cell_delete(&raw, &l, selection).unwrap().unwrap();
        assert_eq!(ch.candidate, expected, "{body:?} {selection:?}");
        assert_eq!(ch.lens.visible(), expected_visible);
        assert_eq!(ch.source_before, before);
        let a = selection.0.min(selection.1);
        assert_eq!(ch.local_after, (a,a));
        assert_eq!(ch.next.cell_local_selection(&ch.candidate, &ch.lens, ch.source_after), Ok((a,a)));
        assert_eq!(ch.next.visible, v.visible);
        // Task semantic/visible row identities stay exact, but their
        // canonical state-byte offsets shift by only the deleted source
        // bytes (including hidden delimiters). Verify that explicit delta.
        assert_eq!(ch.next.lines.len(), v.lines.len());
        let removed = raw.len() - expected.len();
        for (old, new) in v.lines.iter().zip(&ch.next.lines) {
            assert_eq!((new.row, new.display_row), (old.row, old.display_row));
            match (&old.kind, &new.kind) {
                (nomder_core::live_edit::LineKind::Task{checked:a,state:at},
                 nomder_core::live_edit::LineKind::Task{checked:b,state:bt}) => {
                    assert_eq!(a,b);
                    assert_eq!(*bt, *at - removed);
                    assert_eq!(raw.as_bytes()[*at], expected.as_bytes()[*bt]);
                }
                _ => assert_eq!(old.kind, new.kind),
            }
        }
    }
}

#[test]
fn certified_nested_delete_inner_outer_combined_and_link_targets() {
    let body = "**前 *中😀* 后**";
    let v = "前 中😀 后";
    let a = "前 ".len();
    let b = a + "中😀".len();
    exact_body_delete(body, v, (a,b), "**前  后**", "前  后");
    exact_body_delete(body, v, (0,v.len()), "", "");
    exact_body_delete("***中😀***", "中😀", (0,"中😀".len()), "", "");
    exact_body_delete("[**Label**](./target.md \"T\")", "Label", (0,5), "", "");
    let mixed = "[Before **X** After](./target.md \"T\")";
    exact_body_delete(mixed, "Before X After", (7,8), "[Before  After](./target.md \"T\")", "Before  After");
    exact_body_delete("[Label](./target.md \"T\")", "Label", (1,3), "[Lel](./target.md \"T\")", "Lel");
    exact_body_delete("``a`b``", "a`b", (0,3), "", "");
}

#[test]
fn certified_multiple_whole_marks_and_proven_partial_survivor() {
    let value = "甲中文乙 Label";
    exact_body_delete("**甲中文乙** [Label](https://example.invalid \"title\")", value, (0,value.len()), "", "");
    exact_body_delete("**abc**__def__", "abcdef", (1,6), "**a**", "a");
    exact_body_delete("a **X** b", "a X b", (0,3), " b", " b");
    exact_body_delete("**甲中😀乙**", "甲中😀乙", (3,"甲中😀".len()), "**甲乙**", "甲乙");
    exact_body_delete("前 **X** 后", "前 X 后", (0,"前 X".len()), " 后", " 后");
}

#[test]
fn certified_empty_cell_delete_rebind_preserves_physical_padding() {
    let raw = "| A | B |\r\n| --- | --- |\r\n| **中😀** | Peer |";
    let v = projection(raw);
    let l = lens(&v);
    let at = l.window.start;
    for dir in both(0,"中😀".len()) {
        let ch = v.plan_cell_delete(raw,&l,dir).unwrap().unwrap();
        assert_eq!(ch.candidate,"| A | B |\r\n| --- | --- |\r\n|  | Peer |");
        assert_eq!(ch.source_after,(at,at));
        assert_eq!(ch.lens.window,at..at);
        let rebound = projection(&ch.candidate).cell_lens_at(&ch.candidate,ch.source_after).unwrap();
        assert_eq!(rebound.address,l.address);
        assert_eq!(rebound.window,at..at);
        let again = ch.next.plan_cell(&ch.candidate,&rebound,(0,0),"Q",(1,1)).unwrap().unwrap();
        assert_eq!(again.candidate,"| A | B |\r\n| --- | --- |\r\n| Q | Peer |");
    }
}

#[test]
fn certified_delete_refuses_stale_raw_collapsed_and_partial_crossing() {
    let raw = fixture("**abcd**_efgh_");
    let v = projection(&raw);
    let l = lens(&v);
    assert_eq!(l.visible(), "abcdefgh");
    for dir in both(3,5) {
        assert!(matches!(v.plan_cell_delete(&raw,&l,dir),Err(Refusal::Structural)));
    }
    assert!(v.plan_cell_delete(&raw,&l,(1,1)).is_err());
    let at=l.window.start;
    let verbatim=v.cell_lens_at(&raw,(at,at+1)).unwrap();
    assert!(verbatim.is_verbatim());
    assert!(v.plan_cell_delete(&raw,&verbatim,(0,1)).is_err());
    let stale=raw.replace("abcd","WXYZ");
    assert!(matches!(v.plan_cell_delete(&stale,&l,(0,4)),Err(Refusal::Stale)));
    let raw=fixture("[Label](./a.md)");let v=projection(&raw);let l=lens(&v);
    assert!(matches!(v.plan_cell_delete(&raw.replace("./a.md","./b.md"),&l,(0,5)),Err(Refusal::Stale)));
    let raw=fixture("a**gone**__b__");let v=projection(&raw);let l=lens(&v);
    assert_eq!(l.visible(),"agoneb");
    assert!(matches!(v.plan_cell_delete(&raw,&l,(1,5)),Err(Refusal::Structural)),"remaining mark must survive exact new grammar");
    let raw=fixture("**中文**");let v=projection(&raw);let l=lens(&v);
    assert!(v.plan_cell_delete(&raw,&l,(1,6)).is_err(),"not a UTF8 boundary");
    assert!(v.plan_cell_delete(&raw,&l,(0,99)).is_err());
    assert!(v.plan_cell(&raw,&l,(0,6),"",(0,0)).is_err(),"generic replacement not explicit Delete/Cut");
    for unsupported in ["&amp;","a\\|b","` x `","<https://example.invalid>","[x][r]","<em>x</em>","![x](p.png)","$x$"] {
        let mut raw = fixture(unsupported);
        if unsupported == "[x][r]" {
            // An undefined reference is ordinary literal text; create an
            // actual reference event to verify this transformed syntax.
            raw.push_str("\r\n[r]: ./url.md\r\n");
        }
        let v=projection(&raw);
        assert!(v.tables.is_empty(),"{unsupported}");
    }
}

#[test]
fn complete_delete_never_drops_a_physical_single_column_table_row() {
    // Fixed upstream parser genuinely certifies these undelimited body
    // rows. Emptying them would remove the table row from the grammar.
    for raw in ["| A |\n| --- |\n**x**", "| A |\n| --- |\n**x**\n", "| A |\n| --- |\n**x**\n\nAfter"] {
        let v = projection(raw);
        let l = lens(&v);
        assert_eq!(l.visible(), "x");
        for sel in both(0,1) {
            assert!(matches!(v.plan_cell_delete(raw, &l, sel), Err(Refusal::Structural)));
        }
    }
    // Actual delimited single-column row remains a table even when its
    // complete marked payload disappears. Exact original pipes/spaces stay.
    let raw="| A |\n| --- |\n| **x** |";
    let v=projection(raw);let l=lens(&v);
    let ch=v.plan_cell_delete(raw,&l,(1,0)).unwrap().unwrap();
    assert_eq!(ch.candidate,"| A |\n| --- |\n|  |");
    assert_eq!(ch.next.tables[0].raw.rows.len(),1);
    assert_eq!(ch.lens.visible(),"");
}

#[test]
fn explicit_delete_event_shape_is_not_ordinary_replacement_authority() {
    assert!(exact_selected_delete("甲😀乙",(7,3),"甲乙",(3,3)));
    assert!(exact_selected_delete("甲😀乙",(3,7),"甲乙",(3,3)));
    assert!(!exact_selected_delete("甲😀乙",(3,7),"甲Q乙",(4,4)));
    assert!(!exact_selected_delete("甲😀乙",(3,7),"甲乙",(3,4)));
    assert!(!exact_selected_delete("甲😀乙",(7,7),"甲乙",(3,3)));
    assert!(!exact_selected_delete("甲😀乙",(1,7),"乙",(1,1)));
    assert!(!exact_selected_delete("甲😀乙",(3,7),"丙乙",(3,3)));
}

// Actual headless native dispatch in addition to executable Vulkan replays.
use crate::menu_tests::{Fixture, key, runtime, settle};
use rune::{Key, KeyEvent, Mods};
fn cmd(rt:&mut rune::Runtime<crate::workspace::State>, c:char, shift:bool) {
    rt.key(KeyEvent { key:Key::Command(c), mods:Mods{ctrl:true,cmd:true,shift,..Mods::NONE} });
    settle(rt);
}
#[test]
fn native_selected_rich_delete_cut_single_canonical_undo_and_clipboard() {
    let f=Fixture::new();
    let raw="| A | B |\r\n| --- | --- |\r\n| **中😀** | [中😀](./target.md \"T\") |\r\n";
    let path=f.file("RichDelete.md",raw);
    let mut rt=runtime(std::slice::from_ref(&path));
    let board=rune::clipboard::memory();rt.use_clipboard(&board);board.set_content(rune::ClipboardContent::new("KEEP"));
    rt.click("mode-live");settle(&mut rt);
    let d=rt.state.active_doc().unwrap();let v=&d.live.as_ref().unwrap().view;let first=address(v,0,0,0);let second=address(v,0,0,1);
    rt.click(&super::cell_key(first));settle(&mut rt);cmd(&mut rt,'a',false);
    let sel={let d=rt.state.active_doc().unwrap();let c=d.live.as_ref().unwrap().cell.as_ref().unwrap();assert_eq!(c.field.range(),(0,"中😀".len()));(d.editor().anchor,d.editor().focus)};
    key(&mut rt,Key::Delete);settle(&mut rt);
    let want="| A | B |\r\n| --- | --- |\r\n|  | [中😀](./target.md \"T\") |\r\n";
    let d=rt.state.active_doc().unwrap();assert_eq!(d.editor().text,want);assert!(!d.pending_live());assert_eq!(board.content().unwrap().text(),"KEEP");
    cmd(&mut rt,'z',false);let d=rt.state.active_doc().unwrap();assert_eq!(d.editor().text,raw);assert_eq!((d.editor().anchor,d.editor().focus),sel);cmd(&mut rt,'z',true);assert_eq!(rt.state.active_doc().unwrap().editor().text,want);
    rt.click(&super::cell_key(second));settle(&mut rt);cmd(&mut rt,'a',false);
    let sel={let d=rt.state.active_doc().unwrap();(d.editor().anchor,d.editor().focus)};
    cmd(&mut rt,'x',false);let d=rt.state.active_doc().unwrap();assert_eq!(d.editor().text,"| A | B |\r\n| --- | --- |\r\n|  |  |\r\n");assert_eq!(board.content().unwrap().text(),"中😀");assert!(!d.pending_live());
    cmd(&mut rt,'z',false);let d=rt.state.active_doc().unwrap();assert_eq!(d.editor().text,want);assert_eq!((d.editor().anchor,d.editor().focus),sel);cmd(&mut rt,'z',true);assert_eq!(rt.state.active_doc().unwrap().editor().text,"| A | B |\r\n| --- | --- |\r\n|  |  |\r\n");
}
