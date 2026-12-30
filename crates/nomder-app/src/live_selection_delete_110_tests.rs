//! #110 (2026-12-30) end-to-end Live Edit selection deletion through the real
//! key path (native Rune removal span → canonical planner → one Undo step),
//! on the owner's retest document. Selections are made by keyboard (Home/End
//! with Shift, Shift+Up/Down) and by setting a directed (drag-like) range.
use crate::menu_tests::{Fixture, key, runtime, settle};
use rune::{Key, KeyEvent, Mods};

const SHIFT: Mods = Mods { shift: true, ctrl: false, cmd: false, alt: false, logo: false };
const CMD: Mods = Mods { ctrl: true, cmd: true, shift: false, alt: false, logo: false };
const DOC: &str = "时间轴已经对齐，模型适配。\n**还可以吧** *天气真的不催哦* 你说的我不动;\n\n## 3. 识别\n\nCohere 2.0 只用于**桌面单文件识别**。批量识别、校对。\n\n1. 打开单文件语音识别\n2. 如果名称里没有 `BF16`，下拉框会显示成 `名称 [BF16]`\n3. 执行设备：\n   - Windows x64：自动、CPU\n   - Windows ARM64：固定 CPU\n4. 这台机器上 **BF16** 只验证过 **CPU**。\n\n> 引用 **粗体** 文本\n> 第二行\n\n- [ ] 任务 *一*\n- [x] 任务 ~~二~~\n";

type Rt = rune::Runtime<crate::workspace::State>;
fn src(rt: &Rt) -> String { rt.state.active_doc().unwrap().editor().text.clone() }
fn vis(rt: &Rt) -> String { rt.state.active_doc().unwrap().live.as_ref().map(|l| l.view.visible.clone()).unwrap_or_default() }
fn open(raw: &str) -> (Fixture, Rt) {
    let f = Fixture::new();
    let p = f.file("l.md", raw);
    let mut rt = runtime(&[p]);
    rt.click("mode-live");
    settle(&mut rt);
    (f, rt)
}
fn caret_at_visible(rt: &mut Rt, at: usize) {
    rt.update(|s, _| {
        let d = s.active_doc_mut().unwrap();
        let x = d.live.as_ref().unwrap().view.caret(at).unwrap();
        d.editor_mut().set_selection(x, x);
        d.sync_live();
    });
    settle(rt);
}
/// What a mouse drag does: the native field selection changes, then Live
/// Edit maps it to the canonical source selection.
fn select_visible(rt: &mut Rt, anchor: usize, focus: usize) {
    rt.update(|s, _| {
        let d = s.active_doc_mut().unwrap();
        d.live.as_mut().unwrap().field.set_selection(anchor, focus);
        let target = crate::workspace::live_edit::InputTarget::bind(s.active_doc().unwrap()).unwrap();
        s.live_selection(target);
    });
    settle(rt);
}
fn undo(rt: &mut Rt) {
    rt.key(KeyEvent { key: Key::Command('z'), mods: CMD });
    settle(rt);
}

#[test]
fn owner_retest_rows_delete_by_keyboard_and_drag_selection_and_undo_once() {
    for raw in [DOC.to_string(), DOC.replace('\n', "\r\n")] {
        let (_f, rt0) = open(&raw);
        let rows: Vec<String> = vis(&rt0).split('\n').map(|r| r.trim_end_matches('\r').to_string()).filter(|r| !r.is_empty()).collect();
        drop(rt0);
        for row in &rows {
            for gesture in ["home+shift_end:delete", "end+shift_home:backspace", "home+shift_down:delete", "drag_forward:delete", "drag_backward:backspace"] {
                let (_f, mut rt) = open(&raw);
                let v = vis(&rt);
                let a = v.find(row.as_str()).unwrap();
                let b = a + row.len();
                let del = if gesture.ends_with("delete") { Key::Delete } else { Key::Backspace };
                match gesture {
                    "home+shift_end:delete" => { caret_at_visible(&mut rt, a); key(&mut rt, Key::Home); rt.key(KeyEvent { key: Key::End, mods: SHIFT }); }
                    "end+shift_home:backspace" => { caret_at_visible(&mut rt, b); key(&mut rt, Key::End); rt.key(KeyEvent { key: Key::Home, mods: SHIFT }); }
                    "home+shift_down:delete" => { caret_at_visible(&mut rt, a); key(&mut rt, Key::Home); rt.key(KeyEvent { key: Key::Down, mods: SHIFT }); }
                    "drag_forward:delete" => select_visible(&mut rt, a, b),
                    _ => select_visible(&mut rt, b, a),
                }
                settle(&mut rt);
                let before = src(&rt);
                key(&mut rt, del);
                settle(&mut rt);
                assert!(rt.state.status.is_empty(), "{gesture} {row:?} crlf={}: {:?}", raw.contains('\r'), rt.state.status);
                assert_ne!(src(&rt), before, "{gesture} {row:?}: nothing deleted");
                undo(&mut rt);
                assert_eq!(src(&rt), before, "{gesture} {row:?}: one Undo step restores the exact Markdown");
            }
        }
    }
}

#[test]
fn owner_line_drag_delete_removes_rich_markers_and_keeps_neighbors() {
    let (_f, mut rt) = open(DOC);
    let v = vis(&rt);
    let line = "还可以吧 天气真的不催哦 你说的我不动;";
    let a = v.find(line).unwrap();
    select_visible(&mut rt, a, a + line.len());
    key(&mut rt, Key::Delete);
    settle(&mut rt);
    assert!(rt.state.status.is_empty(), "{:?}", rt.state.status);
    assert!(src(&rt).starts_with("时间轴已经对齐，模型适配。\n\n\n## 3. 识别"), "{:?}", src(&rt));
}

#[test]
fn truly_unsafe_ranges_get_specific_notices_never_the_generic_one() {
    for (raw, sel, needle) in [
        // The untouched *next* paragraph must not be respelled to fix
        // flanking at this join, so the editor explains the safe refusal.
        ("前文 alpha **lead**\n\n左 **_both_** 右\n\n后文 *omega* tail\n", " 右\n\n", "formatting"),
        ("前文 alpha **lead**\n\n1. 左 **bold** 右\n2. 兄弟 sibling\n", "lead\n\n左 ", "list, quote or heading structure"),
    ] {
        let (_f, mut rt) = open(raw);
        let v = vis(&rt);
        let a = v.find(sel).unwrap();
        select_visible(&mut rt, a, a + sel.len());
        key(&mut rt, Key::Delete);
        settle(&mut rt);
        assert_eq!(src(&rt), raw);
        assert!(rt.state.status.contains(needle), "{raw:?}: {:?}", rt.state.status);
        assert!(!rt.state.status.contains("Cannot safely delete"), "{:?}", rt.state.status);
    }
}

#[test]
fn previously_refused_nested_join_is_exact_and_undoable() {
    let raw = "前文 alpha **lead**\n\n左 **_both_** 右\n";
    let (_f, mut rt) = open(raw);
    let original = vis(&rt);
    let needle = " lead\n\n左 ";
    let start = original.find(needle).unwrap();
    select_visible(&mut rt, start, start + needle.len());
    key(&mut rt, Key::Delete);
    settle(&mut rt);
    assert!(rt.state.status.is_empty());
    assert_eq!(vis(&rt), "前文 alphaboth 右\n");
    let lens = &rt.state.active_doc().unwrap().live.as_ref().unwrap().view;
    for style in [nomder_core::live_edit::Style::Strong, nomder_core::live_edit::Style::Emphasis] {
        assert!(lens.runs.iter().any(|r| r.style == style && &lens.visible[r.range.clone()] == "both"));
    }
    undo(&mut rt);
    assert_eq!(src(&rt), raw);
}
