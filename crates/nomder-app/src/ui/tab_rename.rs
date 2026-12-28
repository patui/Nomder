use super::controls::button;
use crate::workspace::State;
use rune::{
    row, text, text_input,
    tok::type_,
    El, Key,
};

pub(super) fn panel(s: &State) -> El {
    let t = super::theme::tok_for(s);
    row()
        .key("rename-panel")
        .w_full()
        .h(38.)
        .px(12.)
        .gap(8.)
        .items_center()
        .fill(t.card)
        .child(text("Rename file").font(type_::LABEL).color(t.text))
        .child(
            text_input(&s.rename_name, type_::LABEL)
                .key("rename-filename")
                .label("New filename")
                .single_line()
                .w(260.)
                .h(28.)
                .px(8.)
                .align_y(rune::Align::Center)
                .color(t.text)
                .fill(t.bg)
                .radius(4.)
                .on_edit(|s: &mut State| &mut s.rename_name)
                .on_input_key(|s: &mut State, ev, _| match ev.key {
                    Key::Enter => {
                        s.submit_tab_rename();
                        true
                    }
                    Key::Escape => {
                        s.tab_rename = None;
                        true
                    }
                    _ => false,
                }),
        )
        .child(button("rename-apply", "Rename", s.is_dark(), |s, _| {
            s.submit_tab_rename()
        }))
        .child(button("rename-cancel", "Cancel", s.is_dark(), |s, _| {
            s.tab_rename = None
        }))
}

#[cfg(all(test, any(target_os = "linux", windows)))]
mod replay {
    use crate::menu_tests::{active_path, key, more, runtime, settle, Fixture};
    use crate::workspace::State;
    use rune::{FileDialogKind, Key, Runtime, TextEdit};

    fn choose(rt: &mut Runtime<State>, id: u64) {
        let (x, y) = rt.find(&format!("select-{id}")).unwrap();
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        settle(rt);
        assert_eq!(rt.state.tab_context.map(|(id, _)| id), Some(id));
        rt.click("tab-rename");
        settle(rt);
    }

    #[test]
    fn right_click_inactive_rename_cancel_then_apply() {
        let f = Fixture::new();
        let a = f.file("A.md", "first");
        let b = f.file("B.md", "second");
        let mut rt = runtime(&[a.clone(), b.clone()]);
        choose(&mut rt, 1);
        assert!(rt.find("rename-filename").is_some());
        key(&mut rt, Key::Escape);
        settle(&mut rt);
        assert!(rt.state.tab_rename.is_none());
        assert!(a.exists());
        assert_eq!(active_path(&rt), Some(b.as_path()));
        choose(&mut rt, 1);
        rt.update(|s, _| s.rename_name = TextEdit::new("New.md"));
        rt.click("rename-apply");
        settle(&mut rt);
        assert!(rt.state.tab_rename.is_none());
        assert!(!a.exists());
        assert_eq!(
            std::fs::read_to_string(f.0.join("New.md")).unwrap(),
            "first"
        );
        assert_eq!(active_path(&rt), Some(b.as_path()));
    }

    #[test]
    fn untitled_context_uses_save_as_without_changing_active_tab() {
        let f = Fixture::new();
        let other = f.file("Other.md", "other");
        let mut rt = runtime(&[]);
        more(&mut rt, "new");
        let id = rt.state.docs[rt.state.active_index().unwrap()].id;
        rt.update(|s, _| s.open(std::slice::from_ref(&other)));
        settle(&mut rt);
        choose(&mut rt, id);
        assert_eq!(rt.file_dialog().unwrap().0, FileDialogKind::Save);
        rt.resolve_file_dialog(None).unwrap();
        settle(&mut rt);
        assert!(rt
            .state
            .docs
            .iter()
            .find(|d| d.id == id)
            .unwrap()
            .path
            .is_none());
        choose(&mut rt, id);
        let invalid = f.0.join("Draft.log");
        rt.resolve_file_dialog(Some(invalid.clone())).unwrap();
        settle(&mut rt);
        assert!(!invalid.exists());
        assert!(rt.state.status.contains(".md"));
        assert!(rt.state.docs.iter().find(|d| d.id == id).unwrap().path.is_none());
        assert_eq!(active_path(&rt), Some(other.as_path()));

        choose(&mut rt, id);
        rt.resolve_file_dialog(Some(f.0.join("Draft"))).unwrap();
        settle(&mut rt);
        let saved = f.0.join("Draft.md");
        assert!(saved.is_file());
        assert_eq!(
            rt.state
                .docs
                .iter()
                .find(|d| d.id == id)
                .unwrap()
                .path
                .as_ref(),
            Some(&saved)
        );
        assert_eq!(active_path(&rt), Some(other.as_path()));
    }
}
