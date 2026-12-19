//! Open tab identities and selection, never document contents.
use crate::{
    files::{markdown_path, replace},
    recent::{decode_path, encode_path, state_dir},
};
use std::{collections::HashSet, fs, io::Read, path::PathBuf};

const MAGIC_V1: &[u8] = b"Nomder open tabs v1";
const MAGIC_V2: &[u8] = b"Nomder open tabs v2";
const MAGIC: &[u8] = b"Nomder open tabs v3";
const MAX_TABS: usize = 64;
const MAX_PATH: usize = 64 * 1024;
const MAX_FILE: usize = MAGIC.len() + 8 + MAX_TABS * (11 + MAX_PATH);
const NONE: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Preview,
    Editor,
    Split,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Untitled {
    pub id: u128,
    pub number: u64,
}

impl Untitled {
    pub fn valid(self) -> bool {
        self.id != 0 && (1..u64::MAX / 2).contains(&self.number)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Named(PathBuf),
    Untitled(Untitled),
}

impl Target {
    fn valid(&self) -> bool {
        match self {
            Self::Named(path) => {
                path.is_absolute() && markdown_path(path) && encode_path(path).len() <= MAX_PATH
            }
            Self::Untitled(key) => key.valid(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub target: Target,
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
    pub fn new(tabs: impl Iterator<Item = Tab>, active: Option<&Target>) -> Self {
        let mut seen = HashSet::new();
        let tabs: Vec<_> = tabs
            .filter(|tab| tab.target.valid() && seen.insert(tab.target.clone()))
            .take(MAX_TABS)
            .collect();
        let active = active.and_then(|p| tabs.iter().position(|tab| &tab.target == p));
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
    has_saved_snapshot: bool,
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
        })();
        Self {
            file: Some(file),
            has_saved_snapshot: last.is_some(),
            last: last.unwrap_or_default(),
        }
    }

    /// No session (first launch or unreadable state) differs from a saved empty workspace.
    pub fn has_saved_snapshot(&self) -> bool {
        self.has_saved_snapshot
    }

    pub fn snapshot(&self) -> &Snapshot {
        &self.last
    }

    pub fn save(&mut self, snapshot: Snapshot) -> Result<(), String> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        if self.has_saved_snapshot && self.last == snapshot {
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
            match &tab.target {
                Target::Named(path) => {
                    data.push(0);
                    let raw = encode_path(path);
                    data.extend_from_slice(&(raw.len() as u32).to_le_bytes());
                    data.extend_from_slice(&raw);
                }
                Target::Untitled(key) => {
                    data.push(1);
                    data.extend_from_slice(&key.id.to_le_bytes());
                    data.extend_from_slice(&key.number.to_le_bytes());
                }
            }
        }
        replace(file, &data, false, || Ok(()))?;
        self.last = snapshot;
        self.has_saved_snapshot = true;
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
    let (mut bytes, version) = if let Some(body) = bytes.strip_prefix(MAGIC) {
        (body, 3)
    } else if let Some(body) = bytes.strip_prefix(MAGIC_V2) {
        (body, 2)
    } else {
        (bytes.strip_prefix(MAGIC_V1)?, 1)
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
        let pinned = if version >= 2 {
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
        let kind = if version >= 3 {
            let (&kind, rest) = bytes.split_first()?;
            bytes = rest;
            kind
        } else {
            0
        };
        let target = match kind {
            0 => {
                let len = read_u32(&mut bytes)? as usize;
                if len > MAX_PATH {
                    return None;
                }
                let (raw, rest) = bytes.split_at_checked(len)?;
                bytes = rest;
                Target::Named(decode_path(raw)?)
            }
            1 => {
                let (id, rest) = bytes.split_at_checked(16)?;
                let (number, rest) = rest.split_at_checked(8)?;
                bytes = rest;
                Target::Untitled(Untitled {
                    id: u128::from_le_bytes(id.try_into().ok()?),
                    number: u64::from_le_bytes(number.try_into().ok()?),
                })
            }
            _ => return None,
        };
        if !target.valid() || !seen.insert(target.clone()) {
            return None;
        }
        tabs.push(Tab {
            target,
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
    fn closing_the_first_open_tab_can_record_an_initial_empty_session() {
        let dir = std::env::temp_dir().join(format!("nomder-initial-empty-{}", std::process::id()));
        let file = dir.join("open-tabs");
        let mut store = Session::load(file.clone());
        assert!(!store.has_saved_snapshot());
        store.save(Snapshot::default()).unwrap();
        let restored = Session::load(file);
        assert!(restored.has_saved_snapshot());
        assert!(restored.snapshot().tabs().is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn named_tab_order_selection_and_explicit_empty_session_roundtrip() {
        let dir = std::env::temp_dir().join(format!("nomder-session-{}", std::process::id()));
        let file = dir.join("open-tabs");
        let mut store = Session::load(file.clone());
        let paths = [dir.join("甲.md"), dir.join("乙.markdown")];
        let snapshot = Snapshot::new(
            paths.iter().cloned().map(|path| Tab {
                pinned: path == paths[1],
                target: Target::Named(path),
                view: View::Split,
                caret: 512,
            }),
            Some(&Target::Named(paths[0].clone())),
        );
        store.save(snapshot.clone()).unwrap();
        assert_eq!(*Session::load(file.clone()).snapshot(), snapshot);
        store.save(Snapshot::default()).unwrap();
        assert_eq!(*Session::load(file).snapshot(), Snapshot::default());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn untitled_key_metadata_roundtrip_and_open_tabs_v2_compatibility() {
        let dir =
            std::env::temp_dir().join(format!("nomder-untitled-session-{}", std::process::id()));
        let file = dir.join("open-tabs");
        let path = dir.join("older.md");
        let mut older = MAGIC_V2.to_vec();
        older.extend_from_slice(&1u32.to_le_bytes());
        older.extend_from_slice(&0u32.to_le_bytes());
        older.extend_from_slice(&[2, 1]); // split, pinned
        older.extend_from_slice(&12u32.to_le_bytes());
        let raw = encode_path(&path);
        older.extend_from_slice(&(raw.len() as u32).to_le_bytes());
        older.extend_from_slice(&raw);
        fs::create_dir_all(&dir).unwrap();
        fs::write(&file, older).unwrap();
        let mut store = Session::load(file.clone());
        let mut tabs = store.snapshot().tabs().to_vec();
        assert_eq!(tabs[0].target, Target::Named(path));
        assert!(tabs[0].pinned);
        assert_eq!((tabs[0].view, tabs[0].caret), (View::Split, 12));
        let draft = Target::Untitled(Untitled {
            id: 0x0123_4567_8abc,
            number: 8,
        });
        tabs.push(Tab {
            target: draft.clone(),
            view: View::Editor,
            caret: 0,
            pinned: false,
        });
        let snapshot = Snapshot::new(tabs.into_iter(), Some(&draft));
        store.save(snapshot.clone()).unwrap();
        assert_eq!(*Session::load(file).snapshot(), snapshot);
        assert_eq!(snapshot.active(), Some(1));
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
                target: Target::Named(path),
                view: View::Preview,
                caret: 0,
                pinned: false,
            }),
            paths.last().cloned().map(Target::Named).as_ref(),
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
                target: Target::Named(paths[0].clone()),
                view: View::Editor,
                caret: 1,
                pinned: false
            }
        );
        assert_eq!(
            recovered.tabs()[1],
            Tab {
                target: Target::Named(paths[1].clone()),
                view: View::Split,
                caret: 2,
                pinned: false
            }
        );
    }
}
