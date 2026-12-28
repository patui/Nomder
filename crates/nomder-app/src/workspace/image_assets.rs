//! Save pasted clipboard images and dropped image files into a local `assets/`
//! folder beside the active document and insert relative Markdown image links.
//! Files are only ever created (never overwritten) inside `<doc_dir>/assets/`.
//! Nothing here uploads or compresses images (see #1).
mod localize;
use super::State;
use nomder_core::files::{MAX_BYTES, linked_image_in};
use rune::Tx;
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

/// Extensions Nomder's local preview image resolver accepts.
const IMAGE_EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "svg"];
const ASSETS: &str = "assets";
const MAX_STEM_CHARS: usize = 80;
const MAX_COLLISIONS: u32 = 10_000;

pub(crate) fn is_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| IMAGE_EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Make a portable file stem: path separators, Windows-reserved punctuation,
/// Markdown destination breakers (`#`, parentheses, angle brackets), control and
/// bidi characters become `-`. Spaces and Unicode letters are kept.
pub(crate) fn sanitize_stem(stem: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in stem.chars() {
        let bad = c.is_control()
            || matches!(
                c,
                '/' | '\\'
                    | ':'
                    | '*'
                    | '?'
                    | '"'
                    | '<'
                    | '>'
                    | '|'
                    | '#'
                    | '('
                    | ')'
                    | '['
                    | ']'
                    | '%'
                    | '`'
                    | '\u{2028}'
                    | '\u{2029}'
            )
            || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
        if bad {
            if !dash && !out.is_empty() {
                out.push('-');
            }
            dash = true;
        } else {
            out.push(c);
            dash = false;
        }
        if out.chars().count() >= MAX_STEM_CHARS {
            break;
        }
    }
    let trimmed = out.trim_matches(|c: char| c == '.' || c == ' ' || c == '-');
    if trimmed.is_empty() {
        "image".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// True when `relative` can be written as a local Markdown destination that
/// resolves to exactly this path: `Destination::parse` accepts it as a local,
/// portable, document-relative path (no `#`, `%`, `?`, `:`, `<`, `>`, `\`, …)
/// and the insert planner's pulldown-cmark round trip confirms the parsed
/// `dest_url` equals it (#40).
pub(crate) fn portable_local_destination(relative: &str) -> bool {
    use nomder_core::formatting::insert::{Destination, Kind, reference};
    Destination::parse(relative)
        .ok()
        .filter(|d| d.local() == Some(relative))
        .is_some_and(|d| reference("", [0, 0], Kind::Image, "", &d).is_ok())
}

/// Markdown image syntax for a document-relative destination. Destinations with
/// spaces or parentheses use the angle-bracket form, which Nomder's preview resolves
/// literally (it does not percent-decode image sources). `&` is backslash-escaped
/// like the insert planner does, so a file name such as `a&copy;b.png` is not
/// turned into an HTML entity by the Markdown parser. `alt` must already be a
/// safe, Markdown-escaped label (see `markdown_alt`); an empty `alt` writes `![]`.
pub(crate) fn image_markdown(alt: &str, relative: &str) -> String {
    let dest = relative.replace('&', "\\&");
    if relative
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '(' | ')'))
    {
        format!("![{alt}](<{dest}>)")
    } else {
        format!("![{alt}]({dest})")
    }
}

/// Longest default Alt text, in bytes (the insert planner's label limit).
const MAX_ALT_BYTES: usize = 1024;

/// Default Alt text for an image chosen or dropped from disk: the original file
/// name without its extension and without any stored content hash. Control,
/// line-separator and bidi characters are removed so the label stays a safe
/// single line accepted by the insert planner; spaces, Unicode and Markdown
/// punctuation are kept. Returns an empty string when nothing usable remains.
pub(crate) fn default_image_alt(path: &Path) -> String {
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
        return String::new();
    };
    let mut out = String::new();
    for c in stem.chars().filter(|c| !disallowed_alt_char(*c)) {
        if out.len() + c.len_utf8() > MAX_ALT_BYTES {
            break;
        }
        out.push(c);
    }
    out.trim().to_owned()
}

/// Same characters the insert planner rejects in a label.
fn disallowed_alt_char(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
        )
}

/// Escape Alt text exactly like the insert planner does (every ASCII
/// punctuation character gets a backslash), so a file name such as
/// `[draft] photo` cannot break the `![alt](dest)` syntax.
pub(crate) fn markdown_alt(alt: &str) -> String {
    let mut out = String::with_capacity(alt.len());
    for c in alt.chars() {
        if c.is_ascii_punctuation() {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// First 8 lowercase hex characters of the SHA-256 of the image bytes.
pub(crate) fn short_content_hash(bytes: &[u8]) -> String {
    let hex = rune_sha::hex_lower_32(&rune_sha::sha256(bytes));
    String::from_utf8_lossy(&hex[..8]).into_owned()
}

/// `<stem>-<8hex>.<ext>`; on a rare hash-prefix collision `<stem>-<8hex>-n.<ext>`.
fn candidate(stem: &str, hash: &str, ext: &str, n: u32) -> String {
    if n == 0 {
        format!("{stem}-{hash}.{ext}")
    } else {
        format!("{stem}-{hash}-{n}.{ext}")
    }
}

/// `true` when `path` is a regular file (not a symlink) whose bytes equal `bytes`.
fn same_regular_file(path: &Path, bytes: &[u8]) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if !meta.file_type().is_file() || meta.len() != bytes.len() as u64 {
        return false;
    }
    fs::read(path).is_ok_and(|existing| existing == bytes)
}

/// Ensure `<doc_dir>/assets` exists as a real directory inside the document folder.
fn assets_dir(doc_dir: &Path) -> Result<PathBuf, String> {
    let dir = doc_dir.join(ASSETS);
    match fs::symlink_metadata(&dir) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err("The assets folder is a symbolic link; images were not saved.".into());
        }
        Ok(meta) if !meta.is_dir() => {
            return Err(
                "An \"assets\" file already exists beside this document; images were not saved."
                    .into(),
            );
        }
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            fs::create_dir(&dir).map_err(|e| format!("Could not create the assets folder: {e}"))?;
        }
        Err(e) => return Err(format!("Could not open the assets folder: {e}")),
    }
    Ok(dir)
}

fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(e);
    }
    Ok(())
}

/// Store `bytes` as `assets/<stem>-<8hex>[-n].<ext>` without overwriting; returns
/// the file name used. An existing regular file with the same name and identical
/// bytes is reused instead of writing a duplicate.
fn store_new(dir: &Path, stem: &str, ext: &str, bytes: &[u8]) -> Result<String, String> {
    let hash = short_content_hash(bytes);
    for n in 0..MAX_COLLISIONS {
        let name = candidate(stem, &hash, ext, n);
        let path = dir.join(&name);
        if same_regular_file(&path, bytes) {
            return Ok(name);
        }
        match write_new(&path, bytes) {
            Err(e)
                if e.kind() == io::ErrorKind::AlreadyExists && same_regular_file(&path, bytes) =>
            {
                return Ok(name);
            }
            Ok(()) => return Ok(name),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("Could not save {name} to assets: {e}")),
        }
    }
    Err("Too many images with the same name in assets.".into())
}

fn read_image(path: &Path) -> Result<Vec<u8>, String> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let meta = fs::metadata(path).map_err(|e| format!("{name}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{name}: not a file"));
    }
    if meta.len() > MAX_BYTES {
        return Err(format!("{name}: image is larger than 16 MiB"));
    }
    fs::read(path).map_err(|e| format!("{name}: {e}"))
}

/// Relative destination for a dropped image that already lives inside the
/// document's `assets/` folder (no duplicate copy).
fn existing_asset(doc_dir: &Path, source: &Path) -> Option<String> {
    let assets = doc_dir.join(ASSETS).canonicalize().ok()?;
    let real = source.canonicalize().ok()?;
    let inside = real.strip_prefix(&assets).ok()?;
    let mut parts = vec![ASSETS.to_owned()];
    for c in inside.components() {
        parts.push(c.as_os_str().to_str()?.to_owned());
    }
    let relative = parts.join("/");
    linked_image_in(doc_dir, &relative)?;
    // An older asset whose name is not a portable destination (e.g. `logo#1.png`
    // or `100%.png`) is not linked by its original name: fall through and copy it
    // to a sanitized hashed name in `assets/` instead (#40).
    portable_local_destination(&relative).then_some(relative)
}

/// Name that `store_new` would use for `bytes` in `dir` (the `assets` folder),
/// without writing anything.
fn planned_name(dir: &Path, stem: &str, ext: &str, bytes: &[u8]) -> String {
    let hash = short_content_hash(bytes);
    let usable_dir = fs::symlink_metadata(dir).is_ok_and(|m| m.file_type().is_dir());
    for n in 0..MAX_COLLISIONS {
        let name = candidate(stem, &hash, ext, n);
        if !usable_dir {
            return name;
        }
        let path = dir.join(&name);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return name,
            _ if same_regular_file(&path, bytes) => return name,
            _ => continue,
        }
    }
    candidate(stem, &hash, ext, 0)
}

/// Validate an external image chosen in Insert image and return the destination
/// spelling to preview (`assets/<sanitized stem>-<8hex>[-n].<ext>`, the name
/// Insert will use). Nothing is written: the copy happens only when the user
/// confirms Insert.
pub(crate) fn planned_asset_destination(
    doc_dir: &Path,
    source: &Path,
) -> Result<String, &'static str> {
    const UNSUPPORTED: &str =
        "Choose a supported image (png, jpg, jpeg, gif, webp or svg) up to 16 MiB.";
    if !is_image_path(source) {
        return Err(UNSUPPORTED);
    }
    let meta = fs::metadata(source).map_err(|_| "Could not read the chosen image.")?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return Err(UNSUPPORTED);
    }
    let file_name = source
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Choose a file with a portable, document-relative path.")?;
    let (stem, ext) = match file_name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, e.to_ascii_lowercase()),
        _ => (file_name, "png".to_owned()),
    };
    let bytes = fs::read(source).map_err(|_| "Could not read the chosen image.")?;
    let name = planned_name(&doc_dir.join(ASSETS), &sanitize_stem(stem), &ext, &bytes);
    let shown = format!("{ASSETS}/{name}");
    nomder_core::formatting::insert::Destination::parse(&shown)
        .ok()
        .and_then(|d| d.local().map(|_| shown.clone()))
        .ok_or("Choose a file with a portable, document-relative path.")
}

/// Copy one dropped image into `assets/`; returns its document-relative destination.
pub(crate) fn store_dropped_image(doc_dir: &Path, source: &Path) -> Result<String, String> {
    if !is_image_path(source) {
        return Err("Not a supported image.".into());
    }
    if let Some(relative) = existing_asset(doc_dir, source) {
        return Ok(relative);
    }
    let bytes = read_image(source)?;
    let dir = assets_dir(doc_dir)?;
    let file_name = source
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("image");
    let (stem, ext) = match file_name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, e.to_ascii_lowercase()),
        _ => (file_name, "png".to_owned()),
    };
    let name = store_new(&dir, &sanitize_stem(stem), &ext, &bytes)?;
    Ok(format!("{ASSETS}/{name}"))
}

/// Save clipboard PNG bytes as `assets/pasted-<8hex>[-n].png`. Pasting the same
/// image again reuses the existing file.
pub(crate) fn store_pasted_png(doc_dir: &Path, png: &[u8]) -> Result<String, String> {
    if png.len() as u64 > MAX_BYTES {
        return Err("The clipboard image is larger than 16 MiB.".into());
    }
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("The clipboard image is not a valid PNG.".into());
    }
    let dir = assets_dir(doc_dir)?;
    let name = store_new(&dir, "pasted", "png", png)?;
    Ok(format!("{ASSETS}/{name}"))
}

/// Planned document-relative destination of a dropped image, without writing.
/// Mirrors `store_dropped_image`.
fn planned_dropped_image(doc_dir: &Path, source: &Path) -> Result<String, String> {
    if !is_image_path(source) {
        return Err("Not a supported image.".into());
    }
    if let Some(relative) = existing_asset(doc_dir, source) {
        return Ok(relative);
    }
    let bytes = read_image(source)?;
    let file_name = source
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("image");
    let (stem, ext) = match file_name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, e.to_ascii_lowercase()),
        _ => (file_name, "png".to_owned()),
    };
    let name = planned_name(&doc_dir.join(ASSETS), &sanitize_stem(stem), &ext, &bytes);
    Ok(format!("{ASSETS}/{name}"))
}

/// Planned `assets/pasted-<8hex>[-n].png` destination, without writing.
fn planned_pasted_png(doc_dir: &Path, png: &[u8]) -> Result<String, String> {
    if png.len() as u64 > MAX_BYTES {
        return Err("The clipboard image is larger than 16 MiB.".into());
    }
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("The clipboard image is not a valid PNG.".into());
    }
    let name = planned_name(&doc_dir.join(ASSETS), "pasted", "png", png);
    Ok(format!("{ASSETS}/{name}"))
}

/// One image link to insert: its Markdown spelling and the unescaped Alt text.
struct Link {
    markdown: String,
    alt: String,
    relative: String,
}

/// A certified Live Edit insertion: exact source range, replacement and caret.
struct LivePlan {
    range: std::ops::Range<usize>,
    replacement: String,
    caret: usize,
    revision: u64,
}

struct LiveRefusal {
    code: &'static str,
    message: String,
}

const LIVE_UNSAFE: &str = "Place the Live Edit caret in plain text, on an empty line or in an empty list item to insert images. No assets were written.";
const LIVE_PENDING: &str = "Finish or review the current Live Edit input before adding images. No assets were written.";

fn live_refusal(code: &'static str, message: &str) -> LiveRefusal {
    LiveRefusal {
        code,
        message: message.to_owned(),
    }
}

/// Validate the exact Live Edit source insertion point for `links` before any
/// asset is written. Uses the same Live Edit image planner as the Insert image
/// dialog (`live_image_reference`) and the embedded-object boundary checks of
/// explicit format patches.
fn plan_live_insertion(s: &State, links: &[Link]) -> Result<LivePlan, LiveRefusal> {
    use nomder_core::formatting::insert::{self, Destination, Error, Kind};
    let Some(d) = s.active_doc() else {
        return Err(live_refusal("no_document", "Open a Markdown document before adding images."));
    };
    if d.live_guarded() || d.live_cell_guarded() {
        return Err(live_refusal("pending_or_ime", LIVE_PENDING));
    }
    if d.live.as_ref().is_some_and(|l| l.cell.is_some()) {
        return Err(live_refusal(
            "table_cell",
            "Leave the table cell and place the caret in plain text to insert images in Live Edit. No assets were written.",
        ));
    }
    if !d.mapped_live_selection() {
        return Err(live_refusal("unmapped", LIVE_PENDING));
    }
    if d.live_code_selection() {
        return Err(live_refusal("code", LIVE_UNSAFE));
    }
    if s.active_modal().is_some()
        || s.history.workbench.open()
        || s.file_picker_is_open()
        || s.folders.trash_running
        || s.tab_rename.is_some()
        || s.history.naming.is_some()
        || s.tab_picker.is_open()
    {
        return Err(live_refusal(
            "dialog",
            "Close the open dialog before adding images. No assets were written.",
        ));
    }
    if d.disk_changed {
        return Err(live_refusal(
            "disk_changed",
            "Resolve this document's disk change before adding images. No assets were written.",
        ));
    }
    let editor = d.editor();
    if editor.has_extra_carets() {
        return Err(live_refusal("multi_caret", LIVE_UNSAFE));
    }
    let source = editor.text.as_str();
    let caret = [editor.anchor, editor.focus];
    let context = |e: Error| match e {
        Error::TooLarge => live_refusal(
            "too_large",
            "This document or selection is too large to insert images here. No assets were written.",
        ),
        _ => live_refusal("context", LIVE_UNSAFE),
    };
    let first = &links[0];
    let destination = Destination::parse(&first.relative).map_err(context)?;
    let plan = insert::live_image_reference(source, caret, &first.alt, &destination).map_err(context)?;
    let token = insert::reference(source, caret, Kind::Image, &first.alt, &destination)
        .map_err(context)?
        .replacement;
    let blank_slot = plan.replacement != token;
    let eol = if source.contains("\r\n") { "\r\n" } else { "\n" };
    let replacement = if blank_slot {
        // Keep the certified blank-block separators; each image gets its own
        // paragraph so Live Edit renders it as a native image.
        let joined = links
            .iter()
            .map(|l| l.markdown.as_str())
            .collect::<Vec<_>>()
            .join(&format!("{eol}{eol}"));
        if plan.replacement.contains(&token) {
            plan.replacement.replacen(&token, &joined, 1)
        } else {
            return Err(live_refusal("context", LIVE_UNSAFE));
        }
    } else if links.len() == 1 {
        first.markdown.clone()
    } else {
        links
            .iter()
            .map(|l| l.markdown.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let range = plan.range.clone();
    let live = d.live.as_ref().expect("mapped live selection");
    if !live
        .view
        .preserves_images_for_explicit_patch(source, range.clone(), &replacement)
        || !live
            .view
            .preserves_body_objects_for_explicit_patch(source, range.clone(), &replacement)
    {
        return Err(live_refusal(
            "embedded_boundary",
            "Inserting here would change an embedded image or formula boundary. Use Source; no assets were written.",
        ));
    }
    let caret_after = range.start + replacement.len();
    let mut probe = source.to_owned();
    probe.replace_range(range.clone(), &replacement);
    if !probe.is_char_boundary(caret_after) {
        return Err(live_refusal("boundary", LIVE_UNSAFE));
    }
    if blank_slot {
        let view = nomder_core::live_edit::Projection::parse(&probe)
            .map_err(|_| live_refusal("context", LIVE_UNSAFE))?;
        let displayed = view.to_display(caret_after);
        if view.source_selection(displayed, displayed).ok() != Some((caret_after, caret_after)) {
            return Err(live_refusal("caret", LIVE_UNSAFE));
        }
    }
    Ok(LivePlan {
        range,
        replacement,
        caret: caret_after,
        revision: editor.content_revision(),
    })
}

/// Apply a certified Live Edit insertion as one exact, undoable source
/// transaction, then re-project Live Edit.
fn apply_live_plan(s: &mut State, id: u64, plan: LivePlan, tx: &mut Tx) -> bool {
    let Some(doc) = s.docs.iter_mut().find(|d| d.id == id && d.editable()) else {
        return false;
    };
    let editor = doc.editor_mut();
    if editor.content_revision() != plan.revision {
        return false;
    }
    let before = editor.content_revision();
    let mut next = editor.text.clone();
    next.replace_range(plan.range.clone(), &plan.replacement);
    editor.undo_group(|edit| {
        edit.replace_text_recorded(next);
        edit.set_selection(plan.caret, plan.caret);
    });
    let changed = doc.editor().content_revision() != before;
    if changed {
        s.note_source_change(id, tx);
    }
    changed
}

#[derive(Clone, Copy)]
enum AssetOp {
    Drop,
    Paste,
}

impl AssetOp {
    fn code(self) -> &'static str {
        match self {
            Self::Drop => "drop",
            Self::Paste => "paste",
        }
    }
}

/// Content-free diagnostic for image file drops and clipboard image pastes.
fn asset_diag(
    s: &State,
    op: AssetOp,
    outcome: &'static str,
    reason: &'static str,
    images: usize,
    written: usize,
    started: std::time::Instant,
) {
    use crate::app_log::{Level, Value as V};
    let doc = s.active_doc();
    let mode = doc.map_or("none", |d| crate::op_log::mode_name(d.mode));
    crate::app_log::log(
        if matches!(outcome, "accepted") { Level::Info } else { Level::Warn },
        "image_assets",
        "insert",
        &[
            ("mode", V::Code(mode)),
            ("operation", V::Code(op.code())),
            ("outcome", V::Code(outcome)),
            ("reason", V::Code(reason)),
            ("images", V::Count(images as u64)),
            ("assets_written", V::Count(written as u64)),
            ("model", V::Count(doc.map_or(0, |d| d.editor().model_id()))),
            (
                "source_rev",
                V::Count(doc.map_or(0, |d| d.editor().content_revision())),
            ),
            (
                "elapsed_us",
                V::Count(started.elapsed().as_micros().min(u64::MAX as u128) as u64),
            ),
        ],
    );
}

fn count_assets(dir: &Path) -> usize {
    fs::read_dir(dir.join(ASSETS))
        .map(|rd| rd.filter_map(Result::ok).count())
        .unwrap_or(0)
}

enum Target {
    Ready { id: u64, dir: PathBuf },
    Refused(String),
}

fn target(s: &State) -> Target {
    let Some(d) = s.active_doc() else {
        return Target::Refused("Open a Markdown document before adding images.".into());
    };
    if !d.editable() {
        return Target::Refused("This large file is open read-only. Images were not added.".into());
    }
    // Live Edit is allowed: the exact source insertion point is certified by
    // `plan_live_insertion` before any asset file is written.
    let Some(dir) = d.path.as_deref().and_then(Path::parent) else {
        return Target::Refused(
            "Save this document first so images can be stored in an assets folder beside it."
                .into(),
        );
    };
    if !d.mode.editor() {
        return Target::Refused("Switch to Edit or Split mode to insert images.".into());
    }
    if d.editor().is_composing() {
        return Target::Refused("Finish the current text composition before adding images.".into());
    }
    if s.settings.is_open()
        || s.pending_close.is_some()
        || s.viewing_image.is_some()
        || s.viewing_diagram.is_some()
    {
        return Target::Refused("Close the open dialog before adding images.".into());
    }
    Target::Ready {
        id: d.id,
        dir: dir.to_path_buf(),
    }
}

fn insert_links(s: &mut State, id: u64, links: &[String], tx: &mut Tx) -> bool {
    if links.is_empty() {
        return false;
    }
    let Some(doc) = s.docs.iter_mut().find(|d| d.id == id && d.editable()) else {
        return false;
    };
    let text = links.join("\n");
    let editor = doc.editor_mut();
    let before = editor.content_revision();
    editor.undo_group(|edit| {
        edit.insert(&text);
    });
    let changed = doc.editor().content_revision() != before;
    if changed {
        s.note_source_change(id, tx);
    }
    changed
}

fn summary(inserted: usize, errors: &[String]) -> String {
    let mut msg = match inserted {
        0 => String::new(),
        1 => "Inserted 1 image from assets.".to_owned(),
        n => format!("Inserted {n} images from assets."),
    };
    if !errors.is_empty() {
        if !msg.is_empty() {
            msg.push(' ');
        }
        msg.push_str(&errors.join(" "));
    }
    msg
}

fn is_live(s: &State) -> bool {
    s.active_doc()
        .is_some_and(|d| d.mode == super::Mode::Live)
}

impl State {
    /// Root file-drop handler. Dropped images are saved beside the active document
    /// and linked; every other drop keeps the existing open-files behavior.
    pub(crate) fn drop_files(&mut self, files: &[PathBuf], tx: &mut Tx) {
        let started = std::time::Instant::now();
        let (images, others): (Vec<PathBuf>, Vec<PathBuf>) =
            files.iter().cloned().partition(|p| is_image_path(p));
        if images.is_empty() {
            self.open(files);
            self.reveal_active_tab(tx);
            return;
        }
        match target(self) {
            Target::Refused(reason) => {
                if !others.is_empty() {
                    self.open(&others);
                    self.reveal_active_tab(tx);
                }
                asset_diag(self, AssetOp::Drop, "refused", "target", images.len(), 0, started);
                self.status = reason;
            }
            Target::Ready { id, dir } if is_live(self) => {
                let before = count_assets(&dir);
                let mut links = Vec::new();
                let mut errors = Vec::new();
                let mut planned_sources: Vec<PathBuf> = Vec::new();
                for image in &images {
                    match planned_dropped_image(&dir, image) {

                        Ok(relative) => links.push(Link {
                            markdown: image_markdown(
                                &markdown_alt(&default_image_alt(image)),
                                &relative,
                            ),
                            alt: default_image_alt(image),
                            relative,
                        }),
                        Err(e) => errors.push(e),
                    }
                    if links.len() > planned_sources.len() {
                        planned_sources.push(image.clone());
                    }
                }
                if links.is_empty() {
                    asset_diag(self, AssetOp::Drop, "failed", "unreadable", images.len(), 0, started);
                    self.status = summary(0, &errors);
                    return;
                }
                // Certify the Live Edit insertion point before writing anything.
                let plan = match plan_live_insertion(self, &links) {
                    Ok(plan) => plan,
                    Err(refusal) => {
                        if !others.is_empty() {
                            self.open(&others);
                            self.reveal_active_tab(tx);
                        }
                        asset_diag(self, AssetOp::Drop, "refused", refusal.code, images.len(), 0, started);
                        self.status = refusal.message;
                        return;
                    }
                };
                let mut stored = Vec::new();
                for image in planned_sources.iter() {
                    match store_dropped_image(&dir, image) {
                        Ok(relative) => stored.push(Link {
                            markdown: image_markdown(
                                &markdown_alt(&default_image_alt(image)),
                                &relative,
                            ),
                            alt: default_image_alt(image),
                            relative,
                        }),
                        Err(e) => errors.push(e),
                    }
                }
                let written = count_assets(&dir).saturating_sub(before);
                let plan = if stored
                    .iter()
                    .map(|l| &l.relative)
                    .eq(links.iter().map(|l| &l.relative))
                {
                    Ok(plan)
                } else if stored.is_empty() {
                    Err(live_refusal("store_failed", ""))
                } else {
                    // The stored name differs from the planned one (rare race):
                    // certify the actual spelling before editing.
                    plan_live_insertion(self, &stored)
                };
                let inserted = match plan {
                    Ok(plan) if !stored.is_empty() => {
                        if apply_live_plan(self, id, plan, tx) {
                            stored.len()
                        } else {
                            0
                        }
                    }
                    _ => 0,
                };
                if !others.is_empty() {
                    self.open(&others);
                    self.reveal_active_tab(tx);
                }
                asset_diag(
                    self,
                    AssetOp::Drop,
                    if inserted > 0 { "accepted" } else { "failed" },
                    if inserted > 0 { "inserted" } else { "not_inserted" },
                    images.len(),
                    written,
                    started,
                );
                self.status = summary(inserted, &errors);
            }
            Target::Ready { id, dir } => {
                let before = count_assets(&dir);
                let mut links = Vec::new();
                let mut errors = Vec::new();
                for image in &images {
                    match store_dropped_image(&dir, image) {
                        Ok(relative) => links.push(image_markdown(
                            &markdown_alt(&default_image_alt(image)),
                            &relative,
                        )),
                        Err(e) => errors.push(e),
                    }
                }
                let inserted = if insert_links(self, id, &links, tx) {
                    links.len()
                } else {
                    0
                };
                if !others.is_empty() {
                    self.open(&others);
                    self.reveal_active_tab(tx);
                }
                let written = count_assets(&dir).saturating_sub(before);
                asset_diag(
                    self,
                    AssetOp::Drop,
                    if inserted > 0 { "accepted" } else { "failed" },
                    if inserted > 0 { "inserted" } else { "not_inserted" },
                    images.len(),
                    written,
                    started,
                );
                self.status = summary(inserted, &errors);
            }
        }
    }

    /// Editor paste hook. Returns `true` when the paste was an image paste that
    /// this handler dealt with; text pastes always fall through unchanged.
    pub(crate) fn paste_image(
        &mut self,
        id: u64,
        content: &rune::ClipboardContent,
        tx: &mut Tx,
    ) -> bool {
        let Some(image) = content.image() else {
            return false;
        };
        if !content.text().is_empty() || !content.files().is_empty() {
            return false;
        }
        if self.active_doc().is_none_or(|d| d.id != id) {
            return false;
        }
        let started = std::time::Instant::now();
        match target(self) {
            Target::Refused(reason) => {
                asset_diag(self, AssetOp::Paste, "refused", "target", 1, 0, started);
                self.status = reason;
            }
            Target::Ready { id, dir } if is_live(self) => {
                let before = count_assets(&dir);
                let planned = match planned_pasted_png(&dir, image.png()) {
                    Ok(relative) => relative,
                    Err(e) => {
                        asset_diag(self, AssetOp::Paste, "failed", "invalid_image", 1, 0, started);
                        self.status = e;
                        tx.focus("input", false);
                        return true;
                    }
                };
                let link = |relative: &str| Link {
                    markdown: image_markdown("", relative),
                    alt: String::new(),
                    relative: relative.to_owned(),
                };
                let plan = match plan_live_insertion(self, &[link(&planned)]) {
                    Ok(plan) => plan,
                    Err(refusal) => {
                        asset_diag(self, AssetOp::Paste, "refused", refusal.code, 1, 0, started);
                        self.status = refusal.message;
                        tx.focus("input", false);
                        return true;
                    }
                };
                match store_pasted_png(&dir, image.png()) {
                    Ok(relative) => {
                        let plan = if relative == planned {
                            Ok(plan)
                        } else {
                            plan_live_insertion(self, &[link(&relative)])
                        };
                        let inserted = plan.is_ok_and(|plan| apply_live_plan(self, id, plan, tx));
                        let written = count_assets(&dir).saturating_sub(before);
                        asset_diag(
                            self,
                            AssetOp::Paste,
                            if inserted { "accepted" } else { "failed" },
                            if inserted { "inserted" } else { "not_inserted" },
                            1,
                            written,
                            started,
                        );
                        self.status = summary(usize::from(inserted), &[]);
                    }
                    Err(e) => {
                        asset_diag(self, AssetOp::Paste, "failed", "store_failed", 1, 0, started);
                        self.status = e;
                    }
                }
            }
            Target::Ready { id, dir } => {
                let before = count_assets(&dir);
                match store_pasted_png(&dir, image.png()) {
                    Ok(relative) => {
                        let inserted = insert_links(self, id, &[image_markdown("", &relative)], tx);
                        let written = count_assets(&dir).saturating_sub(before);
                        asset_diag(
                            self,
                            AssetOp::Paste,
                            if inserted { "accepted" } else { "failed" },
                            if inserted { "inserted" } else { "not_inserted" },
                            1,
                            written,
                            started,
                        );
                        self.status = summary(usize::from(inserted), &[]);
                    }
                    Err(e) => {
                        asset_diag(self, AssetOp::Paste, "failed", "store_failed", 1, 0, started);
                        self.status = e;
                    }
                }
            }
        }
        tx.focus("input", false);
        true
    }
}

#[allow(dead_code)]
#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let p = std::env::temp_dir().join(format!(
                "nomder-assets-{}-{}",
                std::process::id(),
                SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            fs::create_dir(&p).unwrap();
            Self(p.canonicalize().unwrap())
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n-fake-png-bytes";

    #[test]
    fn sanitize_stem_replaces_unsafe_characters_and_keeps_spaces_and_unicode() {
        assert_eq!(sanitize_stem("my photo"), "my photo");
        assert_eq!(sanitize_stem("图片 1"), "图片 1");
        assert_eq!(sanitize_stem("a/b\\c:d?e#f(g)"), "a-b-c-d-e-f-g");
        assert_eq!(sanitize_stem("..."), "image");
        assert_eq!(sanitize_stem(""), "image");
        assert_eq!(sanitize_stem("  spaced  "), "spaced");
    }

    #[test]
    fn markdown_uses_angle_brackets_only_when_needed() {
        assert_eq!(image_markdown("", "assets/a.png"), "![](assets/a.png)");
        assert_eq!(
            image_markdown("", "assets/my photo.png"),
            "![](<assets/my photo.png>)"
        );
        assert_eq!(
            image_markdown(&markdown_alt("my photo"), "assets/my photo-0a1b2c3d.png"),
            "![my photo](<assets/my photo-0a1b2c3d.png>)"
        );
    }

    fn h(bytes: &[u8]) -> String {
        short_content_hash(bytes)
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn short_content_hash_is_first_eight_sha256_hex_chars() {
        // SHA-256("abc") = ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad
        assert_eq!(short_content_hash(b"abc"), "ba7816bf");
        assert_eq!(short_content_hash(b""), "e3b0c442");
    }

    #[test]
    fn dropped_images_get_content_hash_and_identical_bytes_are_reused() {
        let docs = Temp::new();
        let src = Temp::new();
        let a = src.0.join("Photo One.PNG");
        fs::write(&a, PNG).unwrap();
        let expected = format!("assets/Photo One-{}.png", h(PNG));
        assert_eq!(store_dropped_image(&docs.0, &a).unwrap(), expected);
        assert_eq!(store_dropped_image(&docs.0, &a).unwrap(), expected);
        assert_eq!(names(&docs.0.join("assets")), [format!("Photo One-{}.png", h(PNG))]);
        assert_eq!(fs::read(docs.0.join(&expected)).unwrap(), PNG);
    }

    #[test]
    fn same_named_images_with_different_content_get_distinct_hashed_names() {
        let docs = Temp::new();
        let a = Temp::new();
        let b = Temp::new();
        let pa = a.0.join("photo.png");
        let pb = b.0.join("photo.png");
        let (ba, bb) = (b"png-a".as_slice(), b"png-b".as_slice());
        fs::write(&pa, ba).unwrap();
        fs::write(&pb, bb).unwrap();
        let na = format!("photo-{}.png", h(ba));
        let nb = format!("photo-{}.png", h(bb));
        assert_ne!(na, nb);
        assert_eq!(store_dropped_image(&docs.0, &pa).unwrap(), format!("assets/{na}"));
        assert_eq!(store_dropped_image(&docs.0, &pb).unwrap(), format!("assets/{nb}"));
        let mut expected = vec![na.clone(), nb.clone()];
        expected.sort();
        assert_eq!(names(&docs.0.join("assets")), expected);
        assert_eq!(fs::read(docs.0.join("assets").join(&na)).unwrap(), ba);
        assert_eq!(fs::read(docs.0.join("assets").join(&nb)).unwrap(), bb);
    }

    #[test]
    fn existing_hashed_name_with_different_bytes_falls_back_to_suffix() {
        let docs = Temp::new();
        let src = Temp::new();
        let a = src.0.join("photo.png");
        fs::write(&a, PNG).unwrap();
        let dir = docs.0.join("assets");
        fs::create_dir(&dir).unwrap();
        let taken = format!("photo-{}.png", h(PNG));
        fs::write(dir.join(&taken), b"other-bytes").unwrap();
        assert_eq!(
            store_dropped_image(&docs.0, &a).unwrap(),
            format!("assets/photo-{}-1.png", h(PNG))
        );
        assert_eq!(fs::read(dir.join(&taken)).unwrap(), b"other-bytes");
        assert_eq!(fs::read(dir.join(format!("photo-{}-1.png", h(PNG)))).unwrap(), PNG);
        // Repeating reuses the -1 file instead of adding -2.
        assert_eq!(
            store_dropped_image(&docs.0, &a).unwrap(),
            format!("assets/photo-{}-1.png", h(PNG))
        );
        assert_eq!(names(&dir).len(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_at_hashed_name_is_not_reused_or_overwritten() {
        let docs = Temp::new();
        let src = Temp::new();
        let a = src.0.join("photo.png");
        fs::write(&a, PNG).unwrap();
        let dir = docs.0.join("assets");
        fs::create_dir(&dir).unwrap();
        let target = src.0.join("elsewhere.png");
        fs::write(&target, PNG).unwrap();
        let link = dir.join(format!("photo-{}.png", h(PNG)));
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert_eq!(
            store_dropped_image(&docs.0, &a).unwrap(),
            format!("assets/photo-{}-1.png", h(PNG))
        );
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
    }

    #[test]
    fn dropped_image_already_in_assets_is_reused() {
        let docs = Temp::new();
        fs::create_dir(docs.0.join("assets")).unwrap();
        let inside = docs.0.join("assets/logo.svg");
        fs::write(&inside, b"<svg/>").unwrap();
        assert_eq!(
            store_dropped_image(&docs.0, &inside).unwrap(),
            "assets/logo.svg"
        );
        assert_eq!(fs::read_dir(docs.0.join("assets")).unwrap().count(), 1);
    }

    #[test]
    fn unsupported_or_missing_sources_write_nothing() {
        let docs = Temp::new();
        let src = Temp::new();
        let bmp = src.0.join("old.bmp");
        fs::write(&bmp, b"BM").unwrap();
        assert!(store_dropped_image(&docs.0, &bmp).is_err());
        assert!(store_dropped_image(&docs.0, &src.0.join("missing.png")).is_err());
        assert!(!docs.0.join("assets").exists());
        fs::write(docs.0.join("assets"), b"file").unwrap();
        let png = src.0.join("x.png");
        fs::write(&png, PNG).unwrap();
        assert!(store_dropped_image(&docs.0, &png).is_err());
        assert_eq!(fs::read(docs.0.join("assets")).unwrap(), b"file");
    }

    #[test]
    fn pasted_png_uses_content_hash_and_deduplicates() {
        let docs = Temp::new();
        let expected = format!("assets/pasted-{}.png", h(PNG));
        assert_eq!(store_pasted_png(&docs.0, PNG).unwrap(), expected);
        assert_eq!(store_pasted_png(&docs.0, PNG).unwrap(), expected);
        assert_eq!(names(&docs.0.join("assets")), [format!("pasted-{}.png", h(PNG))]);
        assert!(store_pasted_png(&docs.0, b"not png").is_err());
    }

    #[test]
    fn planned_destination_matches_stored_hashed_name() {
        let docs = Temp::new();
        let src = Temp::new();
        let a = src.0.join("My Pic.png");
        fs::write(&a, PNG).unwrap();
        let planned = planned_asset_destination(&docs.0, &a).unwrap();
        assert_eq!(planned, format!("assets/My Pic-{}.png", h(PNG)));
        assert!(!docs.0.join("assets").exists(), "planning writes nothing");
        assert_eq!(store_dropped_image(&docs.0, &a).unwrap(), planned);
        // Already stored identical bytes: preview shows the reused file.
        assert_eq!(planned_asset_destination(&docs.0, &a).unwrap(), planned);
        // Simulated collision: preview shows the -1 fallback that Insert uses.
        let b = src.0.join("Other.png");
        let other = b"other-image".as_slice();
        fs::write(&b, other).unwrap();
        fs::write(docs.0.join(format!("assets/Other-{}.png", h(other))), b"zzz").unwrap();
        let planned_b = planned_asset_destination(&docs.0, &b).unwrap();
        assert_eq!(planned_b, format!("assets/Other-{}-1.png", h(other)));
        assert_eq!(store_dropped_image(&docs.0, &b).unwrap(), planned_b);
    }
    #[test]
    fn default_alt_text_uses_original_stem_and_drops_unsafe_characters() {
        assert_eq!(default_image_alt(Path::new("/x/Photo One.png")), "Photo One");
        assert_eq!(default_image_alt(Path::new("/x/diagram.PNG")), "diagram");
        assert_eq!(default_image_alt(Path::new("/x/图(片)#2.jpg")), "图(片)#2");
        assert_eq!(default_image_alt(Path::new("/x/[draft] v1.2.png")), "[draft] v1.2");
        assert_eq!(default_image_alt(Path::new("/x/a\tb\u{202e}c\nd.png")), "abcd");
        assert_eq!(default_image_alt(Path::new("/x/\t\u{2028}.png")), "");
        let long = format!("{}.png", "很长".repeat(400));
        let alt = default_image_alt(Path::new(&long));
        assert!(alt.len() <= 1024 && !alt.is_empty() && long.starts_with(&alt), "{}", alt.len());
        assert_eq!(markdown_alt("[draft] v1.2"), "\\[draft\\] v1\\.2");
        assert_eq!(markdown_alt("图片 1"), "图片 1");
    }
    #[test]
    fn portable_local_destination_rejects_fragment_percent_and_non_portable_names() {
        for good in ["assets/logo.svg", "assets/inside logo.png", "assets/a&copy;b.png", "图 片.png", "a(1).png"] {
            assert!(portable_local_destination(good), "rejected {good:?}");
        }
        for bad in ["assets/logo#1.png", "assets/100%.png", "assets/a?b.png", "assets/a:b.png", "../x.png", "assets/a\u{202e}b.png"] {
            assert!(!portable_local_destination(bad), "accepted {bad:?}");
        }
    }

    #[test]
    fn image_markdown_escapes_ampersands_in_destinations() {
        assert_eq!(image_markdown("", "assets/a&copy;b.png"), "![](assets/a\\&copy;b.png)");
        assert_eq!(image_markdown("x", "assets/a & b.png"), "![x](<assets/a \\& b.png>)");
    }

    #[test]
    fn dropped_asset_with_non_portable_name_is_copied_to_sanitized_hashed_name() {
        let docs = Temp::new();
        let dir = docs.0.join("assets");
        fs::create_dir(&dir).unwrap();
        for (name, bytes) in [("logo#1.png", PNG), ("100%.png", b"png-percent".as_slice()), ("a?b.png", b"png-question".as_slice())] {
            let inside = dir.join(name);
            fs::write(&inside, bytes).unwrap();
            let stem = sanitize_stem(name.rsplit_once('.').unwrap().0);
            let relative = store_dropped_image(&docs.0, &inside).unwrap();
            assert_eq!(relative, format!("assets/{}", candidate(&stem, &short_content_hash(bytes), "png", 0)), "{name}");
            assert!(portable_local_destination(&relative), "{relative}");
            assert_eq!(fs::read(docs.0.join(&relative)).unwrap(), bytes);
            assert_eq!(fs::read(&inside).unwrap(), bytes, "original asset kept");
            // Dropping again reuses the sanitized copy.
            assert_eq!(store_dropped_image(&docs.0, &inside).unwrap(), relative);
        }
        // Portable existing assets are still linked without copying.
        fs::write(dir.join("logo (1).png"), PNG).unwrap();
        assert_eq!(store_dropped_image(&docs.0, &dir.join("logo (1).png")).unwrap(), "assets/logo (1).png");
    }
}
