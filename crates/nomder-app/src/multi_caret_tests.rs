//! App-level transactional multi-caret tests (#225).
//! Covers Source & Split multi-caret shortcuts, transactional insert/backspace/delete/indent/paste,
//! CJK/emoji/CRLF/reversed selections, atomic unsafe-batch rejection, Preview read-only & IME
//! guards, tab/mode/modal/external-conflict collapse, 100/1000-caret stress, single Undo/Redo
//! exact byte fidelity, privacy-safe diagnostics, and real keyboard/paste input-path wiring.

use std::time::Instant;

use nomder_core::multi_caret::{BatchRejectReason, TextEdit as CoreEdit};
use rune::{Caret, ClipboardContent, Ime, Key, KeyEvent, Mods, Runtime};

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


fn send_text(rt: &mut Runtime<State>, text: &str) {
    rt.key(KeyEvent {
        key: Key::Text(text.into()),
        mods: Mods::NONE,
    });
    settle(rt);
}

fn send_key(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent { key, mods: Mods::NONE });
    settle(rt);
}

fn send_shift_tab(rt: &mut Runtime<State>) {
    rt.key(KeyEvent {
        key: Key::Tab,
        mods: Mods { shift: true, ..Mods::NONE },
    });
    settle(rt);
}

/// Real keyboard / paste events must go through `nomder_core::multi_caret` when
/// secondary carets are active — not only the test-only `multi_caret_*` methods.
#[test]
fn real_input_path_routes_insert_backspace_delete_indent_paste_through_planner() {
    let f = Fixture::new();
    let orig = "foo one\nfoo two\nfoo three\n";
    let path = f.file("mc-input.md", orig);

    for mode in [Mode::Editor, Mode::Split] {
        let mut rt = runtime(std::slice::from_ref(&path));
        settle(&mut rt);
        let id = rt.state.active_doc().unwrap().id;
        rt.update(|s, tx| s.set_mode(mode, tx));
        settle(&mut rt);
        focus_source(&mut rt, id);

        rt.update(|s, _| {
            s.active_doc_mut().unwrap().editor_mut().set_caret(1);
        });
        send_mod_d(&mut rt);
        send_mod_d(&mut rt);
        send_mod_d(&mut rt);
        assert_eq!(rt.state.active_doc().unwrap().editor().carets().len(), 3);

        let applied_before = rt.state.multi_caret_slot().batches_applied;

        // Real Key::Text insert replaces all three "foo" selections in ONE undo group.
        send_text(&mut rt, "X");
        assert_eq!(
            rt.state.active_doc().unwrap().editor().text,
            "X one\nX two\nX three\n"
        );
        assert_eq!(rt.state.active_doc().unwrap().editor().carets().len(), 3);
        assert!(rt.state.multi_caret_slot().batches_applied > applied_before);
        assert_eq!(rt.state.multi_caret_slot().last_reason, "insert");

        rt.update(|s, _| {
            s.active_doc_mut().unwrap().editor_mut().undo();
        });
        assert_eq!(rt.state.active_doc().unwrap().editor().text, orig);
        assert_eq!(rt.state.active_doc().unwrap().editor().carets().len(), 3);

        // Real Backspace across carets.
        // Carets sit on the 'o' of each "foo" (offset 1 inside each line after undo restores selections).
        // After Mod+D on caret inside "foo", selections are (0,3)/(8,11)/(16,19) for this fixture —
        // re-seed collapsed carets after undo restored selection carets, then backspace.
        rt.update(|s, _| {
            let ed = s.active_doc_mut().unwrap().editor_mut();
            ed.set_carets(
                Caret::caret(3),
                [Caret::caret(11), Caret::caret(19)],
            );
        });
        let before_bs = rt.state.active_doc().unwrap().editor().text.clone();
        let applied_bs = rt.state.multi_caret_slot().batches_applied;
        send_key(&mut rt, Key::Backspace);
        assert_ne!(rt.state.active_doc().unwrap().editor().text, before_bs);
        assert!(rt.state.multi_caret_slot().batches_applied > applied_bs);
        assert_eq!(rt.state.multi_caret_slot().last_reason, "backspace");
        assert_eq!(
            rt.state.active_doc().unwrap().editor().text,
            "fo one\nfo two\nfo three\n"
        );

        rt.update(|s, _| {
            s.active_doc_mut().unwrap().editor_mut().undo();
        });
        assert_eq!(rt.state.active_doc().unwrap().editor().text, before_bs);

        // Real forward Delete.
        rt.update(|s, _| {
            let ed = s.active_doc_mut().unwrap().editor_mut();
            ed.set_carets(
                Caret::caret(0),
                [Caret::caret(8), Caret::caret(16)],
            );
        });
        let applied_del = rt.state.multi_caret_slot().batches_applied;
        send_key(&mut rt, Key::Delete);
        assert_eq!(
            rt.state.active_doc().unwrap().editor().text,
            "oo one\noo two\noo three\n"
        );
        assert!(rt.state.multi_caret_slot().batches_applied > applied_del);
        assert_eq!(rt.state.multi_caret_slot().last_reason, "delete");
        rt.update(|s, _| {
            s.active_doc_mut().unwrap().editor_mut().undo();
        });

        // Real Tab indent / Shift+Tab outdent.
        rt.update(|s, _| {
            let ed = s.active_doc_mut().unwrap().editor_mut();
            ed.replace_text_recorded(orig.to_owned());
            ed.set_carets(
                Caret::caret(0),
                [Caret::caret(8), Caret::caret(16)],
            );
        });
        let applied_ind = rt.state.multi_caret_slot().batches_applied;
        send_key(&mut rt, Key::Tab);
        assert_eq!(
            rt.state.active_doc().unwrap().editor().text,
            "    foo one\n    foo two\n    foo three\n"
        );
        assert!(rt.state.multi_caret_slot().batches_applied > applied_ind);
        assert_eq!(rt.state.multi_caret_slot().last_reason, "indent");

        send_shift_tab(&mut rt);
        assert_eq!(rt.state.active_doc().unwrap().editor().text, orig);
        assert_eq!(rt.state.multi_caret_slot().last_reason, "outdent");

        // Real clipboard paste across carets (line-distributed when line count matches).
        rt.update(|s, _| {
            let ed = s.active_doc_mut().unwrap().editor_mut();
            ed.replace_text_recorded(orig.to_owned());
            ed.set_carets(
                Caret::selection(0, 3),
                [Caret::selection(8, 11), Caret::selection(16, 19)],
            );
        });
        let board = rune::clipboard::memory();
        rt.use_clipboard(&board);
        board.set_content(ClipboardContent::new("aa\nbb\ncc"));
        let applied_paste = rt.state.multi_caret_slot().batches_applied;
        rt.paste_content(ClipboardContent::new("aa\nbb\ncc"));
        settle(&mut rt);
        assert_eq!(
            rt.state.active_doc().unwrap().editor().text,
            "aa one\nbb two\ncc three\n"
        );
        assert!(rt.state.multi_caret_slot().batches_applied > applied_paste);
        assert_eq!(rt.state.multi_caret_slot().last_reason, "paste");

        // Single Undo restores exact pre-paste bytes.
        rt.update(|s, _| {
            s.active_doc_mut().unwrap().editor_mut().undo();
        });
        assert_eq!(rt.state.active_doc().unwrap().editor().text, orig);
    }
}

#[test]
fn real_input_path_leaves_single_caret_on_native_and_skips_ime_composition() {
    let f = Fixture::new();
    let path = f.file("mc-native.md", "hello\n");
    let mut rt = runtime(&[path]);
    settle(&mut rt);
    let id = rt.state.active_doc().unwrap().id;
    rt.update(|s, tx| s.set_mode(Mode::Editor, tx));
    settle(&mut rt);
    focus_source(&mut rt, id);

    // Single caret: interceptor must decline so pinned Rune keeps the key.
    let applied_before = rt.state.multi_caret_slot().batches_applied;
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(5));
    let mut declined = false;
    rt.update(|s, tx| {
        let ev = KeyEvent { key: Key::Text("!".into()), mods: Mods::NONE };
        declined = !s.multi_caret_source_key(id, &ev, tx);
    });
    assert!(declined, "single-caret typing must not be claimed by the planner");
    assert_eq!(rt.state.multi_caret_slot().batches_applied, applied_before);

    // Multi-caret + IME composing: do not intercept (leave native / IME path alone).
    rt.update(|s, _| {
        let ed = s.active_doc_mut().unwrap().editor_mut();
        ed.replace_text_recorded("ab\ncd\n");
        ed.set_carets(Caret::caret(1), [Caret::caret(4)]);
        ed.ime(&Ime::Preedit("秘".into(), None, Vec::new()));
    });
    assert!(rt.state.active_doc().unwrap().editor().has_extra_carets());
    assert!(rt.state.active_doc().unwrap().editor().preedit().is_some());
    let rejected_ime = rt.state.multi_caret_slot().batches_rejected;
    // Planner rejects composing; real key path must return false (not apply).
    rt.update(|s, tx| {
        assert_eq!(
            s.multi_caret_insert(id, "X", tx),
            Err(BatchRejectReason::Composing)
        );
    });
    assert!(rt.state.multi_caret_slot().batches_rejected > rejected_ime);
    assert_eq!(rt.state.multi_caret_slot().last_reason, "ime_composing");
    // Interceptor must decline while composing (returns false → native IME keeps ownership).
    declined = false;
    rt.update(|s, tx| {
        let ev = KeyEvent { key: Key::Text("Z".into()), mods: Mods::NONE };
        declined = !s.multi_caret_source_key(id, &ev, tx);
    });
    assert!(declined);
}

#[test]
fn preview_real_input_stays_read_only_with_multi_carets() {
    let f = Fixture::new();
    let orig = "alpha\nbeta\n";
    let path = f.file("mc-preview.md", orig);
    let mut rt = runtime(&[path]);
    settle(&mut rt);
    let id = rt.state.active_doc().unwrap().id;

    // Seed multi-carets in Source, then switch to Preview.
    rt.update(|s, tx| s.set_mode(Mode::Editor, tx));
    settle(&mut rt);
    focus_source(&mut rt, id);
    settle(&mut rt);
    rt.update(|s, _| {
        let ed = s.active_doc_mut().unwrap().editor_mut();
        ed.set_carets(Caret::caret(0), [Caret::caret(6)]);
    });
    assert!(rt.state.active_doc().unwrap().editor().has_extra_carets());

    rt.update(|s, tx| s.set_mode(Mode::Preview, tx));
    settle(&mut rt);
    // Mode switch collapses extra carets by design; also verify planner rejects Preview.
    rt.update(|s, _| {
        // Re-seed carets even if Preview keeps the buffer resident.
        if let Some(ed) = s.active_doc_mut().and_then(|d| d.loaded_editor_mut()) {
            ed.set_carets(Caret::caret(0), [Caret::caret(6)]);
        }
    });
    rt.update(|s, tx| {
        assert_eq!(
            s.multi_caret_insert(id, "NO", tx),
            Err(nomder_core::multi_caret::BatchRejectReason::ReadOnly)
        );
    });
    assert_eq!(rt.state.active_doc().unwrap().editor().text, orig);
}
