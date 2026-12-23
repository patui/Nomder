//! Save pasted clipboard images and dropped image files into a local `assets/`
//! folder beside the active document and insert relative Markdown image links.
//!
//! Files are only ever created (never overwritten) inside `<doc_dir>/assets/`.
//! Nothing here uploads or compresses images (see #1).
use super::State;
use nomder_core::files::{MAX_BYTES, linked_image_in};
use rune::Tx;
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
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

/// Markdown image syntax for a document-relative destination. Destinations with
/// spaces or parentheses use the angle-bracket form, which Nomder's preview resolves
/// literally (it does not percent-decode image sources).
pub(crate) fn image_markdown(relative: &str) -> String {
    if relative
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '(' | ')'))
    {
        format!("![](<{relative}>)")
    } else {
        format!("![]({relative})")
    }
}

/// `pasted-YYYYMMDD-HHMMSS` in UTC.
pub(crate) fn pasted_stem(now: SystemTime) -> String {
    let secs = now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "pasted-{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

fn candidate(stem: &str, ext: &str, n: u32) -> String {
    if n == 0 {
        format!("{stem}.{ext}")
    } else {
        format!("{stem}-{n}.{ext}")
    }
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

/// Create `assets/<stem>[-n].<ext>` without overwriting; returns the file name used.
fn store_new(dir: &Path, stem: &str, ext: &str, bytes: &[u8]) -> Result<String, String> {
    for n in 0..MAX_COLLISIONS {
        let name = candidate(stem, ext, n);
        match write_new(&dir.join(&name), bytes) {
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
    linked_image_in(doc_dir, &relative).map(|_| relative)
}

/// Validate an external image chosen in Insert image and return the destination
/// spelling to preview (`assets/<sanitized name>`). Nothing is written: the copy
/// happens only when the user confirms Insert.
pub(crate) fn planned_asset_destination(source: &Path) -> Result<String, &'static str> {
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
    let shown = format!("{ASSETS}/{}.{ext}", sanitize_stem(stem));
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

/// Save clipboard PNG bytes as `assets/pasted-<timestamp>[-n].png`.
pub(crate) fn store_pasted_png(
    doc_dir: &Path,
    png: &[u8],
    now: SystemTime,
) -> Result<String, String> {
    if png.len() as u64 > MAX_BYTES {
        return Err("The clipboard image is larger than 16 MiB.".into());
    }
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("The clipboard image is not a valid PNG.".into());
    }
    let dir = assets_dir(doc_dir)?;
    let name = store_new(&dir, &pasted_stem(now), "png", png)?;
    Ok(format!("{ASSETS}/{name}"))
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

impl State {
    /// Root file-drop handler. Dropped images are saved beside the active document
    /// and linked; every other drop keeps the existing open-files behavior.
    pub(crate) fn drop_files(&mut self, files: &[PathBuf], tx: &mut Tx) {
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
                self.status = reason;
            }
            Target::Ready { id, dir } => {
                let mut links = Vec::new();
                let mut errors = Vec::new();
                for image in &images {
                    match store_dropped_image(&dir, image) {
                        Ok(relative) => links.push(image_markdown(&relative)),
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
        match target(self) {
            Target::Refused(reason) => self.status = reason,
            Target::Ready { id, dir } => {
                match store_pasted_png(&dir, image.png(), SystemTime::now()) {
                    Ok(relative) => {
                        let inserted = insert_links(self, id, &[image_markdown(&relative)], tx);
                        self.status = summary(usize::from(inserted), &[]);
                    }
                    Err(e) => self.status = e,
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
        assert_eq!(image_markdown("assets/a.png"), "![](assets/a.png)");
        assert_eq!(
            image_markdown("assets/my photo.png"),
            "![](<assets/my photo.png>)"
        );
    }

    #[test]
    fn pasted_stem_formats_utc_timestamp() {
        assert_eq!(pasted_stem(UNIX_EPOCH), "pasted-19700101-000000");
        assert_eq!(
            pasted_stem(UNIX_EPOCH + std::time::Duration::from_secs(1_798_000_000)),
            {
                // 2026-12-23 04:26:40 UTC
                "pasted-20261223-042640".to_owned()
            }
        );
    }

    #[test]
    fn dropped_images_are_copied_with_collision_suffixes() {
        let docs = Temp::new();
        let src = Temp::new();
        let a = src.0.join("Photo One.PNG");
        fs::write(&a, PNG).unwrap();
        assert_eq!(
            store_dropped_image(&docs.0, &a).unwrap(),
            "assets/Photo One.png"
        );
        assert_eq!(
            store_dropped_image(&docs.0, &a).unwrap(),
            "assets/Photo One-1.png"
        );
        assert_eq!(
            store_dropped_image(&docs.0, &a).unwrap(),
            "assets/Photo One-2.png"
        );
        assert_eq!(
            fs::read(docs.0.join("assets/Photo One-2.png")).unwrap(),
            PNG
        );
        assert!(linked_image_in(&docs.0, "assets/Photo One-1.png").is_some());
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
    fn pasted_png_uses_timestamp_and_collision_suffix() {
        let docs = Temp::new();
        let now = UNIX_EPOCH + std::time::Duration::from_secs(1_798_000_000);
        assert_eq!(
            store_pasted_png(&docs.0, PNG, now).unwrap(),
            "assets/pasted-20261223-042640.png"
        );
        assert_eq!(
            store_pasted_png(&docs.0, PNG, now).unwrap(),
            "assets/pasted-20261223-042640-1.png"
        );
        assert!(store_pasted_png(&docs.0, b"not png", now).is_err());
    }
}
