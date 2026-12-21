//! Crash-recoverable local drafts. The application never stores these next to the user document.
use crate::{
    files::{MAX_BYTES, MAX_READING_BYTES, markdown_path, replace},
    recent::{decode_path, encode_path},
};
use std::{
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

const MAGIC_V1: &[u8] = b"Nomder draft v1\n";
const MAGIC: &[u8] = b"Nomder draft v2\n";
const PATH_BYTES: usize = 64 * 1024;
const NAME_BYTES: usize = 4096;
const RECORD_BYTES: u64 = MAX_BYTES + MAX_READING_BYTES + PATH_BYTES as u64 + 8192;
const RESTORE_BYTES: u64 = 2 * MAX_READING_BYTES;
static RUN: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug)]
pub struct Key {
    run: usize,
    tab: u64,
}

pub struct Recovery {
    pub key: Key,
    pub path: Option<PathBuf>,
    pub hint: String,
    pub saved: String,
    pub text: String,
    pub bom: bool,
    pub caret: u32,
}

pub struct Snapshot<'a> {
    pub path: Option<&'a Path>,
    pub hint: &'a str,
    pub saved: &'a str,
    pub text: &'a str,
    pub bom: bool,
    pub caret: u32,
}

struct Session {
    folder: PathBuf,
    // Other running instances must not restore or delete these drafts.
    lock: Option<File>,
}

impl Drop for Session {
    fn drop(&mut self) {
        // Clean up empty runs, but never remove a record or an incomplete
        // snapshot here. Other running instances acquire their own run locks.
        let empty = fs::read_dir(&self.folder).is_ok_and(|mut entries| {
            entries.all(|entry| entry.is_ok_and(|e| e.file_name() == ".lock"))
        });
        if empty {
            drop(self.lock.take());
            let _ = fs::remove_file(self.folder.join(".lock"));
            let _ = fs::remove_dir(&self.folder);
        }
    }
}

pub struct Drafts {
    closed: PathBuf,
    runs: Vec<Session>, // index 0 belongs to this instance
}

impl Drafts {
    pub fn open(state: &Path) -> Result<(Self, Vec<Recovery>), String> {
        let root = state.join("drafts");
        private_dirs(&root).map_err(display)?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let name = format!(
            "run-{now:039}-{}-{}",
            std::process::id(),
            RUN.fetch_add(1, Ordering::Relaxed)
        );
        let current = root.join(name);
        private_dirs(&current).map_err(display)?;
        let current = lock(current).ok_or("Cannot acquire the local draft session")?;
        sync_directory(&root);

        let mut folders: Vec<_> = fs::read_dir(&root)
            .map_err(display)?
            .filter_map(Result::ok)
            .filter(|d| {
                d.file_name().to_string_lossy().starts_with("run-")
                    && d.file_type().is_ok_and(|t| t.is_dir())
            })
            .map(|d| d.path())
            .collect();
        folders.sort_unstable_by(|a, b| b.cmp(a));
        let mut drafts = Self {
            closed: state.join("closed-drafts"),
            runs: vec![current],
        };
        let mut recovered = Vec::new();
        let mut size = 0;
        for folder in folders {
            if folder == drafts.runs[0].folder {
                continue;
            }
            let Some(session) = lock(folder) else {
                continue;
            };
            let Ok(entries) = fs::read_dir(&session.folder) else {
                continue;
            };
            let run = drafts.runs.len();
            let before = recovered.len();
            for file in entries.filter_map(Result::ok) {
                let path = file.path();
                if !file.file_type().is_ok_and(|t| t.is_file())
                    || path.extension().and_then(|s| s.to_str()) != Some("draft")
                {
                    continue;
                }
                let Some(tab) = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .and_then(|s| s.parse().ok())
                else {
                    continue;
                };
                let Ok(meta) = file.metadata() else {
                    continue;
                };
                if meta.len() > RECORD_BYTES
                    || size + meta.len() > RESTORE_BYTES
                    || recovered.len() >= 128
                {
                    continue;
                }
                if let Some(draft) = read(&path, Key { run, tab }) {
                    size += meta.len();
                    recovered.push(draft);
                }
            }
            if recovered.len() != before {
                drafts.runs.push(session);
            }
        }
        Ok((drafts, recovered))
    }

    fn closed_path(&self, identity: u128, extension: &str) -> PathBuf {
        self.closed.join(format!("{identity:032x}.{extension}"))
    }

    /// The backup itself is also a durable tombstone. An empty or explicitly
    /// discarded tab needs only a marker, not Markdown content.
    pub fn close_untitled(
        &self,
        identity: u128,
        contents: Option<(&str, bool)>,
    ) -> Result<Option<PathBuf>, String> {
        if identity == 0 {
            return Err("Invalid Untitled identity".into());
        }
        private_dirs(&self.closed).map_err(display)?;
        if let Some(parent) = self.closed.parent() {
            sync_directory(parent);
        }
        let path = self.closed_path(identity, if contents.is_some() { "md" } else { "closed" });
        let answer = contents.map(|_| path.clone());
        let (text, bom) = contents.unwrap_or(("", false));
        if text.len() as u64 > MAX_READING_BYTES {
            return Err("Draft exceeds the recovery limit".into());
        }
        if fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file())
            && same_closed_text(&path, text, bom)
        {
            sync_directory(&self.closed);
            return Ok(answer);
        }
        let with_bom;
        let bytes = if bom {
            with_bom = [b"\xef\xbb\xbf".as_slice(), text.as_bytes()].concat();
            with_bom.as_slice()
        } else {
            text.as_bytes()
        };
        replace(&path, bytes, true, || Ok(()))?;
        Ok(answer)
    }

    pub fn discard_matching_closed_backup(
        &self,
        identity: u128,
        text: &str,
        bom: bool,
    ) -> Result<(), String> {
        if self.has_closed_backup(identity, text, bom) {
            fs::remove_file(self.closed_path(identity, "md")).map_err(display)?;
            sync_directory(&self.closed);
        }
        Ok(())
    }

    pub fn was_closed(&self, identity: u128) -> bool {
        ["md", "closed"].iter().any(|ext| {
            fs::symlink_metadata(self.closed_path(identity, ext))
                .is_ok_and(|m| m.file_type().is_file())
        })
    }

    /// If cleanup failed after publication, suppress only the exact journal
    /// already present in the backup. Never hide a newer or different edit.
    pub fn has_closed_backup(&self, identity: u128, text: &str, bom: bool) -> bool {
        let path = self.closed_path(identity, "md");
        fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file())
            && same_closed_text(&path, text, bom)
    }

    pub fn new_key(&self, tab: u64) -> Key {
        Key { run: 0, tab }
    }

    pub fn save(&self, key: Key, snapshot: Snapshot<'_>) -> Result<(), String> {
        let folder = &self.runs[key.run].folder;
        let path = snapshot.path.map_or_else(Vec::new, encode_path);
        if path.len() > PATH_BYTES
            || snapshot.hint.len() > NAME_BYTES
            || snapshot.saved.len() as u64 > MAX_BYTES
            || snapshot.text.len() as u64 > MAX_READING_BYTES
        {
            return Err("Draft exceeds the recovery limit".into());
        }
        let mut bytes = Vec::with_capacity(
            MAGIC.len()
                + 21
                + path.len()
                + snapshot.hint.len()
                + snapshot.saved.len()
                + snapshot.text.len(),
        );
        bytes.extend_from_slice(MAGIC);
        bytes.push(u8::from(snapshot.bom));
        bytes.extend_from_slice(&snapshot.caret.to_le_bytes());
        for part in [
            path.as_slice(),
            snapshot.hint.as_bytes(),
            snapshot.saved.as_bytes(),
            snapshot.text.as_bytes(),
        ] {
            bytes.extend_from_slice(&(part.len() as u32).to_le_bytes());
            bytes.extend_from_slice(part);
        }
        replace(
            &folder.join(format!("{}.draft", key.tab)),
            &bytes,
            false,
            || Ok(()),
        )?;
        sync_directory(folder);
        Ok(())
    }

    pub fn remove(&self, key: Key) -> Result<(), String> {
        let folder = &self.runs[key.run].folder;
        match fs::remove_file(folder.join(format!("{}.draft", key.tab))) {
            Ok(()) => {
                sync_directory(folder);
                Ok(())
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(display(err)),
        }
    }
}

fn same_closed_text(path: &Path, text: &str, bom: bool) -> bool {
    let compare = || -> io::Result<bool> {
        let mut file = File::open(path)?;
        let prefix: &[u8] = if bom { b"\xef\xbb\xbf" } else { b"" };
        if file.metadata()?.len() != (text.len() + prefix.len()) as u64 {
            return Ok(false);
        }
        let mut buffer = [0; 8192];
        for chunk in [prefix, text.as_bytes()]
            .into_iter()
            .flat_map(|s| s.chunks(8192))
        {
            file.read_exact(&mut buffer[..chunk.len()])?;
            if buffer[..chunk.len()] != *chunk {
                return Ok(false);
            }
        }
        Ok(true)
    };
    compare().unwrap_or(false)
}

fn private_dirs(path: &Path) -> io::Result<()> {
    let mut dir = DirBuilder::new();
    dir.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        dir.mode(0o700);
    }
    dir.create(path)
}

fn lock(folder: PathBuf) -> Option<Session> {
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(folder.join(".lock"))
        .ok()?;
    lock.try_lock().ok()?;
    Some(Session {
        folder,
        lock: Some(lock),
    })
}

fn sync_directory(dir: &Path) {
    #[cfg(unix)]
    let _ = File::open(dir).and_then(|f| f.sync_all());
    #[cfg(not(unix))]
    let _ = dir;
}

fn display(err: io::Error) -> String {
    err.to_string()
}

fn pull<'a>(buffer: &mut &'a [u8], limit: usize) -> Option<&'a [u8]> {
    let (len, rest) = buffer.split_at_checked(4)?;
    let len = u32::from_le_bytes(len.try_into().ok()?) as usize;
    if len > limit {
        return None;
    }
    let (part, tail) = rest.split_at_checked(len)?;
    *buffer = tail;
    Some(part)
}

fn read(path: &Path, key: Key) -> Option<Recovery> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(RECORD_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > RECORD_BYTES {
        return None;
    }
    let (record, has_caret) = if let Some(record) = bytes.strip_prefix(MAGIC) {
        (record, true)
    } else {
        (bytes.strip_prefix(MAGIC_V1)?, false)
    };
    let (&bom, mut rest) = record.split_first()?;
    let caret = if has_caret {
        let (caret, fields) = rest.split_at_checked(4)?;
        rest = fields;
        u32::from_le_bytes(caret.try_into().ok()?)
    } else {
        0
    };
    let raw_path = pull(&mut rest, PATH_BYTES)?;
    let path = if raw_path.is_empty() {
        None
    } else {
        let path = decode_path(raw_path)?;
        if !path.is_absolute() || !markdown_path(&path) {
            return None;
        }
        Some(path)
    };
    let hint = std::str::from_utf8(pull(&mut rest, NAME_BYTES)?)
        .ok()?
        .to_owned();
    let saved = std::str::from_utf8(pull(&mut rest, MAX_BYTES as usize)?)
        .ok()?
        .to_owned();
    let text = std::str::from_utf8(pull(&mut rest, MAX_READING_BYTES as usize)?)
        .ok()?
        .to_owned();
    if !rest.is_empty() {
        return None;
    }
    Some(Recovery {
        key,
        path,
        hint,
        saved,
        text,
        bom: bom != 0,
        caret,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locked_session_is_private_until_exit_then_drafts_can_be_adopted_and_removed() {
        let base = std::env::temp_dir().join(format!("nomder-draft-{}", std::process::id()));
        let file = base.join("中文 文件.md");
        let (first, _) = Drafts::open(&base).unwrap();
        first
            .save(
                first.new_key(7),
                Snapshot {
                    path: Some(&file),
                    hint: "",
                    saved: "# v1",
                    text: "# 草稿",
                    bom: true,
                    caret: 5,
                },
            )
            .unwrap();
        let (other, none) = Drafts::open(&base).unwrap();
        assert!(none.is_empty());
        drop(other);
        drop(first);
        let (next, recovered) = Drafts::open(&base).unwrap();
        let [d] = recovered.as_slice() else {
            panic!("expected one recovered draft")
        };
        assert_eq!(d.path.as_ref(), Some(&file));
        assert_eq!((&*d.saved, &*d.text, d.bom), ("# v1", "# 草稿", true));
        assert_eq!(d.caret, 5);
        next.remove(d.key).unwrap();
        drop(next);
        let (last, none) = Drafts::open(&base).unwrap();
        assert!(none.is_empty());
        drop(last);
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn reads_legacy_drafts_without_a_caret() {
        let base = std::env::temp_dir().join(format!("nomder-draft-v1-{}", std::process::id()));
        let folder = base.join("drafts").join("run-legacy");
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("1.draft");
        let mut bytes = MAGIC_V1.to_vec();
        bytes.push(0);
        for value in ["", "", "", "# Legacy 草稿"] {
            bytes.extend_from_slice(&(value.len() as u32).to_le_bytes());
            bytes.extend_from_slice(value.as_bytes());
        }
        fs::write(&file, &bytes).unwrap();
        let (store, drafts) = Drafts::open(&base).unwrap();
        assert_eq!(drafts.len(), 1);
        assert_eq!(drafts[0].text, "# Legacy 草稿");
        assert_eq!(drafts[0].caret, 0);
        assert_eq!(fs::read(file).unwrap(), bytes);
        drop(store);
        let _ = fs::remove_dir_all(base);
    }
}
