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

// Import is a copy, never a move. Prepare into a bounded-memory temporary
// file under the verified destination and publish only a complete file using
// an atomic no-replace link. A failed copy cannot truncate an existing file.
use std::{io::{Read,Write},sync::atomic::{AtomicU64,Ordering}};
static IMPORT_SEQUENCE:AtomicU64=AtomicU64::new(0);
pub(super) struct ImportReport {pub(super) imported:usize,pub(super) failed:usize,pub(super) first_error:Option<String>,pub(super) parent:PathBuf}
impl Ticket {
    pub(super) fn import_files(&self,paths:Vec<PathBuf>)->ImportReport{
        let mut report=ImportReport{imported:0,failed:0,first_error:None,parent:self.parent.clone()};
        for path in paths {
            match self.import_one(&path){
                Ok(())=>report.imported+=1,
                Err(e)=>{report.failed+=1;if report.first_error.is_none(){
                    report.first_error=Some(format!("{}: {e}",super::scan::label(&path)));
                }}
            }
        }
        report
    }
    fn import_one(&self,source:&Path)->io::Result<()>{
        if !nomder_core::files::markdown_path(source){return Err(invalid("Choose a Markdown or text file."))}
        let name=name(source.file_name().and_then(|n|n.to_str()).ok_or_else(||invalid("Unsupported filename."))?,true)?;
        let root=chain(&self.root,true)?;let parent=chain(&self.parent,true)?;
        let root_end=root.last().ok_or_else(changed)?;let parent_end=parent.last().ok_or_else(changed)?;
        if identity(root_end)?!=identity(&self.root_handle)?||identity(parent_end)?!=identity(&self.parent_handle)?{return Err(changed())}
        let dest=self.parent.join(&name);
        match std::fs::symlink_metadata(&dest){
            Ok(_)=>return Err(io::Error::new(io::ErrorKind::AlreadyExists,"A file or folder with this name already exists.")),
            Err(e)if e.kind()==io::ErrorKind::NotFound=>{},
            Err(e)=>return Err(e),
        }
        let mut input=source_file(source)?;
        let before=input.metadata()?;
        let limit=nomder_core::disk_pages::MAX_DISK_BYTES;
        if !before.is_file()||before.len()>limit{return Err(invalid("Import requires a regular supported file, at most 1 GiB."))}
        let temp=format!(".nomder-import-{}-{}-{}.tmp",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos(),IMPORT_SEQUENCE.fetch_add(1,Ordering::Relaxed));
        let mut output=temporary(parent_end,&self.parent,&temp)?;
        let result=(||{
            copy_utf8(&mut input,&mut output,before.len(),limit)?;
            let after=input.metadata()?;
            if before.len()!=after.len()||before.modified().ok()!=after.modified().ok(){return Err(invalid("The source file changed during import."))}
            output.sync_all()?;
            Ok(())
        })();
        let result=result.and_then(|_|temp_matches(parent_end,&self.parent,&temp,&output))
            .and_then(|_|publish(parent_end,&self.parent,&temp,&name));
        // Do not delete an unrelated file if another application has replaced
        // the temporary path. The physically open temporary handle is the proof.
        let cleanup=temp_matches(parent_end,&self.parent,&temp,&output)
            .and_then(|_|remove_temp(parent_end,&self.parent,&temp));
        drop(output);
        match(result,cleanup){
            (Ok(()),Ok(()))=>Ok(()),
            (Err(e),_)=>Err(e),
            (Ok(()),Err(e))=>Err(io::Error::other(format!("File imported, but temporary cleanup failed: {e}"))),
        }
    }
}

fn copy_utf8(input:&mut File,output:&mut File,expected:u64,limit:u64)->io::Result<()>{
    let mut buf=[0u8;64*1024+4];let mut carry=0usize;let mut total=0u64;
    loop{
        let n=input.read(&mut buf[carry..])?;
        if n==0{
            if carry!=0||total!=expected{return Err(invalid("Incomplete UTF-8 or source length changed."))}
            return Ok(())
        }
        total=total.checked_add(n as u64).ok_or_else(||invalid("Source too large."))?;
        if total>limit{return Err(invalid("Source exceeds the 1 GiB limit."))}
        let occupied=carry+n;
        let good=match std::str::from_utf8(&buf[..occupied]){
            Ok(_)=>occupied,
            Err(e)if e.error_len().is_none()=>e.valid_up_to(),
            Err(_)=>return Err(invalid("Only UTF-8 Markdown and text are supported.")),
        };
        output.write_all(&buf[..good])?;
        buf.copy_within(good..occupied,0);carry=occupied-good;
    }
}

#[cfg(unix)]
fn source_file(path:&Path)->io::Result<File>{
    use rustix::fs::{open,Mode,OFlags};Ok(File::from(open(path,OFlags::RDONLY|OFlags::NOFOLLOW|OFlags::NONBLOCK|OFlags::CLOEXEC,Mode::empty())?))
}
#[cfg(windows)]
fn source_file(path:&Path)->io::Result<File>{
    use std::os::windows::fs::{OpenOptionsExt,MetadataExt};
    let f=std::fs::OpenOptions::new().read(true).custom_flags(0x00200000).share_mode(1).open(path)?;
    if f.metadata()?.file_attributes()&0x400!=0{return Err(invalid("Import requires a regular file, not a link."))}
    Ok(f)
}
#[cfg(unix)]
fn temporary(parent:&File,_:&Path,name:&str)->io::Result<File>{
    use rustix::fs::{openat,Mode,OFlags};Ok(File::from(openat(parent,name,OFlags::WRONLY|OFlags::CREATE|OFlags::EXCL|OFlags::NOFOLLOW|OFlags::CLOEXEC,Mode::from_raw_mode(0o644))?))
}
#[cfg(unix)]
fn temp_matches(parent:&File,_:&Path,temp:&str,file:&File)->io::Result<()>{
    use rustix::fs::{fstat,statat,AtFlags};
    let current=statat(parent,temp,AtFlags::SYMLINK_NOFOLLOW)?;
    let held=fstat(file)?;
    if current.st_dev!=held.st_dev || current.st_ino!=held.st_ino{return Err(changed())}
    Ok(())
}
#[cfg(windows)]
fn temp_matches(_:&File,parent:&Path,temp:&str,file:&File)->io::Result<()>{
    use std::os::windows::fs::{OpenOptionsExt,MetadataExt};
    let live=std::fs::OpenOptions::new().access_mode(0x80).share_mode(7).custom_flags(0x00200000).open(parent.join(temp))?;
    if live.metadata()?.file_attributes()&0x400!=0 || identity(&live)?!=identity(file)?{return Err(changed())}
    Ok(())
}
#[cfg(not(any(unix,windows)))]
fn temp_matches(_:&File,_:&Path,_:&str,_:&File)->io::Result<()>{Err(changed())}
#[cfg(unix)]
fn publish(parent:&File,_:&Path,temp:&str,name:&str)->io::Result<()>{
    use rustix::fs::{linkat,AtFlags};linkat(parent,temp,parent,name,AtFlags::empty()).map_err(Into::into)
}
#[cfg(unix)]
fn remove_temp(parent:&File,_:&Path,temp:&str)->io::Result<()>{
    use rustix::fs::{unlinkat,AtFlags};unlinkat(parent,temp,AtFlags::empty()).map_err(Into::into)
}
#[cfg(windows)]
fn temporary(_:&File,parent:&Path,name:&str)->io::Result<File>{std::fs::OpenOptions::new().write(true).create_new(true).open(parent.join(name))}
#[cfg(windows)]
fn publish(_:&File,parent:&Path,temp:&str,name:&str)->io::Result<()>{std::fs::hard_link(parent.join(temp),parent.join(name))}
#[cfg(windows)]
fn remove_temp(_:&File,parent:&Path,temp:&str)->io::Result<()>{std::fs::remove_file(parent.join(temp))}
#[cfg(not(any(unix,windows)))]
fn source_file(_:&Path)->io::Result<File>{Err(changed())}
#[cfg(not(any(unix,windows)))]
fn temporary(_:&File,_:&Path,_:&str)->io::Result<File>{Err(changed())}
#[cfg(not(any(unix,windows)))]
fn publish(_:&File,_:&Path,_:&str,_:&str)->io::Result<()>{Err(changed())}
#[cfg(not(any(unix,windows)))]
fn remove_temp(_:&File,_:&Path,_:&str)->io::Result<()>{Err(changed())}

#[cfg(all(test,unix))]
#[test]
fn import_copies_exact_utf8_and_refuses_conflicts_or_partial_bad_input(){
    let base=std::env::temp_dir().join(format!("nomder-import-{}-{}",std::process::id(),IMPORT_SEQUENCE.fetch_add(1,Ordering::Relaxed)));
    std::fs::create_dir(&base).unwrap();let base=std::fs::canonicalize(base).unwrap();
    let root=base.join("root");std::fs::create_dir(&root).unwrap();
    let source=base.join("Imported.md");let bad=base.join("Broken.md");
    let bytes=[b"\xef\xbb\xbf".as_slice(), "a".repeat(65536).as_bytes(),"甲\r\n".as_bytes()].concat();
    std::fs::write(&source,&bytes).unwrap();std::fs::write(&bad,b"\xff").unwrap();
    let ticket=Ticket::capture(root.clone(),root.clone()).unwrap();
    assert_eq!(ticket.import_files(vec![source.clone()]).imported,1);
    assert_eq!(std::fs::read(root.join("Imported.md")).unwrap(),bytes);
    assert_eq!(std::fs::read(&source).unwrap(),bytes);
    assert_eq!(ticket.import_files(vec![source,bad]).failed,2);
    assert!(!root.join("Broken.md").exists());
    assert_eq!(std::fs::read_dir(&root).unwrap().count(),1);
    std::fs::remove_dir_all(base).unwrap();
}

pub(super) fn capture_node(path:&Path,dir:bool)->io::Result<File>{
    let file=if dir{chain(path,false)?.pop().ok_or_else(changed)?}else{source_file(path)?};
    let meta=file.metadata()?;
    if if dir{!meta.is_dir()}else{!meta.is_file()}{return Err(changed())}
    Ok(file)
}
pub(super) fn same_node(path:&Path,dir:bool,held:&File)->io::Result<()>{if identity(&capture_node(path,dir)?)?==identity(held)?{Ok(())}else{Err(changed())}}
