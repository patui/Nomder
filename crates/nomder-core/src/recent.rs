//! Per-user recently opened paths. No document contents are stored.
use crate::files::{markdown_path, replace};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

const MAGIC: &[u8] = b"Nomder recent paths v1";
const LIMIT: usize = 20;
const MAX_PATH: usize = 64 * 1024;
const MAX_FILE: usize = MAGIC.len() + LIMIT * (MAX_PATH + 4);

#[derive(Default)]
pub struct Recent {
    file: Option<PathBuf>,
    paths: Vec<PathBuf>,
}

impl Recent {
    /// Resolve the conventional per-user app-data directory, never the project directory.
    pub fn load_user() -> Self {
        state_dir()
            .map(|base| Self::load(base.join("recent-files-v1")))
            .unwrap_or_default()
    }

    pub fn load(file: PathBuf) -> Self {
        let paths = (|| {
            let mut bytes = Vec::new();
            fs::File::open(&file)
                .ok()?
                .take((MAX_FILE + 1) as u64)
                .read_to_end(&mut bytes)
                .ok()?;
            decode(&bytes)
        })()
        .unwrap_or_default();
        Self {
            file: Some(file),
            paths,
        }
    }

    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }

    /// Record a successful open/Save As. Call save once after a batch.
    pub fn remember(&mut self, path: &Path) -> bool {
        if !path.is_absolute()
            || !markdown_path(path)
            || self.paths.first().is_some_and(|p| p == path)
        {
            return false;
        }
        self.paths.retain(|p| p != path);
        self.paths.insert(0, path.to_path_buf());
        self.paths.truncate(LIMIT);
        true
    }

    pub fn remove(&mut self, path: &Path) {
        self.paths.retain(|p| p != path);
    }

    pub fn clear(&mut self) {
        self.paths.clear();
    }

    pub fn save(&self) -> Result<(), String> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        if self.paths.is_empty() {
            return match fs::remove_file(file) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e.to_string()),
            };
        }
        let parent = file.parent().ok_or("Missing history directory")?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let mut data = MAGIC.to_vec();
        for path in &self.paths {
            let raw = encode_path(path);
            if raw.len() > MAX_PATH {
                continue;
            }
            data.extend_from_slice(&(raw.len() as u32).to_le_bytes());
            data.extend_from_slice(&raw);
        }
        replace(file, &data, false, || Ok(()))
    }
}

/// Per-user local application state, optionally isolated for tests or portable profiles.
pub fn state_dir() -> Option<PathBuf> {
    if let Some(base) = std::env::var_os("NOMDER_STATE_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        return Some(base);
    }
    let base = match () {
        #[cfg(windows)]
        () => std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
        #[cfg(target_os = "macos")]
        () => {
            std::env::var_os("HOME").map(|p| PathBuf::from(p).join("Library/Application Support"))
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        () => std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/state"))),
    };
    base.filter(|p| p.is_absolute()).map(|p| p.join("Nomder"))
}

fn decode(bytes: &[u8]) -> Option<Vec<PathBuf>> {
    if bytes.len() > MAX_FILE {
        return None;
    }
    let mut bytes = bytes.strip_prefix(MAGIC)?;
    let mut paths = Vec::new();
    while !bytes.is_empty() && paths.len() < LIMIT {
        let (prefix, rest) = bytes.split_at_checked(4)?;
        let size = u32::from_le_bytes(prefix.try_into().ok()?) as usize;
        if size > MAX_PATH {
            return None;
        }
        let (raw, tail) = rest.split_at_checked(size)?;
        bytes = tail;
        if let Some(path) = decode_path(raw)
            && path.is_absolute()
            && markdown_path(&path)
            && !paths.contains(&path)
        {
            paths.push(path);
        }
    }
    Some(paths)
}

#[cfg(windows)]
pub(crate) fn encode_path(path: &Path) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(windows)]
pub(crate) fn decode_path(raw: &[u8]) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    if raw.len() % 2 != 0 {
        return None;
    }
    let wide: Vec<_> = raw
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .collect();
    if wide.contains(&0) {
        return None;
    }
    Some(PathBuf::from(std::ffi::OsString::from_wide(&wide)))
}

#[cfg(unix)]
pub(crate) fn encode_path(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().to_vec()
}

#[cfg(unix)]
pub(crate) fn decode_path(raw: &[u8]) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    if raw.contains(&0) {
        return None;
    }
    Some(PathBuf::from(std::ffi::OsString::from_vec(raw.to_vec())))
}

#[cfg(not(any(windows, unix)))]
pub(crate) fn encode_path(path: &Path) -> Vec<u8> {
    path.to_string_lossy().as_bytes().to_vec()
}
#[cfg(not(any(windows, unix)))]
pub(crate) fn decode_path(raw: &[u8]) -> Option<PathBuf> {
    String::from_utf8(raw.to_vec()).ok().map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_history_roundtrips_and_is_bounded_and_reorderable() {
        let dir = std::env::temp_dir().join(format!("nomder-recents-{}", std::process::id()));
        let file = dir.join("recent");
        let mut recent = Recent::load(file.clone());
        for i in 0..23 {
            recent.remember(&dir.join(format!("中文 文件 {i}.md")));
        }
        let oldest_retained = dir.join("中文 文件 3.md");
        assert!(recent.remember(&oldest_retained));
        assert!(!recent.remember(&oldest_retained));
        assert!(!recent.remember(Path::new("relative.md")));
        assert_eq!(recent.paths.len(), LIMIT);
        recent.save().unwrap();
        let mut reloaded = Recent::load(file.clone());
        assert_eq!(reloaded.paths, recent.paths);
        assert_eq!(reloaded.paths.first(), Some(&oldest_retained));
        reloaded.remove(&oldest_retained);
        reloaded.save().unwrap();
        assert_eq!(Recent::load(file.clone()).paths.len(), LIMIT - 1);
        reloaded.clear();
        reloaded.save().unwrap();
        assert!(!file.exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn malformed_snapshot_is_ignored() {
        let mut invalid = MAGIC.to_vec();
        invalid.extend_from_slice(&99u32.to_le_bytes());
        assert!(decode(&invalid).is_none());
    }
}
