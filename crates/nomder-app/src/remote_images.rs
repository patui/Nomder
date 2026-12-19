//! Automatic HTTPS images for the active Markdown preview. Rune owns the bounded fetch and
//! decode worker pools; a render pass only queues work and holds handles for that preview.
use reqwest::{
    StatusCode, Url,
    blocking::Client,
    dns::{Addrs, Name, Resolve, Resolving},
    header::{ACCEPT, CONTENT_TYPE},
    redirect::Policy,
};
use rune::{Image, ImageCache, ImageError, ImageLimits};
use std::{
    collections::{HashMap, HashSet},
    io::{self, Read},
    net::IpAddr,
    sync::{Arc, OnceLock},
    time::Duration,
};

const MAX_IMAGES: usize = 64;
const MAX_BYTES: u64 = 8 * 1024 * 1024;
const MAX_URL: usize = 4096;
const LIMITS: ImageLimits = ImageLimits::new()
    .with_max_encoded_bytes(MAX_BYTES)
    .with_max_side(780)
    .with_max_pixels(780 * 780)
    .with_max_alloc(3 * 1024 * 1024)
    .with_max_source_side(8192)
    .with_max_source_pixels(24_000_000)
    .with_max_source_alloc(96_000_000)
    .with_first_frame_only(true);

#[derive(Default)]
pub(crate) struct RemoteImages {
    handles: HashMap<Url, Image>,
    seen: HashSet<Url>,
    next: u64,
}

impl RemoteImages {
    pub(crate) fn begin(&mut self) {
        self.seen.clear();
    }

    pub(crate) fn end(&mut self) {
        // Dropping the last handle also makes Rune skip queued work for unseen images.
        self.handles.retain(|url, _| self.seen.contains(url));
        self.seen.clear();
    }

    pub(crate) fn clear(&mut self) {
        self.handles.clear();
        self.seen.clear();
    }

    pub(crate) fn ready_count(&self) -> usize {
        self.handles
            .values()
            .filter(|image| image.is_ready())
            .count()
    }

    pub(crate) fn image(&mut self, source: &str, cache: &ImageCache) -> Option<Image> {
        self.image_with(source, cache, fetch)
    }

    fn image_with(
        &mut self,
        source: &str,
        cache: &ImageCache,
        fetcher: impl FnOnce(&Url, usize) -> Result<Arc<[u8]>, &'static str> + Send + 'static,
    ) -> Option<Image> {
        if source.len() > MAX_URL {
            return None;
        }
        let mut url = Url::parse(source).ok()?;
        if !public_url(&url) {
            return None;
        }
        url.set_fragment(None);
        if self.seen.len() >= MAX_IMAGES && !self.seen.contains(&url) {
            return None;
        }
        self.seen.insert(url.clone());
        if let Some(img) = self.handles.get(&url) {
            return Some(img.clone());
        }
        // Scoped to this ImageCache and namespaced away from local content-addressed handles.
        self.next += 1;
        let mut key = [0; 32];
        key[..16].copy_from_slice(b"nomder-remote-v1");
        key[16..24].copy_from_slice(&self.next.to_le_bytes());
        let request = url.clone();
        let img = cache.fetch_keyed_scaled_with_limits(key, 780., 1., LIMITS, move |max| {
            fetcher(&request, max).map_err(|err| ImageError(err.into()))
        });
        self.handles.insert(url, img.clone());
        Some(img)
    }
}

fn public_url(url: &Url) -> bool {
    if url.scheme() != "https"
        || url.port_or_known_default() != Some(443)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.as_str().len() > MAX_URL
    {
        return false;
    }
    match url.host() {
        Some(url::Host::Domain(host)) => {
            // No single-label or local/special-use DNS names (avoid using DNS search suffixes).
            let domain = host.trim_end_matches('.');
            domain.contains('.')
                && ![".localhost", ".local", ".internal", ".home.arpa", ".onion"]
                    .iter()
                    .any(|suffix| domain.ends_with(suffix))
                && domain != "home.arpa"
        }
        Some(url::Host::Ipv4(addr)) => public_addr(addr.into()),
        Some(url::Host::Ipv6(addr)) => public_addr(addr.into()),
        None => false,
    }
}

fn public_addr(addr: IpAddr) -> bool {
    match addr {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !matches!(
                (a, b, c),
                (0 | 10 | 127 | 224..=255, _, _)
                    | (100, 64..=127, _)
                    | (169, 254, _)
                    | (172, 16..=31, _)
                    | (192, 0, 0 | 2)
                    | (192, 88, 99)
                    | (192, 168, _)
                    | (198, 18 | 19, _)
                    | (198, 51, 100)
                    | (203, 0, 113)
            )
        }
        IpAddr::V6(ip) => {
            // Restrict to global unicast and exclude documentation, protocol and transition ranges.
            let [a, b, ..] = ip.segments();
            (0x2000..=0x3fff).contains(&a)
                && !(a == 0x2001 && (b <= 0x01ff || b == 0x0db8))
                && a != 0x2002
                && a != 0x3fff
        }
    }
}

struct PublicDns;

impl Resolve for PublicDns {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            // Check the addresses actually handed to the transport, avoiding check/resolve races.
            let absolute = format!("{}.", name.as_str().trim_end_matches('.'));
            let addresses: Vec<_> = tokio::net::lookup_host((absolute.as_str(), 0))
                .await?
                .filter(|addr| public_addr(addr.ip()))
                .collect();
            if addresses.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Not a public image host",
                )
                .into());
            }
            Ok(Box::new(addresses.into_iter()) as Addrs)
        })
    }
}

fn image_redirect(attempt: reqwest::redirect::Attempt<'_>) -> reqwest::redirect::Action {
    if attempt.previous().len() >= 5 || !public_url(attempt.url()) {
        attempt.stop()
    } else {
        attempt.follow()
    }
}

fn fetch(url: &Url, max: usize) -> Result<Arc<[u8]>, &'static str> {
    static CLIENT: OnceLock<Result<Client, reqwest::Error>> = OnceLock::new();
    if !public_url(url) {
        return Err("Image URL is not public HTTPS");
    }
    let client = CLIENT
        .get_or_init(|| {
            Client::builder()
                .https_only(true)
                // A proxy can independently resolve URLs and bypass the public-address filter.
                .no_proxy()
                .referer(false)
                .dns_resolver(Arc::new(PublicDns))
                .redirect(Policy::custom(image_redirect))
                .connect_timeout(Duration::from_secs(4))
                .timeout(Duration::from_secs(12))
                .pool_max_idle_per_host(1)
                .build()
        })
        .as_ref()
        .map_err(|_| "Could not initialize image networking")?;
    download(client, url, max)
}

fn download(client: &Client, url: &Url, max: usize) -> Result<Arc<[u8]>, &'static str> {
    let response = client
        .get(url.clone())
        .header(
            ACCEPT,
            "image/png,image/jpeg,image/webp,image/gif,image/svg+xml",
        )
        .send()
        .map_err(|_| "Image download failed")?;
    if response.status() != StatusCode::OK
        || response
            .content_length()
            .is_some_and(|len| len > max as u64)
    {
        return Err("Image response unavailable or too large");
    }
    let is_svg = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|h| h.to_str().ok())
        .is_some_and(|h| {
            h.split(';')
                .next()
                .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("image/svg+xml"))
        });
    // Raster files may be served as application/octet-stream; inspect their actual signatures.
    let mut bytes = Vec::new();
    response
        .take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Image transfer failed")?;
    if bytes.len() > max || !supported_image(&bytes, is_svg) {
        return Err("Unsupported or oversized preview image");
    }
    Ok(bytes.into())
}

fn supported_image(bytes: &[u8], is_svg: bool) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(b"\xff\xd8\xff")
        || bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
        // Rune's SVG parser ignores external file and HTTP references, even in nested SVGs.
        || (is_svg && bytes.len() <= 1024 * 1024 && std::str::from_utf8(bytes).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_https_urls_and_normalized_addresses_pass() {
        for source in [
            "https://example.com/image.png",
            "https://8.8.8.8/a.gif",
            "https://cdn.example.com/a?x=1",
        ] {
            assert!(public_url(&Url::parse(source).unwrap()), "{source}");
        }
        for source in [
            "http://example.com/a",
            "https://127.0.0.1/a",
            "https://127.1/a",
            "https://2130706433/a",
            "https://[::1]/a",
            "https://[::ffff:10.10.0.2]/x",
            "https://a.local/x",
            "https://localhost/x",
            "https://host.home.arpa/x",
            "https://100.64.0.2/x",
            "https://169.254.169.254/x",
            "https://example.com:444/x",
            "https://user:secret@example.com/x",
        ] {
            assert!(!public_url(&Url::parse(source).unwrap()), "{source}");
        }
        assert!(public_addr("2606:4700::1111".parse().unwrap()));
        assert!(!public_addr("2002:7f00:0001::".parse().unwrap()));
    }

    // This tests the transfer/size/format boundary with a loopback HTTP fixture. The
    // production client rejects loopback and plaintext before it ever gets this far.
    fn fixture_response(
        raw_response: &'static [u8],
        cap: usize,
    ) -> Result<Arc<[u8]>, &'static str> {
        use std::{io::Write, net::TcpListener};
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let url = Url::parse(&format!("http://{}/image", listener.local_addr().unwrap())).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut request = [0; 2048];
            let count = stream.read(&mut request).unwrap();
            let request = String::from_utf8_lossy(&request[..count]).to_ascii_lowercase();
            assert!(request.starts_with("get /image "));
            assert!(!request.contains("referer:") && !request.contains("cookie:"));
            stream.write_all(raw_response).unwrap();
        });
        let client = Client::builder()
            .no_proxy()
            .redirect(Policy::custom(image_redirect))
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap();
        let result = download(&client, &url, cap);
        server.join().unwrap();
        result
    }

    #[test]
    fn transfer_reads_a_real_response_and_does_not_follow_insecure_redirects() {
        let valid = fixture_response(b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 8\r\n\r\n\x89PNG\r\n\x1a\n", 16).unwrap();
        assert_eq!(&*valid, b"\x89PNG\r\n\x1a\n");
        let oversized = fixture_response(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n8\r\n\x89PNG\r\n\x1a\n\r\n0\r\n\r\n", 7);
        assert!(oversized.is_err());
        assert!(
            fixture_response(
                b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/\r\nContent-Length: 0\r\n\r\n",
                16
            )
            .is_err()
        );
        assert!(
            fixture_response(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\n<html>", 16).is_err()
        );
    }

    #[test]
    fn remote_asset_decodes_on_runes_queue_without_triggering_duplicate_fetches() {
        let cache = ImageCache::new(Arc::new(|| {}));
        let mut remote = RemoteImages::default();
        remote.begin();
        assert!(
            remote
                .image_with("https://127.0.0.1/wrong.png", &cache, |_, _| {
                    panic!("blocked destinations must never be queued");
                })
                .is_none()
        );
        let image = remote
            .image_with("https://images.example.org/asset.png", &cache, |_, cap| {
                let bytes = include_bytes!("../../../assets/nomder.png");
                assert!(bytes.len() < cap);
                Ok(Arc::from(bytes.as_slice()))
            })
            .unwrap();
        let duplicate = remote
            .image_with(
                "https://images.example.org/asset.png#section",
                &cache,
                |_, _| {
                    panic!("the same normalized image must not be queued twice");
                },
            )
            .unwrap();
        assert!(image.wait().is_ok());
        assert!(duplicate.is_ready());
        assert_eq!(remote.ready_count(), 1);
        remote.end();
        remote.begin();
        remote.end();
        assert_eq!(remote.ready_count(), 0);
    }

    #[test]
    fn only_supported_bounded_image_bodies_reach_the_decoder() {
        assert!(supported_image(b"\x89PNG\r\n\x1a\n", false));
        assert!(supported_image(b"RIFF0000WEBP", false));
        assert!(!supported_image(b"<html>Not an image</html>", false));
        assert!(supported_image(b"<svg/>", true));
        assert!(!supported_image(&vec![b'x'; 1024 * 1024 + 1], true));
    }
}
