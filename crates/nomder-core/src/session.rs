//! Last open named tabs. This stores paths and selection, never document contents.
use crate::{
    files::{markdown_path, replace},
    recent::{decode_path, encode_path, state_dir},
};
use std::{
    collections::HashSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const MAGIC_V1: &[u8] = b"Nomder open tabs v1";
const MAGIC: &[u8] = b"Nomder open tabs v2";
const MAX_TABS: usize = 64;
const MAX_PATH: usize = 64 * 1024;
const MAX_FILE: usize = MAGIC.len() + 8 + MAX_TABS * (10 + MAX_PATH);
const NONE: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Preview,
    Editor,
    Split,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub path: PathBuf,
    pub view: View,
    pub caret: u32,
    pub pinned: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    tabs: Vec<Tab>,
    active: Option<usize>,
}

impl Snapshot {
    pub fn new(tabs: impl Iterator<Item = Tab>, active: Option<&Path>) -> Self {
        let mut seen = HashSet::new();
        let tabs: Vec<_> = tabs
            .filter(|tab| {
                tab.path.is_absolute()
                    && markdown_path(&tab.path)
                    && encode_path(&tab.path).len() <= MAX_PATH
                    && seen.insert(tab.path.clone())
            })
            .take(MAX_TABS)
            .collect();
        let active = active.and_then(|p| tabs.iter().position(|tab| tab.path == p));
        Self { tabs, active }
    }

    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn active(&self) -> Option<usize> {
        self.active
    }
}

#[derive(Default)]
pub struct Session {
    file: Option<PathBuf>,
    last: Snapshot,
}

impl Session {
    pub fn load_user() -> Self {
        state_dir()
            .map(|base| Self::load(base.join("open-tabs-v1")))
            .unwrap_or_default()
    }

    pub fn load(file: PathBuf) -> Self {
        let last = (|| {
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
            last,
        }
    }

    pub fn snapshot(&self) -> &Snapshot {
        &self.last
    }

    pub fn save(&mut self, snapshot: Snapshot) -> Result<(), String> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        if self.last == snapshot {
            return Ok(());
        }
        let parent = file.parent().ok_or("Missing session directory")?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let mut data = MAGIC.to_vec();
        data.extend_from_slice(&(snapshot.tabs.len() as u32).to_le_bytes());
        data.extend_from_slice(&snapshot.active.map_or(NONE, |i| i as u32).to_le_bytes());
        for tab in &snapshot.tabs {
            data.push(match tab.view {
                View::Preview => 0,
                View::Editor => 1,
                View::Split => 2,
            });
            data.push(u8::from(tab.pinned));
            data.extend_from_slice(&tab.caret.to_le_bytes());
            let raw = encode_path(&tab.path);
            data.extend_from_slice(&(raw.len() as u32).to_le_bytes());
            data.extend_from_slice(&raw);
        }
        replace(file, &data, false, || Ok(()))?;
        self.last = snapshot;
        Ok(())
    }
}

fn read_u32(bytes: &mut &[u8]) -> Option<u32> {
    let (prefix, rest) = bytes.split_at_checked(4)?;
    *bytes = rest;
    Some(u32::from_le_bytes(prefix.try_into().ok()?))
}

fn decode(bytes: &[u8]) -> Option<Snapshot> {
    if bytes.len() > MAX_FILE {
        return None;
    }
    let (mut bytes, has_pins) = if let Some(body) = bytes.strip_prefix(MAGIC) {
        (body, true)
    } else {
        (bytes.strip_prefix(MAGIC_V1)?, false)
    };
    let count = read_u32(&mut bytes)? as usize;
    let active = read_u32(&mut bytes)?;
    if count > MAX_TABS || (active != NONE && active as usize >= count) {
        return None;
    }
    let mut tabs = Vec::with_capacity(count);
    let mut seen = HashSet::with_capacity(count);
    for _ in 0..count {
        let (&mode, rest) = bytes.split_first()?;
        bytes = rest;
        let view = match mode {
            0 => View::Preview,
            1 => View::Editor,
            2 => View::Split,
            _ => return None,
        };
        let pinned = if has_pins {
            let (&flag, rest) = bytes.split_first()?;
            bytes = rest;
            match flag {
                0 => false,
                1 => true,
                _ => return None,
            }
        } else {
            false
        };
        let caret = read_u32(&mut bytes)?;
        let len = read_u32(&mut bytes)? as usize;
        if len > MAX_PATH {
            return None;
        }
        let (raw, rest) = bytes.split_at_checked(len)?;
        bytes = rest;
        let path = decode_path(raw)?;
        if !path.is_absolute() || !markdown_path(&path) || !seen.insert(path.clone()) {
            return None;
        }
        tabs.push(Tab {
            path,
            view,
            caret,
            pinned,
        });
    }
    bytes.is_empty().then_some(Snapshot {
        tabs,
        active: (active != NONE).then_some(active as usize),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_tab_order_selection_and_explicit_empty_session_roundtrip() {
        let dir = std::env::temp_dir().join(format!("nomder-session-{}", std::process::id()));
        let file = dir.join("open-tabs");
        let mut store = Session::load(file.clone());
        let paths = [dir.join("甲.md"), dir.join("乙.markdown")];
        let snapshot = Snapshot::new(
            paths.iter().cloned().map(|path| Tab {
                pinned: path == paths[1],
                path,
                view: View::Split,
                caret: 512,
            }),
            Some(&paths[0]),
        );
        store.save(snapshot.clone()).unwrap();
        assert_eq!(*Session::load(file.clone()).snapshot(), snapshot);
        store.save(Snapshot::default()).unwrap();
        assert_eq!(*Session::load(file).snapshot(), Snapshot::default());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn invalid_or_oversize_session_cannot_restore_paths() {
        assert!(decode(MAGIC).is_none());
        let mut data = MAGIC.to_vec();
        data.extend_from_slice(&((MAX_TABS + 1) as u32).to_le_bytes());
        data.extend_from_slice(&NONE.to_le_bytes());
        assert!(decode(&data).is_none());
        let dir = std::env::temp_dir();
        let paths: Vec<_> = (0..MAX_TABS + 2)
            .map(|i| dir.join(format!("{i}.md")))
            .collect();
        let snapshot = Snapshot::new(
            paths.iter().cloned().map(|path| Tab {
                path,
                view: View::Preview,
                caret: 0,
                pinned: false,
            }),
            paths.last().map(PathBuf::as_path),
        );
        assert_eq!(snapshot.tabs.len(), MAX_TABS);
        assert_eq!(snapshot.active, None);
    }

    #[test]
    fn old_session_preserves_tab_order_selection_and_carets_with_no_pins() {
        let dir = std::env::temp_dir();
        let paths = [dir.join("乙.md"), dir.join("甲.md")];
        let mut data = MAGIC_V1.to_vec();
        data.extend_from_slice(&2u32.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        for (i, path) in paths.iter().enumerate() {
            let raw = encode_path(path);
            data.push((i + 1) as u8);
            data.extend_from_slice(&((i + 1) as u32).to_le_bytes());
            data.extend_from_slice(&(raw.len() as u32).to_le_bytes());
            data.extend_from_slice(&raw);
        }
        let recovered = decode(&data).unwrap();
        assert_eq!(recovered.active(), Some(1));
        assert_eq!(
            recovered.tabs()[0],
            Tab {
                path: paths[0].clone(),
                view: View::Editor,
                caret: 1,
                pinned: false
            }
        );
        assert_eq!(
            recovered.tabs()[1],
            Tab {
                path: paths[1].clone(),
                view: View::Split,
                caret: 2,
                pinned: false
            }
        );
    }
}
