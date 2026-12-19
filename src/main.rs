#![forbid(unsafe_code)]
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use rune::tok::{self, type_};
use rune::{
    App, AppSpec, Cursor, Cx, El, FileDialogOptions, ScrollSpec, TextEdit, Tx, col, el, row, text,
    text_input,
};
use rune_kit::{
    Kit, Markdown,
    markdown::{self, Case},
};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

const INTRO: &str = include_str!("../Welcome.md");
const MAX_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Heading {
    offset: usize,
    level: u8,
    title: String,
}

fn headings(source: &str) -> Vec<Heading> {
    let mut out = Vec::new();
    let mut current: Option<Heading> = None;
    for (event, span) in Parser::new_ext(source, Options::all()).into_offset_iter() {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                current = Some(Heading {
                    offset: span.start,
                    level: level as u8,
                    title: String::new(),
                });
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some(h) = current.take() {
                    out.push(h);
                }
            }
            Event::Text(t) | Event::Code(t) => {
                if let Some(h) = &mut current {
                    h.title.push_str(&t);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some(h) = &mut current {
                    h.title.push(' ');
                }
            }
            _ => {}
        }
    }
    out
}

struct Document {
    id: u64,
    path: Option<PathBuf>,
    source: String,
    outline: Vec<Heading>,
    modified: Option<SystemTime>,
    len: u64,
}
impl Document {
    fn new(
        id: u64,
        path: Option<PathBuf>,
        source: String,
        modified: Option<SystemTime>,
        len: u64,
    ) -> Self {
        let outline = headings(&source);
        Self {
            id,
            path,
            source,
            outline,
            modified,
            len,
        }
    }
    fn title(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or("Welcome".into())
    }
    fn key(&self) -> String {
        format!("document-{}", self.id)
    }
}

fn read_doc(path: &Path) -> Result<(String, Option<SystemTime>, u64), String> {
    let m = fs::metadata(path).map_err(|e| e.to_string())?;
    if !m.is_file() {
        return Err("Not a regular file".into());
    }
    if m.len() > MAX_BYTES {
        return Err("Document exceeds 16 MiB".into());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("Document exceeds 16 MiB".into());
    }
    let source =
        String::from_utf8(bytes).map_err(|_| "Only UTF-8 Markdown is supported".to_owned())?;
    Ok((
        source.trim_start_matches('\u{feff}').to_owned(),
        m.modified().ok(),
        m.len(),
    ))
}

struct State {
    docs: Vec<Document>,
    active: usize,
    next_id: u64,
    query: TextEdit,
    dark: bool,
    outline: bool,
    status: String,
    search_index: usize,
    last_query: String,
    last_check: Instant,
    math: rune_kit::math::Client,
    images: Option<std::rc::Rc<rune::ImageCache>>,
    image_handles: std::rc::Rc<std::cell::RefCell<std::collections::HashMap<PathBuf, rune::Image>>>,
    images_ready: usize,
}
impl Default for State {
    fn default() -> Self {
        Self {
            docs: vec![Document::new(0, None, INTRO.into(), None, 0)],
            active: 0,
            next_id: 1,
            query: TextEdit::new(""),
            dark: false,
            outline: true,
            status: String::new(),
            search_index: 0,
            last_query: String::new(),
            last_check: Instant::now(),
            math: rune_kit::math::Client::default(),
            images: None,
            image_handles: Default::default(),
            images_ready: 0,
        }
    }
}
impl State {
    fn open(&mut self, paths: &[PathBuf]) {
        for p in paths {
            let path = match fs::canonicalize(p) {
                Ok(p) => p,
                Err(e) => {
                    self.status = format!("{}: {e}", p.display());
                    continue;
                }
            };
            if !matches!(
                path.extension()
                    .and_then(|x| x.to_str())
                    .map(str::to_ascii_lowercase)
                    .as_deref(),
                Some("md" | "markdown" | "mdown" | "txt")
            ) {
                self.status = "Choose a Markdown or text file".into();
                continue;
            }
            if let Some(i) = self
                .docs
                .iter()
                .position(|d| d.path.as_ref() == Some(&path))
            {
                self.active = i;
                continue;
            }
            match read_doc(&path) {
                Ok((source, modified, len)) => {
                    self.docs.push(Document::new(
                        self.next_id,
                        Some(path),
                        source,
                        modified,
                        len,
                    ));
                    self.next_id += 1;
                    self.active = self.docs.len() - 1;
                    self.status.clear();
                }
                Err(e) => self.status = format!("{}: {e}", path.display()),
            }
        }
        self.search_index = 0;
    }
    fn close(&mut self, i: usize) {
        if i >= self.docs.len() {
            return;
        }
        self.docs.remove(i);
        self.image_handles.borrow_mut().clear();
        if self.docs.is_empty() {
            self.docs
                .push(Document::new(self.next_id, None, INTRO.into(), None, 0));
            self.next_id += 1;
        }
        if i < self.active {
            self.active -= 1;
        }
        self.active = self.active.min(self.docs.len() - 1);
        self.search_index = 0;
    }
    fn refresh(&mut self, force: bool) -> bool {
        let mut changed = false;
        for d in &mut self.docs {
            let Some(p) = &d.path else { continue };
            if !force
                && fs::metadata(p)
                    .is_ok_and(|m| m.modified().ok() == d.modified && m.len() == d.len)
            {
                continue;
            }
            if let Ok((source, modified, len)) = read_doc(p) {
                d.modified = modified;
                d.len = len;
                if source != d.source {
                    d.outline = headings(&source);
                    d.source = source;
                    changed = true;
                }
            } else if force {
                self.status = format!("Unable to reload {}", p.display());
                changed = true;
            }
        }
        if changed || force {
            self.image_handles.borrow_mut().clear();
        }
        changed
    }
}
fn open_dialog(_: &mut State, tx: &mut Tx) {
    let opts = FileDialogOptions {
        title: "Open Markdown".into(),
        filters: vec![(
            "Markdown".into(),
            vec!["md".into(), "markdown".into(), "mdown".into(), "txt".into()],
        )],
        ..Default::default()
    };
    tx.open_files(opts, |s: &mut State, result, _| match result {
        Ok(Some(paths)) => s.open(&paths),
        Ok(None) => {}
        Err(e) => s.status = e.to_string(),
    });
}
fn button(
    key: impl Into<String>,
    label: impl Into<String>,
    dark: bool,
    click: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let t = tok::theme(dark);
    el().key(key.into())
        .role("button")
        .focusable(true)
        .cursor(Cursor::Pointer)
        .px(10.0)
        .py(7.0)
        .radius(6.0)
        .hover(t.hover)
        .press(t.press)
        .child(text(label.into()).font(type_::LABEL).color(t.text))
        .on_press(click)
}
fn view(s: &State, _: &mut Cx<State>) -> El {
    let t = tok::theme(s.dark);
    let k = Kit::neutral(s.dark);
    let reading_bg = if s.dark { t.bg } else { t.card };
    let nav_bg = if s.dark { t.card } else { t.bg };
    let d = &s.docs[s.active];
    let hits = markdown::find(&d.source, &s.query.text, Case::Insensitive);
    let count = hits.len();
    let mut bar = row()
        .w_full()
        .h(48.0)
        .items_center()
        .gap(6.0)
        .px(12.0)
        .fill(t.card)
        .child(text("Nomder").font(type_::TITLE).color(t.text))
        .child(button("open", "Open", s.dark, open_dialog))
        .child(button("reload", "Reload", s.dark, |s, _| {
            s.refresh(true);
        }))
        .child(button("outline", "Outline", s.dark, |s, _| {
            s.outline = !s.outline
        }))
        .child(el().grow(1.0))
        .child(
            text_input(&s.query, type_::LABEL)
                .key("find")
                .label("Find in document")
                .single_line()
                .w(184.0)
                .h(30.0)
                .px(8.0)
                .align_y(rune::Align::Center)
                .placeholder("Find in document", t.text_secondary)
                .color(t.text)
                .fill(t.bg)
                .radius(6.0)
                .on_edit(|s: &mut State| &mut s.query),
        )
        .child(
            text(format!("{count}"))
                .font(type_::LABEL)
                .color(t.text_secondary),
        )
        .child(button("prev", "↑", s.dark, |s, tx| {
            find_step(s, tx, false)
        }))
        .child(button("next", "↓", s.dark, |s, tx| {
            find_step(s, tx, true)
        }))
        .child(button(
            "theme",
            if s.dark { "Light" } else { "Dark" },
            s.dark,
            |s, _| s.dark = !s.dark,
        ));
    bar = bar.border(1.0, t.card_border);
    let tabs = row()
        .w_full()
        .h(40.0)
        .items_center()
        .gap(4.0)
        .px(12.0)
        .fill(t.card)
        .children(s.docs.iter().enumerate().map(|(i, d)| {
            row()
                .key(format!("tab-{}", d.id))
                .items_center()
                .gap(0.0)
                .radius(6.0)
                .fill(if i == s.active { t.bg } else { t.card })
                .child(button(
                    format!("select-{}", d.id),
                    d.title(),
                    s.dark,
                    move |s, _| {
                        s.active = i;
                        s.search_index = 0;
                    },
                ))
                .child(button(
                    format!("close-{}", d.id),
                    "×",
                    s.dark,
                    move |s, _| s.close(i),
                ))
        }));
    let sidebar = col()
        .w(238.0)
        .h_full()
        .fill(nav_bg)
        .padding(12.0)
        .gap(8.0)
        .child(text("CONTENTS").font(type_::LABEL).color(t.text_secondary))
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .children(d.outline.iter().enumerate().map(|(i, h)| {
                    let key = format!("heading-{}-{}", d.id, i);
                    el().w_full()
                        .px(8.0 + (h.level.saturating_sub(1).min(4) as f32) * 10.0)
                        .py(6.0)
                        .radius(5.0)
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .role("button")
                        .focusable(true)
                        .key(format!("toc-{}-{i}", d.id))
                        .child(text(h.title.clone()).font(type_::LABEL).color(t.text))
                        .on_press(move |_: &mut State, tx: &mut Tx| {
                            tx.scroll_into_view(key.clone())
                        })
                })),
        );
    let base = d
        .path
        .as_ref()
        .and_then(|p| p.parent())
        .map(Path::to_path_buf);
    let cache = s.images.clone();
    let handles = s.image_handles.clone();
    let md = Markdown::new(d.source.as_str())
        .key(d.key())
        .block_keys(
            d.outline
                .iter()
                .enumerate()
                .map(|(i, h)| (h.offset, format!("heading-{}-{i}", d.id))),
        )
        .highlights(hits)
        .selectable(true)
        .tasks_read_only()
        .scroll_wide(true)
        .images(move |source| {
            let base = base.as_ref()?;
            let cache = cache.as_ref()?;
            let path = base.join(source).canonicalize().ok()?;
            if !path.starts_with(base)
                || !matches!(
                    path.extension()
                        .and_then(|x| x.to_str())
                        .map(str::to_ascii_lowercase)
                        .as_deref(),
                    Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "svg")
                )
            {
                return None;
            }
            if !fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= MAX_BYTES) {
                return None;
            }
            let mut held = handles.borrow_mut();
            if held.len() >= 64 && !held.contains_key(&path) {
                return None;
            }
            Some(
                held.entry(path.clone())
                    .or_insert_with(|| cache.file_scaled(path, 780.0, 1.0))
                    .clone(),
            )
        })
        .link_menu(false)
        .on_link_tx(|s: &mut State, url, tx| {
            // Never dispatch file://, executable, or other custom schemes from documents.
            if url.starts_with("https://") || url.starts_with("http://") {
                let _ = tx.open_url(url);
            } else {
                s.status = "Only HTTP(S) links can be opened".into();
            }
        })
        .build(&k);
    let reading = col()
        .key(format!("scroll-{}", d.id))
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .fill(reading_bg)
        .child(
            col()
                .w_full()
                .items_center()
                .px(34.0)
                .py(28.0)
                .child(col().w_full().max_w(820.0).child(md)),
        );
    let mut body = row().w_full().grow(1.0).min_h(0.0);
    if s.outline {
        body = body.child(sidebar);
    }
    body = body.child(reading);
    let status = if s.status.is_empty() {
        format!(
            "{}  ·  {} characters  ·  Read only",
            d.title(),
            d.source.chars().count()
        )
    } else {
        s.status.clone()
    };
    col()
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(bar)
        .child(tabs)
        .child(body)
        .child(
            row()
                .w_full()
                .h(28.0)
                .px(12.0)
                .items_center()
                .fill(t.card)
                .child(text(status).font(type_::LABEL).color(t.text_secondary)),
        )
        .on_drop_files(|s: &mut State, files, _| s.open(files))
}
fn find_step(s: &mut State, tx: &mut Tx, forward: bool) {
    let d = &s.docs[s.active];
    let count = markdown::find(&d.source, &s.query.text, Case::Insensitive).len();
    if count == 0 {
        return;
    }
    s.search_index %= count;
    if !forward {
        s.search_index = (s.search_index + count - 1) % count;
    }
    tx.scroll_into_view(Markdown::highlight_key(s.search_index));
    if forward {
        s.search_index = (s.search_index + 1) % count;
    }
}
fn setup(s: &mut State, wake: rune::Waker) {
    s.math.set_waker(wake.clone());
    s.images = Some(std::rc::Rc::new(rune::ImageCache::new(wake)));
}
fn poll(s: &mut State, _: f64, tx: &mut Tx) -> bool {
    tx.wake_after(Duration::from_secs(1));
    let mut changed = s.math.changed();
    let ready = s
        .image_handles
        .borrow()
        .values()
        .filter(|i| i.is_ready())
        .count();
    if ready != s.images_ready {
        s.images_ready = ready;
        changed = true;
    }
    if s.last_query != s.query.text {
        s.last_query = s.query.text.clone();
        s.search_index = 0;
    }
    if s.last_check.elapsed() >= Duration::from_secs(1) {
        s.last_check = Instant::now();
        changed |= s.refresh(false);
    }
    changed
}
fn init() -> State {
    let mut s = State::default();
    let paths: Vec<_> = std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .filter(|p| {
            p.is_file()
                && matches!(
                    p.extension().and_then(|x| x.to_str()),
                    Some("md" | "markdown" | "txt" | "mdown")
                )
        })
        .collect();
    s.open(&paths);
    s
}
fn keyboard(s: &mut State, ev: &rune::KeyEvent, tx: &mut Tx) -> bool {
    if ev.is_command('o') {
        open_dialog(s, tx);
        true
    } else if ev.is_command('f') {
        tx.focus("find", true);
        true
    } else if ev.is_command('w') {
        s.close(s.active);
        true
    } else if ev.is_command('r') {
        s.refresh(true);
        true
    } else if ev.key == rune::Key::Function(3) {
        find_step(s, tx, !ev.mods.shift);
        true
    } else {
        false
    }
}
fn main() {
    let spec = AppSpec {
        min_size: Some((900.0, 500.0)),
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(keyboard),
        scenes: &[("dark", |s| s.dark = true)],
        ..AppSpec::new("Nomder", (1100.0, 780.0), init, view)
    };
    App::new(spec)
        .on_open_files(|s, files, _| s.open(files))
        .run();
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn outline_ignores_code() {
        let h = headings("# Hello\n\n```md\n# Not a heading\n```\n\n## 中文 **标题**\n");
        assert_eq!(h.len(), 2);
        assert_eq!(h[1].title, "中文 标题");
    }
    #[test]
    fn close_last_tab() {
        let mut s = State::default();
        s.close(0);
        assert_eq!(s.docs.len(), 1);
        assert_eq!(s.active, 0);
    }
    #[test]
    fn open_refresh_and_deduplicate() {
        let p = std::env::temp_dir().join(format!("nomder-refresh-{}.md", std::process::id()));
        fs::write(&p, "# First").unwrap();
        let mut s = State::default();
        s.open(&[p.clone(), p.clone()]);
        assert_eq!(s.docs.len(), 2);
        assert_eq!(s.active, 1);
        assert_eq!(s.docs[1].outline[0].title, "First");
        fs::write(&p, "# Second heading").unwrap();
        assert!(s.refresh(false));
        assert_eq!(s.docs[1].outline[0].title, "Second heading");
        fs::remove_file(p).unwrap();
    }
    #[test]
    fn search_rendered_text() {
        assert_eq!(
            markdown::find("**Hello** hello", "hello", Case::Insensitive).len(),
            2
        );
    }
    #[test]
    fn invalid_utf8() {
        let p = std::env::temp_dir().join(format!("nomder-test-{}.md", std::process::id()));
        fs::write(&p, [0xff]).unwrap();
        assert!(read_doc(&p).is_err());
        fs::remove_file(p).unwrap();
    }
}
