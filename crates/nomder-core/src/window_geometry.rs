//! Persisted native window bounds, independent of document session data.
use crate::{files::replace, recent::state_dir};
use std::{fs, io::Read, path::PathBuf};

const MAGIC: &str = "nomder-window-v1";
const MAX_FILE: usize = 160;
pub const DEFAULT_SIZE: (f32, f32) = (1100.0, 780.0);
pub const MIN_SIZE: (f32, f32) = (580.0, 400.0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub position: (i32, i32),
    pub size: (u32, u32),
    pub scale: f64,
}

impl Bounds {
    fn valid(self) -> bool {
        (0.5..=16.0).contains(&self.scale)
            && (1..=32_768).contains(&self.size.0)
            && (1..=32_768).contains(&self.size.1)
            && self.position.0.unsigned_abs() <= 1_000_000
            && self.position.1.unsigned_abs() <= 1_000_000
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub normal: Bounds,
    pub maximized: bool,
}

#[derive(Default)]
pub struct Store {
    file: Option<PathBuf>,
    saved: Option<Placement>,
    pending: Option<Placement>,
}

impl Store {
    pub fn load_user() -> Self {
        state_dir()
            .map(|base| Self::load(base.join("window-geometry-v1")))
            .unwrap_or_default()
    }

    pub fn load(file: PathBuf) -> Self {
        let saved = (|| {
            let mut text = String::new();
            fs::File::open(&file)
                .ok()?
                .take((MAX_FILE + 1) as u64)
                .read_to_string(&mut text)
                .ok()?;
            decode(&text)
        })();
        Self {
            file: Some(file),
            saved,
            pending: None,
        }
    }

    pub fn placement(&self) -> Option<Placement> {
        self.pending.or(self.saved)
    }

    /// Prefer the OS's normal restore bounds; otherwise remember the last normal sample.
    /// Minimized/fullscreen geometry never overwrites the last visible placement.
    pub fn observe(
        &mut self,
        bounds: Bounds,
        restore: Option<Bounds>,
        maximized: bool,
        transient: bool,
    ) {
        if transient || !bounds.valid() {
            return;
        }
        let normal = if maximized {
            restore
                .filter(|b| b.valid())
                .or_else(|| self.placement().map(|p| p.normal))
                .unwrap_or(Bounds {
                    size: (
                        (f64::from(DEFAULT_SIZE.0) * bounds.scale).round() as u32,
                        (f64::from(DEFAULT_SIZE.1) * bounds.scale).round() as u32,
                    ),
                    ..bounds
                })
        } else {
            bounds
        };
        self.pending = Some(Placement { normal, maximized });
    }

    pub fn flush(&mut self) -> Result<(), String> {
        let (Some(file), Some(placement)) = (&self.file, self.pending) else {
            return Ok(());
        };
        if self.saved == Some(placement) {
            self.pending = None;
            return Ok(());
        }
        let parent = file.parent().ok_or("Missing window state directory")?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let Bounds {
            position: (x, y),
            size: (w, h),
            scale,
        } = placement.normal;
        let maximized = u8::from(placement.maximized);
        let raw = format!("{MAGIC} {x} {y} {w} {h} {scale} {maximized}\n");
        replace(file, raw.as_bytes(), false, || Ok(()))?;
        self.saved = Some(placement);
        self.pending = None;
        Ok(())
    }
}

fn decode(text: &str) -> Option<Placement> {
    if text.len() > MAX_FILE {
        return None;
    }
    let mut fields = text.split_whitespace();
    if fields.next()? != MAGIC {
        return None;
    }
    let normal = Bounds {
        position: (fields.next()?.parse().ok()?, fields.next()?.parse().ok()?),
        size: (fields.next()?.parse().ok()?, fields.next()?.parse().ok()?),
        scale: fields.next()?.parse().ok()?,
    };
    let maximized = match fields.next()? {
        "0" => false,
        "1" => true,
        _ => return None,
    };
    (normal.valid() && fields.next().is_none()).then_some(Placement { normal, maximized })
}

#[cfg(test)]
mod tests {
    use super::*;
    const NORMAL: Bounds = Bounds {
        position: (-1260, 110),
        size: (1024, 768),
        scale: 1.25,
    };
    const MAXIMIZED: Bounds = Bounds {
        position: (0, 0),
        size: (1920, 1080),
        scale: 1.25,
    };

    #[test]
    fn placement_survives_restart_and_replacement() {
        let dir = std::env::temp_dir().join(format!("nomder-window-state-{}", std::process::id()));
        let file = dir.join("window");
        let mut state = Store::load(file.clone());
        assert_eq!(state.placement(), None);
        state.observe(NORMAL, None, false, false);
        state.flush().unwrap();
        let mut restored = Store::load(file.clone());
        assert_eq!(restored.placement().unwrap().normal, NORMAL);
        restored.observe(MAXIMIZED, None, true, false);
        restored.flush().unwrap();
        assert_eq!(
            Store::load(file).placement(),
            Some(Placement {
                normal: NORMAL,
                maximized: true
            })
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn keep_native_restore_bounds_and_ignore_transient_states() {
        let mut state = Store::default();
        state.observe(NORMAL, None, false, false);
        let moved = Bounds {
            position: (50, 100),
            ..NORMAL
        };
        state.observe(MAXIMIZED, Some(moved), true, false);
        state.observe(MAXIMIZED, None, false, true);
        assert_eq!(
            state.placement(),
            Some(Placement {
                normal: moved,
                maximized: true
            })
        );
    }

    #[test]
    fn reject_broken_or_unreasonable_geometry() {
        for text in [
            "nomder-window-v2 10 20 800 600 1 0",
            "nomder-window-v1 10 20 800 600 NaN 0",
            "nomder-window-v1 10 20 0 600 1 0",
            "nomder-window-v1 10 20 9999999 600 1 0",
            "nomder-window-v1 -2000000 20 800 600 1 0",
            "nomder-window-v1 10 20 800 600 1 2",
            "nomder-window-v1 10 20 800 600 1 0 extra",
            "nomder-window-v1 10 20 800 600 1",
        ] {
            assert_eq!(decode(text), None, "{text}");
        }
    }
}
