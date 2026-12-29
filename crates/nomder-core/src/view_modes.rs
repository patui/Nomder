//! Which ordinary document view modes the user keeps available (#82).
//! Stored separately from documents, sessions and other settings; missing or
//! invalid files keep every mode available, matching earlier profiles.
use crate::{files::replace, recent::state_dir};
use std::{fs, io::Read, path::PathBuf};

const FILE: &str = "view-modes-v1";
const HEADER: &str = "nomder-view-modes-v1";
const MAX_BYTES: usize = 128;

/// Order matches the top-right switcher: Source Editor, Live Edit, Split View, Preview.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ViewMode {
    Source,
    Live,
    Split,
    Preview,
}

pub const ALL: [ViewMode; 4] = [
    ViewMode::Source,
    ViewMode::Live,
    ViewMode::Split,
    ViewMode::Preview,
];

impl ViewMode {
    pub const fn index(self) -> usize {
        match self {
            Self::Source => 0,
            Self::Live => 1,
            Self::Split => 2,
            Self::Preview => 3,
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Source => "Source Editor",
            Self::Live => "Live Edit",
            Self::Split => "Split View",
            Self::Preview => "Preview",
        }
    }
    pub const fn key(self) -> &'static str {
        match self {
            Self::Source => "source",
            Self::Live => "live",
            Self::Split => "split",
            Self::Preview => "preview",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Available {
    enabled: [bool; 4],
}

impl Default for Available {
    fn default() -> Self {
        Self { enabled: [true; 4] }
    }
}

impl Available {
    pub fn enabled(self, mode: ViewMode) -> bool {
        self.enabled[mode.index()]
    }
    pub fn count(self) -> usize {
        self.enabled.iter().filter(|on| **on).count()
    }
    /// True when `mode` is the only enabled ordinary mode.
    pub fn is_last(self, mode: ViewMode) -> bool {
        self.enabled(mode) && self.count() == 1
    }
    /// Returns the updated set, or `None` when disabling `mode` would leave no mode.
    pub fn with(self, mode: ViewMode, on: bool) -> Option<Self> {
        if !on && self.is_last(mode) {
            return None;
        }
        let mut next = self;
        next.enabled[mode.index()] = on;
        Some(next)
    }
    /// The mode itself when enabled, otherwise a deterministic enabled fallback:
    /// the closest editing context first.
    pub fn resolve(self, mode: ViewMode) -> ViewMode {
        use ViewMode::*;
        let order: [ViewMode; 4] = match mode {
            Source => [Source, Live, Split, Preview],
            Live => [Live, Source, Split, Preview],
            Split => [Split, Live, Source, Preview],
            Preview => [Preview, Split, Live, Source],
        };
        order
            .into_iter()
            .find(|m| self.enabled(*m))
            .unwrap_or(Preview)
    }
    fn encode(self) -> String {
        let mut out = String::from(HEADER);
        for mode in ALL {
            out.push_str(&format!(" {}={}", mode.key(), u8::from(self.enabled(mode))));
        }
        out.push('\n');
        out
    }
}

fn parse(raw: &[u8]) -> Option<Available> {
    let content = std::str::from_utf8(raw).ok()?.strip_suffix('\n')?;
    let mut parts = content.split(' ');
    if parts.next()? != HEADER {
        return None;
    }
    let mut available = Available::default();
    for mode in ALL {
        let (key, value) = parts.next()?.split_once('=')?;
        if key != mode.key() {
            return None;
        }
        available.enabled[mode.index()] = match value {
            "0" => false,
            "1" => true,
            _ => return None,
        };
    }
    if parts.next().is_some() || available.count() == 0 {
        return None;
    }
    Some(available)
}

#[derive(Default)]
pub struct Store {
    path: Option<PathBuf>,
    current: Available,
}

impl Store {
    pub fn load_user() -> Self {
        state_dir()
            .map(|base| Self::load(base.join(FILE)))
            .unwrap_or_default()
    }
    pub fn load(path: PathBuf) -> Self {
        let mut bytes = Vec::new();
        let current = fs::File::open(&path)
            .and_then(|file| file.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes))
            .ok()
            .filter(|n| *n <= MAX_BYTES)
            .and_then(|_| parse(&bytes))
            .unwrap_or_default();
        Self {
            path: Some(path),
            current,
        }
    }
    pub fn current(&self) -> Available {
        self.current
    }
    pub fn has_storage(&self) -> bool {
        self.path.is_some()
    }
    /// Apply immediately. If storage fails, the choice still applies for this run.
    pub fn set(&mut self, next: Available) -> Result<(), String> {
        if next.count() == 0 {
            return Err("At least one view mode must stay available.".into());
        }
        self.current = next;
        let Some(file) = &self.path else {
            return Ok(());
        };
        let parent = file
            .parent()
            .ok_or("Missing view mode settings directory")?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        replace(file, next.encode().as_bytes(), false, || Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "nomder-view-modes-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn defaults_to_all_modes_and_persists_each_combination() {
        let t = Temp::new();
        let path = t.0.join(FILE);
        assert_eq!(Store::load(path.clone()).current(), Available::default());
        assert_eq!(Available::default().count(), 4);
        for mask in 1u8..16 {
            let mut want = Available::default();
            for mode in ALL {
                if mask & (1 << mode.index()) == 0 {
                    if let Some(n) = want.with(mode, false) {
                        want = n;
                    }
                }
            }
            assert!(want.count() >= 1);
            let mut s = Store::load(path.clone());
            s.set(want).unwrap();
            assert_eq!(Store::load(path.clone()).current(), want, "mask {mask}");
        }
    }

    #[test]
    fn refuses_to_disable_the_last_enabled_mode() {
        let mut a = Available::default();
        for mode in [ViewMode::Source, ViewMode::Live, ViewMode::Split] {
            a = a.with(mode, false).unwrap();
        }
        assert!(a.is_last(ViewMode::Preview));
        assert_eq!(a.with(ViewMode::Preview, false), None);
        assert_eq!(a.with(ViewMode::Preview, true), Some(a));
        let t = Temp::new();
        let mut s = Store::load(t.0.join(FILE));
        assert!(
            s.set(Available {
                enabled: [false; 4]
            })
            .is_err()
        );
    }

    #[test]
    fn invalid_files_keep_every_mode_available() {
        let t = Temp::new();
        let path = t.0.join(FILE);
        for bytes in [
            b"nomder-view-modes-v2 source=0 live=1 split=1 preview=1\n".as_slice(),
            b"nomder-view-modes-v1 source=0 live=0 split=0 preview=0\n",
            b"nomder-view-modes-v1 source=0 live=1 split=1\n",
            b"nomder-view-modes-v1 preview=0 live=1 split=1 source=1\n",
            b"nomder-view-modes-v1 source=2 live=1 split=1 preview=1\n",
            b"nomder-view-modes-v1 source=0 live=1 split=1 preview=1",
        ] {
            fs::write(&path, bytes).unwrap();
            assert_eq!(Store::load(path.clone()).current(), Available::default());
        }
        fs::write(
            &path,
            b"nomder-view-modes-v1 source=0 live=1 split=0 preview=1\n",
        )
        .unwrap();
        let a = Store::load(path).current();
        assert!(!a.enabled(ViewMode::Source) && a.enabled(ViewMode::Live));
        assert!(!a.enabled(ViewMode::Split) && a.enabled(ViewMode::Preview));
    }

    #[test]
    fn fallback_is_deterministic_and_prefers_nearest_context() {
        use ViewMode::*;
        let mk = |on: [bool; 4]| Available { enabled: on };
        // Source, Live, Split, Preview
        let no_source = mk([false, true, true, true]);
        assert_eq!(no_source.resolve(Source), Live);
        let only_preview = mk([false, false, false, true]);
        assert_eq!(only_preview.resolve(Source), Preview);
        assert_eq!(only_preview.resolve(Split), Preview);
        let no_split = mk([true, false, false, true]);
        assert_eq!(no_split.resolve(Split), Source);
        let no_preview = mk([true, true, true, false]);
        assert_eq!(no_preview.resolve(Preview), Split);
        let only_live = mk([false, true, false, false]);
        assert_eq!(only_live.resolve(Preview), Live);
        for mask in 1u8..16 {
            let a = mk([mask & 1 != 0, mask & 2 != 0, mask & 4 != 0, mask & 8 != 0]);
            for m in ALL {
                let r = a.resolve(m);
                assert!(a.enabled(r));
                if a.enabled(m) {
                    assert_eq!(r, m);
                }
                assert_eq!(a.resolve(m), r);
            }
        }
    }
}
