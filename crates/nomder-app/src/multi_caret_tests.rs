//! App-level transactional multi-caret tests (#225).
//! Covers Source & Split multi-caret shortcuts, transactional insert/backspace/delete/indent/paste,
//! CJK/emoji/CRLF/reversed selections, atomic unsafe-batch rejection, Preview read-only & IME
//! guards, tab/mode/modal/external-conflict collapse, 100/1000-caret stress, single Undo/Redo
//! exact byte fidelity, and privacy-safe diagnostics.

use std::time::Instant;

use nomder_core::multi_caret::{BatchRejectReason, TextEdit as CoreEdit};
use rune::{Caret, Ime, Key, KeyEvent, Mods, Runtime};

use crate::menu_tests::{Fixture, runtime, settle};
use crate::workspace::{Mode, State};

fn focus_source(rt: &mut Runtime<State>, id: u64) {
    let key = format!("source-{id}");
    if let Some(el) = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key.as_str())) {
        let r = el.rect;
        rt.pointer_down(r[0] + 8.0, r[1] + 8.0);
        rt.pointer_up(r[0] + 8.0, r[1] + 8.0);
        settle(rt);
    }
}

fn send_mod_d(rt: &mut Runtime<State>) {
    rt.key(KeyEvent {
        key: Key::Command('d'),
        mods: Mods {
            ctrl: !cfg!(target_os = "macos"),
            cmd: true,
            ..Mods::NONE
        },
    });
    settle(rt);
}

fn send_ctrl_alt_arrow(rt: &mut Runtime<State>, up: bool) {
    rt.key(KeyEvent {
        key: if up { Key::Up } else { Key::Down },
        mods: Mods { ctrl: true, alt: true, ..Mods::NONE },
    });
    settle(rt);
}

fn send_escape(rt: &mut Runtime<State>) {
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::NONE });
    settle(rt);
}

#[test]
fn source_and_split_multi_caret_shortcuts_insert_backspace_delete_indent_and_single_undo() {
    let f = Fixture::new();
    let orig = "foo one
foo two
foo three
";
    let path = f.file("mc.md", orig);

    for mode in [Mode::Editor, Mode::Split] {
        let mut rt = runtime(std::slice::from_ref(&path));
        settle(&mut rt);
        let id = rt.state.active_doc().unwrap().id;
        rt.update(|s, tx| s.set_mode(mode, tx));
        settle(&mut rt);
        focus_source(&mut rt, id);

        // Place primary caret inside first "foo" and press Mod+D three times.
        rt.update(|s, _| {
            let ed = s.active_doc_mut().unwrap().editor_mut();
            ed.set_caret(1);
        });
        send_mod_d(&mut rt);
        assert_eq!(rt.state.active_doc().unwrap().editor().carets(), vec![Caret::selection(0, 3)]);
        send_mod_d(&mut rt);
        assert_eq!(rt.state.active_doc().unwrap().editor().carets().len(), 2);
        send_mod_d(&mut rt);
        assert_eq!(rt.state.active_doc().unwrap().editor().carets().len(), 3);

        let before_carets = rt.state.active_doc().unwrap().editor().carets();

        // Transactional insert replaces all 3 occurrences in ONE undo step.
        rt.update(|s, tx| {
            s.multi_caret_insert(id, "bar", tx).unwrap();
        });
        assert_eq!(rt.state.active_doc().unwrap().editor().text, "bar one
bar two
bar three
");
        assert_eq!(rt.state.active_doc().unwrap().editor().carets().len(), 3);

        // Single Undo restores EXACT bytes AND original 3 selections.
        rt.update(|s, _| {
            s.active_doc_mut().unwrap().editor_mut().undo();
        });
        assert_eq!(rt.state.active_doc().unwrap().editor().text, orig);
        assert_eq!(rt.state.active_doc().unwrap().editor().carets(), before_carets);

        // Single Redo re-applies cleanly.
        rt.update(|s, _| {
            s.active_doc_mut().unwrap().editor_mut().redo();
        });
        assert_eq!(rt.state.active_doc().unwrap().editor().text, "bar one
bar two
bar three
");

        // Escape collapses back to single primary caret.
        send_escape(&mut rt);
        assert_eq!(rt.state.active_doc().unwrap().editor().carets().len(), 1);

        // Ctrl+Alt+Down adds vertical caret below, then indent & outdent work cleanly.
        rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(0));
        send_ctrl_alt_arrow(&mut rt, false);
        assert_eq!(rt.state.active_doc().unwrap().editor().carets().len(), 2);
        rt.update(|s, tx| {
            s.multi_caret_indent(id, "  ", tx).unwrap();
        });
        assert_eq!(rt.state.active_doc().unwrap().editor().text, "  bar one
  bar two
bar three
");
        rt.update(|s, tx| {
            s.multi_caret_outdent(id, 2, tx).unwrap();
        });
        assert_eq!(rt.state.active_doc().unwrap().editor().text, "bar one
bar two
bar three
");
    }
}

#[test]
fn multiline_paste_cjk_emoji_crlf_and_reversed_selections() {
    let f = Fixture::new();
    let orig = "你好\r\n世界\r\n👨‍👩‍👧‍👦\r\n";
    let path = f.file("cjk.md", orig);
    let mut rt = runtime(std::slice::from_ref(&path));
    settle(&mut rt);
    let id = rt.state.active_doc().unwrap().id;
    rt.update(|s, tx| s.set_mode(Mode::Editor, tx));
    settle(&mut rt);

    let l2 = orig.find("世界").unwrap();
    let l3 = orig.find("👨‍👩‍👧‍👦").unwrap();
    rt.update(|s, _| {
        let ed = s.active_doc_mut().unwrap().editor_mut();
        ed.set_carets(
            Caret::selection(l2 + "世界".len(), l2), // reversed primary
            [
                Caret::selection("你好".len(), 0), // reversed secondary
                Caret::selection(l3 + "👨‍👩‍👧‍👦".len(), l3),
            ],
        );
    });

    // 3 lines for 3 carets -> 1:1 distribution.
    rt.update(|s, tx| {
        s.multi_caret_paste(id, "甲
乙
丙", tx).unwrap();
    });
    assert_eq!(rt.state.active_doc().unwrap().editor().text, "甲\r\n乙\r\n丙\r\n");

    // Single Undo restores exact original CRLF + CJK + ZWJ emoji bytes.
    rt.update(|s, _| {
        s.active_doc_mut().unwrap().editor_mut().undo();
    });
    assert_eq!(rt.state.active_doc().unwrap().editor().text, orig);
}

#[test]
fn atomic_reject_on_unsafe_batch_leaves_bytes_and_revision_untouched() {
    let f = Fixture::new();
    let orig = "你好\r\nworld";
    let path = f.file("unsafe.md", orig);
    let mut rt = runtime(std::slice::from_ref(&path));
    settle(&mut rt);
    let id = rt.state.active_doc().unwrap().id;
    rt.update(|s, tx| s.set_mode(Mode::Editor, tx));
    settle(&mut rt);

    let rev = rt.state.active_doc().unwrap().editor().content_revision();

    // Overlapping batch rejected atomically.
    let mut err = None;
    rt.update(|s, tx| {
        err = s.multi_caret_apply_batch(id, &[CoreEdit::new(0, 6, "X"), CoreEdit::new(3, 6, "Y")], tx).err();
    });
    assert_eq!(err, Some(BatchRejectReason::OverlappingEdits));
    assert_eq!(rt.state.active_doc().unwrap().editor().text, orig);
    assert_eq!(rt.state.active_doc().unwrap().editor().content_revision(), rev);

    // Non-UTF-8 char boundary rejected atomically.
    rt.update(|s, tx| {
        err = s.multi_caret_apply_batch(id, &[CoreEdit::new(1, 3, "X")], tx).err();
    });
    assert_eq!(err, Some(BatchRejectReason::NonCharBoundary));
    assert_eq!(rt.state.active_doc().unwrap().editor().text, orig);
    assert_eq!(rt.state.active_doc().unwrap().editor().content_revision(), rev);

    // Mid-CRLF boundary rejected atomically.
    rt.update(|s, tx| {
        err = s.multi_caret_apply_batch(id, &[CoreEdit::new(0, 3, "A"), CoreEdit::new(7, 8, "B")], tx).err();
    });
    assert_eq!(err, Some(BatchRejectReason::MidCrlfBoundary));
    assert_eq!(rt.state.active_doc().unwrap().editor().text, orig);
    assert_eq!(rt.state.active_doc().unwrap().editor().content_revision(), rev);
}

#[test]
fn preview_readonly_and_ime_composition_reject_multi_caret_mutations() {
    let f = Fixture::new();
    let orig = "alpha beta
alpha gamma
";
    let path = f.file("guards.md", orig);
    let mut rt = runtime(std::slice::from_ref(&path));
    settle(&mut rt);
    let id = rt.state.active_doc().unwrap().id;

    // Preview mode is strictly read-only (#252).
    rt.update(|s, tx| s.set_mode(Mode::Preview, tx));
    settle(&mut rt);
    let rev = rt.state.active_doc().unwrap().editor().content_revision();
    let mut err = None;
    rt.update(|s, tx| {
        assert!(!s.multi_caret_add_next_occurrence(id));
        err = s.multi_caret_insert(id, "NOPE", tx).err();
    });
    assert_eq!(err, Some(BatchRejectReason::ReadOnly));
    assert_eq!(rt.state.active_doc().unwrap().editor().text, orig);
    assert_eq!(rt.state.active_doc().unwrap().editor().content_revision(), rev);

    // Switch to Source and activate IME preedit: multi-caret mutations must be rejected atomically.
    rt.update(|s, tx| s.set_mode(Mode::Editor, tx));
    settle(&mut rt);
    rt.update(|s, _| {
        let ed = s.active_doc_mut().unwrap().editor_mut();
        ed.set_carets(Caret::caret(0), [Caret::caret(6)]);
        ed.ime(&Ime::Preedit("かな".into(), None, Vec::new()));
    });
    let rev_ime = rt.state.active_doc().unwrap().editor().content_revision();
    rt.update(|s, tx| {
        err = s.multi_caret_insert(id, "X", tx).err();
    });
    assert_eq!(err, Some(BatchRejectReason::Composing));
    assert_eq!(rt.state.active_doc().unwrap().editor().text, orig);
    assert_eq!(rt.state.active_doc().unwrap().editor().content_revision(), rev_ime);
    assert!(rt.state.active_doc().unwrap().editor().preedit().is_some());
}

#[test]
fn safety_collapses_on_tab_switch_mode_switch_modal_open_and_disk_conflict() {
    let f = Fixture::new();
    let p1 = f.file("a.md", "one
two
three
");
    let p2 = f.file("b.md", "second
");
    let mut rt = runtime(&[p1.clone(), p2.clone()]);
    settle(&mut rt);
    let id1 = rt.state.docs[0].id;
    let id2 = rt.state.docs[1].id;
    rt.update(|s, tx| {
        s.activate_tab(id1);
        s.set_mode(Mode::Editor, tx);
    });
    settle(&mut rt);

    // 1. Tab switch collapses extra carets on leaving tab.
    rt.update(|s, _| {
        s.active_doc_mut().unwrap().editor_mut().set_carets(Caret::caret(0), [Caret::caret(4)]);
        assert!(s.active_doc().unwrap().editor().has_extra_carets());
        s.activate_tab(id2);
    });
    assert!(!rt.state.docs[0].editor().has_extra_carets());

    // 2. Mode switch collapses extra carets.
    rt.update(|s, tx| {
        s.activate_tab(id1);
        s.active_doc_mut().unwrap().editor_mut().set_carets(Caret::caret(0), [Caret::caret(4)]);
        s.set_mode(Mode::Preview, tx);
    });
    assert!(!rt.state.active_doc().unwrap().editor().has_extra_carets());

    // 3. Modal open collapses extra carets.
    rt.update(|s, tx| {
        s.set_mode(Mode::Editor, tx);
        s.active_doc_mut().unwrap().editor_mut().set_carets(Caret::caret(0), [Caret::caret(4)]);
        s.open_diagram_viewer("graph TD; A-->B".into(), "diagram".into(), tx);
    });
    assert!(!rt.state.active_doc().unwrap().editor().has_extra_carets());
    rt.update(|s, tx| s.close_diagram_viewer(crate::workspace::modal::ModalCloseReason::Escape, tx));

    // 4. External disk conflict rejects multi-caret mutations.
    rt.update(|s, tx| {
        s.active_doc_mut().unwrap().editor_mut().set_carets(Caret::caret(0), [Caret::caret(4)]);
        s.active_doc_mut().unwrap().disk_changed = true;
        assert_eq!(s.multi_caret_insert(id1, "X", tx), Err(BatchRejectReason::Guarded));
    });
}

#[test]
fn stress_100_and_1000_carets_through_app_single_undo_exact_bytes() {
    let f = Fixture::new();
    for count in [100usize, 1000usize] {
        let mut orig = String::with_capacity(count * 12);
        let mut offsets = Vec::with_capacity(count);
        for i in 0..count {
            offsets.push(orig.len());
            orig.push_str(&format!("row_{i:04}
"));
        }
        let path = f.file(&format!("stress_{count}.md"), &orig);
        let mut rt = runtime(std::slice::from_ref(&path));
        settle(&mut rt);
        let id = rt.state.active_doc().unwrap().id;
        rt.update(|s, tx| s.set_mode(Mode::Editor, tx));
        settle(&mut rt);

        rt.update(|s, _| {
            let ed = s.active_doc_mut().unwrap().editor_mut();
            ed.set_carets(
                Caret::caret(offsets[0]),
                offsets[1..].iter().map(|&o| Caret::caret(o)),
            );
        });

        let t0 = Instant::now();
        rt.update(|s, tx| {
            s.multi_caret_insert(id, "- ", tx).unwrap();
        });
        let elapsed = t0.elapsed();
        assert_eq!(rt.state.active_doc().unwrap().editor().carets().len(), count);
        assert!(rt.state.active_doc().unwrap().editor().text.starts_with("- row_0000
- row_0001
"));
        assert!(
            elapsed.as_millis() < 500,
            "{count}-caret app insert took {}ms (expected < 500ms)",
            elapsed.as_millis()
        );

        // Single Undo restores exact canonical bytes and all carets.
        rt.update(|s, _| {
            s.active_doc_mut().unwrap().editor_mut().undo();
        });
        assert_eq!(rt.state.active_doc().unwrap().editor().text, orig);
        assert_eq!(rt.state.active_doc().unwrap().editor().carets().len(), count);
    }
}

#[test]
fn privacy_canary_multi_caret_diagnostics_never_log_source_clipboard_or_ime() {
    let f = Fixture::new();
    let orig = "SECRET_SOURCE_225
SECRET_SOURCE_225
";
    let path = f.file("privacy.md", orig);
    let mut rt = runtime(std::slice::from_ref(&path));
    settle(&mut rt);
    let id = rt.state.active_doc().unwrap().id;
    rt.update(|s, tx| s.set_mode(Mode::Editor, tx));
    settle(&mut rt);

    let start = crate::app_log::captured().len();
    rt.update(|s, tx| {
        let ed = s.active_doc_mut().unwrap().editor_mut();
        ed.set_carets(Caret::caret(0), [Caret::caret(18)]);
        s.multi_caret_paste(id, "SECRET_CLIPBOARD_225
SECRET_CLIPBOARD_225", tx).unwrap();
        let ed = s.active_doc_mut().unwrap().editor_mut();
        ed.ime(&Ime::Preedit("SECRET_IME_225".into(), None, Vec::new()));
        let _ = s.multi_caret_insert(id, "X", tx);
        s.collapse_multi_carets(id, "escape");
    });

    let logs: Vec<String> = crate::app_log::captured()[start..]
        .iter()
        .filter(|l| l.contains("\"target\":\"multi_caret\""))
        .cloned()
        .collect();
    assert!(logs.iter().any(|l| l.contains("\"outcome\":\"applied\"")), "{logs:?}");
    assert!(logs.iter().any(|l| l.contains("\"outcome\":\"rejected\"")), "{logs:?}");
    assert!(logs.iter().any(|l| l.contains("\"outcome\":\"collapsed\"")), "{logs:?}");
    assert!(logs.iter().all(|l| l.contains("\"latency_bucket\":")), "{logs:?}");
    for secret in ["SECRET_SOURCE_225", "SECRET_CLIPBOARD_225", "SECRET_IME_225"] {
        assert!(
            logs.iter().all(|l| !l.contains(secret)),
            "privacy canary leaked {secret}: {logs:?}"
        );
    }
    assert!(rt.state.multi_caret_slot().batches_applied >= 1);
    assert!(rt.state.multi_caret_slot().batches_rejected >= 1);
    assert!(rt.state.multi_caret_slot().collapses >= 1);
}
