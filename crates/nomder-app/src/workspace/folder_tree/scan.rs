//! One checked directory read. No recursive traversal, watches, or file contents.
use std::fs::{self, Metadata};
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};

pub(super) const MAX_ROWS: usize = 256;
const MAX_ENTRIES: usize = 4096;
const MAX_DEPTH: usize = 32;

pub(super) struct Entry {
    pub(super) path: PathBuf,
    pub(super) title: String,
    pub(super) dir: bool,
}

pub(super) struct Listing {
    pub(super) entries: Vec<Entry>,
    pub(super) limited: bool,
}

fn denied() -> io::Error {
    io::Error::new(ErrorKind::PermissionDenied, "The path is outside this folder or is a link.")
}

fn is_link(meta: &Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT includes directory junctions and mounts.
        if meta.file_attributes() & 0x0400 != 0 {
            return true;
        }
    }
    false
}

fn metadata(path: &Path) -> io::Result<Metadata> {
    let meta = fs::symlink_metadata(path)?;
    if is_link(&meta) { Err(denied()) } else { Ok(meta) }
}

pub(super) fn label(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

pub(super) fn select_root(path: &Path) -> io::Result<PathBuf> {
    if !path.is_absolute() || !metadata(path)?.is_dir() {
        return Err(denied());
    }
    let root = fs::canonicalize(path)?;
    if !metadata(&root)?.is_dir() {
        return Err(denied());
    }
    Ok(root)
}

/// Check again when expanding or opening, not just when the entry was first listed.
/// This is a navigation boundary, not a sandbox against a process replacing paths
/// concurrently. The app's ordinary file opener still owns actual file loading.
pub(super) fn checked(root: &Path, target: &Path, directory: bool) -> io::Result<PathBuf> {
    let relative = target.strip_prefix(root).map_err(|_| denied())?;
    if !metadata(root)?.is_dir() || fs::canonicalize(root)? != root {
        return Err(denied());
    }
    let mut current = root.to_owned();
    let mut segments = relative.components().peekable();
    if !directory && segments.peek().is_none() {
        return Err(denied());
    }
    let mut depth = 0;
    while let Some(segment) = segments.next() {
        depth += 1;
        let Component::Normal(segment) = segment else { return Err(denied()); };
        if depth > MAX_DEPTH || segment.to_str().is_some_and(|s| s.eq_ignore_ascii_case(".git")) {
            return Err(denied());
        }
        current.push(segment);
        let meta = metadata(&current)?;
        if if directory || segments.peek().is_some() { !meta.is_dir() } else { !meta.is_file() } {
            return Err(denied());
        }
    }
    let resolved = fs::canonicalize(&current)?;
    if resolved != current || !resolved.starts_with(root) {
        return Err(denied());
    }
    Ok(resolved)
}

pub(super) fn list(root: &Path, folder: &Path) -> io::Result<Listing> {
    let folder = checked(root, folder, true)?;
    let mut read = fs::read_dir(&folder)?;
    let mut entries = Vec::new();
    for entry in read.by_ref().take(MAX_ENTRIES) {
        let Ok(entry) = entry else { continue; };
        if entry.file_name().to_str().is_some_and(|s| s.eq_ignore_ascii_case(".git")) {
            continue;
        }
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue; };
        if kind.is_symlink()
            || !(kind.is_dir() || kind.is_file() && nomder_core::files::markdown_path(&path))
        {
            continue;
        }
        #[cfg(windows)]
        if metadata(&path).is_err() {
            continue;
        }
        entries.push(Entry { title: label(&path), path, dir: kind.is_dir() });
    }
    let limited = read.next().is_some() || entries.len() > MAX_ROWS;
    entries.sort_by_cached_key(|item| (!item.dir, item.title.to_lowercase(), item.path.clone()));
    entries.truncate(MAX_ROWS);
    // Catch a replacement found while listing; don't publish its children.
    checked(root, &folder, true)?;
    Ok(Listing { entries, limited })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!("nomder-scan-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
            fs::create_dir(&path).unwrap();
            Self(fs::canonicalize(path).unwrap())
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    #[test]
    fn each_list_reads_only_its_branch_and_files_match_the_existing_opener() {
        let base = Fixture::new();
        let root = base.0.join("notes");
        fs::create_dir_all(root.join("child/deeper")).unwrap();
        fs::create_dir(root.join(".git")).unwrap();
        for p in ["10.md", "alpha.txt", "skip.zip", "child/local.markdown", "child/deeper/later.md"] {
            fs::write(root.join(p), b"test").unwrap();
        }
        let root = select_root(&root).unwrap();
        let top = list(&root, &root).unwrap();
        assert_eq!(top.entries.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(), ["child", "10.md", "alpha.txt"]);
        assert!(!top.limited);
        let sub = list(&root, &root.join("child")).unwrap();
        assert_eq!(sub.entries.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(), ["deeper", "local.markdown"]);
        // Joining onto a verbatim Windows root (`\\?\C:\...`) normalizes
        // `..` away, so build the path by literal concatenation and prove the
        // parent segment is really present before the production check.
        let mut escaped = root.as_os_str().to_os_string();
        escaped.push(std::path::MAIN_SEPARATOR_STR);
        escaped.push("../notes/10.md");
        let escaped = PathBuf::from(escaped);
        assert!(
            escaped.components().any(|c| c == Component::ParentDir),
            "fixture lost its parent segment: {}",
            escaped.display()
        );
        assert!(checked(&root, &escaped, false).is_err());
        assert!(checked(&root, &root.join("10.md"), false).is_ok());
        assert!(checked(&root, &base.0, true).is_err());
    }

    #[test]
    fn per_directory_row_limit_is_explicit() {
        let base = Fixture::new();
        for number in 0..(MAX_ROWS + 5) {
            fs::write(base.0.join(format!("note-{number:04}.md")), b"").unwrap();
        }
        let list = list(&base.0, &base.0).unwrap();
        assert!(list.limited);
        assert_eq!(list.entries.len(), MAX_ROWS);
        assert_eq!(list.entries.last().unwrap().title, "note-0255.md");
    }

    #[cfg(unix)]
    #[test]
    fn skips_links_and_rejects_replacements_even_when_the_destination_is_inside() {
        use std::os::unix::fs::symlink;
        let base = Fixture::new();
        let root = base.0.join("root");
        fs::create_dir_all(root.join("branch")).unwrap();
        fs::create_dir(base.0.join("outside")).unwrap();
        fs::write(root.join("still-here.md"), b"inside").unwrap();
        fs::write(root.join("list-first.md"), b"original").unwrap();
        fs::write(base.0.join("outside/private.md"), b"outside").unwrap();
        symlink(base.0.join("outside"), root.join("alias")).unwrap();
        symlink(base.0.join("outside/private.md"), root.join("alias.md")).unwrap();
        assert!(select_root(&root.join("alias")).is_err());
        let top = list(&root, &root).unwrap();
        assert!(!top.entries.iter().any(|e| e.title.starts_with("alias")));
        assert!(top.entries.iter().any(|e| e.title == "list-first.md"));
        fs::remove_file(root.join("list-first.md")).unwrap();
        symlink(root.join("still-here.md"), root.join("list-first.md")).unwrap();
        assert!(checked(&root, &root.join("list-first.md"), false).is_err());
        fs::remove_dir(root.join("branch")).unwrap();
        symlink(base.0.join("outside"), root.join("branch")).unwrap();
        assert!(list(&root, &root.join("branch")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn two_invalid_utf8_names_keep_distinct_native_paths() {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;
        let base = Fixture::new();
        let a = base.0.join(OsString::from_vec(b"note-\xfe.md".to_vec()));
        let b = base.0.join(OsString::from_vec(b"note-\xff.md".to_vec()));
        fs::write(&a, b"a").unwrap();
        fs::write(&b, b"b").unwrap();
        let rows = list(&base.0, &base.0).unwrap().entries;
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].title, rows[1].title);
        assert_ne!(rows[0].path, rows[1].path);
        for row in rows { assert_eq!(checked(&base.0, &row.path, false).unwrap(), row.path); }
    }
}
