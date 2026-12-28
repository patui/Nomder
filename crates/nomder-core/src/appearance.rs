//! Versioned, bounded local typography settings. Kept separate from tab sessions.
use crate::{files::replace, recent::state_dir};
use std::{fs, io::Read, path::PathBuf};

const NAME: &str = "appearance-v1";
const HEADER: &str = "nomder-appearance-v1";
pub const EDITOR_DEFAULT: u8 = 13;
pub const EDITOR_MIN: u8 = 9;
pub const EDITOR_MAX: u8 = 32;
pub const PREVIEW_DEFAULT: u16 = 100;
pub const PREVIEW_MIN: u16 = 75;
pub const PREVIEW_MAX: u16 = 200;
const MAX_BYTES: usize = 512;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Preferences {
    pub editor_family: String,
    pub editor_size: u8,
    pub preview_family: String,
    pub preview_percent: u16,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            editor_family: String::new(),
            editor_size: EDITOR_DEFAULT,
            preview_family: String::new(),
            preview_percent: PREVIEW_DEFAULT,
        }
    }
}

/// A single font name, not an arbitrary CSS value or filename.
pub fn family_name(name: &str) -> Result<&str, String> {
    let value = name.trim();
    if value.len() <= 120
        && value
            .chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, ' ' | '-' | '_' | '.' | '(' | ')' | '+'))
    {
        Ok(value)
    } else {
        Err("Enter one font family name (up to 120 bytes), or leave it blank.".into())
    }
}

fn parse(raw: &[u8]) -> Option<Preferences> {
    let content = std::str::from_utf8(raw).ok()?.strip_suffix('\n')?;
    let mut lines = content.split('\n');
    if lines.next()? != HEADER {
        return None;
    }
    let editor_size = lines
        .next()?
        .parse()
        .ok()
        .filter(|n| (EDITOR_MIN..=EDITOR_MAX).contains(n))?;
    let preview_percent = lines
        .next()?
        .parse()
        .ok()
        .filter(|n| (PREVIEW_MIN..=PREVIEW_MAX).contains(n))?;
    let editor_family = family_name(lines.next()?).ok()?.to_owned();
    let preview_family = family_name(lines.next()?).ok()?.to_owned();
    if lines.next().is_some() {
        return None;
    }
    Some(Preferences {
        editor_family,
        editor_size,
        preview_family,
        preview_percent,
    })
}

#[derive(Default)]
pub struct Store {
    path: Option<PathBuf>,
    current: Preferences,
    editor_revision: u64,
    preview_revision: u64,
}

impl Store {
    pub fn load_user() -> Self {
        state_dir()
            .map(|p| Self::load(p.join(NAME)))
            .unwrap_or_default()
    }
    pub fn load(path: PathBuf) -> Self {
        let mut raw = Vec::new();
        let current = fs::File::open(&path)
            .and_then(|file| file.take((MAX_BYTES + 1) as u64).read_to_end(&mut raw))
            .ok()
            .filter(|n| *n <= MAX_BYTES)
            .and_then(|_| parse(&raw))
            .unwrap_or_default();
        Self {
            path: Some(path),
            current,
            ..Self::default()
        }
    }
    pub fn current(&self) -> &Preferences {
        &self.current
    }
    pub fn has_storage(&self) -> bool {
        self.path.is_some()
    }
    pub fn editor_revision(&self) -> u64 {
        self.editor_revision
    }
    pub fn preview_revision(&self) -> u64 {
        self.preview_revision
    }
    pub fn apply(&mut self, mut next: Preferences) -> Result<(), String> {
        next.editor_family = family_name(&next.editor_family)?.to_owned();
        next.preview_family = family_name(&next.preview_family)?.to_owned();
        next.editor_size = next.editor_size.clamp(EDITOR_MIN, EDITOR_MAX);
        next.preview_percent = next.preview_percent.clamp(PREVIEW_MIN, PREVIEW_MAX);
        if self.current.editor_family != next.editor_family
            || self.current.editor_size != next.editor_size
        {
            self.editor_revision = self.editor_revision.wrapping_add(1);
        }
        if self.current.preview_family != next.preview_family
            || self.current.preview_percent != next.preview_percent
        {
            self.preview_revision = self.preview_revision.wrapping_add(1);
        }
        self.current = next;
        let Some(path) = &self.path else {
            return Ok(());
        };
        fs::create_dir_all(path.parent().ok_or("Missing appearance settings folder")?)
            .map_err(|err| err.to_string())?;
        let p = &self.current;
        let text = format!(
            "{HEADER}\n{}\n{}\n{}\n{}\n",
            p.editor_size, p.preview_percent, p.editor_family, p.preview_family
        );
        replace(path, text.as_bytes(), false, || Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stores_independent_fonts_and_recovers_defaults_from_invalid_file() {
        let dir = std::env::temp_dir().join(format!("nomder-appearance-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join(NAME);
        let mut s = Store::load(path.clone());
        assert_eq!(s.current(), &Preferences::default());
        let next = Preferences {
            editor_family: "DejaVu Serif".into(),
            editor_size: 17,
            preview_family: "思源黑体".into(),
            preview_percent: 150,
        };
        s.apply(next.clone()).unwrap();
        assert_eq!(Store::load(path.clone()).current(), &next);
        let mut next = next;
        next.preview_percent = 200;
        s.apply(next).unwrap();
        assert_eq!((s.editor_revision(), s.preview_revision()), (1, 2));
        for bytes in [
            b"nomder-appearance-v2\n17\n100\n\n\n".as_slice(),
            b"nomder-appearance-v1\n17\n255\n\n\n",
            b"nomder-appearance-v1\n17\n100\n\n\nextra\n",
            b"nomder-appearance-v1\n17\n100\nabc, serif\n\n",
        ] {
            fs::write(&path, bytes).unwrap();
            assert_eq!(Store::load(path.clone()).current(), &Preferences::default());
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
