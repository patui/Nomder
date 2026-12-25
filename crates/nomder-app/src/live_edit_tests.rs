use crate::menu_tests::{Fixture, key, runtime, settle};
use crate::workspace::Mode;
use rune::{Key, KeyEvent, Mods};

#[test]
fn live_only_publishes_the_exact_source_transaction() {
    let f = Fixture::new();
    let p = f.file("A.md", "a**bold**c");
    let mut rt = runtime(std::slice::from_ref(&p));
    rt.click("mode-live");
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Live);
    key(&mut rt, Key::Home);
    key(&mut rt, Key::Right);
    // Native Delete at the display start of bold must not delete just an asterisk.
    key(&mut rt, Key::Delete);
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    assert_eq!(d.editor().text, "a**old**c");
    assert!(d.editor().has_history());
    let mirror = d.live.as_ref().unwrap();
    assert_eq!(mirror.field.text, "aoldc");
    assert!(!mirror.field.has_history());
    rt.key(KeyEvent {
        key: Key::Command('z'),
        mods: Mods {
            ctrl: true,
            cmd: true,
            ..Mods::NONE
        },
    });
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    assert_eq!(d.editor().text, "a**bold**c");
    assert_eq!(d.live.as_ref().unwrap().field.text, "aboldc");
    assert_eq!(std::fs::read(&p).unwrap(), b"a**bold**c");
}

#[test]
fn cross_syntax_paste_cannot_dirty_source_or_close_away_unapplied_input() {
    let f = Fixture::new();
    let p = f.file("A.md", "# Title\n\n**body**");
    let mut rt = runtime(std::slice::from_ref(&p));
    rt.click("mode-live");
    settle(&mut rt);
    let id = rt.state.active_id().unwrap();
    rt.key(KeyEvent {
        key: Key::Command('a'),
        mods: Mods {
            ctrl: true,
            cmd: true,
            ..Mods::NONE
        },
    });
    rt.paste("new version");
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    assert_eq!(d.editor().text, "# Title\n\n**body**");
    assert!(!d.dirty() && !d.editor().has_history());
    assert_eq!(
        d.live.as_ref().unwrap().pending.as_deref(),
        Some("new version")
    );
    rt.update(|s, _| s.request_close(s.active_index().unwrap()));
    assert_eq!(rt.state.active_id(), Some(id));
    rt.click("mode-editor");
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Live);
    rt.click("live-discard");
    settle(&mut rt);
    rt.click("mode-editor");
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Editor);
    assert_eq!(std::fs::read(&p).unwrap(), b"# Title\n\n**body**");
}

#[test]
fn inactive_or_stale_native_input_cannot_be_applied_to_another_document() {
    let f = Fixture::new();
    let p = f.file("A.md", "**alpha**");
    let q = f.file("B.md", "other");
    let mut rt = runtime(&[p]);
    rt.click("mode-live");
    settle(&mut rt);
    let target =
        crate::workspace::live_edit::InputTarget::bind(rt.state.active_doc().unwrap()).unwrap();
    rt.update(|s, _| {
        let d = s.active_doc_mut().unwrap();
        d.replace_editor(rune::TextEdit::new("external data"));
        assert!(
            s.live_input(target).is_none(),
            "reject input tagged to previous source model"
        );
    });
    settle(&mut rt);
    assert_eq!(
        rt.state.active_doc().unwrap().editor().text,
        "external data"
    );
    rt.update(|s, tx| {
        assert!(
            s.live_input(target).is_none(),
            "old view must not reach replacement on same tab"
        );
        s.live_changed(target, tx);
    });
    rt.update(|s, _| s.open(&[q]));
    settle(&mut rt);
    rt.update(|s, tx| {
        assert!(s.live_input(target).is_none());
        s.live_changed(target, tx)
    });
    assert_eq!(rt.state.active_doc().unwrap().editor().text, "other");
}

#[test]
fn pending_input_survives_bulk_close_and_a_large_external_replacement() {
    let f = Fixture::new();
    let a = f.file("A.md", "# Heading\n\n**Known**");
    let b = f.file("B.md", "other");
    let mut rt = runtime(std::slice::from_ref(&a));
    rt.click("mode-live");
    settle(&mut rt);
    let id = rt.state.active_id().unwrap();
    rt.key(KeyEvent {
        key: Key::Command('a'),
        mods: Mods {
            ctrl: true,
            cmd: true,
            ..Mods::NONE
        },
    });
    rt.paste("do not silently discard this");
    settle(&mut rt);
    assert!(rt.state.active_doc().unwrap().pending_live());
    rt.update(|s, _| s.open(std::slice::from_ref(&b)));
    settle(&mut rt);
    rt.update(|s, _| s.close_group(s.active_index().unwrap(), false));
    let d = rt.state.docs.iter().find(|d| d.id == id).unwrap();
    assert_eq!(
        d.live.as_ref().unwrap().pending.as_deref(),
        Some("do not silently discard this")
    );
    let replacement = "r".repeat(nomder_core::live_edit::MAX_SOURCE_BYTES + 1024);
    std::fs::write(&a, &replacement).unwrap();
    let watched = std::collections::HashSet::from([a.clone()]);
    rt.update(|s, _| {
        s.refresh_watched(&watched);
    });
    settle(&mut rt);
    let d = rt.state.docs.iter().find(|d| d.id == id).unwrap();
    assert!(d.disk_changed);
    assert!(d.pending_live());
    assert_eq!(d.editor().text, "# Heading\n\n**Known**");
    assert_eq!(std::fs::read_to_string(&a).unwrap(), replacement);
}

#[test]
fn toolbar_does_not_reuse_older_selection_at_an_ambiguous_visible_boundary() {
    let f = Fixture::new();
    let p = f.file("A.md", "**one**`two`");
    let mut rt = runtime(&[p]);
    rt.click("mode-live");
    settle(&mut rt);
    key(&mut rt, Key::Home);
    for _ in 0..3 {
        key(&mut rt, Key::Right);
    }
    let d = rt.state.active_doc().unwrap();
    let l = d.live.as_ref().unwrap();
    assert_eq!((l.field.anchor, l.field.focus), (3, 3));
    assert!(!d.mapped_live_selection());
    assert!(!rt.state.can_format_source());
}

#[test]
fn cut_copies_visible_bytes_only_after_the_source_edit_has_succeeded() {
    let f = Fixture::new();
    let p = f.file("A.md", "**one** and `two`");
    let mut rt = runtime(&[p]);
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    rt.click("mode-live");
    settle(&mut rt);
    key(&mut rt, Key::Home);
    let shift = Mods {
        shift: true,
        ..Mods::NONE
    };
    let command = Mods {
        ctrl: true,
        cmd: true,
        ..Mods::NONE
    };
    for _ in 0..2 {
        rt.key(KeyEvent {
            key: Key::Right,
            mods: shift,
        });
    }
    rt.key(KeyEvent {
        key: Key::Command('x'),
        mods: command,
    });
    settle(&mut rt);
    assert_eq!(board.content().unwrap().text(), "on");
    assert_eq!(
        rt.state.active_doc().unwrap().editor().text,
        "**e** and `two`"
    );
    rt.key(KeyEvent {
        key: Key::Command('z'),
        mods: command,
    });
    settle(&mut rt);
    assert_eq!(
        rt.state.active_doc().unwrap().editor().text,
        "**one** and `two`"
    );
    board.set_content(rune::ClipboardContent::new("unchanged sentinel"));
    rt.key(KeyEvent {
        key: Key::Command('a'),
        mods: command,
    });
    rt.key(KeyEvent {
        key: Key::Command('x'),
        mods: command,
    });
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    assert_eq!(d.editor().text, "");
    assert!(!d.pending_live(),"complete certified inline runs do not create recovery");
    assert_eq!(board.content().unwrap().text(), "one and two");
    rt.key(KeyEvent{key:Key::Command('z'),mods:command});settle(&mut rt);
    let d=rt.state.active_doc().unwrap();
    assert_eq!(d.editor().text,"**one** and `two`");
    assert_eq!(d.live.as_ref().unwrap().field.selected(),"one and two");
    rt.key(KeyEvent{key:Key::Command('z'),mods:Mods{shift:true,..command}});settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().editor().text,"");
}
#[test]
fn unproved_mixed_root_delete_and_cut_refuse_without_lock_or_clipboard_change(){
    let f=Fixture::new();
    let raw="# Heading\r\n\r\n**body**";
    let path=f.file("Guard.md",raw);
    let mut rt=runtime(&[path.clone()]);
    let board=rune::clipboard::memory();rt.use_clipboard(&board);
    board.set_content(rune::ClipboardContent::new("KEEP"));
    rt.click("mode-live");settle(&mut rt);
    let cmd=Mods{ctrl:true,cmd:true,..Mods::NONE};
    rt.key(KeyEvent{key:Key::Command('a'),mods:cmd});settle(&mut rt);
    let original={
        let d=rt.state.active_doc().unwrap();let l=d.live.as_ref().unwrap();
        (l.field.anchor,l.field.focus,d.editor().anchor,d.editor().focus)
    };
    for ev in [KeyEvent::from(Key::Delete),KeyEvent{key:Key::Command('x'),mods:cmd}]{
        rt.key(ev);settle(&mut rt);
        let d=rt.state.active_doc().unwrap();let l=d.live.as_ref().unwrap();
        assert_eq!(d.editor().text,raw);assert!(!d.pending_live()&&!d.editor().has_history());
        assert_eq!((l.field.anchor,l.field.focus,d.editor().anchor,d.editor().focus),original);
        assert_eq!(board.content().unwrap().text(),"KEEP");
    }
    // The same mounted main input must accept ordinary keystrokes without
    // a mode change or clicking a recovery action.
    rt.key(KeyEvent{key:Key::End,mods:cmd});settle(&mut rt);
    key(&mut rt,Key::Text("Q".into()));settle(&mut rt);
    let d=rt.state.active_doc().unwrap();
    assert!(!d.pending_live());
    assert_eq!(d.editor().text,"# Heading\r\n\r\n**bodyQ**");
    rt.key(KeyEvent{key:Key::Command('z'),mods:cmd});settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().editor().text,raw);
    rt.click("mode-preview");settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode,Mode::Preview);
    rt.click("mode-live");settle(&mut rt);
    assert_eq!(std::fs::read_to_string(path).unwrap(),raw);
}
#[test]
fn stale_same_visible_label_delete_never_authorizes_new_hidden_destination(){
    use crate::workspace::live_edit::InputTarget;
    let f=Fixture::new();let path=f.file("Links.md","[word](./a.md)");let mut rt=runtime(&[path]);
    rt.click("mode-live");settle(&mut rt);
    let target=InputTarget::bind(rt.state.active_doc().unwrap()).unwrap();
    rt.update(|s,tx|{
        let d=s.active_doc_mut().unwrap();
        d.replace_editor(rune::TextEdit::new("[word](./b.md)"));
        let ev=KeyEvent{key:Key::Backspace,mods:Mods{ctrl:true,cmd:true,..Mods::NONE}};
        assert!(s.live_input_key(target,&ev,tx));
        let d=s.active_doc().unwrap();
        assert_eq!(d.editor().text,"[word](./b.md)");assert!(!d.editor().has_history());
    });
}
#[test]
fn structural_checkbox_changes_one_byte_without_moving_the_canonical_selection() {
    let f = Fixture::new();
    let raw = "Plain\n\n- [X] First\n- [ ] Second\n";
    let p = f.file("Tasks.md", raw);
    let mut rt = runtime(std::slice::from_ref(&p));
    rt.click("mode-live");
    settle(&mut rt);
    let id =
        crate::workspace::live_edit::InputTarget::bind(rt.state.active_doc().unwrap()).unwrap();
    rt.update(|s, tx| {
        let d = s.active_doc_mut().unwrap();
        d.editor_mut().set_selection(5, 1);
        d.sync_live();
        s.apply_live_task(id, 0, tx); // ordinary row; don't address item index 0.
        assert_eq!(s.active_doc().unwrap().editor().text, raw);
        s.apply_live_task(id, 3, tx);
    });
    let d = rt.state.active_doc().unwrap();
    assert_eq!(d.editor().text, "Plain\n\n- [X] First\n- [x] Second\n");
    assert_eq!((d.editor().anchor, d.editor().focus), (5, 1));
    assert_eq!(
        d.live.as_ref().unwrap().field.text,
        "Plain\n\nFirst\nSecond\n"
    );
    assert!(!d.live.as_ref().unwrap().field.has_history());
    rt.update(|s, _| {
        let d = s.active_doc_mut().unwrap();
        d.editor_mut().undo();
        d.sync_live();
    });
    assert_eq!(rt.state.active_doc().unwrap().editor().text, raw);
    assert_eq!(std::fs::read(&p).unwrap(), raw.as_bytes());
}
#[test]
fn list_enter_reuses_native_field_but_retires_old_input_callbacks() {
    let f = Fixture::new();
    let p = f.file("List.md", "+ Alpha\n+ Tail");
    let mut rt = runtime(std::slice::from_ref(&p));
    rt.click("mode-live");
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    let target = crate::workspace::live_edit::InputTarget::bind(d).unwrap();
    let model = d.live.as_ref().unwrap().field.model_id();
    rt.update(|s, _| {
        let d = s.active_doc_mut().unwrap();
        d.editor_mut().set_selection(4, 4);
        d.sync_live();
    });
    key(&mut rt, Key::Enter);
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    assert_eq!(d.editor().text, "+ Al\n+ pha\n+ Tail");
    assert_eq!(d.live.as_ref().unwrap().field.text, "Al\npha\nTail");
    assert_eq!(model, d.live.as_ref().unwrap().field.model_id());
    rt.update(|s, _| {
        assert!(s.live_input(target).is_none());
    });
    assert_eq!(std::fs::read(&p).unwrap(), b"+ Alpha\n+ Tail");
}
#[test]
fn explicit_structural_commit_retires_old_epoch_and_canonical_undo_recovers_exact_direction() {
    use crate::workspace::live_edit::InputTarget;
    let f = Fixture::new();
    let raw = "009) AlphaBeta\r\n010) GammaDelta\r\n011) GammaDelta\r\n";
    let want = "009) AlphaDelta\r\n011) GammaDelta\r\n";
    let path = f.file("A.md", raw);
    let other = f.file("B.md", raw);
    let mut rt = runtime(&[path.clone()]);
    rt.click("mode-live");
    settle(&mut rt);
    let left = "009) Alpha".len();
    let right = "009) AlphaBeta\r\n010) Gamma".len();
    let old = InputTarget::bind(rt.state.active_doc().unwrap()).unwrap();
    let model = rt
        .state
        .active_doc()
        .unwrap()
        .live
        .as_ref()
        .unwrap()
        .field
        .model_id();
    let ev = KeyEvent {
        key: Key::Delete,
        mods: Mods::NONE,
    };
    rt.update(|s, tx| {
        let d = s.active_doc_mut().unwrap();
        d.editor_mut().set_selection(right, left);
        d.sync_live();
        assert!(
            !s.live_key(old, &ev, tx),
            "checkbox chrome must not delete a retained field selection"
        );
        assert!(
            !s.live_key(
                old,
                &KeyEvent {
                    key: Key::Tab,
                    mods: Mods::NONE
                },
                tx
            ),
            "checkbox Tab belongs to focus traversal"
        );
        assert_eq!(s.active_doc().unwrap().editor().text, raw);
        assert!(s.live_input_key(old, &ev, tx));
        assert_eq!(s.active_doc().unwrap().editor().text, want);
        assert!(
            s.live_input(old).is_none(),
            "structural command must retire its input ticket"
        );
        assert!(
            s.live_input_key(old, &ev, tx),
            "stale command is consumed without editing"
        );
        assert_eq!(s.active_doc().unwrap().editor().text, want);
        let d = s.active_doc_mut().unwrap();
        assert_eq!(d.live.as_ref().unwrap().field.model_id(), model);
        assert!(!d.live.as_ref().unwrap().field.has_history());
        d.editor_mut().undo();
        d.sync_live();
        assert_eq!(d.editor().text, raw);
        assert_eq!((d.editor().anchor, d.editor().focus), (right, left));
        d.editor_mut().redo();
        d.sync_live();
        assert_eq!(d.editor().text, want);
        assert_eq!((d.editor().anchor, d.editor().focus), (left, left));
        s.open(std::slice::from_ref(&other));
    });
    settle(&mut rt);
    rt.click("mode-live");
    settle(&mut rt);
    rt.update(|s, tx| {
        assert!(s.live_input_key(old, &ev, tx));
        assert_eq!(s.active_doc().unwrap().editor().text, raw);
        assert!(!s.active_doc().unwrap().editor().has_history());
    });
    assert_eq!(std::fs::read_to_string(path).unwrap(), raw);
    assert_eq!(std::fs::read_to_string(other).unwrap(), raw);
}

#[test]
fn plain_select_all_delete_and_undo_remains_a_native_edit_with_exact_crlf() {
    let f = Fixture::new();
    let raw = "First\r\n\r\nSecond\r\n";
    let path = f.file("Plain.md", raw);
    let mut rt = runtime(std::slice::from_ref(&path));
    rt.click("mode-live");
    settle(&mut rt);
    let command = Mods {
        ctrl: true,
        cmd: true,
        ..Mods::NONE
    };
    rt.key(KeyEvent {
        key: Key::Command('a'),
        mods: command,
    });
    key(&mut rt, Key::Delete);
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    assert_eq!(d.editor().text, "");
    assert_eq!(d.live.as_ref().unwrap().field.text, "");
    assert!(!d.pending_live());
    rt.key(KeyEvent {
        key: Key::Command('z'),
        mods: command,
    });
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    assert_eq!(d.editor().text, raw);
    assert_eq!(d.live.as_ref().unwrap().field.text, raw);
    assert_eq!(std::fs::read_to_string(path).unwrap(), raw);
}

#[test]
fn live_return_exact_crlf_directional_selection_single_canonical_undo_and_epoch(){
    use crate::workspace::live_edit::InputTarget;
    let f=Fixture::new();let raw="Earlier\r\nBefore 中文 tail\r\nAfter";let path=f.file("Return.md",raw);
    let mut rt=runtime(&[path.clone()]);rt.click("mode-live");settle(&mut rt);
    let a=raw.find("中文").unwrap();let b=a+"中文".len();
    rt.update(|s,_|{let d=s.active_doc_mut().unwrap();d.editor_mut().set_selection(b,a);d.sync_live();});
    let d=rt.state.active_doc().unwrap();let old=InputTarget::bind(d).unwrap();let model=d.live.as_ref().unwrap().field.model_id();
    key(&mut rt,Key::Enter);settle(&mut rt);
    let want=format!("{}\r\n{}",&raw[..a],&raw[b..]);
    let d=rt.state.active_doc().unwrap();assert_eq!(d.editor().text,want);
    assert_eq!((d.editor().anchor,d.editor().focus),(a+2,a+2));
    assert_eq!(d.live.as_ref().unwrap().field.model_id(),model);
    assert!(!d.live.as_ref().unwrap().field.has_history());
    let rev=d.editor().content_revision();
    rt.update(|s,tx|{assert!(s.live_input_key(old,&KeyEvent{key:Key::Enter,mods:Mods::NONE},tx));});
    assert_eq!(rt.state.active_doc().unwrap().editor().content_revision(),rev);
    rt.key(KeyEvent{key:Key::Command('z'),mods:Mods{ctrl:true,cmd:true,..Mods::NONE}});settle(&mut rt);
    let d=rt.state.active_doc().unwrap();assert_eq!(d.editor().text,raw);assert_eq!((d.editor().anchor,d.editor().focus),(b,a));
    rt.key(KeyEvent{key:Key::Command('z'),mods:Mods{ctrl:true,cmd:true,shift:true,..Mods::NONE}});settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().editor().text,want);
    assert_eq!(std::fs::read(&path).unwrap(),raw.as_bytes());
}

#[test]
fn live_return_same_visible_initial_empty_item_affinity_and_usable_exit(){
    let f=Fixture::new();let path=f.file("Empty-list.md","- ");
    let mut rt=runtime(&[path.clone()]);rt.click("mode-live");settle(&mut rt);
    rt.update(|s,_|{let d=s.active_doc_mut().unwrap();d.editor_mut().set_selection(0,0);d.sync_live();});
    let d=rt.state.active_doc().unwrap();
    assert_eq!((d.editor().anchor,d.editor().focus),(0,0));assert_eq!(d.live.as_ref().unwrap().field.text,"");
    assert_eq!(d.live.as_ref().unwrap().view.caret(0),Ok(2));
    key(&mut rt,Key::Enter);settle(&mut rt);
    let d=rt.state.active_doc().unwrap();assert_eq!(d.editor().text,"");assert!(!d.live.as_ref().unwrap().field.has_history());
    rt.paste("新");settle(&mut rt);assert_eq!(rt.state.active_doc().unwrap().editor().text,"新");
    rt.key(KeyEvent{key:Key::Command('z'),mods:Mods{ctrl:true,cmd:true,..Mods::NONE}});settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().editor().text,"");
    rt.key(KeyEvent{key:Key::Command('z'),mods:Mods{ctrl:true,cmd:true,..Mods::NONE}});settle(&mut rt);
    let d=rt.state.active_doc().unwrap();assert_eq!(d.editor().text,"- ");assert_eq!((d.editor().anchor,d.editor().focus),(0,0));assert_eq!(std::fs::read(&path).unwrap(),b"- ");
}

#[test]
fn live_selected_identical_eol_collapses_without_content_revision_or_undo(){
    let f=Fixture::new();let raw="Before\r\nAfter";let p=f.file("Same-eol.md",raw);
    let mut rt=runtime(&[p]);rt.click("mode-live");settle(&mut rt);
    rt.update(|s,_|{let d=s.active_doc_mut().unwrap();d.editor_mut().set_selection(8,6);d.sync_live();});
    let d=rt.state.active_doc().unwrap();let rev=d.editor().content_revision();
    key(&mut rt,Key::Enter);settle(&mut rt);
    let d=rt.state.active_doc().unwrap();
    assert_eq!(d.editor().text,raw);assert_eq!((d.editor().anchor,d.editor().focus),(8,8));
    assert_eq!(d.editor().content_revision(),rev);assert!(!d.editor().has_history());
    assert_eq!((d.live.as_ref().unwrap().field.anchor,d.live.as_ref().unwrap().field.focus),(8,8));
    assert!(!d.live.as_ref().unwrap().field.has_history());
}

#[test]
fn live_return_does_not_intercept_preedit_as_a_source_break(){
    let f=Fixture::new();let raw="Before\r\nAfter";let p=f.file("Composition.md",raw);
    let mut rt=runtime(&[p]);rt.click("mode-live");settle(&mut rt);
    rt.update(|s,_|{let d=s.active_doc_mut().unwrap();d.editor_mut().set_selection(6,6);d.sync_live();});
    rt.ime(rune::Ime::Preedit("候选".into(),Some((6,6)),Vec::new()));settle(&mut rt);
    assert!(rt.state.active_doc().unwrap().live.as_ref().unwrap().field.is_composing());
    key(&mut rt,Key::Enter);settle(&mut rt);assert_eq!(rt.state.active_doc().unwrap().editor().text,raw);
    rt.ime(rune::Ime::Commit("新".into()));settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().editor().text,"Before新\r\nAfter");
    key(&mut rt,Key::Enter);settle(&mut rt);assert_eq!(rt.state.active_doc().unwrap().editor().text,"Before新\r\n\r\nAfter");
}

#[test]
fn live_crlf_clipboard_paste_keeps_explicit_new_bytes_and_one_undo(){
    let f=Fixture::new();let raw="Before\r\n\r\nAfter";let path=f.file("Clipboard.md",raw);
    let mut rt=runtime(&[path.clone()]);rt.click("mode-live");settle(&mut rt);
    rt.update(|s,_|{let d=s.active_doc_mut().unwrap();d.editor_mut().set_selection(8,8);d.sync_live();});
    rt.paste("ONE\r\nTWO");settle(&mut rt);
    let d=rt.state.active_doc().unwrap();assert_eq!(d.editor().text,"Before\r\nONE\r\nTWO\r\nAfter");
    assert_eq!(d.live.as_ref().unwrap().field.text,d.editor().text);assert!(!d.live.as_ref().unwrap().field.has_history());
    rt.key(KeyEvent{key:Key::Command('z'),mods:Mods{ctrl:true,cmd:true,..Mods::NONE}});settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().editor().text,raw);assert_eq!(std::fs::read(&path).unwrap(),raw.as_bytes());
}

#[test]
fn live_list_soft_return_refused_source_escape_keeps_direction_and_retires_stale_notice(){
    use crate::workspace::live_edit::InputTarget;
    let f=Fixture::new();let raw="- Item chosen tail\r\n\r\nAfter";let p=f.file("Soft.md",raw);
    let mut rt=runtime(&[p.clone()]);rt.click("mode-live");settle(&mut rt);
    let pair=(13,6);
    rt.update(|s,_|{let d=s.active_doc_mut().unwrap();d.editor_mut().set_selection(pair.0,pair.1);d.sync_live();});
    let target=InputTarget::bind(rt.state.active_doc().unwrap()).unwrap();
    rt.key(KeyEvent{key:Key::Enter,mods:Mods{shift:true,..Mods::NONE}});settle(&mut rt);
    let d=rt.state.active_doc().unwrap();assert_eq!(d.editor().text,raw);
    assert_eq!((d.editor().anchor,d.editor().focus),pair);assert!(d.live_line_break_escape_ready());
    rt.update(|s,tx|{
        let d=s.active_doc_mut().unwrap();d.editor_mut().set_selection(6,6);d.sync_live();
        s.open_live_line_break_source(target,tx);
    });settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode,Mode::Live);
    rt.update(|s,_|{let d=s.active_doc_mut().unwrap();d.editor_mut().set_selection(pair.0,pair.1);d.sync_live();});
    rt.key(KeyEvent{key:Key::Enter,mods:Mods{shift:true,..Mods::NONE}});settle(&mut rt);
    assert!(rt.state.active_doc().unwrap().live_line_break_escape_ready());
    rt.click("live-line-break-source");settle(&mut rt);
    let d=rt.state.active_doc().unwrap();assert_eq!(d.mode,Mode::Editor);assert_eq!(d.editor().text,raw);
    assert_eq!((d.editor().anchor,d.editor().focus),pair);assert_eq!(std::fs::read(&p).unwrap(),raw.as_bytes());
}
