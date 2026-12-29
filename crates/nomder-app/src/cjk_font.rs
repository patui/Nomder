//! Load the application-selected OS CJK font once, then register it before the first paint.
//!
//! CJK families ship their weights as separate files on Windows (`msyh.ttc` Regular,
//! `msyhbd.ttc` Bold) and Linux (`NotoSansCJK-Regular.ttc`, `NotoSansCJK-Bold.ttc`). Rune's
//! `Tx::add_font` replaces only faces with the same family, width, style and weight, so
//! registering the Bold file next to the Regular file of the same family keeps both: Regular
//! (400) stays for body text and Bold (700) draws `**bold**`, headings and table headers.
//! Without the Bold file those runs fall back to the Regular face, because Rune does not
//! synthesize bold for application-registered fonts.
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

/// One application-selected OS CJK family: its Regular file and, where the OS ships one as a
/// separate file, its Bold companion.
pub(crate) struct InstalledCjk {
    pub(crate) regular: Arc<[u8]>,
    pub(crate) bold: Option<Arc<[u8]>>,
    pub(crate) family: &'static str,
}

/// `(regular file, bold companions tried in order, family)`.
type Candidate = (PathBuf, Vec<PathBuf>, &'static str);

fn candidates() -> Vec<Candidate> {
    // Only application-selected OS fonts, never user-supplied paths or a directory scan.
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("WINDIR")
            .into_iter()
            .flat_map(|dir| {
                let fonts = PathBuf::from(dir).join("Fonts");
                [
                    (
                        fonts.join("msyh.ttc"),
                        vec![fonts.join("msyhbd.ttc"), fonts.join("msyhbd.ttf")],
                        "Microsoft YaHei",
                    ),
                    // SimSun has no bold face on Windows; bold then stays Regular.
                    (fonts.join("simsun.ttc"), Vec::new(), "SimSun"),
                ]
            })
            .collect()
    }
    #[cfg(target_os = "macos")]
    {
        // PingFang.ttc and Songti.ttc are collections that carry their own weight faces.
        [
            (
                PathBuf::from("/System/Library/Fonts/PingFang.ttc"),
                Vec::new(),
                "PingFang SC",
            ),
            (
                PathBuf::from("/System/Library/Fonts/Supplemental/Songti.ttc"),
                Vec::new(),
                "Songti SC",
            ),
        ]
        .into_iter()
        .collect()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        [
            "/usr/share/fonts/opentype/noto",
            "/usr/share/fonts/noto-cjk",
        ]
        .into_iter()
        .map(|dir| {
            let dir = PathBuf::from(dir);
            (
                dir.join("NotoSansCJK-Regular.ttc"),
                vec![dir.join("NotoSansCJK-Bold.ttc")],
                "Noto Sans CJK SC",
            )
        })
        .collect()
    }
}

fn load(candidates: Vec<Candidate>) -> Option<InstalledCjk> {
    candidates.into_iter().find_map(|(regular, bolds, family)| {
        let regular = read_bounded(&regular, FONT_LIMIT).ok()?;
        let bold = bolds
            .iter()
            .find_map(|file| read_bounded(file, FONT_LIMIT).ok())
            .map(Arc::<[u8]>::from);
        Some(InstalledCjk {
            regular: Arc::from(regular),
            bold,
            family,
        })
    })
}

static CJK: OnceLock<Option<InstalledCjk>> = OnceLock::new();

pub(crate) fn installed() -> Option<&'static InstalledCjk> {
    CJK.get_or_init(|| load(candidates())).as_ref()
}

/// Start loading OS CJK fonts without blocking the first interactive frame (#176).
/// In production builds, disk reads run on a dedicated background thread and wake
/// the window once ready; tests remain synchronous and deterministic.
pub(crate) fn preload_async(wake: rune::Waker) {
    #[cfg(test)]
    {
        let _ = wake;
        let _ = installed();
    }
    #[cfg(not(test))]
    {
        if CJK.get().is_some() {
            return;
        }
        static STARTED: AtomicBool = AtomicBool::new(false);
        if STARTED.swap(true, Ordering::SeqCst) {
            return;
        }
        let _ = std::thread::Builder::new()
            .name("nomder-cjk-font".into())
            .spawn(move || {
                let _ = installed();
                wake();
            });
    }
}

pub(crate) fn register(tx: &mut Tx) -> bool {
    static DONE: AtomicBool = AtomicBool::new(false);
    if DONE.load(Ordering::Acquire) {
        return false;
    }
    #[cfg(not(test))]
    let Some(loaded) = CJK.get() else {
        return false;
    };
    #[cfg(not(test))]
    let fonts = loaded.as_ref();
    #[cfg(test)]
    let fonts = installed();
    if DONE.swap(true, Ordering::SeqCst) {
        return false;
    }
    let Some(fonts) = fonts else {
        return false;
    };
    let families = tx.add_font(Arc::clone(&fonts.regular));
    // Same family, different weight: Rune merges the Bold faces beside the Regular ones.
    if let Some(bold) = &fonts.bold {
        tx.add_font(Arc::clone(bold));
    }
    let family = families.first().map(String::as_str).unwrap_or(fonts.family);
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
    use crate::{
        menu_tests::{Fixture, settle},
        workspace::{Mode, State},
    };
    use rune::{Runtime, text::GlyphQuad};

    #[test]
    fn installed_cjk_font_is_available_on_this_machine_or_absent_cleanly() {
        if let Some(fonts) = installed() {
            assert!(!fonts.regular.is_empty());
            assert!(!fonts.family.is_empty());
            if let Some(bold) = &fonts.bold {
                assert!(!bold.is_empty());
                assert!(bold.len() as u64 <= FONT_LIMIT);
            }
        }
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    #[test]
    fn linux_candidates_pair_each_regular_file_with_its_bold_companion() {
        let list = candidates();
        assert!(!list.is_empty());
        for (regular, bolds, _) in &list {
            assert!(regular.ends_with("NotoSansCJK-Regular.ttc"));
            assert_eq!(bolds.len(), 1);
            assert_eq!(bolds[0].parent(), regular.parent());
            assert!(bolds[0].ends_with("NotoSansCJK-Bold.ttc"));
        }
    }

    #[test]
    fn a_missing_bold_companion_keeps_the_regular_face_and_a_missing_regular_tries_the_next() {
        let dir = std::env::temp_dir().join(format!("nomder-cjk-bold-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let regular = dir.join("regular.ttc");
        fs::write(&regular, b"regular").unwrap();
        let loaded = load(vec![
            (
                dir.join("absent.ttc"),
                vec![dir.join("absent-bold.ttc")],
                "Absent",
            ),
            (
                regular.clone(),
                vec![dir.join("missing-bold.ttc")],
                "Present",
            ),
        ])
        .unwrap();
        assert_eq!(loaded.family, "Present");
        assert_eq!(&*loaded.regular, b"regular");
        assert!(loaded.bold.is_none());
        let bold = dir.join("bold.ttc");
        fs::write(&bold, b"bold").unwrap();
        let loaded = load(vec![(
            regular,
            vec![dir.join("missing-bold.ttc"), bold],
            "Present",
        )])
        .unwrap();
        assert_eq!(loaded.bold.as_deref(), Some(&b"bold"[..]));
        let _ = fs::remove_dir_all(&dir);
    }

    /// Coverage bytes of one rasterized glyph, plus its ink sum.
    fn glyph_bits(rt: &Runtime<State>, q: &GlyphQuad) -> (Vec<u8>, u64) {
        let page = q.atlas_page();
        let [u, v] = q.atlas_uv();
        let (w, h) = (q.rect[2] as usize, q.rect[3] as usize);
        let bpp = if q.lcd { 3 } else { 1 };
        let mut bits = Vec::with_capacity(w * h * bpp);
        if let Some(data) = rt.text.atlas.page_data(page) {
            for y in 0..h {
                let start = (v as usize + y) * 2048 * bpp + u as usize * bpp;
                for x in 0..w * bpp {
                    bits.push(data.get(start + x).copied().unwrap_or(0));
                }
            }
        }
        let ink = bits.iter().map(|&b| u64::from(b)).sum();
        (bits, ink)
    }

    fn shaped(
        rt: &mut Runtime<State>,
        text: &str,
        weight: f32,
        italic: bool,
    ) -> Vec<(Vec<u8>, u64)> {
        let mut style = rune::TextStyle::new(32., weight);
        if italic {
            style = style.italic();
        }
        let mut out = Vec::new();
        rt.text.glyphs(text, style, 1., [0., 0.], &mut out);
        out.iter().map(|q| glyph_bits(rt, q)).collect()
    }

    fn ink(glyphs: &[(Vec<u8>, u64)]) -> u64 {
        glyphs.iter().map(|g| g.1).sum()
    }

    fn runtime() -> Runtime<State> {
        let mut rt = crate::app::build()
            .with_state(State::default())
            .headless_runtime((1000., 760.), rune::Env::new(false, 1.));
        settle(&mut rt);
        rt
    }

    fn linux_bold_available() -> bool {
        installed().is_some_and(|f| f.bold.is_some())
    }

    #[test]
    fn cjk_bold_requests_resolve_a_distinct_heavier_face_than_regular() {
        if !linux_bold_available() && !cfg!(any(target_os = "windows", target_os = "macos")) {
            return;
        }
        let mut rt = runtime();
        if !linux_bold_available() {
            return;
        }
        let regular = shaped(&mut rt, "你还不错", 400., false);
        let bold = shaped(&mut rt, "你还不错", 700., false);
        let strong = shaped(&mut rt, "你还不错", 670., false);
        let heading = shaped(&mut rt, "标题", 600., false);
        let heading_regular = shaped(&mut rt, "标题", 400., false);
        assert_eq!(regular.len(), 4);
        assert_ne!(
            regular.iter().map(|g| &g.0).collect::<Vec<_>>(),
            bold.iter().map(|g| &g.0).collect::<Vec<_>>(),
            "bold CJK must not reuse the Regular glyphs"
        );
        assert!(
            ink(&bold) > ink(&regular) * 5 / 4,
            "bold ink {} vs regular ink {}",
            ink(&bold),
            ink(&regular)
        );
        // Preview strong text is weight 670 and headings 600: both select the Bold face.
        assert_eq!(
            strong.iter().map(|g| &g.0).collect::<Vec<_>>(),
            bold.iter().map(|g| &g.0).collect::<Vec<_>>()
        );
        assert!(ink(&heading) > ink(&heading_regular) * 5 / 4);
        // Italic is a synthetic oblique of the chosen weight, so bold italic is heavier too
        // and differs from upright bold.
        let italic = shaped(&mut rt, "你还不错", 400., true);
        let bold_italic = shaped(&mut rt, "你还不错", 700., true);
        assert_ne!(
            italic.iter().map(|g| &g.0).collect::<Vec<_>>(),
            regular.iter().map(|g| &g.0).collect::<Vec<_>>()
        );
        assert!(ink(&bold_italic) > ink(&italic) * 5 / 4);
        assert_ne!(
            bold_italic.iter().map(|g| &g.0).collect::<Vec<_>>(),
            bold.iter().map(|g| &g.0).collect::<Vec<_>>()
        );
        // Latin bold keeps working.
        let latin = shaped(&mut rt, "text", 400., false);
        let latin_bold = shaped(&mut rt, "text", 700., false);
        assert!(ink(&latin_bold) > ink(&latin));
    }

    /// Coverage bytes of a painted glyph instance (`uv` origin, `params[2]` page).
    fn painted_bits(rt: &Runtime<State>, inst: &rune::render::Instance) -> Vec<u8> {
        let page = inst.params[2] as usize;
        let (u, v) = (inst.uv[0] as usize, inst.uv[1] as usize);
        let (w, h) = (inst.rect[2].round() as usize, inst.rect[3].round() as usize);
        let bpp = if inst.radii[0] != 0. { 3 } else { 1 };
        let mut bits = Vec::with_capacity(w * h * bpp);
        if let Some(data) = rt.text.atlas.page_data(page) {
            for y in 0..h {
                let start = (v + y) * 2048 * bpp + u * bpp;
                for x in 0..w * bpp {
                    bits.push(data.get(start + x).copied().unwrap_or(0));
                }
            }
        }
        bits
    }

    fn reference(rt: &mut Runtime<State>, text: &str, size: f32, weight: f32) -> Vec<Vec<u8>> {
        let style = rune::TextStyle::new(size, weight);
        let mut out = Vec::new();
        rt.text.glyphs(text, style, 1., [0., 0.], &mut out);
        out.iter().map(|q| glyph_bits(rt, q).0).collect()
    }

    fn open_mode(rt: &mut Runtime<State>, path: &Path, mode: &str) {
        rt.update(|s, _| s.open(&[path.to_path_buf()]));
        settle(rt);
        rt.click(mode);
        settle(rt);
    }

    fn bits_ink(bits: &[u8]) -> u64 {
        bits.iter().map(|&b| u64::from(b)).sum()
    }

    /// Ink of the painted glyphs whose centres lie inside `area`.
    fn painted_ink(rt: &Runtime<State>, area: [f32; 4]) -> (usize, u64) {
        let mut count = 0;
        let mut ink = 0;
        for i in rt
            .instances
            .iter()
            .filter(|i| i.params[1] == rune::render::KIND_GLYPH)
        {
            let (cx, cy) = (i.rect[0] + i.rect[2] / 2., i.rect[1] + i.rect[3] / 2.);
            if cx >= area[0] && cx <= area[0] + area[2] && cy >= area[1] && cy <= area[1] + area[3]
            {
                let bits = painted_bits(rt, i);
                if bits.iter().any(|&b| b != 0) {
                    count += 1;
                    ink += bits_ink(&bits);
                }
            }
        }
        (count, ink)
    }

    /// Glyph coverage shifts slightly with subpixel placement, so compare ink totals: the
    /// painted run must be much closer to the Bold raster than to the Regular raster.
    fn assert_painted_bold(
        rt: &Runtime<State>,
        area: [f32; 4],
        bold: &[Vec<u8>],
        regular: &[Vec<u8>],
        what: &str,
    ) {
        let (count, ink) = painted_ink(rt, area);
        let bold_ink: u64 = bold.iter().map(|b| bits_ink(b)).sum();
        let regular_ink: u64 = regular.iter().map(|b| bits_ink(b)).sum();
        assert_eq!(count, bold.len(), "{what}: painted glyph count");
        assert!(bold_ink > regular_ink * 5 / 4, "{what}: references differ");
        let db = ink.abs_diff(bold_ink);
        let dr = ink.abs_diff(regular_ink);
        assert!(
            db * 3 < dr && ink > regular_ink * 11 / 10,
            "{what}: painted ink {ink}, bold reference {bold_ink}, regular reference {regular_ink}"
        );
    }

    #[test]
    fn preview_split_and_live_edit_paint_cjk_strong_text_with_the_bold_face() {
        if !linux_bold_available() {
            return;
        }
        let f = Fixture::new();
        let path = f.file("cjk-bold.md", "**你还不错**\n\n**text**\n\n# 标题\n");
        for mode in ["mode-preview", "mode-split", "mode-live"] {
            let mut rt = runtime();
            open_mode(&mut rt, &path, mode);
            let expected = match mode {
                "mode-preview" => Mode::Preview,
                "mode-split" => Mode::Split,
                _ => Mode::Live,
            };
            assert_eq!(rt.state.active_doc().unwrap().mode, expected, "{mode}");
            let shown = rt
                .elements()
                .iter()
                .filter(|e| {
                    !e.exiting && e.text.as_deref().is_some_and(|t| t.starts_with("你还不错"))
                })
                .map(|e| (e.rect, e.text_style.as_ref().map(|s| s.size), e.text_size))
                .collect::<Vec<_>>();
            let Some((rect, Some(size), text_size)) = shown.first().copied() else {
                panic!("{mode}: rendered CJK strong text not found");
            };
            let bold = reference(&mut rt, "你还不错", size, 700.);
            let regular = reference(&mut rt, "你还不错", size, 400.);
            assert_ne!(bold, regular, "{mode}: reference faces differ");
            // The element box spans the pane; the laid-out text width bounds the run itself.
            let width = text_size.map_or(rect[2], |t| t[0]).min(rect[2]);
            let area = [rect[0] - 2., rect[1] - 2., width + 4., size * 1.6 + 4.];
            assert_painted_bold(&rt, area, &bold, &regular, &format!("{mode}: **你还不错**"));
            // `# 标题` is weight 600 and resolves to the same Bold face.
            if mode == "mode-live" {
                // Live Edit draws the document as one text box; its heading glyphs are the
                // large ones (about twice the body size) on the last line.
                let big = rt
                    .instances
                    .iter()
                    .filter(|i| i.params[1] == rune::render::KIND_GLYPH)
                    .filter(|i| {
                        i.rect[1] > rect[1] && i.rect[3] >= size * 1.6 && i.rect[0] < rect[0] + 200.
                    })
                    .collect::<Vec<_>>();
                assert_eq!(big.len(), 2, "mode-live: heading glyph count");
                let top = big.iter().map(|i| i.rect[1]).fold(f32::MAX, f32::min);
                let bottom = big.iter().map(|i| i.rect[1] + i.rect[3]).fold(0., f32::max);
                let right = big.iter().map(|i| i.rect[0] + i.rect[2]).fold(0., f32::max);
                let left = big.iter().map(|i| i.rect[0]).fold(f32::MAX, f32::min);
                let harea = [left - 1., top - 1., right - left + 2., bottom - top + 2.];
                let hbold = reference(&mut rt, "标题", 28., 700.);
                let hregular = reference(&mut rt, "标题", 28., 400.);
                assert_painted_bold(&rt, harea, &hbold, &hregular, "mode-live: heading");
                continue;
            }
            let heading = rt
                .elements()
                .iter()
                .filter(|e| !e.exiting && e.text.as_deref() == Some("标题"))
                .map(|e| (e.rect, e.text_style.as_ref().map(|s| (s.size, s.weight))))
                .collect::<Vec<_>>();
            let Some((hrect, Some((hsize, hweight)))) = heading.first().copied() else {
                let all = rt
                    .elements()
                    .iter()
                    .filter(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains("标题")))
                    .map(|e| {
                        (
                            e.text.clone(),
                            e.rect,
                            e.text_style.as_ref().map(|s| (s.size, s.weight)),
                            e.role,
                        )
                    })
                    .collect::<Vec<_>>();
                panic!("{mode}: rendered CJK heading not found: {all:?}");
            };
            assert!(hweight >= 600., "{mode}: heading weight {hweight}");
            let hbold = reference(&mut rt, "标题", hsize, 700.);
            let hregular = reference(&mut rt, "标题", hsize, 400.);
            assert_ne!(hbold, hregular);
            let harea = [hrect[0] - 2., hrect[1] - 2., hrect[2] + 4., hrect[3] + 4.];
            assert_painted_bold(&rt, harea, &hbold, &hregular, &format!("{mode}: # 标题"));
        }
    }
}
