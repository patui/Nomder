//! Open tab identities and selection, never document contents.
use crate::{
    files::{markdown_path, replace},
    recent::{decode_path, encode_path, state_dir},
};
use std::{collections::HashSet, fs, io::Read, path::PathBuf};

const MAGIC_V1: &[u8] = b"Nomder open tabs v1";
const MAGIC_V2: &[u8] = b"Nomder open tabs v2";
const MAGIC_V3: &[u8] = b"Nomder open tabs v3";
const MAGIC: &[u8] = b"Nomder open tabs v4";
const READING_BYTES: usize = 45;
const MAX_TABS: usize = 256;
const MAX_PATH: usize = 64 * 1024;
// Keep the pre-existing byte budget even though normal sessions may have more tabs.
const MAX_FILE: usize = MAGIC.len() + 8 + 64 * (12 + MAX_PATH + READING_BYTES);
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

/// Bounded reading metadata. Positions are quarter-points and fractional
/// progress is in millionths. No source text or renderer keys are stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reading {
    pub offset_q: u32,
    pub width_q: u32,
    pub fraction: u32,
    pub layout: u8,
    pub file_len: u64,
    pub source_stamp: u64,
    pub page_start: Option<u64>,
    pub anchor: Option<(u32, i32)>,
}
impl Reading {
    fn valid(self) -> bool {
        self.fraction <= 1_000_000
            && self.layout <= 5
            && self.page_start.is_none_or(|start| start < self.file_len)
            && self
                .anchor
                .is_none_or(|(byte, _)| u64::from(byte) <= crate::files::MAX_BYTES)
    }
    fn encode(self, bytes: &mut Vec<u8>) {
        bytes.extend_from_slice(&self.offset_q.to_le_bytes());
        bytes.extend_from_slice(&self.width_q.to_le_bytes());
        bytes.extend_from_slice(&self.fraction.to_le_bytes());
        bytes.push(self.layout);
        bytes.extend_from_slice(&self.file_len.to_le_bytes());
        bytes.extend_from_slice(&self.source_stamp.to_le_bytes());
        bytes.extend_from_slice(&self.page_start.unwrap_or(u64::MAX).to_le_bytes());
        let (byte, local_q) = self.anchor.unwrap_or((NONE, 0));
        bytes.extend_from_slice(&byte.to_le_bytes());
        bytes.extend_from_slice(&local_q.to_le_bytes());
    }
    fn decode(mut bytes: &[u8]) -> Option<Self> {
        let offset_q = read_u32(&mut bytes)?;
        let width_q = read_u32(&mut bytes)?;
        let fraction = read_u32(&mut bytes)?;
        let (&layout, mut bytes) = bytes.split_first()?;
        let file_len = u64::from_le_bytes(read_array(&mut bytes)?);
        let source_stamp = u64::from_le_bytes(read_array(&mut bytes)?);
        let page_start = u64::from_le_bytes(read_array(&mut bytes)?);
        let byte = read_u32(&mut bytes)?;
        let local_q = i32::from_le_bytes(read_array(&mut bytes)?);
        let record = Self {
            offset_q,
            width_q,
            fraction,
            layout,
            file_len,
            source_stamp,
            page_start: (page_start != u64::MAX).then_some(page_start),
            anchor: (byte != NONE).then_some((byte, local_q)),
        };
        record.valid().then_some(record)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub target: Target,
    pub view: View,
    pub caret: u32,
    pub pinned: bool,
    pub reading: Option<Reading>,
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
        if snapshot.tabs.len() > MAX_TABS {
            return Err(format!(
                "Close tabs to save the workspace (limit: {MAX_TABS} tabs)."
            ));
        }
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
            if let Some(reading) = tab.reading.filter(|reading| reading.valid()) {
                data.push(1);
                reading.encode(&mut data);
            } else {
                data.push(0);
            }
            if data.len() > MAX_FILE {
                return Err("Close tabs to save the workspace (tab metadata is too large).".into());
            }
        }
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        replace(file, &data, false, || Ok(()))?;
        self.last = snapshot;
        self.has_saved_snapshot = true;
        Ok(())
    }
}

fn read_array<const N: usize>(bytes: &mut &[u8]) -> Option<[u8; N]> {
    let (prefix, rest) = bytes.split_at_checked(N)?;
    *bytes = rest;
    prefix.try_into().ok()
}
fn read_u32(bytes: &mut &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(read_array(bytes)?))
}

fn decode(bytes: &[u8]) -> Option<Snapshot> {
    if bytes.len() > MAX_FILE {
        return None;
    }
    let (mut bytes, version) = if let Some(body) = bytes.strip_prefix(MAGIC) {
        (body, 4)
    } else if let Some(body) = bytes.strip_prefix(MAGIC_V3) {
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
        let reading = if version >= 4 {
            let (&flag, rest) = bytes.split_first()?;
            bytes = rest;
            match flag {
                0 => None,
                1 => {
                    let (record, rest) = bytes.split_at_checked(READING_BYTES)?;
                    bytes = rest;
                    Reading::decode(record)
                }
                _ => return None,
            }
        } else {
            None
        };
        tabs.push(Tab {
            target,
            view,
            caret,
            pinned,
            reading,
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
                reading: None,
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
            reading: None,
        });
        let snapshot = Snapshot::new(tabs.into_iter(), Some(&draft));
        store.save(snapshot.clone()).unwrap();
        assert_eq!(*Session::load(file).snapshot(), snapshot);
        assert_eq!(snapshot.active(), Some(1));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn session_roundtrips_beyond_old_64_tab_limit() {
        let dir =
            std::env::temp_dir().join(format!("nomder-session-old-limit-{}", std::process::id()));
        let file = dir.join("open-tabs");
        for count in [63, 64, 65] {
            let paths: Vec<_> = (0..count).map(|i| dir.join(format!("{i}.md"))).collect();
            let snapshot = Snapshot::new(
                paths.iter().cloned().enumerate().map(|(i, path)| Tab {
                    pinned: i == 0,
                    target: Target::Named(path),
                    view: View::Split,
                    caret: i as u32,
                    reading: None,
                }),
                paths.last().cloned().map(Target::Named).as_ref(),
            );
            let mut store = Session::load(file.clone());
            store.save(snapshot).unwrap();
            let restored = Session::load(file.clone());
            assert_eq!(restored.snapshot().tabs().len(), count);
            assert_eq!(restored.snapshot().active(), Some(count - 1));
            assert!(restored.snapshot().tabs()[0].pinned);
            assert_eq!(
                restored.snapshot().tabs()[count - 1].caret,
                (count - 1) as u32
            );
        }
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
                reading: None,
            }),
            paths.last().cloned().map(Target::Named).as_ref(),
        );
        assert_eq!(snapshot.tabs.len(), MAX_TABS + 2);
        assert_eq!(snapshot.active, Some(MAX_TABS + 1));
        let folder = dir.join(format!("nomder-oversize-session-{}", std::process::id()));
        let file = folder.join("open-tabs");
        let mut store = Session::load(file.clone());
        store.save(Snapshot::default()).unwrap();
        let previous = fs::read(&file).unwrap();
        assert!(store.save(snapshot).unwrap_err().contains("limit"));
        assert_eq!(fs::read(&file).unwrap(), previous);
        let _ = fs::remove_dir_all(folder);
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
                pinned: false,
                reading: None,
            }
        );
        assert_eq!(
            recovered.tabs()[1],
            Tab {
                target: Target::Named(paths[1].clone()),
                view: View::Split,
                caret: 2,
                pinned: false,
                reading: None,
            }
        );
    }
    #[test]
    fn v3_draft_golden_loads_as_before_with_no_bookmark() {
        let key = Untitled {
            id: 0xfeed_abcd,
            number: 8,
        };
        let mut data = MAGIC_V3.to_vec();
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&[2, 1]); // split and pinned
        data.extend_from_slice(&27u32.to_le_bytes());
        data.push(1);
        data.extend_from_slice(&key.id.to_le_bytes());
        data.extend_from_slice(&key.number.to_le_bytes());
        let found = decode(&data).unwrap();
        assert_eq!(found.active(), Some(0));
        assert_eq!(
            found.tabs(),
            &[Tab {
                target: Target::Untitled(key),
                view: View::Split,
                caret: 27,
                pinned: true,
                reading: None,
            }]
        );
    }

    #[test]
    fn v4_bookmark_roundtrip_and_invalid_fields_do_not_hide_valid_tabs() {
        let dir = std::env::temp_dir().join(format!("nomder-reading-v4-{}", std::process::id()));
        let file = dir.join("open-tabs");
        let target = Target::Named(dir.join("read.md"));
        let reading = Reading {
            offset_q: 1500,
            width_q: 4000,
            fraction: 417_500,
            layout: 2,
            file_len: 19_000_000,
            source_stamp: 456_778,
            page_start: Some(14_000_000),
            anchor: Some((300, -4)),
        };
        let snapshot = Snapshot::new(
            [Tab {
                target: target.clone(),
                view: View::Preview,
                caret: 8,
                pinned: true,
                reading: Some(reading),
            }]
            .into_iter(),
            Some(&target),
        );
        let mut store = Session::load(file.clone());
        store.save(snapshot.clone()).unwrap();
        assert_eq!(*Session::load(file.clone()).snapshot(), snapshot);
        let mut data = fs::read(file).unwrap();
        assert!(data.starts_with(MAGIC));
        assert!(data.len() <= MAGIC.len() + 8 + 12 + 1024 + READING_BYTES);
        let start = data.len() - READING_BYTES;
        data[start + 8..start + 12].copy_from_slice(&u32::MAX.to_le_bytes());
        let without_bookmark = decode(&data).unwrap();
        assert_eq!(without_bookmark.active(), Some(0));
        assert_eq!(without_bookmark.tabs()[0].target, target);
        assert!(without_bookmark.tabs()[0].reading.is_none());
        assert!(decode(&data[..data.len() - 1]).is_none());
        let _ = fs::remove_dir_all(dir);
    }
}
