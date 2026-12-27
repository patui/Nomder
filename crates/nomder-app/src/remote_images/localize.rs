//! Bounded, explicit localization. Downloads never write to the document folder.
use super::{LIMITS, MAX_BYTES, MAX_IMAGES, MAX_URL, RemoteImages, Ticket, network, public_url};
use crate::workspace::{Mode, Selection};
use nomder_core::images::localize::destinations;
use reqwest::Url;
use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

const BATCH_BYTES: usize = 32 * 1024 * 1024;
const MAX_REFERENCES: usize = 4096;

#[derive(PartialEq, Eq)]
pub(crate) struct Target {
    pub selection: Selection,
    pub path: PathBuf,
    pub mode: Mode,
    pub model: u64,
    pub revision: u64,
}

pub(crate) struct Job {
    pub target: Target,
    pub started: Instant,
    pub result: mpsc::Receiver<Batch>,
    pub cancelled: Arc<AtomicBool>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

pub(crate) struct Asset {
    pub stem: String,
    pub extension: &'static str,
    pub bytes: Arc<[u8]>,
    pub spans: Vec<Range<usize>>,
}

#[derive(Default)]
pub(crate) struct Batch {
    pub assets: Vec<Asset>,
    pub skipped: usize,
    pub failed: usize,
}

impl RemoteImages {
    pub(crate) fn start_localization(
        &mut self,
        target: Target,
        source: String,
    ) -> std::io::Result<()> {
        let (send, result) = mpsc::sync_channel(1);
        let service = self.service.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        let started = Instant::now();
        std::thread::Builder::new()
            .name("nomder-localize".into())
            .spawn(move || {
                let batch = collect(&source, started, |url| {
                    if stop.load(Ordering::Acquire) {
                        return None;
                    }
                    let service = service.as_ref()?;
                    service
                        .load(url, MAX_BYTES as usize, Ticket::default(), network)
                        .ok()
                });
                let _ = send.send(batch);
            })?;
        self.localizing = Some(Job {
            target,
            started,
            result,
            cancelled,
        });
        Ok(())
    }
}

// Trust the decoded format, never a URL suffix or an arbitrary MIME label.
fn extension(bytes: &[u8]) -> Option<&'static str> {
    if bytes.is_empty() || bytes.len() > MAX_BYTES as usize {
        return None;
    }
    if bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'<') {
        if bytes.len() > 1024 * 1024 {
            return None;
        }
        rune::svg_rgba_with_options(bytes, &rune::SvgRasterOptions::new(780).limits(LIMITS))
            .ok()?;
        return Some("svg");
    }
    rune::raster_rgba_contain(bytes, 780, 780, LIMITS).ok()?;
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("jpg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("gif")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("webp")
    } else {
        None
    }
}

fn collect(
    source: &str,
    started: Instant,
    mut load: impl FnMut(&Url) -> Option<Arc<[u8]>>,
) -> Batch {
    let mut batch = Batch::default();
    let mut indexes = HashMap::new();
    let mut groups: Vec<(Url, Vec<Range<usize>>)> = Vec::new();
    for (i, image) in destinations(source).enumerate() {
        if i >= MAX_REFERENCES
            || image.url.len() > MAX_URL
            || !image
                .url
                .get(..8)
                .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
        {
            batch.skipped += 1;
            continue;
        }
        let Some((mut url, span)) = Url::parse(&image.url).ok().zip(image.span) else {
            batch.skipped += 1;
            continue;
        };
        if !public_url(&url) {
            batch.skipped += 1;
            continue;
        }
        url.set_fragment(None);
        let index = if let Some(&index) = indexes.get(&url) {
            index
        } else if groups.len() == MAX_IMAGES {
            batch.skipped += 1;
            continue;
        } else {
            let index = groups.len();
            indexes.insert(url.clone(), index);
            groups.push((url, Vec::new()));
            index
        };
        groups[index].1.push(span);
    }

    let mut remaining = BATCH_BYTES;
    for (url, spans) in groups {
        if remaining == 0 || started.elapsed() >= Duration::from_secs(45) {
            batch.skipped += spans.len();
            continue;
        }
        let Some(bytes) = load(&url) else {
            batch.failed += spans.len();
            continue;
        };
        if bytes.len() > remaining {
            batch.failed += spans.len();
            continue;
        }
        remaining -= bytes.len();
        let Some(extension) = extension(&bytes) else {
            batch.failed += spans.len();
            continue;
        };
        let name = url
            .path_segments()
            .and_then(|mut s| s.next_back())
            .unwrap_or_default();
        let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
        // Signed links and queries can carry private identifiers.
        let stem = if url.query().is_some() || super::disk::key(&url).is_none() {
            "image"
        } else {
            stem
        };
        batch.assets.push(Asset {
            stem: stem.to_owned(),
            extension,
            bytes,
            spans,
        });
    }
    batch
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = include_bytes!("../../../../assets/nomder.png");

    #[test]
    fn localize_fetches_once_and_filters_private_addresses_and_untrusted_payloads() {
        let source = concat!(
            "![a](https://img.example.org/ok.jpg) ![b](https://img.example.org/ok.jpg)\n",
            "![http](http://img.example.org/test) ![private](https://127.0.0.1/test)\n",
            "![local](assets/a.png) ![file](file:///a) ![user](https://u:p@img.example.org/path)\n",
            "![bad](https://img.example.org/bad) ![missing](https://img.example.org/missing)\n",
            "![bad](https://img.example.org/bad) `![code](https://img.example.org/code)`"
        );
        let mut calls = Vec::new();
        let batch = collect(source, Instant::now(), |url| {
            calls.push(url.path().to_owned());
            match url.path() {
                "/ok.jpg" => Some(PNG.into()),
                "/bad" => Some(b"<html>not an image</html>".as_slice().into()),
                _ => None,
            }
        });
        assert_eq!(calls, ["/ok.jpg", "/bad", "/missing"]);
        assert_eq!((batch.assets.len(), batch.failed, batch.skipped), (1, 3, 5));
        assert_eq!(batch.assets[0].spans.len(), 2);
        assert_eq!(batch.assets[0].extension, "png");
        assert!(extension(b"\x89PNG\r\n\x1a\n").is_none());
        assert!(extension(&vec![0; MAX_BYTES as usize + 1]).is_none());
    }

    #[test]
    fn localize_caps_requests_and_skips_expired_batches() {
        let source = (0..70)
            .map(|i| format!("![](https://img.example.org/{i})\n"))
            .collect::<String>();
        let batch = collect(&source, Instant::now(), |_| None);
        assert_eq!((batch.failed, batch.skipped), (64, 6));
        let batch = collect(
            &source,
            Instant::now() - Duration::from_secs(46),
            |_| panic!(),
        );
        assert_eq!(batch.skipped, 70);
    }
}
