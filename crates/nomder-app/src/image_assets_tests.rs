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
    assert!(text.contains(&format!("![](<assets/{}>)", hashed("Photo One", PNG, "png"))), "{text}");
    assert!(text.contains(&format!("![](assets/{})", hashed("图-片-2", b"jpeg-bytes", "jpg"))), "{text}");
    assert!(
        text.contains(&format!("![](<assets/{}>)\n![](assets/{})", hashed("Photo One", PNG, "png"), hashed("图-片-2", b"jpeg-bytes", "jpg"))),
        "multiple dropped images are inserted on consecutive lines: {text:?}"
    );
    assert_eq!(
        text.replace(&format!("![](<assets/{}>)\n", hashed("Photo One", PNG, "png")), "")
            .replace(&format!("![](assets/{})", hashed("图-片-2", b"jpeg-bytes", "jpg")), ""),
        "Hello world"
    );
    assert_eq!(names(&assets(&doc)), [hashed("Photo One", PNG, "png"), hashed("图-片-2", b"jpeg-bytes", "jpg")]);
    assert_eq!(fs::read(assets(&doc).join(hashed("Photo One", PNG, "png"))).unwrap(), PNG);
    assert_eq!(open_ids(&rt).len(), 2, "images must not open as tabs");

    // Dropping the same file again reuses the identical hashed file (no duplicate).
    rt.drop_files(vec![a.clone()], Some((500., 300.)));
    settle(&mut rt);
    assert!(
        source(&rt).matches(&format!("![](<assets/{}>)", hashed("Photo One", PNG, "png"))).count() == 2,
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
    assert_eq!(source(&rt), "![](assets/logo.png)");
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
    assert_eq!(note.editor().text, format!("![](assets/{})", hashed("pic", b"webp", "webp")));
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

fn insert_menu(rt: &mut Runtime<State>, key: &str) {
    rt.click("format-menu-trigger");
    settle(rt);
    rt.click(key);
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
