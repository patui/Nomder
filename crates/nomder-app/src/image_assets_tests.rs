use crate::{
    menu_tests::{Fixture, key, open_ids, runtime, settle},
    workspace::{Mode, State},
};
use rune::{ClipboardContent, ClipboardImage, Key, KeyEvent, Mods, Runtime};

fn chord(rt: &mut Runtime<State>, k: char, shift: bool) {
    rt.key(KeyEvent {
        key: Key::Command(k),
        mods: Mods {
            cmd: true,
            ctrl: true,
            shift,
            ..Mods::NONE
        },
    });
    settle(rt);
}
use std::{fs, path::PathBuf};

const PNG: &[u8] = include_bytes!("../../../assets/nomder.png");

fn source(rt: &Runtime<State>) -> String {
    rt.state.active_doc().unwrap().editor().text.to_owned()
}

/// `<stem>-<8 hex of SHA-256>.<ext>` (#36).
fn hashed(stem: &str, bytes: &[u8], ext: &str) -> String {
    use std::fmt::Write;
    let mut hex = String::new();
    for b in &rune_sha::sha256(bytes)[..4] {
        write!(hex, "{b:02x}").unwrap();
    }
    format!("{stem}-{hex}.{ext}")
}

fn assets(doc: &PathBuf) -> PathBuf {
    doc.parent().unwrap().join("assets")
}

fn names(dir: &PathBuf) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .map(|rd| {
            rd.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn image_paste(rt: &mut Runtime<State>) {
    let image = ClipboardImage::from_png(PNG).expect("valid png");
    rt.paste_content(ClipboardContent::default().with_image(image));
    settle(rt);
}

fn edit_mode(rt: &mut Runtime<State>) {
    rt.click("mode-editor");
    settle(rt);
}

#[test]
fn dropped_images_are_copied_to_assets_inserted_at_caret_and_undoable() {
    let f = Fixture::new();
    let doc = f.file("note.md", "Hello world");
    let pics = Fixture::new();
    let a = pics.file("Photo One.PNG", "");
    fs::write(&a, PNG).unwrap();
    let b = pics.file("图(片)#2.jpg", "");
    fs::write(&b, b"jpeg-bytes").unwrap();
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    rt.click("source-1");
    settle(&mut rt);
    rt.drop_files(vec![a.clone(), b.clone()], Some((500., 300.)));
    settle(&mut rt);
    let text = source(&rt);
    assert!(text.contains(&format!("![Photo One](<assets/{}>)", hashed("Photo One", PNG, "png"))), "{text}");
    assert!(text.contains(&format!("![图\\(片\\)\\#2](assets/{})", hashed("图-片-2", b"jpeg-bytes", "jpg"))), "{text}");
    assert!(
        text.contains(&format!("![Photo One](<assets/{}>)\n![图\\(片\\)\\#2](assets/{})", hashed("Photo One", PNG, "png"), hashed("图-片-2", b"jpeg-bytes", "jpg"))),
        "multiple dropped images are inserted on consecutive lines: {text:?}"
    );
    assert_eq!(
        text.replace(&format!("![Photo One](<assets/{}>)\n", hashed("Photo One", PNG, "png")), "")
            .replace(&format!("![图\\(片\\)\\#2](assets/{})", hashed("图-片-2", b"jpeg-bytes", "jpg")), ""),
        "Hello world"
    );
    assert_eq!(names(&assets(&doc)), [hashed("Photo One", PNG, "png"), hashed("图-片-2", b"jpeg-bytes", "jpg")]);
    assert_eq!(fs::read(assets(&doc).join(hashed("Photo One", PNG, "png"))).unwrap(), PNG);
    assert_eq!(open_ids(&rt).len(), 2, "images must not open as tabs");

    // Dropping the same file again reuses the identical hashed file (no duplicate).
    rt.drop_files(vec![a.clone()], Some((500., 300.)));
    settle(&mut rt);
    assert!(
        source(&rt).matches(&format!("![Photo One](<assets/{}>)", hashed("Photo One", PNG, "png"))).count() == 2,
        "{}",
        source(&rt)
    );
    assert_eq!(
        names(&assets(&doc)),
        [hashed("Photo One", PNG, "png"), hashed("图-片-2", b"jpeg-bytes", "jpg")]
    );

    chord(&mut rt, 'z', false);
    assert!(
        source(&rt).matches("Photo One-").count() == 1,
        "one undo removes the last insertion"
    );
    chord(&mut rt, 'z', false);
    assert_eq!(source(&rt), "Hello world");
    chord(&mut rt, 'z', true);
    assert!(source(&rt).contains(&hashed("Photo One", PNG, "png")));
}

#[test]
fn dropped_image_already_inside_assets_is_linked_without_copying() {
    let f = Fixture::new();
    let doc = f.file("note.md", "");
    fs::create_dir(assets(&doc)).unwrap();
    fs::write(assets(&doc).join("logo.png"), PNG).unwrap();
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    rt.drop_files(vec![assets(&doc).join("logo.png")], Some((500., 300.)));
    settle(&mut rt);
    assert_eq!(source(&rt), "![logo](assets/logo.png)");
    assert_eq!(names(&assets(&doc)), ["logo.png"]);
}

#[test]
fn non_image_drops_and_unsupported_images_keep_open_behavior() {
    let f = Fixture::new();
    let doc = f.file("note.md", "Body");
    let other = f.file("other.md", "# Other");
    let bmp = f.file("legacy.bmp", "BM");
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    rt.drop_files(vec![other.clone()], Some((500., 300.)));
    settle(&mut rt);
    assert_eq!(open_ids(&rt).len(), 3);
    rt.drop_files(vec![bmp], Some((500., 300.)));
    settle(&mut rt);
    assert!(
        rt.state.status.contains("Choose a Markdown or text file"),
        "{}",
        rt.state.status
    );
    assert!(!assets(&doc).exists());
}

#[test]
fn mixed_drop_inserts_images_and_opens_markdown_files() {
    let f = Fixture::new();
    let doc = f.file("note.md", "");
    let other = f.file("other.md", "# Other");
    let pic = f.file("pic.webp", "webp");
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    rt.drop_files(vec![pic, other.clone()], Some((500., 300.)));
    settle(&mut rt);
    assert_eq!(open_ids(&rt).len(), 3);
    let note = rt
        .state
        .docs
        .iter()
        .find(|d| d.path.as_deref() == Some(doc.as_path()))
        .unwrap();
    assert_eq!(note.editor().text, format!("![pic](assets/{})", hashed("pic", b"webp", "webp")));
    assert_eq!(names(&assets(&doc)), [hashed("pic", b"webp", "webp")]);
}

#[test]
fn pasted_clipboard_image_is_saved_as_png_inserted_and_undoable() {
    let f = Fixture::new();
    let doc = f.file("note.md", "abc");
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    rt.click("source-1");
    settle(&mut rt);
    key(&mut rt, Key::Text("X".into()));
    settle(&mut rt);
    image_paste(&mut rt);
    let text = source(&rt);
    let saved = names(&assets(&doc));
    assert_eq!(saved.len(), 1, "{saved:?}");
    assert_eq!(saved[0], hashed("pasted", PNG, "png"), "{saved:?}");
    let link = format!("![](assets/{})", saved[0]);
    assert!(text.contains(&link), "{text}");
    assert_eq!(
        text.replace(&link, ""),
        "abcX",
        "paste keeps surrounding source bytes"
    );
    assert_eq!(fs::read(assets(&doc).join(&saved[0])).unwrap(), PNG);
    chord(&mut rt, 'z', false);
    assert_eq!(
        source(&rt),
        "abcX",
        "one undo removes the pasted image link"
    );
    chord(&mut rt, 'z', false);
    assert_eq!(
        source(&rt),
        "abc",
        "the earlier typed edit is a separate undo step"
    );
    chord(&mut rt, 'z', true);
    assert_eq!(source(&rt), "abcX");
    chord(&mut rt, 'z', true);
    assert_eq!(source(&rt), text, "redo restores the pasted image link");

    // Text paste is unchanged and writes no image.
    rt.paste(" pasted text ");
    settle(&mut rt);
    assert_eq!(
        source(&rt),
        format!("{text} pasted text "),
        "plain text paste is inserted unchanged"
    );
    assert_eq!(names(&assets(&doc)).len(), 1);

    // Image plus text: text wins, unchanged behavior.
    let image = ClipboardImage::from_png(PNG).unwrap();
    rt.paste_content(ClipboardContent::new("T").with_image(image));
    settle(&mut rt);
    assert!(source(&rt).contains('T'));
    assert_eq!(names(&assets(&doc)).len(), 1);
}

#[test]
fn untitled_documents_refuse_images_without_writing_or_editing() {
    let mut rt = runtime(&[]);
    chord(&mut rt, 'n', false);
    settle(&mut rt);
    edit_mode(&mut rt);
    key(&mut rt, Key::Text("draft".into()));
    settle(&mut rt);
    let before = source(&rt);
    let pics = Fixture::new();
    let a = pics.file("a.png", "");
    fs::write(&a, PNG).unwrap();
    rt.drop_files(vec![a], Some((500., 300.)));
    settle(&mut rt);
    assert!(
        rt.state.status.contains("Save this document first"),
        "{}",
        rt.state.status
    );
    assert_eq!(source(&rt), before);
    image_paste(&mut rt);
    assert!(
        rt.state.status.contains("Save this document first"),
        "{}",
        rt.state.status
    );
    assert_eq!(source(&rt), before);
    assert!(!pics.0.join("assets").exists());
}

#[test]
fn preview_mode_refuses_image_drops_without_writing() {
    let f = Fixture::new();
    let doc = f.file("note.md", "Body");
    let pic = f.file("p.gif", "gif");
    let mut rt = runtime(std::slice::from_ref(&doc));
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Preview);
    rt.drop_files(vec![pic], Some((500., 300.)));
    settle(&mut rt);
    assert!(
        rt.state.status.contains("Edit or Split"),
        "{}",
        rt.state.status
    );
    assert!(!assets(&doc).exists());
    assert_eq!(source(&rt), "Body");
}

#[test]
fn large_read_only_documents_refuse_image_drops() {
    let f = Fixture::new();
    let file = f.file("big.md", "");
    let section = format!("# Big\n\n{}\n\n", "content ".repeat(30));
    let body = section.repeat((35 << 20) / section.len());
    fs::write(&file, &body).unwrap();
    let pic = f.file("p.png", "");
    fs::write(&pic, PNG).unwrap();
    let mut rt = runtime(std::slice::from_ref(&file));
    settle(&mut rt);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while rt.state.docs[1].large.as_ref().unwrap().worker.is_some() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(15));
        rt.frame(1.0 / 60.0);
    }
    assert!(!rt.state.docs[1].editable());
    rt.drop_files(vec![pic], Some((500., 300.)));
    settle(&mut rt);
    assert!(rt.state.status.contains("read-only"), "{}", rt.state.status);
    assert!(!assets(&file).exists());
}

// ---- #34: Insert image dialog copies external images to <doc_dir>/assets/ ----

/// Opens Insert image/link from its direct toolbar button. The "More ▾" menu
/// that previously hosted these entries is hidden for now (#42).
fn insert_menu(rt: &mut Runtime<State>, key: &str) {
    let direct = match key {
        "format-menu-insert-link" => "format-link",
        "format-menu-insert-image" => "format-image",
        other => panic!("no direct toolbar button for {other}"),
    };
    assert!(rt.find(direct).is_some(), "missing {direct}");
    rt.click(direct);
    settle(rt);
}

fn choose(rt: &mut Runtime<State>, path: &std::path::Path) {
    rt.click("format-insert-browse");
    rt.resolve_file_dialog(Some(path.to_path_buf())).unwrap();
    settle(rt);
}

fn external_png(dir: &Fixture, name: &str, tag: u8) -> PathBuf {
    let p = dir.file(name, "");
    let mut bytes = PNG.to_vec();
    bytes.push(tag);
    fs::write(&p, bytes).unwrap();
    p
}

#[test]
fn insert_image_dialog_copies_external_image_on_insert_and_undo_reverts_text() {
    let f = Fixture::new();
    let doc = f.file("note.md", "Hello\n\nWorld");
    let pics = Fixture::new();
    let ext = external_png(&pics, "Photo One.png", 1);
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(7));
    insert_menu(&mut rt, "format-menu-insert-image");
    choose(&mut rt, &ext);
    let ext_bytes = fs::read(&ext).unwrap();
    let ext_name = hashed("Photo One", &ext_bytes, "png");
    assert_eq!(rt.state.formatting.insert.destination.text, format!("assets/{ext_name}"));
    assert!(rt.state.formatting.insert.error.is_none());
    assert!(!assets(&doc).exists(), "choosing must not copy before Insert");
    rt.update(|s, _| s.formatting.insert.label = rune::TextEdit::new("Pic"));
    rt.click("format-insert-submit");
    settle(&mut rt);
    assert!(rt.state.insertion_dialog().is_none());
    let text = source(&rt);
    assert!(text.contains(&format!("![Pic](<assets/{ext_name}>)")), "{text}");
    assert_eq!(fs::read(assets(&doc).join(&ext_name)).unwrap(), ext_bytes);
    assert_eq!(fs::read(&doc).unwrap(), b"Hello\n\nWorld", "no implicit save");
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().undo());
    assert_eq!(source(&rt), "Hello\n\nWorld");
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().redo());
    assert_eq!(source(&rt), text);
}

#[test]
fn insert_image_dialog_cancel_after_external_choice_leaves_assets_untouched() {
    let f = Fixture::new();
    let doc = f.file("note.md", "Hello");
    let pics = Fixture::new();
    let ext = external_png(&pics, "cancel.png", 2);
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    insert_menu(&mut rt, "format-menu-insert-image");
    choose(&mut rt, &ext);
    assert_eq!(rt.state.formatting.insert.destination.text, format!("assets/{}", hashed("cancel", &fs::read(&ext).unwrap(), "png")));
    rt.click("format-insert-cancel");
    settle(&mut rt);
    assert!(rt.state.insertion_dialog().is_none());
    assert!(!assets(&doc).exists());
    assert_eq!(source(&rt), "Hello");
}

#[test]
fn insert_image_dialog_same_named_external_images_get_suffix_without_overwrite() {
    let f = Fixture::new();
    let doc = f.file("note.md", "Hello");
    let a = Fixture::new();
    let b = Fixture::new();
    let first = external_png(&a, "same.png", 3);
    let second = external_png(&b, "same.png", 4);
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(0));
    insert_menu(&mut rt, "format-menu-insert-image");
    choose(&mut rt, &first);
    rt.click("format-insert-submit");
    settle(&mut rt);
    let end = source(&rt).len();
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(end));
    insert_menu(&mut rt, "format-menu-insert-image");
    choose(&mut rt, &second);
    rt.click("format-insert-submit");
    settle(&mut rt);
    let (fb, sb) = (fs::read(&first).unwrap(), fs::read(&second).unwrap());
    let (fa, sa) = (hashed("same", &fb, "png"), hashed("same", &sb, "png"));
    assert_ne!(fa, sa);
    let mut expected = vec![fa.clone(), sa.clone()];
    expected.sort();
    assert_eq!(names(&assets(&doc)), expected);
    assert_eq!(fs::read(assets(&doc).join(&fa)).unwrap(), fb);
    assert_eq!(fs::read(assets(&doc).join(&sa)).unwrap(), sb);
    let text = source(&rt);
    assert!(text.contains(&format!("assets/{fa}")), "{text}");
    assert!(text.contains(&format!("assets/{sa}")), "{text}");
}

#[test]
fn insert_image_dialog_links_image_already_in_assets_without_duplicate() {
    let f = Fixture::new();
    let doc = f.file("note.md", "Hello");
    fs::create_dir(assets(&doc)).unwrap();
    let inside = assets(&doc).join("logo.png");
    fs::write(&inside, PNG).unwrap();
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(0));
    insert_menu(&mut rt, "format-menu-insert-image");
    choose(&mut rt, &inside);
    assert_eq!(rt.state.formatting.insert.destination.text, "assets/logo.png");
    rt.click("format-insert-submit");
    settle(&mut rt);
    assert!(source(&rt).contains("assets/logo.png"), "{}", source(&rt));
    assert_eq!(names(&assets(&doc)), ["logo.png"]);
}

#[test]
fn insert_image_dialog_manual_destination_edit_drops_staged_external_image() {
    let f = Fixture::new();
    let doc = f.file("note.md", "Hello");
    fs::create_dir(assets(&doc)).unwrap();
    fs::write(assets(&doc).join("logo.png"), PNG).unwrap();
    let pics = Fixture::new();
    let ext = external_png(&pics, "manual.png", 5);
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(0));
    insert_menu(&mut rt, "format-menu-insert-image");
    choose(&mut rt, &ext);
    assert_eq!(rt.state.formatting.insert.destination.text, format!("assets/{}", hashed("manual", &fs::read(&ext).unwrap(), "png")));
    rt.update(|s, _| s.formatting.insert.destination = rune::TextEdit::new("assets/logo.png"));
    rt.click("format-insert-submit");
    settle(&mut rt);
    assert!(source(&rt).contains("assets/logo.png"), "{}", source(&rt));
    assert_eq!(names(&assets(&doc)), ["logo.png"], "manual input must not copy the staged image");
}

#[test]
fn insert_image_dialog_copy_failure_keeps_dialog_open_and_document_unchanged() {
    let f = Fixture::new();
    let doc = f.file("note.md", "Hello");
    let pics = Fixture::new();
    let ext = external_png(&pics, "gone.png", 6);
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    insert_menu(&mut rt, "format-menu-insert-image");
    choose(&mut rt, &ext);
    fs::remove_file(&ext).unwrap();
    rt.click("format-insert-submit");
    settle(&mut rt);
    assert!(rt.state.insertion_dialog().is_some(), "dialog stays open on copy failure");
    assert!(rt.state.formatting.insert.error.is_some());
    assert!(rt.find("format-insert-error").is_some());
    assert!(!assets(&doc).exists());
    assert_eq!(source(&rt), "Hello");

    // A symlinked assets folder is refused as well.
    #[cfg(unix)]
    {
        let ext2 = external_png(&pics, "sym.png", 7);
        let elsewhere = Fixture::new();
        choose(&mut rt, &ext2);
        std::os::unix::fs::symlink(&elsewhere.0, assets(&doc)).unwrap();
        rt.click("format-insert-submit");
        settle(&mut rt);
        assert!(rt.state.insertion_dialog().is_some());
        assert!(rt.state.formatting.insert.error.as_deref().is_some_and(|e| e.contains("symbolic link")));
        assert_eq!(names(&elsewhere.0), Vec::<String>::new());
        assert_eq!(source(&rt), "Hello");
    }
}

#[test]
fn insert_link_dialog_still_rejects_external_files() {
    let f = Fixture::new();
    let doc = f.file("note.md", "Hello");
    let other = Fixture::new();
    let ext = other.file("external.md", "x");
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    insert_menu(&mut rt, "format-menu-insert-link");
    choose(&mut rt, &ext);
    assert_eq!(rt.state.formatting.insert.destination.text, "");
    assert_eq!(
        rt.state.formatting.insert.error.as_deref(),
        Some("Choose a file inside this document's folder.")
    );
    assert!(!assets(&doc).exists());
}

#[cfg(unix)]
#[test]
fn insert_image_dialog_still_rejects_symlink_inside_folder_pointing_outside() {
    let f = Fixture::new();
    let doc = f.file("note.md", "Hello");
    let other = Fixture::new();
    let ext = external_png(&other, "target.png", 8);
    let link = f.0.join("redirect.png");
    std::os::unix::fs::symlink(&ext, &link).unwrap();
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    insert_menu(&mut rt, "format-menu-insert-image");
    choose(&mut rt, &link);
    assert_eq!(rt.state.formatting.insert.destination.text, "");
    assert!(rt.state.formatting.insert.error.is_some());
    assert!(!assets(&doc).exists());
}

// ---- #36: short content-hash asset filenames ----

#[test]
fn dialog_same_external_image_inserted_twice_reuses_hashed_file() {
    let f = Fixture::new();
    let doc = f.file("note.md", "Hello");
    let pics = Fixture::new();
    let ext = external_png(&pics, "twice.png", 9);
    let name = hashed("twice", &fs::read(&ext).unwrap(), "png");
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    for i in 0..2 {
        if i > 0 {
            key(&mut rt, Key::Enter);
            settle(&mut rt);
        }
        let end = source(&rt).len();
        rt.update(move |s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(end));
        insert_menu(&mut rt, "format-menu-insert-image");
        choose(&mut rt, &ext);
        assert_eq!(rt.state.formatting.insert.destination.text, format!("assets/{name}"));
        rt.click("format-insert-submit");
        settle(&mut rt);
    }
    assert_eq!(names(&assets(&doc)), [name.clone()]);
    assert_eq!(source(&rt).matches(&format!("assets/{name}")).count(), 2, "{}", source(&rt));
}

#[test]
fn dialog_preview_shows_suffix_when_hashed_name_is_taken_by_different_bytes() {
    let f = Fixture::new();
    let doc = f.file("note.md", "Hello");
    let pics = Fixture::new();
    let ext = external_png(&pics, "taken.png", 10);
    let bytes = fs::read(&ext).unwrap();
    let name = hashed("taken", &bytes, "png");
    let fallback = name.replace(".png", "-1.png");
    fs::create_dir(assets(&doc)).unwrap();
    fs::write(assets(&doc).join(&name), b"different-bytes").unwrap();
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(0));
    insert_menu(&mut rt, "format-menu-insert-image");
    choose(&mut rt, &ext);
    assert_eq!(rt.state.formatting.insert.destination.text, format!("assets/{fallback}"));
    rt.click("format-insert-submit");
    settle(&mut rt);
    assert_eq!(fs::read(assets(&doc).join(&name)).unwrap(), b"different-bytes");
    assert_eq!(fs::read(assets(&doc).join(&fallback)).unwrap(), bytes);
    assert!(source(&rt).contains(&format!("assets/{fallback}")), "{}", source(&rt));
}

#[test]
fn pasted_identical_clipboard_image_twice_reuses_one_file() {
    let f = Fixture::new();
    let doc = f.file("note.md", "abc");
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    rt.click("source-1");
    settle(&mut rt);
    image_paste(&mut rt);
    let end = source(&rt).len();
    rt.update(move |s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(end));
    image_paste(&mut rt);
    let name = hashed("pasted", PNG, "png");
    assert_eq!(names(&assets(&doc)), [name.clone()]);
    assert_eq!(source(&rt).matches(&format!("assets/{name}")).count(), 2, "{}", source(&rt));
}

// ---- #38: default Alt text is the original filename stem ----

fn label(rt: &Runtime<State>) -> String {
    rt.state.formatting.insert.label.text.to_owned()
}

fn set_label(rt: &mut Runtime<State>, text: &str) {
    let text = text.to_owned();
    rt.update(move |s, _| s.formatting.insert.label = rune::TextEdit::new(text));
    settle(rt);
}

fn cancel_dialog(rt: &mut Runtime<State>) {
    rt.click("format-insert-cancel");
    settle(rt);
    assert!(rt.state.insertion_dialog().is_none());
}

#[test]
fn insert_image_dialog_defaults_alt_text_to_external_file_stem_without_hash() {
    let f = Fixture::new();
    let doc = f.file("note.md", "Hello");
    let pics = Fixture::new();
    let ext = external_png(&pics, "Photo One.png", 11);
    let name = hashed("Photo One", &fs::read(&ext).unwrap(), "png");
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(0));
    insert_menu(&mut rt, "format-menu-insert-image");
    assert_eq!(label(&rt), "");
    choose(&mut rt, &ext);
    assert_eq!(label(&rt), "Photo One");
    rt.click("format-insert-submit");
    settle(&mut rt);
    assert!(rt.state.insertion_dialog().is_none());
    assert_eq!(source(&rt), format!("![Photo One](<assets/{name}>)Hello"));
}

#[test]
fn insert_image_dialog_defaults_alt_text_for_image_inside_document_folder() {
    let f = Fixture::new();
    let doc = f.file("note.md", "Hello");
    fs::create_dir(assets(&doc)).unwrap();
    let inside = assets(&doc).join("logo.png");
    fs::write(&inside, PNG).unwrap();
    let sibling = f.file("My Diagram.jpg", "");
    fs::write(&sibling, b"jpeg").unwrap();
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(0));
    insert_menu(&mut rt, "format-menu-insert-image");
    choose(&mut rt, &inside);
    assert_eq!(label(&rt), "logo");
    // Re-picking another in-folder image updates the auto-filled Alt text.
    choose(&mut rt, &sibling);
    assert_eq!(label(&rt), "My Diagram");
    rt.click("format-insert-submit");
    settle(&mut rt);
    assert_eq!(source(&rt), "![My Diagram](<My Diagram.jpg>)Hello");
    assert_eq!(names(&assets(&doc)), ["logo.png"]);
}

#[test]
fn insert_image_dialog_repick_updates_auto_alt_but_keeps_manual_and_selected_text() {
    let f = Fixture::new();
    let doc = f.file("note.md", "Hello");
    let pics = Fixture::new();
    let a = external_png(&pics, "alpha.png", 12);
    let b = external_png(&pics, "beta.png", 13);
    let c = external_png(&pics, "gamma.png", 14);
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(0));

    // Auto-filled A -> picking B replaces it with B.
    insert_menu(&mut rt, "format-menu-insert-image");
    choose(&mut rt, &a);
    assert_eq!(label(&rt), "alpha");
    choose(&mut rt, &b);
    assert_eq!(label(&rt), "beta");
    // Manual edit wins over later picks.
    set_label(&mut rt, "My caption");
    choose(&mut rt, &c);
    assert_eq!(label(&rt), "My caption");
    rt.click("format-insert-submit");
    settle(&mut rt);
    let cn = hashed("gamma", &fs::read(&c).unwrap(), "png");
    assert_eq!(source(&rt), format!("![My caption](<assets/{cn}>)Hello"));
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().undo());
    assert_eq!(source(&rt), "Hello");

    // Text selected in the editor pre-fills Alt text and is never overwritten.
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_selection(0, 5));
    insert_menu(&mut rt, "format-menu-insert-image");
    assert_eq!(label(&rt), "Hello");
    choose(&mut rt, &a);
    assert_eq!(label(&rt), "Hello");
    choose(&mut rt, &b);
    assert_eq!(label(&rt), "Hello");
    rt.click("format-insert-submit");
    settle(&mut rt);
    let bn = hashed("beta", &fs::read(&b).unwrap(), "png");
    assert_eq!(source(&rt), format!("![Hello](<assets/{bn}>)"));
}

#[test]
fn insert_image_dialog_cleared_auto_alt_inserts_empty_alt_and_resets_between_dialogs() {
    let f = Fixture::new();
    let doc = f.file("note.md", "Hello");
    let pics = Fixture::new();
    let a = external_png(&pics, "alpha.png", 15);
    let b = external_png(&pics, "beta.png", 16);
    let an = hashed("alpha", &fs::read(&a).unwrap(), "png");
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(0));
    insert_menu(&mut rt, "format-menu-insert-image");
    choose(&mut rt, &a);
    assert_eq!(label(&rt), "alpha");
    set_label(&mut rt, "");
    rt.click("format-insert-submit");
    settle(&mut rt);
    assert!(rt.state.insertion_dialog().is_none());
    assert_eq!(source(&rt), format!("![](<assets/{an}>)Hello"));
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().undo());

    // Cancel resets the remembered auto-fill: a later selection equal to the old
    // auto value is treated as user text, not as an auto-fill.
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(0));
    insert_menu(&mut rt, "format-menu-insert-image");
    choose(&mut rt, &a);
    assert_eq!(label(&rt), "alpha");
    cancel_dialog(&mut rt);
    rt.update(|s, _| {
        let e = s.active_doc_mut().unwrap().editor_mut();
        e.set_caret(0);
        e.insert("alpha");
        e.set_selection(0, 5);
    });
    settle(&mut rt);
    insert_menu(&mut rt, "format-menu-insert-image");
    assert_eq!(label(&rt), "alpha");
    choose(&mut rt, &b);
    assert_eq!(label(&rt), "alpha");
    cancel_dialog(&mut rt);
}

#[test]
fn insert_image_dialog_special_filename_characters_give_safe_alt_text() {
    let f = Fixture::new();
    let doc = f.file("note.md", "");
    let pics = Fixture::new();
    let bracket = external_png(&pics, "[draft] 图片.png", 17);
    let bn = hashed("draft- 图片", &fs::read(&bracket).unwrap(), "png");
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(0));
    insert_menu(&mut rt, "format-menu-insert-image");
    choose(&mut rt, &bracket);
    assert_eq!(label(&rt), "[draft] 图片");
    rt.click("format-insert-submit");
    settle(&mut rt);
    assert!(rt.state.insertion_dialog().is_none(), "{:?}", rt.state.formatting.insert.error);
    assert!(rt.state.formatting.insert.error.is_none());
    let text = source(&rt);
    assert!(text.starts_with("![\\[draft\\] 图片]("), "{text}");
    assert_eq!(text, format!("![\\[draft\\] 图片](<assets/{bn}>)"));

    // Control characters are dropped from the default Alt text.
    #[cfg(unix)]
    {
        let ctrl = external_png(&pics, "a\tb\u{202e}c.png", 18);
        let end = source(&rt).len();
        rt.update(move |s, _| {
            let e = s.active_doc_mut().unwrap().editor_mut();
            e.set_caret(end);
            e.insert("\n\n");
        });
        settle(&mut rt);
        let end = source(&rt).len();
        rt.update(move |s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(end));
        insert_menu(&mut rt, "format-menu-insert-image");
        choose(&mut rt, &ctrl);
        assert_eq!(label(&rt), "abc");
        cancel_dialog(&mut rt);
    }
}

#[test]
fn insert_link_dialog_does_not_fill_label_from_chosen_file() {
    let f = Fixture::new();
    let doc = f.file("note.md", "Hello");
    let other = f.file("Other Page.md", "x");
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(0));
    insert_menu(&mut rt, "format-menu-insert-link");
    choose(&mut rt, &other);
    assert_eq!(rt.state.formatting.insert.destination.text, "Other Page.md");
    assert_eq!(label(&rt), "", "Insert link label is unchanged");
    cancel_dialog(&mut rt);
}

#[test]
fn dropped_images_use_original_stem_as_alt_text_with_escaped_punctuation() {
    let f = Fixture::new();
    let doc = f.file("note.md", "");
    let pics = Fixture::new();
    let ext = pics.file("[draft] Photo.png", "");
    fs::write(&ext, PNG).unwrap();
    fs::create_dir(assets(&doc)).unwrap();
    fs::write(assets(&doc).join("inside logo.png"), PNG).unwrap();
    let sibling = f.file("图 片.webp", "");
    fs::write(&sibling, b"webp").unwrap();
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    rt.drop_files(
        vec![ext.clone(), assets(&doc).join("inside logo.png"), sibling.clone()],
        Some((500., 300.)),
    );
    settle(&mut rt);
    let text = source(&rt);
    let en = hashed("draft- Photo", PNG, "png");
    let sn = hashed("图 片", b"webp", "webp");
    assert_eq!(
        text,
        format!("![\\[draft\\] Photo](<assets/{en}>)\n![inside logo](<assets/inside logo.png>)\n![图 片](<assets/{sn}>)"),
        "{text}"
    );
}

#[test]
fn pasted_clipboard_image_keeps_empty_alt_text() {
    let f = Fixture::new();
    let doc = f.file("note.md", "");
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(0));
    image_paste(&mut rt);
    assert_eq!(source(&rt), format!("![](assets/{})", hashed("pasted", PNG, "png")));
}

// ---- #40: non-portable local path characters (# and %) ----

fn set_destination(rt: &mut Runtime<State>, text: &str) {
    let text = text.to_owned();
    rt.update(move |s, _| s.formatting.insert.destination = rune::TextEdit::new(text));
    settle(rt);
}

const PORTABLE: &str = "Choose a file with a portable, document-relative path.";
const TYPED: &str = "Use an explicit HTTPS address or a file path relative to this document.";

#[test]
fn insert_link_dialog_rejects_local_files_with_fragment_or_percent_characters() {
    let f = Fixture::new();
    let doc = f.file("note.md", "Hello");
    let hash = f.file("note#1.md", "x");
    let pct = f.file("100%done.md", "x");
    let ok = f.file("Photo One (1).md", "x");
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(0));
    insert_menu(&mut rt, "format-menu-insert-link");
    for bad in [&hash, &pct] {
        choose(&mut rt, bad);
        assert_eq!(rt.state.formatting.insert.destination.text, "");
        assert_eq!(rt.state.formatting.insert.error.as_deref(), Some(PORTABLE), "{bad:?}");
    }
    // Typed local paths are refused too, and the document is unchanged.
    for typed in ["note#1.md", "100%done.md"] {
        set_destination(&mut rt, typed);
        set_label(&mut rt, "link");
        rt.click("format-insert-submit");
        settle(&mut rt);
        assert!(rt.state.insertion_dialog().is_some(), "{typed}");
        assert_eq!(rt.state.formatting.insert.error.as_deref(), Some(TYPED), "{typed}");
        assert_eq!(source(&rt), "Hello");
    }
    // HTTPS URLs keep fragments and percent escapes.
    set_destination(&mut rt, "https://example.test/a%20b#frag");
    rt.click("format-insert-submit");
    settle(&mut rt);
    assert!(rt.state.insertion_dialog().is_none(), "{:?}", rt.state.formatting.insert.error);
    assert_eq!(source(&rt), "[link](<https://example.test/a%20b#frag>)Hello");

    // Portable local names with spaces and parentheses still insert.
    rt.update(|s, _| {
        let end = s.active_doc().unwrap().editor().text.len();
        s.active_doc_mut().unwrap().editor_mut().set_caret(end);
    });
    insert_menu(&mut rt, "format-menu-insert-link");
    choose(&mut rt, &ok);
    assert_eq!(rt.state.formatting.insert.destination.text, "Photo One (1).md");
    set_label(&mut rt, "ok");
    rt.click("format-insert-submit");
    settle(&mut rt);
    assert!(source(&rt).ends_with("[ok](<Photo One (1).md>)"), "{}", source(&rt));
}

#[test]
fn insert_image_dialog_external_hash_or_percent_names_are_copied_sanitized() {
    let f = Fixture::new();
    let doc = f.file("note.md", "Hello");
    let pics = Fixture::new();
    let ext = external_png(&pics, "shot#1 100%.png", 21);
    let bytes = fs::read(&ext).unwrap();
    let name = hashed("shot-1 100", &bytes, "png");
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(0));
    insert_menu(&mut rt, "format-menu-insert-image");
    choose(&mut rt, &ext);
    assert_eq!(rt.state.formatting.insert.destination.text, format!("assets/{name}"));
    assert_eq!(label(&rt), "shot#1 100%");
    assert!(!assets(&doc).exists(), "choosing writes nothing");
    rt.click("format-insert-submit");
    settle(&mut rt);
    assert!(rt.state.insertion_dialog().is_none(), "{:?}", rt.state.formatting.insert.error);
    assert_eq!(source(&rt), format!("![shot\\#1 100\\%](<assets/{name}>)Hello"));
    assert_eq!(names(&assets(&doc)), [name]);
}

#[test]
fn insert_image_dialog_rejects_in_folder_images_with_hash_or_percent_without_copying() {
    let f = Fixture::new();
    let doc = f.file("note.md", "Hello");
    fs::create_dir(assets(&doc)).unwrap();
    let in_assets = assets(&doc).join("logo#1.png");
    fs::write(&in_assets, PNG).unwrap();
    let sibling = f.file("100%.png", "");
    fs::write(&sibling, PNG).unwrap();
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(0));
    insert_menu(&mut rt, "format-menu-insert-image");
    for bad in [&in_assets, &sibling] {
        choose(&mut rt, bad);
        assert_eq!(rt.state.formatting.insert.destination.text, "", "{bad:?}");
        assert_eq!(rt.state.formatting.insert.error.as_deref(), Some(PORTABLE), "{bad:?}");
    }
    for typed in ["assets/logo#1.png", "100%.png"] {
        set_destination(&mut rt, typed);
        rt.click("format-insert-submit");
        settle(&mut rt);
        assert!(rt.state.insertion_dialog().is_some(), "{typed}");
        assert_eq!(rt.state.formatting.insert.error.as_deref(), Some(TYPED), "{typed}");
    }
    assert_eq!(source(&rt), "Hello");
    assert_eq!(names(&assets(&doc)), ["logo#1.png"], "nothing copied");
}

#[test]
fn dropped_assets_with_hash_or_percent_names_are_copied_to_sanitized_names() {
    let f = Fixture::new();
    let doc = f.file("note.md", "");
    fs::create_dir(assets(&doc)).unwrap();
    let hash = assets(&doc).join("logo#1.png");
    fs::write(&hash, PNG).unwrap();
    let pct = assets(&doc).join("100%.png");
    fs::write(&pct, b"png-percent").unwrap();
    let amp = assets(&doc).join("a&copy;b.png");
    fs::write(&amp, b"png-amp").unwrap();
    let mut rt = runtime(std::slice::from_ref(&doc));
    edit_mode(&mut rt);
    rt.drop_files(vec![hash.clone(), pct.clone(), amp.clone()], Some((500., 300.)));
    settle(&mut rt);
    let hn = hashed("logo-1", PNG, "png");
    let pn = hashed("100", b"png-percent", "png");
    assert_eq!(
        source(&rt),
        format!("![logo\\#1](assets/{hn})\n![100\\%](assets/{pn})\n![a\\&copy\\;b](assets/a\\&copy;b.png)")
    );
    let mut expected = vec!["logo#1.png".to_owned(), "100%.png".to_owned(), "a&copy;b.png".to_owned(), hn, pn];
    expected.sort();
    assert_eq!(names(&assets(&doc)), expected);
}

// ---- Live Edit image file drop and clipboard PNG paste ----

fn live_mode(rt: &mut Runtime<State>) {
    rt.click("mode-live");
    settle(rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Live);
}

fn live_caret(rt: &mut Runtime<State>, at: usize) {
    rt.update(|s, _| {
        let d = s.active_doc_mut().unwrap();
        d.editor_mut().set_selection(at, at);
        d.sync_live();
    });
    settle(rt);
}

fn png_file(dir: &Fixture, name: &str) -> PathBuf {
    let p = dir.file(name, "");
    fs::write(&p, PNG).unwrap();
    p
}

#[test]
fn live_edit_drop_on_blank_line_inserts_native_image_and_single_step_undo() {
    let f = Fixture::new();
    let raw = "Before\n\nAfter\n";
    let doc = f.file("live-blank.md", raw);
    let pics = Fixture::new();
    let a = png_file(&pics, "Photo One.png");
    let mut rt = runtime(std::slice::from_ref(&doc));
    live_mode(&mut rt);
    live_caret(&mut rt, "Before\n".len());
    rt.drop_files(vec![a], Some((500., 300.)));
    settle(&mut rt);
    let link = format!("![Photo One](<assets/{}>)", hashed("Photo One", PNG, "png"));
    let want = format!("Before\n\n{link}\n\nAfter\n");
    assert_eq!(source(&rt), want, "status: {}", rt.state.status);
    assert_eq!(names(&assets(&doc)), [hashed("Photo One", PNG, "png")]);
    let d = rt.state.active_doc().unwrap();
    assert!(!d.pending_live());
    assert_eq!(d.live.as_ref().unwrap().view.images.len(), 1, "inserted image renders natively");
    chord(&mut rt, 'z', false);
    assert_eq!(source(&rt), raw, "single undo restores the source");
    chord(&mut rt, 'z', true);
    assert_eq!(source(&rt), want, "redo restores the insertion");
}

#[test]
fn live_edit_drop_in_paragraph_inserts_inline_image_and_undoes() {
    let f = Fixture::new();
    let raw = "Hello world\n";
    let doc = f.file("live-para.md", raw);
    let pics = Fixture::new();
    let a = png_file(&pics, "pic.png");
    let mut rt = runtime(std::slice::from_ref(&doc));
    live_mode(&mut rt);
    live_caret(&mut rt, 5);
    rt.drop_files(vec![a], Some((500., 300.)));
    settle(&mut rt);
    let link = format!("![pic](assets/{})", hashed("pic", PNG, "png"));
    let want = format!("Hello{link} world\n");
    assert_eq!(source(&rt), want, "status: {}", rt.state.status);
    assert_eq!(names(&assets(&doc)).len(), 1);
    chord(&mut rt, 'z', false);
    assert_eq!(source(&rt), raw);
}

#[test]
fn live_edit_drop_in_empty_list_item_inserts_image() {
    let f = Fixture::new();
    let raw = "- one\n- \n- three\n";
    let doc = f.file("live-list.md", raw);
    let pics = Fixture::new();
    let a = png_file(&pics, "pic.png");
    let mut rt = runtime(std::slice::from_ref(&doc));
    live_mode(&mut rt);
    live_caret(&mut rt, raw.find("- \n").unwrap() + 2);
    rt.drop_files(vec![a], Some((500., 300.)));
    settle(&mut rt);
    let link = format!("![pic](assets/{})", hashed("pic", PNG, "png"));
    assert_eq!(source(&rt), format!("- one\n- {link}\n- three\n"), "status: {}", rt.state.status);
    chord(&mut rt, 'z', false);
    assert_eq!(source(&rt), raw);
}

#[test]
fn live_edit_drop_in_unsafe_contexts_refuses_without_writing_assets() {
    for (raw, at) in [
        ("```\ncode\n```\n", 5usize),
        ("| A | B |\n| --- | --- |\n| x | y |\n", 3usize),
        ("Text ![a](assets/a.png) end\n", 9usize),
    ] {
        let f = Fixture::new();
        let doc = f.file("live-unsafe.md", raw);
        let pics = Fixture::new();
        let a = png_file(&pics, "pic.png");
        let mut rt = runtime(std::slice::from_ref(&doc));
        live_mode(&mut rt);
        live_caret(&mut rt, at);
        rt.drop_files(vec![a], Some((500., 300.)));
        settle(&mut rt);
        assert_eq!(source(&rt), raw, "{raw:?} at {at}: {}", rt.state.status);
        assert!(!assets(&doc).exists(), "{raw:?} at {at}: no assets written; status {}", rt.state.status);
        assert!(rt.state.status.contains("No assets were written"), "{raw:?}: {}", rt.state.status);
        image_paste(&mut rt);
        assert_eq!(source(&rt), raw, "paste {raw:?} at {at}: {}", rt.state.status);
        assert!(!assets(&doc).exists(), "paste {raw:?} at {at}: no assets written");
    }
}

#[test]
fn live_edit_clipboard_png_paste_saves_asset_inserts_and_undoes() {
    let f = Fixture::new();
    let raw = "Before\n\nAfter\n";
    let doc = f.file("live-paste.md", raw);
    let mut rt = runtime(std::slice::from_ref(&doc));
    live_mode(&mut rt);
    live_caret(&mut rt, "Before\n".len());
    image_paste(&mut rt);
    let link = format!("![](assets/{})", hashed("pasted", PNG, "png"));
    let want = format!("Before\n\n{link}\n\nAfter\n");
    assert_eq!(source(&rt), want, "status: {}", rt.state.status);
    assert_eq!(names(&assets(&doc)), [hashed("pasted", PNG, "png")]);
    assert_eq!(rt.state.active_doc().unwrap().live.as_ref().unwrap().view.images.len(), 1);
    chord(&mut rt, 'z', false);
    assert_eq!(source(&rt), raw);
    chord(&mut rt, 'z', true);
    assert_eq!(source(&rt), want);
}

#[test]
fn live_edit_unsaved_document_still_refuses_images() {
    let mut rt = runtime(&[]);
    chord(&mut rt, 'n', false);
    settle(&mut rt);
    live_mode(&mut rt);
    image_paste(&mut rt);
    assert!(rt.state.status.contains("Save this document first"), "{}", rt.state.status);
}

#[test]
fn live_edit_multiple_dropped_images_on_blank_line_render_and_undo_together() {
    let f = Fixture::new();
    let raw = "Before\r\n\r\nAfter\r\n";
    let doc = f.file("live-multi.md", raw);
    let pics = Fixture::new();
    let a = png_file(&pics, "one.png");
    let b = pics.file("two.jpg", "");
    fs::write(&b, b"jpeg-bytes").unwrap();
    let mut rt = runtime(std::slice::from_ref(&doc));
    live_mode(&mut rt);
    live_caret(&mut rt, "Before\r\n".len());
    rt.drop_files(vec![a, b], Some((500., 300.)));
    settle(&mut rt);
    let la = format!("![one](assets/{})", hashed("one", PNG, "png"));
    let lb = format!("![two](assets/{})", hashed("two", b"jpeg-bytes", "jpg"));
    let want = format!("Before\r\n\r\n{la}\r\n\r\n{lb}\r\n\r\nAfter\r\n");
    assert_eq!(source(&rt), want, "status: {}", rt.state.status);
    assert_eq!(rt.state.active_doc().unwrap().live.as_ref().unwrap().view.images.len(), 2);
    chord(&mut rt, 'z', false);
    assert_eq!(source(&rt), raw);
}

#[test]
fn live_edit_image_insertion_diagnostics_are_content_free() {
    let f = Fixture::new();
    let raw = "Before\n\nAfter\n";
    let doc = f.file("live-diag.md", raw);
    let pics = Fixture::new();
    let a = png_file(&pics, "secret-name.png");
    let mut rt = runtime(std::slice::from_ref(&doc));
    live_mode(&mut rt);
    live_caret(&mut rt, "Before\n".len());
    let start = crate::app_log::captured().len();
    rt.drop_files(vec![a], Some((500., 300.)));
    settle(&mut rt);
    live_caret(&mut rt, 2);
    image_paste(&mut rt);
    let logs: Vec<String> = crate::app_log::captured()
        .into_iter()
        .skip(start)
        .filter(|l| l.contains("image_assets"))
        .collect();
    assert!(logs.iter().any(|l| l.contains("accepted")), "{logs:?}");
    for l in &logs {
        assert!(!l.contains("secret-name") && !l.contains("Before") && !l.contains("live-diag"), "{l}");
    }
}
