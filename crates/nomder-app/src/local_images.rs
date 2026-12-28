//! Keep ordinary image decoding in Rune. Text-bearing local SVGs use its explicit
//! SVG font set on the existing image worker pool; no OS or WebView drawing path.
use rune::{Image, ImageCache, ImageError, ImageLimits, SvgRasterOptions};
use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, atomic::{AtomicU64, Ordering}},
};

const SIDE: u32 = 780;
const IMAGE_LIMIT: u64 = 8 << 20;
const LATIN: &[u8] = include_bytes!("../../../deps/rune/crates/rune/assets/Inter-Regular.ttf");

pub(crate) fn load(cache: &ImageCache, path: PathBuf) -> Image {
    if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("svg")) {
        // Scaled loads decode frame 0 only unless the limits opt into animation playback.
        return cache.file_scaled_with_limits(
            path,
            SIDE as f32,
            1.,
            crate::animated_images::limits(ImageLimits::new()),
        );
    }
    if fs::metadata(&path).is_ok_and(|meta| meta.len() > IMAGE_LIMIT) {
        return cache.file_scaled(path, SIDE as f32, 1.);
    }
    // A new handle on explicit reload must not reuse stale raster bytes from a
    // prior request with the same name. The workspace already bounds live handles.
    static REQUEST: AtomicU64 = AtomicU64::new(0);
    let mut key = [0; 32];
    key[..16].copy_from_slice(b"nomder-svg-local");
    key[16..24].copy_from_slice(&REQUEST.fetch_add(1, Ordering::Relaxed).to_le_bytes());
    cache.fetch_keyed_scaled_with_limits(key, SIDE as f32, 1.,
        ImageLimits::new().with_max_encoded_bytes(IMAGE_LIMIT),
        move |max| {
            let svg = read_bounded(&path, max as u64)
                .map_err(|e| ImageError(format!("Cannot read local SVG: {e}")))?;
            if !svg.windows(5).any(|w| w == b"<text" || w == b":text") {
                return Ok(svg.into());
            }
            let cjk = std::str::from_utf8(&svg).ok().is_some_and(|s| s.chars().any(is_cjk));
            // Preserve vector-only rendering of valid SVG if a font is unavailable
            // or rejected by the isolated font parser.
            let bytes = raster(&svg, cjk).and_then(|(w, h, rgba)| {
                rune::encode_png_rgba8(w, h, &rgba)
            }).unwrap_or(svg);
            Ok(bytes.into())
        },
    )
}

fn read_bounded(path: &Path, max: u64) -> io::Result<Vec<u8>> {
    let meta = fs::metadata(path)?;
    if !meta.is_file() || meta.len() > max {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "not a bounded regular file"));
    }
    let mut out = Vec::new();
    File::open(path)?.take(max + 1).read_to_end(&mut out)?;
    if out.len() as u64 > max {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "file exceeds image/font limit"));
    }
    Ok(out)
}

fn is_cjk(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}'
        | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}')
}

fn raster(svg: &[u8], cjk: bool) -> Result<(u32, u32, Vec<u8>), ImageError> {
    static INTER: OnceLock<Arc<[u8]>> = OnceLock::new();
    let latin = INTER.get_or_init(|| Arc::from(LATIN));
    let options = SvgRasterOptions::new(SIDE).limits(
        ImageLimits::new().with_max_alloc(3 * 1024 * 1024).with_max_encoded_bytes(IMAGE_LIMIT),
    );
    if cjk && let Some(fonts) = crate::cjk_font::installed() {
        // The SVG font set picks the closest weight in the fallback family, so a bold CJK
        // label needs the Bold companion file beside the Regular one.
        let mut mixed = options.clone().font_bytes(Arc::clone(&fonts.regular));
        if let Some(bold) = &fonts.bold {
            mixed = mixed.font_bytes(Arc::clone(bold));
        }
        let mixed = mixed.font_bytes(Arc::clone(latin)).fallback_family(fonts.family);
        if let Ok(frame) = rune::svg_rgba_with_options(svg, &mixed) {
            return Ok(frame);
        }
    }
    rune::svg_rgba_with_options(svg, &options.font_bytes(Arc::clone(latin)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn svg_text_raster_keeps_graphics_and_draws_latin_labels() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="110"><rect x="4" y="4" width="36" height="20" fill="green"/><text x="12" y="80" font-family="sans-serif" font-size="29" fill="red">Source / Parser</text></svg>"#;
        let (_, _, baseline) = rune::svg_rgba_with_options(svg, &SvgRasterOptions::new(SIDE)).unwrap();
        let (_, _, rendered) = raster(svg, false).unwrap();
        let red = |p: &[u8]| p[0] > 150 && p[1] < 70 && p[2] < 70 && p[3] > 230;
        let green = |p: &[u8]| p[0] < 70 && p[1] > 90 && p[2] < 70 && p[3] > 230;
        assert_eq!(baseline.chunks_exact(4).filter(|p| red(p)).count(), 0);
        assert!(rendered.chunks_exact(4).filter(|p| red(p)).count() > 100);
        assert_eq!(baseline.chunks_exact(4).filter(|p| green(p)).count(),
            rendered.chunks_exact(4).filter(|p| green(p)).count());
    }
}

#[cfg(all(test, not(any(target_os = "windows", target_os = "macos"))))]
mod cjk_bold_tests {
    use super::*;

    fn ink(svg: &[u8]) -> usize {
        let (_, _, rgba) = raster(svg, true).unwrap();
        rgba.chunks_exact(4)
            .filter(|p| p[3] > 127 && p[0] < 128)
            .count()
    }

    #[test]
    fn svg_cjk_bold_labels_use_the_bold_companion_face() {
        if !crate::cjk_font::installed().is_some_and(|f| f.bold.is_some()) {
            return;
        }
        let label = |weight: &str| {
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="110"><text x="12" y="80" font-family="sans-serif" font-size="48" font-weight="{weight}" fill="black">你还不错</text></svg>"#
            )
            .into_bytes()
        };
        let regular = ink(&label("normal"));
        let bold = ink(&label("bold"));
        assert!(regular > 100, "regular CJK label ink {regular}");
        assert!(
            bold > regular * 5 / 4,
            "bold SVG CJK ink {bold} vs regular {regular}"
        );
    }
}
