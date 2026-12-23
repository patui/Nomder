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
    assert!(text.contains("![](<assets/Photo One.png>)"), "{text}");
    assert!(text.contains("![](assets/图-片-2.jpg)"), "{text}");
    assert!(
        text.contains("![](<assets/Photo One.png>)\n![](assets/图-片-2.jpg)"),
        "multiple dropped images are inserted on consecutive lines: {text:?}"
    );
    assert_eq!(
        text.replace("![](<assets/Photo One.png>)\n", "")
            .replace("![](assets/图-片-2.jpg)", ""),
        "Hello world"
    );
    assert_eq!(names(&assets(&doc)), ["Photo One.png", "图-片-2.jpg"]);
    assert_eq!(fs::read(assets(&doc).join("Photo One.png")).unwrap(), PNG);
    assert_eq!(open_ids(&rt).len(), 2, "images must not open as tabs");

    // Dropping the same file again never overwrites: a -1 suffix is used.
    rt.drop_files(vec![a.clone()], Some((500., 300.)));
    settle(&mut rt);
    assert!(
        source(&rt).contains("![](<assets/Photo One-1.png>)"),
        "{}",
        source(&rt)
    );
    assert_eq!(
        names(&assets(&doc)),
        ["Photo One-1.png", "Photo One.png", "图-片-2.jpg"]
    );

    chord(&mut rt, 'z', false);
    assert!(
        !source(&rt).contains("Photo One-1"),
        "one undo removes the last insertion"
    );
    chord(&mut rt, 'z', false);
    assert_eq!(source(&rt), "Hello world");
    chord(&mut rt, 'z', true);
    assert!(source(&rt).contains("Photo One.png"));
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
    assert_eq!(note.editor().text, "![](assets/pic.webp)");
    assert!(assets(&doc).join("pic.webp").is_file());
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
    assert!(
        saved[0].starts_with("pasted-") && saved[0].ends_with(".png"),
        "{saved:?}"
    );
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
