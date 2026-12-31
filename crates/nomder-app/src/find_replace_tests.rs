use crate::{
    menu_tests::{Fixture, key, runtime, settle},
    workspace::{Mode, State},
};
use nomder_core::find_options::{FindOptions, source_matches};
use rune::{Key, KeyEvent, Mods, Runtime};

fn chord(rt: &mut Runtime<State>, k: char, shift: bool) {
    rt.key(KeyEvent {
        key: Key::Command(k),
        mods: Mods { cmd: true, ctrl: true, shift, ..Mods::NONE },
    });
    settle(rt);
}

fn source(rt: &Runtime<State>) -> String {
    rt.state.active_doc().unwrap().editor().text.to_owned()
}

fn count(rt: &Runtime<State>) -> String {
    rt.elements()
        .iter()
        .find(|e| e.key.as_deref() == Some("find-count"))
        .and_then(|e| e.text.clone())
        .unwrap_or_default()
}

fn selection(rt: &Runtime<State>) -> (usize, usize) {
    let e = rt.state.active_doc().unwrap().editor();
    (e.anchor.min(e.focus), e.anchor.max(e.focus))
}

fn open_find(rt: &mut Runtime<State>, query: &str) {
    chord(rt, 'f', false);
    key(rt, Key::Text(query.into()));
    settle(rt);
}

fn set_replace(rt: &mut Runtime<State>, text: &str) {
    rt.click("replace-input");
    settle(rt);
    if !text.is_empty() {
        key(rt, Key::Text(text.into()));
    }
    settle(rt);
}

fn split(rt: &mut Runtime<State>) {
    rt.click("mode-split");
    settle(rt);
}

const SAMPLE: &str = "# Title\n\nCat cat catalog cat_ CAT scatter.\n\n中文 中文字 中文。\n\nfoo Foo foo\n";

// ---------- #20 Match Case / Whole Word ----------

#[test]
fn find_options_filter_preview_counts_for_ascii_identifiers_and_cjk() {
    let f = Fixture::new();
    let a = f.file("opts.md", SAMPLE);
    let mut rt = runtime(&[a]);
    open_find(&mut rt, "cat");
    assert_eq!(count(&rt), "6", "case-insensitive substring baseline");
    rt.click("find-match-case");
    settle(&mut rt);
    assert!(rt.state.find_match_case);
    assert_eq!(count(&rt), "4", "Cat and CAT excluded by Match Case");
    rt.click("find-whole-word");
    settle(&mut rt);
    assert_eq!(count(&rt), "1", "catalog, cat_ excluded by Whole Word");
    rt.click("find-match-case");
    settle(&mut rt);
    assert_eq!(count(&rt), "3", "Whole Word alone keeps Cat and CAT");

    // Options survive closing and reopening Find, and navigation stays in range.
    rt.click("close-find");
    settle(&mut rt);
    open_find(&mut rt, "中文");
    assert!(rt.state.find_whole_word);
    assert_eq!(count(&rt), "2", "中文字 is not a whole word");
    rt.click("next");
    settle(&mut rt);
    assert_eq!(rt.state.search_index, Some(0));
    rt.click("next");
    settle(&mut rt);
    assert_eq!(rt.state.search_index, Some(1));
    rt.click("next");
    settle(&mut rt);
    assert_eq!(rt.state.search_index, Some(0), "wraps within filtered hits");
    rt.click("find-whole-word");
    settle(&mut rt);
    assert_eq!(count(&rt), "3");
    assert_eq!(rt.state.search_index, None, "toggling resets navigation");
}

#[test]
fn find_options_apply_in_split_edit_view_and_windowed_long_documents() {
    let f = Fixture::new();
    let a = f.file("split.md", SAMPLE);
    let mut rt = runtime(&[a]);
    split(&mut rt);
    open_find(&mut rt, "foo");
    assert_eq!(count(&rt), "3");
    rt.click("find-match-case");
    settle(&mut rt);
    assert_eq!(count(&rt), "2");
    rt.click("find-match-case");
    settle(&mut rt);

    let mut long = String::new();
    for i in 0..1500 {
        long += &format!("## Section {i:03}\n\nWord word wording _word_ WORD. 中文内容 中文。\n\n");
    }
    let b = f.file("long.md", &long);
    let mut rt = runtime(&[b]);
    settle(&mut rt);
    assert!(rt.state.active_doc().unwrap().preview_key().is_some(), "windowed long document");
    open_find(&mut rt, "word");
    assert_eq!(count(&rt), "7500");
    rt.click("find-match-case");
    settle(&mut rt);
    assert_eq!(count(&rt), "4500");
    rt.click("find-whole-word");
    settle(&mut rt);
    assert_eq!(count(&rt), "1500");
    rt.click("next");
    settle(&mut rt);
    assert_eq!(rt.state.search_index, Some(0));
    rt.click("find-match-case");
    settle(&mut rt);
    open_find_again_cjk(&mut rt);
}

fn open_find_again_cjk(rt: &mut Runtime<State>) {
    rt.click("find");
    settle(rt);
    chord(rt, 'a', false);
    key(rt, Key::Text("中文".into()));
    settle(rt);
    assert!(rt.state.find_whole_word);
    assert_eq!(count(rt), "1500", "中文 followed by 内容 is not a whole word");
}

fn large_body() -> String {
    let section = format!("# 大文件\n\n{}\n\nCat catalog cat.\n\n", "正文 content · ".repeat(30));
    section.repeat((17 << 20) / section.len()) + "\n\n# Final marker CAT\n"
}

fn wait_large(rt: &mut Runtime<State>) {
    settle(rt);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while rt.state.active_doc().unwrap().large.as_ref().unwrap().worker.is_some() {
        assert!(std::time::Instant::now() < deadline, "page index should finish");
        std::thread::sleep(std::time::Duration::from_millis(15));
        rt.frame(1.0 / 60.0);
    }
}

fn disk_find(rt: &mut Runtime<State>) -> Option<u64> {
    key(rt, Key::Function(3));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let r = rt.state.active_doc().unwrap().large.as_ref().unwrap();
        if r.find.is_none() && rt.state.status != crate::ui::panels::SEARCHING_DISK {
            settle(rt);
            let r = rt.state.active_doc().unwrap().large.as_ref().unwrap();
            return r.hit.as_ref().map(|(_, at)| *at).or_else(|| {
                r.continuous.as_ref().and_then(|c| c.engine.screen.as_ref()).map(|s| s.anchor.byte)
            });
        }
        assert!(std::time::Instant::now() < deadline, "{:?}", rt.state.status);
        std::thread::sleep(std::time::Duration::from_millis(15));
        rt.frame(1.0 / 60.0);
    }
}

#[test]
fn large_read_only_file_source_find_honors_match_case_and_whole_word() {
    let f = Fixture::new();
    let body = large_body();
    let file = f.file("large.md", &body);
    let mut rt = runtime(&[file]);
    wait_large(&mut rt);
    assert!(rt.state.active_doc().unwrap().large.is_some());
    open_find(&mut rt, "cat");
    let first = disk_find(&mut rt).expect("case-insensitive hit");
    assert_eq!(first, body.find("Cat").unwrap() as u64);
    rt.click("find-match-case");
    settle(&mut rt);
    let exact = disk_find(&mut rt).expect("match-case hit");
    assert_eq!(exact, body.find("catalog").unwrap() as u64 - 0 + 0, "first exact 'cat' is inside catalog");
    rt.click("find-whole-word");
    settle(&mut rt);
    let whole = disk_find(&mut rt).expect("whole word hit");
    assert_eq!(whole, body.find("catalog cat.").unwrap() as u64 + "catalog ".len() as u64);
    assert!(rt.find("replace-row").is_none());
    assert!(rt.find("toggle-replace").is_none(), "read-only large files never offer Replace");
    chord(&mut rt, 'h', false);
    assert!(rt.find("replace-row").is_none());
    assert!(rt.state.active_doc().unwrap().large.is_some());
}

#[test]
fn disk_source_find_options_match_in_memory_reference() {
    let f = Fixture::new();
    let text = "x".repeat(70_000) + " Cat catalog\ncat_ cat 中文中 中文\n" + &"y".repeat(70_000) + " CAT cat\n";
    let path = f.file("disk.md", &text);
    let source = nomder_core::disk_pages::Source::open(&path).unwrap();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    for options in [
        FindOptions::default(),
        FindOptions { match_case: true, whole_word: false },
        FindOptions { match_case: false, whole_word: true },
        FindOptions { match_case: true, whole_word: true },
    ] {
        for query in ["cat", "Cat", "中文"] {
            let mut forward = Vec::new();
            let mut anchor = None;
            while let Some((_, pos)) = source.find_with_options(query, anchor, true, &cancel, options).unwrap() {
                if anchor.is_some_and(|a| pos <= a) {
                    break; // wrapped around to the first hit
                }
                forward.push(pos as usize);
                anchor = Some(pos);
                assert!(forward.len() < 20);
            }
            let expect = reference_hits(&text, query, options);
            assert_eq!(forward, expect, "{query:?} {options:?}");
            // Backward from the end walks the same hits in reverse.
            let mut backward = Vec::new();
            let mut anchor = None;
            while let Some((_, pos)) = source.find_with_options(query, anchor, false, &cancel, options).unwrap() {
                if anchor.is_some_and(|a| pos >= a) {
                    break;
                }
                backward.push(pos as usize);
                anchor = Some(pos);
            }
            let mut rev = expect.clone();
            rev.reverse();
            assert_eq!(backward, rev, "backward {query:?} {options:?}");
        }
    }
}

/// Reference: ASCII-case-insensitive (or exact) substring search plus Whole Word.
fn reference_hits(text: &str, query: &str, options: FindOptions) -> Vec<usize> {
    let (hay, needle) = if options.match_case {
        (text.as_bytes().to_vec(), query.as_bytes().to_vec())
    } else {
        (text.as_bytes().to_ascii_lowercase(), query.as_bytes().to_ascii_lowercase())
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i + needle.len() <= hay.len() {
        if hay[i..i + needle.len()] == needle[..] && text.is_char_boundary(i) {
            let end = i + needle.len();
            if nomder_core::find_options::accepts_range(text, i, end, query, options) {
                out.push(i);
            }
            i += needle.len();
        } else {
            i += 1;
        }
    }
    out
}

// ---------- #13 Find and Replace ----------

#[test]
fn ctrl_h_opens_replace_in_split_and_ctrl_f_opens_find_cleanly() {
    let f = Fixture::new();
    let a = f.file("h.md", "alpha beta alpha\n");
    let mut rt = runtime(&[a]);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Preview);
    chord(&mut rt, 'h', false);
    assert!(rt.state.find_open && rt.state.replace_open);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Split, "Preview switches to Split for Replace");
    assert!(rt.find("replace-row").is_some());
    assert!(rt.find("replace-one").is_some() && rt.find("replace-all").is_some());
    rt.click("close-find");
    settle(&mut rt);
    assert!(!rt.state.find_open && !rt.state.replace_open);
    rt.click("mode-preview");
    settle(&mut rt);
    chord(&mut rt, 'f', false);
    assert!(rt.state.find_open && !rt.state.replace_open);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Preview, "Ctrl+F keeps Preview");
    assert!(rt.find("replace-row").is_none());
    assert!(rt.find("toggle-replace").is_none(), "Preview-only hides Replace");
    chord(&mut rt, 'h', false);
    chord(&mut rt, 'f', false);
    assert!(rt.state.find_open && !rt.state.replace_open, "Ctrl+F hides the Replace row again");
}

#[test]
fn replace_current_advances_and_is_undone_in_one_step() {
    let f = Fixture::new();
    let original = "one two one two one\n";
    let a = f.file("r.md", original);
    let mut rt = runtime(&[a]);
    split(&mut rt);
    chord(&mut rt, 'h', false);
    key(&mut rt, Key::Text("one".into()));
    settle(&mut rt);
    set_replace(&mut rt, "1");
    rt.click("replace-one");
    settle(&mut rt);
    assert_eq!(source(&rt), "1 two one two one\n");
    let (s, e) = selection(&rt);
    assert_eq!(&source(&rt)[s..e], "one", "next match is selected");
    assert_eq!(s, "1 two ".len());
    rt.click("replace-one");
    settle(&mut rt);
    assert_eq!(source(&rt), "1 two 1 two one\n");
    // Enter in the replace field replaces the current match too.
    rt.click("replace-input");
    key(&mut rt, Key::Enter);
    settle(&mut rt);
    assert_eq!(source(&rt), "1 two 1 two 1\n");
    for expect in ["1 two 1 two one\n", "1 two one two one\n", original] {
        rt.state.active_doc_mut().unwrap().editor_mut().undo();
        assert_eq!(source(&rt), expect, "each Replace is one Undo step");
    }
    rt.state.active_doc_mut().unwrap().editor_mut().redo();
    assert_eq!(source(&rt), "1 two one two one\n");
}

#[test]
fn replace_all_is_one_undo_step_and_handles_growth_overlap_and_empty_replacement() {
    let f = Fixture::new();
    let original = "foo fooo foo\r\nFOO foo\r\n";
    let a = f.file("all.md", original);
    let mut rt = runtime(&[a.clone()]);
    split(&mut rt);
    chord(&mut rt, 'h', false);
    key(&mut rt, Key::Text("foo".into()));
    settle(&mut rt);
    // Replacement contains the search term: must not loop or re-replace.
    set_replace(&mut rt, "foofoo");
    rt.click("replace-all");
    settle(&mut rt);
    assert_eq!(source(&rt), "foofoo foofooo foofoo\r\nfoofoo foofoo\r\n", "CRLF preserved");
    rt.state.active_doc_mut().unwrap().editor_mut().undo();
    assert_eq!(source(&rt), original, "Replace All undone in one step");
    rt.state.active_doc_mut().unwrap().editor_mut().redo();
    assert_eq!(source(&rt), "foofoo foofooo foofoo\r\nfoofoo foofoo\r\n");
    rt.state.active_doc_mut().unwrap().editor_mut().undo();

    // Match Case + Whole Word narrow Replace All.
    rt.click("find-match-case");
    rt.click("find-whole-word");
    settle(&mut rt);
    rt.click("replace-all");
    settle(&mut rt);
    assert_eq!(source(&rt), "foofoo fooo foofoo\r\nFOO foofoo\r\n");
    rt.state.active_doc_mut().unwrap().editor_mut().undo();
    assert_eq!(source(&rt), original);

    // Empty replacement deletes matches.
    rt.click("replace-input");
    settle(&mut rt);
    chord(&mut rt, 'a', false);
    key(&mut rt, Key::Backspace);
    settle(&mut rt);
    assert!(rt.state.replace_text.text.is_empty());
    rt.click("replace-all");
    settle(&mut rt);
    assert_eq!(source(&rt), " fooo \r\nFOO \r\n");
    rt.state.active_doc_mut().unwrap().editor_mut().undo();
    assert_eq!(source(&rt), original);
    assert_eq!(std::fs::read_to_string(&a).unwrap(), original, "no save happened without autosave");
}

#[test]
fn adjacent_matches_and_unicode_replacements_keep_source_bytes() {
    let f = Fixture::new();
    let original = "ababab 中文中文 café\n";
    let a = f.file("adj.md", original);
    let mut rt = runtime(&[a]);
    rt.click("mode-editor");
    settle(&mut rt);
    chord(&mut rt, 'h', false);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Editor, "Ctrl+H keeps Edit mode");
    assert!(rt.find("replace-row").is_some(), "Replace row shows in Edit mode");
    key(&mut rt, Key::Text("ab".into()));
    settle(&mut rt);
    set_replace(&mut rt, "-");
    rt.click("replace-all");
    settle(&mut rt);
    assert_eq!(source(&rt), "--- 中文中文 café\n");
    rt.click("find");
    settle(&mut rt);
    chord(&mut rt, 'a', false);
    key(&mut rt, Key::Text("中文".into()));
    settle(&mut rt);
    rt.click("replace-input");
    settle(&mut rt);
    chord(&mut rt, 'a', false);
    key(&mut rt, Key::Text("汉".into()));
    settle(&mut rt);
    rt.click("replace-one");
    settle(&mut rt);
    assert_eq!(source(&rt), "--- 汉中文 café\n");
    assert_eq!(source_matches(&source(&rt), "汉", FindOptions::default()).len(), 1);
}

#[test]
fn replace_starts_from_the_caret_and_respects_an_exact_selection() {
    let f = Fixture::new();
    let a = f.file("caret.md", "aa bb aa bb aa");
    let mut rt = runtime(&[a]);
    split(&mut rt);
    chord(&mut rt, 'h', false);
    key(&mut rt, Key::Text("aa".into()));
    settle(&mut rt);
    set_replace(&mut rt, "cc");
    rt.state.active_doc_mut().unwrap().editor_mut().set_selection(7, 7);
    rt.click("replace-one");
    settle(&mut rt);
    assert_eq!(source(&rt), "aa bb aa bb cc", "first match at/after the caret");
    rt.state.active_doc_mut().unwrap().editor_mut().set_selection(0, 2);
    rt.click("replace-one");
    settle(&mut rt);
    assert_eq!(source(&rt), "cc bb aa bb cc", "selected match is replaced");
}

#[test]
fn replace_controls_are_hidden_in_preview_only_mode() {
    let f = Fixture::new();
    let original = "same same\n";
    let a = f.file("guard.md", original);
    let mut rt = runtime(&[a.clone()]);
    split(&mut rt);
    chord(&mut rt, 'h', false);
    key(&mut rt, Key::Text("same".into()));
    settle(&mut rt);
    set_replace(&mut rt, "diff");
    assert!(rt.find("replace-row").is_some());
    rt.click("mode-preview");
    settle(&mut rt);
    assert!(rt.state.find_open);
    assert!(rt.find("replace-row").is_none(), "Preview hides Replace controls");
    assert!(rt.find("replace-one").is_none() && rt.find("replace-all").is_none());
    assert!(rt.find("toggle-replace").is_none());
    assert_eq!(source(&rt), original);
    split(&mut rt);
    assert!(rt.find("replace-row").is_some(), "Split shows Replace again");
    assert_eq!(rt.state.replace_text.text, "diff");
}


#[test]
fn replace_schedules_autosave_and_never_overwrites_an_external_change() {
    let f = Fixture::new();
    let original = "alpha beta alpha\r\n";
    let a = f.file("autosave.md", original);
    let mut rt = runtime(std::slice::from_ref(&a));
    rt.update(|s, _| {
        s.autosave = true;
        s.load_drafts_at(&f.0.join("profile")).unwrap();
    });
    split(&mut rt);
    chord(&mut rt, 'h', false);
    key(&mut rt, Key::Text("alpha".into()));
    settle(&mut rt);
    set_replace(&mut rt, "gamma");
    rt.click("replace-all");
    settle(&mut rt);
    assert_eq!(source(&rt), "gamma beta gamma\r\n");
    assert!(rt.state.active_doc().unwrap().autosave_due.is_some(), "Replace schedules the normal autosave");
    rt.update(|s, _| {
        assert!(s.flush_autosave());
    });
    settle(&mut rt);
    assert_eq!(std::fs::read(&a).unwrap(), b"gamma beta gamma\r\n", "autosave writes replaced bytes with CRLF");

    // External modification after a replacement must not be overwritten.
    rt.update(|s, _| {
        s.query = rune::TextEdit::new("gamma");
        s.replace_text = rune::TextEdit::new("delta");
    });
    settle(&mut rt);
    rt.click("replace-all");
    settle(&mut rt);
    let local = source(&rt);
    assert_eq!(local, "delta beta delta\r\n");
    let external = "# EXTERNAL CHANGE\r\n";
    rt.update(|s, _| {
        std::fs::write(&a, external).unwrap();
        let _ = s.auto_commit(s.active_index().unwrap());
    });
    settle(&mut rt);
    assert_eq!(std::fs::read_to_string(&a).unwrap(), external, "external bytes preserved");
    assert_eq!(source(&rt), local, "local replacement kept in the editor");
    assert!(rt.state.active_doc().unwrap().has_disk_conflict());
}


#[test]
fn native_live_fence_has_no_literal_replace_route_until_source_is_explicitly_opened() {
    let f=Fixture::new();let raw="```rust\r\nAlpha\r\n```\r\n";
    let file=f.file("fence.md",raw);
    let mut rt=runtime(&[file]);
    split(&mut rt);chord(&mut rt,'h',false);
    key(&mut rt,Key::Text("rust".into()));settle(&mut rt);
    set_replace(&mut rt,"python");
    assert!(rt.find("replace-all").is_some());
    rt.click("mode-live");settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Live);
    assert!(rt.find("find").is_some());
    assert!(rt.find("replace-row").is_none());
    assert!(rt.find("replace-all").is_none());
    assert!(!rt.state.replace_available());
    assert_eq!(source(&rt),raw);
    rt.click("live-replace-source");settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode,Mode::Editor);
    assert!(rt.find("replace-row").is_some());
    rt.click("replace-all");settle(&mut rt);
    assert_eq!(source(&rt),raw.replace("rust","python"));
    rt.state.active_doc_mut().unwrap().editor_mut().undo();
    assert_eq!(source(&rt),raw);
}

// ---------- #20 reopen: match count after Replace in Source mode ----------

fn source_mode(rt: &mut Runtime<State>) {
    rt.click("mode-editor");
    settle(rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Editor);
}

fn open_replace(rt: &mut Runtime<State>, query: &str, replacement: &str) {
    chord(rt, 'h', false);
    key(rt, Key::Text(query.into()));
    settle(rt);
    set_replace(rt, replacement);
}

fn f3(rt: &mut Runtime<State>, shift: bool) {
    rt.key(KeyEvent { key: Key::Function(3), mods: Mods { shift, ..Mods::NONE } });
    settle(rt);
}

#[test]
fn source_mode_find_count_follows_replace_and_replace_all_with_match_case_off() {
    let f = Fixture::new();
    let mut rt = runtime(&[f.file("count.md", "ALPHA alpha ALPHA\n")]);
    source_mode(&mut rt);
    open_replace(&mut rt, "ALPHA", "X");
    assert_eq!(count(&rt), "3");
    rt.click("replace-one");
    settle(&mut rt);
    assert_eq!(source(&rt), "X alpha ALPHA\n");
    assert_eq!(count(&rt), "2", "count must refresh after Replace in Source mode");
    f3(&mut rt, false);
    assert_eq!(count(&rt), "2", "F3 must not keep a stale count");

    let mut rt = runtime(&[f.file("all.md", "ALPHA alpha ALPHA\n")]);
    source_mode(&mut rt);
    open_replace(&mut rt, "ALPHA", "X");
    assert_eq!(count(&rt), "3");
    rt.click("replace-all");
    settle(&mut rt);
    assert_eq!(source(&rt), "X X X\n");
    assert_eq!(count(&rt), "0", "count must refresh after Replace All in Source mode");
}

#[test]
fn source_mode_find_count_follows_replace_with_match_case_and_whole_word() {
    let f = Fixture::new();
    let mut rt = runtime(&[f.file("case.md", "ALPHA alpha ALPHA\n")]);
    source_mode(&mut rt);
    open_replace(&mut rt, "ALPHA", "X");
    rt.click("find-match-case");
    settle(&mut rt);
    assert_eq!(count(&rt), "2");
    rt.click("replace-one");
    settle(&mut rt);
    assert_eq!(source(&rt), "X alpha ALPHA\n");
    assert_eq!(count(&rt), "1");
    rt.click("replace-one");
    settle(&mut rt);
    assert_eq!(source(&rt), "X alpha X\n");
    assert_eq!(count(&rt), "0");

    let mut rt = runtime(&[f.file("word.md", "ALPHA ALPHABET alpha ALPHA\n")]);
    source_mode(&mut rt);
    open_replace(&mut rt, "ALPHA", "X");
    rt.click("find-whole-word");
    settle(&mut rt);
    assert_eq!(count(&rt), "3");
    rt.click("replace-one");
    settle(&mut rt);
    assert_eq!(source(&rt), "X ALPHABET alpha ALPHA\n");
    assert_eq!(count(&rt), "2");
    rt.click("replace-all");
    settle(&mut rt);
    assert_eq!(source(&rt), "X ALPHABET X X\n");
    assert_eq!(count(&rt), "0");
}

#[test]
fn source_mode_find_count_follows_typing_undo_and_redo_while_find_is_open() {
    let f = Fixture::new();
    let mut rt = runtime(&[f.file("edit.md", "ALPHA alpha ALPHA\n")]);
    source_mode(&mut rt);
    // Ctrl+H opens Find with Replace while staying in Source; Ctrl+F would switch to Split.
    chord(&mut rt, 'h', false);
    key(&mut rt, Key::Text("ALPHA".into()));
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Editor);
    assert_eq!(count(&rt), "3");
    // Type into the source editor at the end of the document.
    rt.click("input");
    settle(&mut rt);
    let end = rt.state.active_doc().unwrap().editor().text.len();
    rt.state.active_doc_mut().unwrap().editor_mut().set_selection(end, end);
    key(&mut rt, Key::Text("alpha".into()));
    settle(&mut rt);
    assert_eq!(source(&rt), "ALPHA alpha ALPHA\nalpha");
    assert_eq!(count(&rt), "4", "typing in Source must refresh the Find count");
    chord(&mut rt, 'z', false);
    settle(&mut rt);
    assert_eq!(source(&rt), "ALPHA alpha ALPHA\n");
    assert_eq!(count(&rt), "3", "Undo must refresh the Find count");
    chord(&mut rt, 'z', true);
    settle(&mut rt);
    assert_eq!(source(&rt), "ALPHA alpha ALPHA\nalpha");
    assert_eq!(count(&rt), "4", "Redo must refresh the Find count");
}

// #298: the Source mode content revision changes even when the preview key's
// length and preview revision remain exactly the same. Both resident Find paths
// must refuse that stale cached parse, not merely invalidate the query result.
#[test]
fn source_same_size_replace_after_warm_preview_never_reuses_old_parse() {
    fn await_count(rt: &mut Runtime<State>, wanted: &str) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
        loop {
            rt.frame(1.0 / 60.0);
            if count(rt) == wanted { return; }
            assert!(std::time::Instant::now() < deadline, "expected {wanted}, saw {}", count(rt));
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
    }
    let f = Fixture::new();
    for n in [1700, 3300] {
        let raw = format!("# Find cache\n\n{}\nReplaceToken **end** [link](https://invalid.test/ReplaceToken)\n",
            "Ordinary paragraph with **bold** and CJK 字符.\n\n".repeat(n));
        let expected = raw.replace("ReplaceToken", "ChangedToken");
        assert_eq!(expected.len(), raw.len());
        let mut rt = runtime(&[f.file(&format!("same-size-{n}.md"), &raw)]);
        settle(&mut rt);
        assert!(rt.state.active_doc().unwrap().preview_key().is_some());
        open_find(&mut rt, "ReplaceToken");
        await_count(&mut rt, "1");
        rt.click("close-find"); settle(&mut rt);
        source_mode(&mut rt);
        open_replace(&mut rt, "ReplaceToken", "ChangedToken");
        await_count(&mut rt, "1");
        let preview_revision = rt.state.active_doc().unwrap().preview_revision;
        rt.click("replace-all"); settle(&mut rt);
        assert_eq!(source(&rt), expected);
        assert_eq!(rt.state.active_doc().unwrap().preview_revision, preview_revision);
        await_count(&mut rt, "0");
        rt.click("input"); settle(&mut rt);
        chord(&mut rt, 'z', false);
        assert_eq!(source(&rt), raw);
        await_count(&mut rt, "1");
        chord(&mut rt, 'z', true);
        assert_eq!(source(&rt), expected);
        await_count(&mut rt, "0");
    }
}
