//! The user's preview-only style, stored separately from documents and shell settings.
use crate::{files::replace, recent::state_dir};
use std::{fs, io::Read, path::PathBuf};

const FILE: &str = "preview-style-v1";
const NOMDER: &[u8] = b"nomder-preview-v1 nomder\n";
const GITHUB: &[u8] = b"nomder-preview-v1 github\n";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Style {
    #[default]
    Nomder,
    GitHub,
}

#[derive(Default)]
pub struct Store {
    path: Option<PathBuf>,
    selected: Style,
}

impl Store {
    pub fn load_user() -> Self {
        state_dir()
            .map(|base| Self::load(base.join(FILE)))
            .unwrap_or_default()
    }

    pub fn load(path: PathBuf) -> Self {
        // The two known encodings have equal length. A truncated, oversized, or
        // future file cannot silently opt the user into a different style.
        let mut bytes = Vec::new();
        let selected = match fs::File::open(&path)
            .and_then(|file| file.take((GITHUB.len() + 1) as u64).read_to_end(&mut bytes))
        {
            Ok(_) if bytes == GITHUB => Style::GitHub,
            _ => Style::Nomder,
        };
        Self {
            path: Some(path),
            selected,
        }
    }

    pub fn selected(&self) -> Style {
        self.selected
    }

    pub fn has_storage(&self) -> bool {
        self.path.is_some()
    }

    /// Apply immediately. If storage is unavailable the selection still works
    /// for the running app; the UI can explain that it might not survive restart.
    pub fn choose(&mut self, style: Style) -> Result<(), String> {
        // Re-selecting can retry a previous failed save.
        self.selected = style;
        let Some(file) = &self.path else {
            return Ok(());
        };
        let parent = file.parent().ok_or("Missing preview settings directory")?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let raw = match style {
            Style::Nomder => NOMDER,
            Style::GitHub => GITHUB,
        };
        replace(file, raw, false, || Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        env,
        sync::atomic::{AtomicUsize, Ordering},
    };

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let folder = env::temp_dir().join(format!(
                "nomder-preview-style-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&folder).unwrap();
            Self(folder)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn preview_style_roundtrips_and_invalid_inputs_default() {
        let tmp = Temp::new();
        let path = tmp.0.join("nested").join(FILE);
        let mut config = Store::load(path.clone());
        assert_eq!(config.selected(), Style::Nomder);
        config.choose(Style::GitHub).unwrap();
        assert_eq!(fs::read(&path).unwrap(), GITHUB);
        let mut config = Store::load(path.clone());
        assert_eq!(config.selected(), Style::GitHub);
        config.choose(Style::Nomder).unwrap();
        assert_eq!(Store::load(path.clone()).selected(), Style::Nomder);
        for bytes in [
            b"nomder-preview-v2 github\n".as_slice(),
            b"nomder-preview-v1 github",
            b"nomder-preview-v1 github\nEXTRA",
            b"\xff",
        ] {
            fs::write(&path, bytes).unwrap();
            assert_eq!(Store::load(path.clone()).selected(), Style::Nomder);
        }
    }

    #[test]
    fn preview_style_keeps_the_session_choice_when_disk_write_fails() {
        let tmp = Temp::new();
        let parent = tmp.0.join("not-a-directory");
        fs::write(&parent, b"existing").unwrap();
        let mut config = Store::load(parent.join(FILE));
        assert!(config.choose(Style::GitHub).is_err());
        assert_eq!(config.selected(), Style::GitHub);
        assert_eq!(fs::read(parent).unwrap(), b"existing");
    }
}
