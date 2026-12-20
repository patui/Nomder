//! Load the application-selected OS CJK font once, then register it before the first paint.
use rune::Tx;
use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

const FONT_LIMIT: u64 = 32 << 20;
const SCRIPTS: [[u8; 4]; 5] = [*b"Hani", *b"Hira", *b"Kana", *b"Hang", *b"Bopo"];

pub(crate) fn installed() -> Option<&'static (Arc<[u8]>, &'static str)> {
    static CJK: OnceLock<Option<(Arc<[u8]>, &'static str)>> = OnceLock::new();
    CJK.get_or_init(|| {
        // Only application-selected OS fonts, never user-supplied paths or a directory scan.
        #[cfg(target_os = "windows")]
        let paths = std::env::var_os("WINDIR").into_iter().flat_map(|dir| {
            let fonts = PathBuf::from(dir).join("Fonts");
            [
                (fonts.join("msyh.ttc"), "Microsoft YaHei"),
                (fonts.join("simsun.ttc"), "SimSun"),
            ]
        });
        #[cfg(target_os = "macos")]
        let paths = [
            (
                PathBuf::from("/System/Library/Fonts/PingFang.ttc"),
                "PingFang SC",
            ),
            (
                PathBuf::from("/System/Library/Fonts/Supplemental/Songti.ttc"),
                "Songti SC",
            ),
        ]
        .into_iter();
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        let paths = [
            (
                PathBuf::from("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"),
                "Noto Sans CJK SC",
            ),
            (
                PathBuf::from("/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc"),
                "Noto Sans CJK SC",
            ),
        ]
        .into_iter();
        paths
            .filter_map(|(file, family)| {
                read_bounded(&file, FONT_LIMIT)
                    .ok()
                    .map(|bytes| (Arc::<[u8]>::from(bytes), family))
            })
            .next()
    })
    .as_ref()
}

pub(crate) fn preload() {
    let _ = installed();
}

pub(crate) fn register(tx: &mut Tx) -> bool {
    static DONE: AtomicBool = AtomicBool::new(false);
    if DONE.swap(true, Ordering::SeqCst) {
        return false;
    }
    let Some((bytes, fallback)) = installed() else {
        return false;
    };
    let families = tx.add_font(Arc::clone(bytes));
    let family = families
        .first()
        .map(String::as_str)
        .unwrap_or(fallback);
    if family.is_empty() {
        return false;
    }
    for script in SCRIPTS {
        tx.set_script_fallback(script, Some(family));
    }
    true
}

fn read_bounded(path: &Path, max: u64) -> io::Result<Vec<u8>> {
    let meta = fs::metadata(path)?;
    if !meta.is_file() || meta.len() > max {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not a bounded regular file",
        ));
    }
    let mut out = Vec::new();
    File::open(path)?.take(max + 1).read_to_end(&mut out)?;
    if out.len() as u64 > max {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "file exceeds image/font limit",
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_cjk_font_is_available_on_this_machine_or_absent_cleanly() {
        if let Some((bytes, family)) = installed() {
            assert!(!bytes.is_empty());
            assert!(!family.is_empty());
        }
    }
}
