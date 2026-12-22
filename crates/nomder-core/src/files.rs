use std::{
    fs,
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::SystemTime,
};

pub const MAX_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_READING_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug)]
pub struct Disk {
    pub first_page: Option<crate::disk_pages::Page>,
    pub source: Option<crate::disk_pages::Source>,
    pub text: String,
    pub bom: bool,
    pub modified: Option<SystemTime>,
    pub len: u64,
}
pub fn read_disk(path: &Path) -> Result<Disk, String> {
    read_limited(path, MAX_BYTES)
}

/// Read a workspace document, including the bounded read-only tier. The
/// editor/save baseline deliberately still uses the smaller read_disk limit.
pub fn read_document(path: &Path) -> Result<Disk, String> {
    let source = crate::disk_pages::Source::open(path)?;
    if source.len() <= MAX_BYTES { return read_disk(path); }
    let (page, text) = source.first()?;
    Ok(Disk { len: source.len(), modified: source.modified(), bom: source.bom(), text,
        first_page: Some(page), source: Some(source) })
}

fn read_limited(path: &Path, limit: u64) -> Result<Disk, String> {
    let too_large = || format!("Document exceeds {} MiB", limit / (1024 * 1024));
    if !fs::metadata(path).map_err(|e| e.to_string())?.is_file() {
        return Err("Not a regular file".into());
    }
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("Not a regular file".into());
    }
    if meta.len() > limit {
        return Err(too_large());
    }
    let mut raw = Vec::with_capacity(meta.len() as usize);
    file.take(limit + 1)
        .read_to_end(&mut raw)
        .map_err(|e| e.to_string())?;
    if raw.len() as u64 > limit {
        return Err(too_large());
    }
    let len = raw.len() as u64;
    let mut text =
        String::from_utf8(raw).map_err(|_| "Only UTF-8 Markdown is supported".to_owned())?;
    let bom = text.starts_with('\u{feff}');
    if bom {
        text.drain(..3);
    }
    Ok(Disk {
        source: None,
        first_page: None,
        text,
        bom,
        modified: meta.modified().ok(),
        len,
    })
}

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);
pub(crate) fn replace(
    path: &Path,
    data: &[u8],
    create: bool,
    check: impl Fn() -> Result<(), String>,
) -> Result<(), String> {
    replace_with(path, data, create, check)
}

fn replace_with<E: From<String>>(
    path: &Path,
    data: &[u8],
    create: bool,
    check: impl Fn() -> Result<(), E>,
) -> Result<(), E> {
    let parent = path.parent().ok_or_else(|| E::from("Missing parent directory".into()))?;
    let target = parent.join(format!(
        ".nomder-{}-{}.tmp",
        std::process::id(),
        TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&target)
        .map_err(|e| E::from(e.to_string()))?;
    let written = (|| {
        file.write_all(data)?;
        if let Ok(meta) = fs::metadata(path) {
            file.set_permissions(meta.permissions())?;
        }
        file.sync_all()
    })();
    drop(file);
    let result = written
        .map_err(|e| E::from(e.to_string()))
        .and_then(|_| check())
        .and_then(|_| {
            if create {
                // Publish a fully written file without clobbering a destination
                // another process may have created since the initial check.
                fs::hard_link(&target, path)
            } else {
                fs::rename(&target, path)
            }
            .map_err(|e| E::from(e.to_string()))
        });
    if create || result.is_err() {
        let _ = fs::remove_file(&target);
    }
    // The file contents were synced before replace; sync the parent directory
    // entry as well where that is supported, before clearing a recovery journal.
    #[cfg(unix)]
    if result.is_ok() {
        fs::File::open(parent)
            .and_then(|dir| dir.sync_all())
            .map_err(|e| E::from(format!("File was written, but the directory could not be synced: {e}")))?;
    }
    result
}

/// Canonical destination, even when the file has not been created yet.
pub fn canonical_destination(path: &Path) -> Result<PathBuf, String> {
    if path.try_exists().map_err(|e| e.to_string())? {
        return fs::canonicalize(path).map_err(|e| e.to_string());
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = fs::canonicalize(parent).map_err(|e| e.to_string())?;
    Ok(parent.join(path.file_name().ok_or("Missing file name")?))
}

pub const MARKDOWN_EXTENSIONS: [&str; 4] = ["md", "markdown", "mdown", "txt"];

/// Only accept known Markdown and plain-text extensions.
pub fn markdown_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            MARKDOWN_EXTENSIONS
                .iter()
                .any(|supported| extension.eq_ignore_ascii_case(supported))
        })
}

#[derive(Debug, PartialEq, Eq)]
pub enum SaveError {
    SourceChanged,
    SourceUnavailable,
    Other(String),
}

impl SaveError {
    pub fn protects_source(&self) -> bool {
        matches!(self, Self::SourceChanged | Self::SourceUnavailable)
    }
}

impl From<String> for SaveError {
    fn from(error: String) -> Self { Self::Other(error) }
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::SourceChanged => "File changed on disk. Use Save As to keep your edits.",
            Self::SourceUnavailable => "Cannot verify original file. Use Save As to keep your edits.",
            Self::Other(message) => message,
        })
    }
}

/// Check the file against the loaded revision before atomically replacing it.
/// A None baseline means Save As: refuse to replace an existing destination.
pub fn save_disk(
    path: &Path,
    text: &str,
    bom: bool,
    baseline: Option<(&str, bool)>,
) -> Result<(Option<SystemTime>, u64), String> {
    save_disk_classified(path, text, bom, baseline).map_err(|e| e.to_string())
}

/// Preserve a mismatch even if the source returns to the baseline before the
/// watcher can observe it. Existing I/O, size and destination errors differ.
pub fn save_disk_classified(
    path: &Path,
    text: &str,
    bom: bool,
    baseline: Option<(&str, bool)>,
) -> Result<(Option<SystemTime>, u64), SaveError> {
    let check = || {
        if let Some((previous, previous_bom)) = baseline {
            let disk = read_disk(path).map_err(|_| SaveError::SourceUnavailable)?;
            if disk.text != previous || disk.bom != previous_bom {
                return Err(SaveError::SourceChanged);
            }
        } else if path.try_exists().map_err(|e| e.to_string())? {
            return Err("Choose a new filename. Save As won't overwrite another file.".to_owned().into());
        }
        Ok(())
    };
    let len = text.len().saturating_add(if bom { 3 } else { 0 });
    if len as u64 > MAX_BYTES {
        return Err("Document exceeds 16 MiB".to_owned().into());
    }
    check()?;
    let mut data = Vec::with_capacity(len);
    if bom {
        data.extend_from_slice(b"\xef\xbb\xbf");
    }
    data.extend_from_slice(text.as_bytes());
    replace_with(path, &data, baseline.is_none(), check)?;
    Ok((
        fs::metadata(path).ok().and_then(|m| m.modified().ok()),
        len as u64,
    ))
}

/// Resolve local Markdown images without pulling files from outside the document
/// directory or fetching remote URLs. The canonical fence also rejects escaping symlinks.
pub fn linked_image_in(directory: &Path, source: &str) -> Option<PathBuf> {
    let relative = Path::new(source);
    if relative.is_absolute()
        || source.contains("://")
        || relative.components().any(|c| {
            matches!(
                c,
                Component::Prefix(_) | Component::RootDir | Component::ParentDir
            )
        })
    {
        return None;
    }
    let path = directory.join(relative).canonicalize().ok()?;
    if !path.starts_with(directory)
        || !matches!(
            path.extension()
                .and_then(|x| x.to_str())
                .map(str::to_ascii_lowercase)
                .as_deref(),
            Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "svg")
        )
        || !fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= MAX_BYTES)
    {
        return None;
    }
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "nomder-core-test-{}-{}",
                std::process::id(),
                TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path.canonicalize().unwrap())
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn create_never_clobbers_a_target_created_after_the_final_check() {
        let f = Fixture::new();
        let path = f.0.join("new.md");
        let result = replace(&path, b"local edits", true, || {
            fs::write(&path, b"competitor").map_err(|e| e.to_string())?;
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&path).unwrap(), b"competitor");
        assert_eq!(fs::read_dir(&f.0).unwrap().count(), 1);
    }

    #[test]
    fn save_requires_the_loaded_baseline() {
        let fixture = Fixture::new();
        let p = fixture.0.join("draft.md");
        save_disk(&p, "初版\r\n", true, None).unwrap();
        let first = read_disk(&p).unwrap();
        assert!(first.bom);
        assert_eq!(first.text, "初版\r\n");
        assert!(save_disk(&p, "unexpected overwrite", true, None).is_err());
        assert!(save_disk(&p, "unexpected overwrite", true, Some(("wrong", true))).is_err());
        assert_eq!(read_disk(&p).unwrap().text, first.text);
        save_disk(&p, "编辑后", true, Some((&first.text, first.bom))).unwrap();
        assert_eq!(read_disk(&p).unwrap().text, "编辑后");
        assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 1);
    }

    #[test]
    fn image_paths_cannot_escape_document_folder() {
        let fixture = Fixture::new();
        let dir = fixture.0.join("doc");
        fs::create_dir(&dir).unwrap();
        let inside = dir.join("inside.svg");
        let outside = fixture.0.join("outside.svg");
        fs::write(&inside, "<svg/>").unwrap();
        fs::write(&outside, "<svg/>").unwrap();
        assert_eq!(linked_image_in(&dir, "inside.svg"), Some(inside.clone()));
        assert!(linked_image_in(&dir, "../outside.svg").is_none());
        assert!(linked_image_in(&dir, &inside.to_string_lossy()).is_none());
        assert!(linked_image_in(&dir, "https://example.org/remote.svg").is_none());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, dir.join("alias.svg")).unwrap();
            assert!(linked_image_in(&dir, "alias.svg").is_none());
        }
    }
}
