//! Explicit create in the selected local folder; never truncate/overwrite.
//! The dialog captures physical directory identities and retains their handles.
//! Reopen a no-link ancestor chain before performing the single creation.
use std::{fs::File, io, path::{Component, Path, PathBuf}};

pub(super) struct Ticket {
    root: PathBuf,
    parent: PathBuf,
    root_handle: File,
    parent_handle: File,
}
fn invalid(message: &str) -> io::Error { io::Error::new(io::ErrorKind::InvalidInput, message) }
fn changed() -> io::Error { io::Error::other("The selected folder moved or changed. Cancel and choose the folder again.") }

pub(super) fn name(raw: &str, dir: bool) -> io::Result<String> {
    let mut name = raw.to_owned();
    if name.trim().is_empty() || name.ends_with([' ', '.']) || name.starts_with(' ')
        || name.chars().any(|c| c.is_control() || "/\\:*?\"<>|".contains(c))
        || name.eq_ignore_ascii_case(".git") || !matches!(Path::new(&name).components().next(), Some(Component::Normal(_)))
        || Path::new(&name).components().count() != 1 {
        return Err(invalid("Enter a single file or folder name without separators or reserved characters."));
    }
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || ["COM", "LPT"].iter().any(|p| stem.strip_prefix(p).is_some_and(|n|
            ["1","2","3","4","5","6","7","8","9","¹","²","³"].contains(&n))) {
        return Err(invalid("This name is reserved by Windows."));
    }
    if !dir {
        if Path::new(&name).extension().is_none() { name.push_str(".md"); }
        if !Path::new(&name).extension().and_then(|e| e.to_str())
            .is_some_and(|e| ["md","markdown","mdown"].iter().any(|m| e.eq_ignore_ascii_case(m))) {
            return Err(invalid("Use a Markdown filename (.md, .markdown or .mdown)."));
        }
    }
    if name.len() > 255 || name.encode_utf16().count() > 255 { return Err(invalid("The name is too long.")); }
    Ok(name)
}

impl Ticket {
    pub(super) fn capture(root: PathBuf, parent: PathBuf) -> io::Result<Self> {
        super::scan::checked(&root, &parent, true)?;
        let root_handle = chain(&root, false)?.pop().ok_or_else(changed)?;
        let parent_handle = chain(&parent, false)?.pop().ok_or_else(changed)?;
        Ok(Self { root, parent, root_handle, parent_handle })
    }

    pub(super) fn create(&self, name: &str, directory: bool) -> io::Result<PathBuf> {
        let name = self::name(name, directory)?;
        // Capture both chains at confirmation. Keep the verified handles alive
        // through creation; no redirect to a substitute directory or symlink.
        let root = chain(&self.root, true)?;
        let parent = chain(&self.parent, true)?;
        let root_end = root.last().ok_or_else(changed)?;
        let parent_end = parent.last().ok_or_else(changed)?;
        if identity(root_end)? != identity(&self.root_handle)? ||
            identity(parent_end)? != identity(&self.parent_handle)? { return Err(changed()); }
        let destination = self.parent.join(&name);
        create_new(parent_end, &destination, &name, directory)?;
        Ok(destination)
    }
}

#[cfg(unix)]
fn chain(path: &Path, _: bool) -> io::Result<Vec<File>> {
    use rustix::fs::{open, openat, Mode, OFlags};
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut components = path.components();
    if components.next() != Some(Component::RootDir) { return Err(changed()); }
    let mut handles = vec![File::from(open("/", flags, Mode::empty())?)];
    for component in components {
        let Component::Normal(name) = component else { return Err(changed()); };
        let next = openat(handles.last().ok_or_else(changed)?, name, flags, Mode::empty())?;
        handles.push(File::from(next));
    }
    Ok(handles)
}
#[cfg(unix)]
fn identity(file: &File) -> io::Result<(u64,u64)> {
    use std::os::unix::fs::MetadataExt;
    let m = file.metadata()?;
    Ok((m.dev(),m.ino()))
}
#[cfg(unix)]
fn create_new(parent: &File, _: &Path, name: &str, dir: bool) -> io::Result<()> {
    use rustix::fs::{mkdirat, openat, Mode, OFlags};
    if dir { mkdirat(parent,name,Mode::from_raw_mode(0o755))?; }
    else { let _file = openat(parent,name,OFlags::WRONLY|OFlags::CREATE|OFlags::EXCL|OFlags::NOFOLLOW|OFlags::CLOEXEC,Mode::from_raw_mode(0o644))?; }
    Ok(())
}

#[cfg(windows)]
fn chain(path: &Path, locked: bool) -> io::Result<Vec<File>> {
    use std::os::windows::fs::{OpenOptionsExt, MetadataExt};
    use std::fs::OpenOptions;
    if !path.is_absolute() { return Err(changed()); }
    let mut paths: Vec<_> = path.ancestors().filter(|p| p.has_root()).collect();
    paths.reverse();
    let mut handles = Vec::new();
    for ancestor in paths {
        let f = OpenOptions::new().access_mode(0x80) // FILE_READ_ATTRIBUTES
            .share_mode(if locked { 0x1 } else { 0x7 }) // allow read only during creation
            .custom_flags(0x02000000 | 0x00200000) // BACKUP_SEMANTICS, OPEN_REPARSE_POINT
            .open(ancestor)?;
        let meta = f.metadata()?;
        if !meta.is_dir() || meta.file_attributes() & 0x400 != 0 { return Err(changed()); }
        handles.push(f);
    }
    Ok(handles)
}
#[cfg(windows)]
fn identity(file: &File) -> io::Result<(u64,u64)> { nomder_platform::file_rename::identity(file) }
#[cfg(windows)]
fn create_new(_: &File, dest: &Path, _: &str, dir: bool) -> io::Result<()> {
    if dir { std::fs::create_dir(dest) } else { std::fs::OpenOptions::new().write(true).create_new(true).open(dest).map(drop) }
}

#[cfg(not(any(unix,windows)))]
fn chain(_: &Path, _: bool) -> io::Result<Vec<File>> { Err(io::Error::other("Safe folder creation is unavailable on this platform.")) }
#[cfg(not(any(unix,windows)))]
fn identity(_: &File) -> io::Result<(u64,u64)> { Err(changed()) }
#[cfg(not(any(unix,windows)))]
fn create_new(_: &File, _: &Path, _: &str, _: bool) -> io::Result<()> { Err(changed()) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portable_names_and_suffix() {
        for bad in ["", "..", "a/b", "a\\b", "COM¹", "LPT9.md", "a.", "a ", "a:stream", ".git", "CON", "a.log"] {
            assert!(name(bad,false).is_err(),"{bad:?}");
        }
        assert_eq!(name("设计",false).unwrap(),"设计.md");
        assert_eq!(name("Notes.MARKDOWN",false).unwrap(),"Notes.MARKDOWN");
        assert_eq!(name("Folder",true).unwrap(),"Folder");
    }
    #[cfg(unix)]
    #[test]
    fn no_replace_and_ancestor_replacement() {
        use std::os::unix::fs::symlink;
        let base=std::env::temp_dir().join(format!("nomder-create-safe-{}",std::process::id()));
        std::fs::create_dir(&base).unwrap();
        let root=base.join("root");let child=root.join("docs");let outside=base.join("outside");
        std::fs::create_dir_all(&child).unwrap();std::fs::create_dir(&outside).unwrap();
        let ticket=Ticket::capture(root.clone(),child.clone()).unwrap();
        assert_eq!(ticket.create("new",false).unwrap(),child.join("new.md"));
        std::fs::write(child.join("new.md"),b"safe").unwrap();
        assert!(ticket.create("new",false).is_err());
        assert_eq!(std::fs::read(child.join("new.md")).unwrap(),b"safe");
        assert!(ticket.create("nested",true).unwrap().is_dir());
        std::fs::rename(&child,root.join("moved")).unwrap();
        symlink(&outside,&child).unwrap();
        assert!(ticket.create("no",false).is_err());assert!(!outside.join("no.md").exists());
        std::fs::remove_file(&child).unwrap();std::fs::create_dir(&child).unwrap();
        assert!(ticket.create("no",true).is_err());assert!(!child.join("no").exists());
        std::fs::remove_dir_all(base).unwrap();
    }
}
