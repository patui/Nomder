//! Rename one regular local file without overwriting a destination, without
//! saving an editor buffer, and checking the source identity before committing.
use std::{
    fs::{self, File},
    io::{self, Read, Seek},
    path::{Path, PathBuf},
    time::SystemTime,
};

pub(super) struct Source {
    pub(super) path: PathBuf,
    file: File, // keep the original object alive; inode/file IDs cannot be recycled
    stamp: (u64, Option<SystemTime>),
    id: (u64, u64),
}
fn changed() -> io::Error {
    io::Error::other("The file changed outside Nomder. Reopen Rename after reviewing the file.")
}
fn invalid(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, s.to_owned())
}
fn regular(p: &Path) -> io::Result<()> {
    if !fs::symlink_metadata(p)?.file_type().is_file() {
        return Err(invalid(
            "Rename requires a regular file, not a directory or link.",
        ));
    }
    Ok(())
}
impl Source {
    pub(super) fn physical_id(&self)->(u64,u64){self.id}
    pub(super) fn begin(path: &Path) -> io::Result<Self> {
        regular(path)?;
        let file = File::open(path)?;
        let meta = file.metadata()?;
        let id = identity(&file)?;
        Ok(Self {
            path: path.to_owned(),
            file,
            stamp: (meta.len(), meta.modified().ok()),
            id,
        })
    }

    pub(super) fn destination(&self, name: &str) -> io::Result<PathBuf> {
        // A basename only. Use the same portable rules for Windows and Unix;
        // Windows silently trims trailing dots/spaces or interprets device names.
        if name.trim().is_empty()
            || name.ends_with([' ', '.'])
            || name
                .chars()
                .any(|c| c.is_control() || "/\\:*?\"<>|".contains(c))
        {
            return Err(invalid(
                "Enter a filename only, without separators or reserved characters.",
            ));
        }
        let stem = name
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end()
            .to_ascii_uppercase();
        if matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || ["COM", "LPT"].iter().any(|s| {
            stem.strip_prefix(s).is_some_and(|n| {
                ["1", "2", "3", "4", "5", "6", "7", "8", "9", "¹", "²", "³"].contains(&n)
            })
        }) {
            return Err(invalid("This filename is reserved by Windows."));
        }
        let dir = self
            .path
            .parent()
            .ok_or_else(|| invalid("No parent directory."))?;
        Ok(dir.join(name))
    }

    pub(super) fn commit(&mut self, name: &str, saved: &str, bom: bool) -> io::Result<PathBuf> {
        let dest = self.destination(name)?;
        regular(&self.path)?;
        // Detect external edits, replacement or moving away the source while
        // the rename UI was open. Never substitute the dirty editor buffer.
        let meta = self.file.metadata()?;
        let length = saved.len() + if bom { 3 } else { 0 };
        if self.stamp != (meta.len(), meta.modified().ok()) || meta.len() != length as u64 {
            return Err(changed());
        }
        self.file.rewind()?;
        let expected = (if bom { &b"\xEF\xBB\xBF"[..] } else { &[][..] })
            .iter()
            .chain(saved.as_bytes().iter());
        let mut expected = expected.copied();
        let mut buf = [0; 8192];
        loop {
            let n = self.file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            if !buf[..n].iter().all(|&b| expected.next() == Some(b)) {
                return Err(changed());
            }
        }
        if expected.next().is_some() {
            return Err(changed());
        }
        let live = for_move(&self.path)?;
        if identity(&live)? != self.id {
            return Err(changed());
        }
        if dest != self.path {
            apply_move(&live, &self.path, &dest)?;
        }
        Ok(dest)
    }
}

/// Observe the current path using the same platform file identity as the verified no-overwrite operation.
pub(super) fn observed(path:&Path,expected:(u64,u64),baseline:&[u8])->io::Result<bool>{
    let meta=match fs::symlink_metadata(path){Ok(m)=>m,Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(false),Err(e)=>return Err(e)};
    if !meta.is_file() || meta.len()!=baseline.len() as u64{return Ok(false)}
    let mut f=File::open(path)?;
    if identity(&f)?!=expected{return Ok(false)}
    let mut buf=[0u8;16384];let mut pos=0;
    loop{let n=f.read(&mut buf)?;if n==0{break}let Some(expected)=baseline.get(pos..pos+n)else{return Ok(false)};if expected!=&buf[..n]{return Ok(false)}pos+=n;}
    // Check the name still refers to the same regular object after reading.
    if pos!=baseline.len(){return Ok(false)}regular(path)?;Ok(identity(&File::open(path)?)?==expected)
}
#[cfg(unix)]
fn identity(f: &File) -> io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let m = f.metadata()?;
    Ok((m.dev(), m.ino()))
}

#[cfg(not(windows))]
fn for_move(p: &Path) -> io::Result<File> {
    File::open(p)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn apply_move(_: &File, old: &Path, new: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    // Linux's RENAME_NOREPLACE and macOS's RENAME_EXCL both refuse collisions
    // in the rename operation itself, including a newly created destination.
    renameat_with(CWD, old, CWD, new, RenameFlags::NOREPLACE).map_err(Into::into)
}

#[cfg(windows)]
use nomder_platform::file_rename::{for_move, identity, move_no_replace as apply_move};

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn apply_move(_: &File, _: &Path, _: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Safe no-overwrite rename is not available on this platform.",
    ))
}
#[cfg(not(any(unix, windows)))]
fn identity(_: &File) -> io::Result<(u64, u64)> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Rename requires file identity support.",
    ))
}
#[cfg(all(test, any(target_os = "linux", windows)))]
mod fs_regressions {
    use super::Source;
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let p = std::env::temp_dir().join(format!(
                "nomder-rename-safe-{}-{}",
                std::process::id(),
                SEQ.fetch_add(1, Ordering::SeqCst)
            ));
            fs::create_dir(&p).unwrap();
            Self(p)
        }
        fn source(&self, name: &str, bytes: &[u8]) -> Source {
            let p = self.0.join(name);
            fs::write(&p, bytes).unwrap();
            Source::begin(&p).unwrap()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn unicode_bom_roundtrip_preserves_content() {
        let dir = Fixture::new();
        let mut s = dir.source("旧名.md", b"\xef\xbb\xbfbody");
        let new = s.commit("新名.md", "body", true).unwrap();
        assert!(!s.path.exists());
        assert_eq!(fs::read(new).unwrap(), b"\xef\xbb\xbfbody");
    }
    #[test]
    fn existing_destination_unchanged_for_casefold_or_race() {
        let dir = Fixture::new();
        let mut s = dir.source("original.md", b"original");
        let target = dir.0.join("occupied.md");
        fs::write(&target, b"other").unwrap();
        assert!(s.commit("occupied.md", "original", false).is_err());
        assert_eq!(fs::read(target).unwrap(), b"other");
        assert_eq!(fs::read(&s.path).unwrap(), b"original");
    }
    #[test]
    fn source_moved_after_dialog_fails_without_moving_new_object() {
        let dir = Fixture::new();
        let mut s = dir.source("open.md", b"aaa");
        fs::rename(&s.path, dir.0.join("moved.md")).unwrap();
        assert!(s.commit("rename.md", "aaa", false).is_err());
        assert!(!dir.0.join("rename.md").exists());
        fs::write(&s.path, b"aaa").unwrap();
        assert!(s.commit("rename.md", "aaa", false).is_err());
        assert!(s.path.exists());
        assert!(!dir.0.join("rename.md").exists());
    }
    #[test]
    fn external_changes_or_old_baseline_do_not_move_anything() {
        let dir = Fixture::new();
        let mut s = dir.source("open.md", b"old");
        assert!(s.commit("new.md", "wrong", false).is_err());
        fs::write(&s.path, b"new").unwrap();
        assert!(s.commit("new.md", "old", false).is_err());
        assert_eq!(fs::read(&s.path).unwrap(), b"new");
        assert!(!dir.0.join("new.md").exists());
    }
    #[test]
    fn path_reserved_names_and_case_unchanged_noop() {
        let dir = Fixture::new();
        let mut s = dir.source("same.md", b"bytes");
        for name in [
            "../x.md",
            "a\\b.md",
            "./x.md",
            "",
            "..",
            ".",
            "a.md:ads",
            "COM1.md",
            "NUL.md",
            "a.md ",
            "a.md.",
            "conin$.md",
            "com¹.md",
        ] {
            assert!(s.commit(name, "bytes", false).is_err(), "{name}");
        }
        assert_eq!(s.commit("same.md", "bytes", false).unwrap(), s.path);
        assert!(s.path.exists());
    }
    #[cfg(unix)]
    #[test]
    fn symbolic_link_dest_and_source_do_not_overwrite_referent() {
        use std::os::unix::fs::symlink;
        let dir = Fixture::new();
        let mut s = dir.source("a.md", b"file");
        let target = dir.0.join("real.md");
        fs::write(&target, b"real").unwrap();
        let link = dir.0.join("link.md");
        symlink(&target, &link).unwrap();
        assert!(Source::begin(&link).is_err());
        assert!(s.commit("link.md", "file", false).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"real");
        fs::rename(&s.path, dir.0.join("old.md")).unwrap();
        symlink(&target, &s.path).unwrap();
        assert!(s.commit("b.md", "file", false).is_err());
        assert!(!dir.0.join("b.md").exists());
    }
}
