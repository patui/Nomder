//! Versioned, bounded atomic local theme preferences (`theme-v1`).
//! Kept independent from typography (`appearance-v1`), preview style, and tab sessions.

use super::{AppearancePreference, ContrastPreference, ThemeId, ThemePreference};
use crate::{files::replace, recent::state_dir};
use std::{fs, io::Read, path::PathBuf};

const NAME: &str = "theme-v1";
const HEADER: &str = "nomder-theme-v1";
const MAX_BYTES: usize = 512;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ThemePersistError {
    NoStoragePath,
    WriteFailed,
}

#[derive(Clone, Debug)]
pub struct ThemeStore {
    path: Option<PathBuf>,
    current: ThemePreference,
}

impl Default for ThemeStore {
    fn default() -> Self {
        Self {
            path: None,
            current: ThemePreference::default(),
        }
    }
}

impl ThemeStore {
    pub fn load_user() -> Self {
        match state_dir().map(|d| d.join(NAME)) {
            Some(path) => Self::load(path),
            None => Self::default(),
        }
    }

    pub fn load(path: PathBuf) -> Self {
        let current = read_bounded(&path)
            .and_then(|raw| parse(&raw))
            .unwrap_or_default();
        Self {
            path: Some(path),
            current,
        }
    }

    pub fn current(&self) -> ThemePreference {
        self.current
    }

    pub fn set_in_memory(&mut self, pref: ThemePreference) {
        self.current = pref;
    }

    /// Persist atomically only when changed. If persistence fails, `self.current`
    /// stays at the last saved value so UI and disk remain truthful.
    pub fn save(&mut self, next: ThemePreference) -> Result<(), ThemePersistError> {
        if next == self.current {
            return Ok(());
        }
        let Some(path) = self.path.as_ref() else {
            self.current = next;
            return Ok(());
        };
        let encoded = encode(next);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|_| ThemePersistError::WriteFailed)?;
        }
        replace(path, encoded.as_bytes(), false, || Ok(())).map_err(|_| ThemePersistError::WriteFailed)?;
        self.current = next;
        Ok(())
    }
}

fn read_bounded(path: &PathBuf) -> Option<String> {
    let mut buf = Vec::new();
    fs::File::open(path)
        .ok()?
        .take((MAX_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .ok()?;
    if buf.len() > MAX_BYTES {
        return None;
    }
    String::from_utf8(buf).ok()
}

pub fn encode(pref: ThemePreference) -> String {
    format!(
        "{HEADER}\ntheme={}\nappearance={}\ncontrast={}\n",
        pref.theme.id(),
        pref.appearance.id(),
        pref.contrast.id(),
    )
}

pub fn parse(raw: &str) -> Option<ThemePreference> {
    let mut lines = raw.lines();
    if lines.next()?.trim() != HEADER {
        return None;
    }
    let mut pref = ThemePreference::default();
    for line in lines {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k.trim() {
            "theme" => {
                if let Some(id) = ThemeId::parse(v) {
                    pref.theme = id;
                }
            }
            "appearance" => {
                if let Some(a) = AppearancePreference::parse(v) {
                    pref.appearance = a;
                }
            }
            "contrast" => {
                if let Some(c) = ContrastPreference::parse(v) {
                    pref.contrast = c;
                }
            }
            _ => {}
        }
    }
    Some(pref)
}
