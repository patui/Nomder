//! Automatic HTTPS images for the active Markdown preview. Rune owns the bounded fetch and
//! decode worker pools; Nomder keeps a bounded in-memory LRU of decoded remote images.
mod attachment;
mod disk;
mod service;
#[cfg(test)]
mod swr_ui;
use reqwest::{
    StatusCode, Url,
    blocking::Client,
    dns::{Addrs, Name, Resolve, Resolving},
    header::{ACCEPT, ACCEPT_ENCODING, CONTENT_TYPE},
    redirect::Policy,
};
use rune::{Image, ImageCache, ImageError, ImageLimits};
use service::{Reply, Service, Ticket};
use std::{
    collections::{HashMap, HashSet},
    io::{self, Read},
    net::IpAddr,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const MAX_IMAGES: usize = 64;
const CACHE_ENTRIES: usize = 96;
const PARKED_DECODED_BYTES: usize = 24 * 1024 * 1024;
fn parked_over_budget(entries: usize, bytes: usize, incoming: usize) -> bool {
    entries >= CACHE_ENTRIES || bytes.saturating_add(incoming) > PARKED_DECODED_BYTES
}
const CACHE_DECODED_BYTES: usize = 64 * 1024 * 1024;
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

struct Entry {
    image: Image,
    recheck: bool,
    hidden: bool,
    candidate: Option<Image>,
    ticket: Ticket,
    last_used: u64,
    observed_image: u8,
    observed_candidate: u8,
    wanted: Arc<AtomicBool>,
}

impl Drop for Entry {
    fn drop(&mut self) {
        self.wanted.store(false, Ordering::Release);
    }
}

#[derive(Default)]
pub(crate) struct RemoteImages {
    pub(crate) menu: bool,
    service: Option<Arc<Service>>,
    doc_id: Option<u64>,
    live: Option<(u64, u64, Option<usize>)>,
    parked: HashMap<((u64, u64, Option<usize>), Url), (std::time::Instant, Entry)>,
    handles: HashMap<Url, Entry>,
    seen: HashSet<Url>,
    next: u64,
    pass: u64,
    windowed_doc: Option<u64>,
}

impl RemoteImages {
    #[cfg(test)]
    pub(crate) fn begin(&mut self) {
        self.begin_preview(None);
    }

    pub(crate) fn begin_preview(&mut self, windowed_doc: Option<u64>) {
        self.seen.clear();
        if self.windowed_doc != windowed_doc {
            self.handles
                .retain(|_, entry| entry.image.frame_count() != 0);
        }
        self.windowed_doc = windowed_doc;
        self.pass += 1;
    }

    pub(crate) fn end(&mut self) {
        // Windowed rows ask for images after view(), including on scroll-only remounts.
        // The eager pass's seen set cannot tell which of those rows is visible.
        if self.windowed_doc.is_none() {
            self.prune(CACHE_ENTRIES, CACHE_DECODED_BYTES);
        }
    }

    pub(crate) fn trim_windowed(&mut self) {
        if self.windowed_doc.is_some() {
            self.trim_lazy(MAX_IMAGES, CACHE_DECODED_BYTES);
        }
    }

    fn trim_lazy(&mut self, max_entries: usize, dec_budget: usize) {
        let mut total = self
            .handles
            .values()
            .map(|e| e.image.decoded_bytes())
            .sum::<usize>();
        if self.handles.len() <= max_entries && total <= dec_budget {
            return;
        }
        let mut order: Vec<_> = self
            .handles
            .iter()
            .map(|(url, entry)| (entry.last_used, url.clone(), entry.image.decoded_bytes()))
            .collect();
        order.sort_unstable_by_key(|(age, _, _)| *age);
        for (_, url, bytes) in order {
            if self.handles.len() <= max_entries && total <= dec_budget {
                break;
            }
            self.handles.remove(&url);
            total = total.saturating_sub(bytes);
        }
    }

    fn prune(&mut self, max_entries: usize, max_decoded_bytes: usize) {
        // Don't keep failed or pending off-screen work. Dropping also prevents
        // queued requests from starting even if the previous render still owns a clone.
        self.handles
            .retain(|url, entry| self.seen.contains(url) || entry.image.frame_count() != 0);

        let mut decoded_bytes = 0usize;
        let mut inactive = Vec::new();
        for (url, entry) in &self.handles {
            let bytes = entry.image.decoded_bytes();
            decoded_bytes = decoded_bytes.saturating_add(bytes);
            if !self.seen.contains(url) {
                inactive.push((entry.last_used, url.clone(), bytes));
            }
        }
        if self.handles.len() <= max_entries && decoded_bytes <= max_decoded_bytes {
            return;
        }

        // The 64 entries of the visible preview are never evicted mid-view.
        // On busy pages with >64 MiB of visible images, keep no inactive pixels.
        inactive
            .sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.as_str().cmp(b.1.as_str())));
        for (_, url, bytes) in inactive {
            if self.handles.len() <= max_entries && decoded_bytes <= max_decoded_bytes {
                break;
            }
            self.handles.remove(&url);
            decoded_bytes = decoded_bytes.saturating_sub(bytes);
        }
    }

    pub(crate) fn clear(&mut self) {
        self.handles.clear();
        self.parked.clear();
        self.seen.clear();
    }

    pub(crate) fn ready_count(&self) -> usize {
        self.handles
            .iter()
            .filter(|(url, entry)| {
                (self.windowed_doc.is_some() || self.seen.contains(*url)) && entry.image.is_ready()
            })
            .count()
    }

    pub(crate) fn image(&mut self, source: &str, cache: &ImageCache) -> Option<Image> {
        let ticket = Ticket::default();
        let t = ticket.clone();
        let service = self.service.clone();
        self.image_with_ticket(source, cache, ticket, move |u, max| match service {
            Some(s) => {
                #[cfg(test)]
                let f = s.fixture_fetch.get().copied().unwrap_or(network);
                #[cfg(not(test))]
                let f = network;
                s.load(u, max, t, f)
            }
            None => fetch(u, max),
        })
    }
    #[cfg(test)]
    pub(crate) fn test_storage(&mut self, dir: &std::path::Path) {
        self.service = Some(Service::new(
            dir.join("image-cache"),
            dir.join("image-prefs"),
        ));
    }
    pub(crate) fn init_user(&mut self, wake: rune::Waker) {
        self.service = Service::for_user(wake);
    }
    pub(crate) fn enabled(&self, offline: bool) -> bool {
        self.service.as_ref().is_some_and(|s| {
            if offline {
                s.offline.load(Ordering::SeqCst)
            } else {
                s.disk.load(Ordering::SeqCst)
            }
        })
    }
    pub(crate) fn finish_settings(&self) {
        if let Some(s) = &self.service {
            s.finish_settings();
        }
    }
    pub(crate) fn setting(&mut self, which: u8) {
        if let Some(s) = &self.service {
            s.settings(which);
            self.handles.clear();
            self.parked.clear();
        }
    }
    // Park bounded, already-rendered pixels for the same unchanged open preview only.
    // This does not change HTTP policy or reuse an authorized response for another document.
    pub(crate) fn live_document(
        &mut self,
        next: Option<(u64, u64, Option<usize>)>,
        still_open: impl Fn(u64) -> bool,
    ) {
        const AGE: Duration = Duration::from_secs(60);
        let offline = self.enabled(true);
        self.parked.retain(|(owner, _), (since, _)| {
            !offline && still_open(owner.0) && since.elapsed() < AGE
        });
        if self.live == next {
            return;
        }
        let previous = std::mem::replace(&mut self.live, next);
        let urls: Vec<_> = self
            .handles
            .keys()
            .filter(|u| attachment::is_origin(u))
            .cloned()
            .collect();
        for url in urls {
            let e = self.handles.remove(&url).unwrap();
            if let Some(owner) =
                previous.filter(|p| still_open(p.0) && next.is_none_or(|n| n.0 != p.0))
            {
                let t = e.ticket.lock().unwrap();
                let allowed = !offline
                    && !e.hidden
                    && !e.recheck
                    && e.candidate.is_none()
                    && e.image.frame_count() > 0
                    && t.replacement.is_none()
                    && t.meta.as_ref().is_some_and(|m| {
                        m.store
                            && !m.object.is_empty()
                            && !m.cc.split(',').any(|d| {
                                matches!(
                                    d.trim()
                                        .split('=')
                                        .next()
                                        .unwrap_or("")
                                        .trim()
                                        .to_ascii_lowercase()
                                        .as_str(),
                                    "no-cache" | "no-store" | "must-revalidate" | "private"
                                )
                            })
                    });
                drop(t);
                if allowed {
                    while !self.parked.is_empty()
                        && parked_over_budget(
                            self.parked.len(),
                            self.parked
                                .values()
                                .map(|(_, v)| v.image.decoded_bytes())
                                .sum(),
                            e.image.decoded_bytes(),
                        )
                    {
                        let k = self
                            .parked
                            .iter()
                            .min_by_key(|(_, (since, _))| *since)
                            .unwrap()
                            .0
                            .clone();
                        self.parked.remove(&k);
                    }
                    if e.image.decoded_bytes() <= PARKED_DECODED_BYTES {
                        self.parked
                            .insert((owner, url), (std::time::Instant::now(), e));
                    }
                }
            }
        }
        self.document(next.map(|n| n.0));
        let keys: Vec<_> = self
            .parked
            .keys()
            .filter(|(owner, _)| Some(*owner) == next)
            .cloned()
            .collect();
        for key in keys {
            let (_, e) = self.parked.remove(&key).unwrap();
            self.handles.insert(key.1, e);
        }
    }
    pub(crate) fn document(&mut self, id: Option<u64>) {
        if self.doc_id != id {
            let now = disk::now();
            let offline = self.enabled(true);
            self.handles.retain(|url, e| {
                let t = e.ticket.lock().unwrap();
                if attachment::is_origin(url) {
                    let Some(m) = t.meta.as_ref() else {
                        return false;
                    };
                    if offline
                        || !m.store
                        || m.object.is_empty()
                        || t.replacement.is_some()
                        || e.candidate.is_some()
                        || e.image.frame_count() == 0
                    {
                        return false;
                    }
                    let m = m.clone();
                    drop(t);
                    // A late response from the previous visit cannot reveal an old image or
                    // attach new metadata to pixels which were never committed in this visit.
                    let next = Ticket::default();
                    next.lock().unwrap().meta = Some(m);
                    e.ticket = next;
                    e.recheck = true;
                    e.hidden = true;
                    return true;
                }
                let Some(m) = &t.meta else {
                    return true;
                };
                if !m.store {
                    return false;
                }
                if now >= m.stamp && now < m.fresh {
                    return true;
                }
                if offline {
                    return !m.restricted && now >= m.stamp;
                }
                e.recheck = true;
                e.hidden = m.restricted || now < m.stamp || now >= m.fresh.saturating_add(m.swr);
                true
            });
            self.doc_id = id;
        }
    }
    pub(crate) fn refresh_results(&mut self, cache: &ImageCache) -> bool {
        let mut changed = false;
        use crate::diagnostics::Event;
        for e in self.handles.values_mut() {
            let trace = e.ticket.lock().unwrap().trace;
            if e.observed_image == 0 && e.image.error().is_some() {
                e.observed_image = 3;
                trace.emit(Event::DecodeFailed, 0);
            }
            if e.observed_image == 0 && e.image.frame_count() > 0 {
                e.observed_image = 1;
                trace.emit(Event::DecodeReady, 0);
            }
            if e.observed_image == 1 && e.image.is_resident() {
                e.observed_image = 2;
                trace.emit(Event::TextureReady, 0);
            }
            if let Some(c) = &e.candidate {
                if e.observed_candidate == 0 && c.error().is_some() {
                    e.observed_candidate = 3;
                    trace.emit(Event::UpdateDecodeFailed, 0);
                }
                if e.observed_candidate == 0 && c.frame_count() > 0 {
                    e.observed_candidate = 1;
                    trace.emit(Event::UpdateDecodeReady, 0);
                }
                if e.observed_candidate == 1 && c.is_resident() {
                    e.observed_candidate = 2;
                    trace.emit(Event::UpdateTextureReady, 0);
                }
            }
            let (update, validated) = {
                let mut t = e.ticket.lock().unwrap();
                (t.replacement.take(), std::mem::take(&mut t.validated))
            };
            if validated && update.is_none() && e.candidate.is_none() && e.hidden {
                e.hidden = false;
                changed = true;
            }
            if let Some(b) = update {
                self.next += 1;
                let mut key = [0; 32];
                key[..16].copy_from_slice(b"nomder-remote-v1");
                key[16..24].copy_from_slice(&self.next.to_le_bytes());
                let candidate =
                    cache.fetch_keyed_scaled_with_limits(key, 780., 1., LIMITS, move |_| Ok(b));
                if !e.hidden {
                    candidate.warm();
                }
                e.observed_candidate = 0;
                e.candidate = Some(candidate);
            }
            if e.candidate
                .as_ref()
                .is_some_and(|candidate| candidate.error().is_some())
            {
                e.candidate = None;
            }
            // Decode readiness is not presentation readiness. When the visible image
            // is GPU-resident, keep it bound until the new texture is also resident.
            if e.candidate.as_ref().is_some_and(|candidate| {
                candidate.frame_count() > 0
                    && (e.hidden || !e.image.is_resident() || candidate.is_resident())
            }) {
                e.image = e.candidate.take().unwrap();
                e.observed_image = e.observed_candidate;
                e.hidden = false;
                changed = true;
            }
        }
        changed
    }

    #[cfg(test)]
    fn image_with(
        &mut self,
        source: &str,
        cache: &ImageCache,
        fetcher: impl FnOnce(&Url, usize) -> Result<Arc<[u8]>, &'static str> + Send + 'static,
    ) -> Option<Image> {
        self.image_with_ticket(source, cache, Ticket::default(), fetcher)
    }
    fn image_with_ticket(
        &mut self,
        source: &str,
        cache: &ImageCache,
        ticket: Ticket,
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
        let lazy = self.windowed_doc.is_some();
        if lazy {
            self.pass += 1;
        } else {
            if self.seen.len() >= MAX_IMAGES && !self.seen.contains(&url) {
                return None;
            }
            self.seen.insert(url.clone());
        }
        if let Some(entry) = self.handles.get_mut(&url) {
            entry.last_used = self.pass;
            if std::mem::take(&mut entry.recheck) {
                if let Some(s) = &self.service {
                    s.recheck(url.clone(), entry.ticket.clone());
                }
            }
            return (!entry.hidden).then(|| entry.image.clone());
        }
        if lazy {
            self.trim_lazy(MAX_IMAGES - 1, CACHE_DECODED_BYTES);
        }
        // Scoped to this ImageCache and namespaced away from local content-addressed handles.
        self.next += 1;
        let mut key = [0; 32];
        key[..16].copy_from_slice(b"nomder-remote-v1");
        key[16..24].copy_from_slice(&self.next.to_le_bytes());
        let request = url.clone();
        let wanted = Arc::new(AtomicBool::new(true));
        let request_wanted = wanted.clone();
        let trace = ticket.lock().unwrap().trace;
        let img = cache.fetch_keyed_scaled_with_limits(key, 780., 1., LIMITS, move |max| {
            if !request_wanted.load(Ordering::Acquire) {
                trace.emit(crate::diagnostics::Event::ImageUnwanted, 0);
                return Err(ImageError(
                    "Remote image request is no longer visible".into(),
                ));
            }
            let bytes = trace
                .around(|| fetcher(&request, max))
                .map_err(|err| ImageError(err.into()))?;
            if !request_wanted.load(Ordering::Acquire) {
                trace.emit(crate::diagnostics::Event::ImageUnwanted, 0);
                return Err(ImageError(
                    "Remote image request is no longer visible".into(),
                ));
            }
            Ok(bytes)
        });
        self.handles.insert(
            url,
            Entry {
                ticket,
                candidate: None,
                recheck: false,
                hidden: false,
                image: img.clone(),
                last_used: self.pass,
                observed_image: 0,
                observed_candidate: 0,
                wanted,
            },
        );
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
    match network(url, max, None)? {
        Reply::Body(_, b) => Ok(b),
        Reply::Same(_) => Err("Unexpected validation response"),
    }
}
fn network(url: &Url, max: usize, old: Option<&disk::Meta>) -> Result<Reply, &'static str> {
    if !public_url(url) {
        return Err("Image URL is not public HTTPS");
    }
    network_impl(url, max, old, attachment::is_origin(url))
}
fn network_impl(
    url: &Url,
    max: usize,
    old: Option<&disk::Meta>,
    attachment: bool,
) -> Result<Reply, &'static str> {
    static DIRECT: OnceLock<Result<Client, reqwest::Error>> = OnceLock::new();
    static CLIENT: OnceLock<Result<Client, reqwest::Error>> = OnceLock::new();
    let direct = old.is_some() || attachment;
    let client = if direct { &DIRECT } else { &CLIENT }
        .get_or_init(|| {
            Client::builder()
                .https_only(true)
                // A proxy can independently resolve URLs and bypass the public-address filter.
                .no_proxy()
                .referer(false)
                .dns_resolver(Arc::new(PublicDns))
                .redirect(if direct {
                    Policy::none()
                } else {
                    Policy::custom(image_redirect)
                })
                .connect_timeout(Duration::from_secs(4))
                .timeout(Duration::from_secs(12))
                .pool_max_idle_per_host(1)
                .build()
        })
        .as_ref()
        .map_err(|_| "Could not initialize image networking")?;
    if attachment {
        let reply = attachment::load(client, url, max, old);
        if !matches!(reply, Err("Unsupported attachment route")) {
            return reply;
        }
        // Preserve the ordinary safe fetch on new redirects/formats, but don't associate the
        // resulting representation with an unchecked alias or send its previous validator.
        let mut fresh = network_impl(url, max, None, false)?;
        if let Reply::Body(m, _) = &mut fresh {
            m.store = false
        }
        return Ok(fresh);
    }
    let reply = transfer(client, url, max, old);
    if matches!(reply, Err("Redirect during validation")) {
        network(url, max, None)
    } else {
        reply
    }
}

#[cfg(test)]
fn download(client: &Client, url: &Url, max: usize) -> Result<Arc<[u8]>, &'static str> {
    match transfer(client, url, max, None)? {
        Reply::Body(_, b) => Ok(b),
        _ => Err("Unexpected validation response"),
    }
}
fn transfer(
    client: &Client,
    url: &Url,
    max: usize,
    old: Option<&disk::Meta>,
) -> Result<Reply, &'static str> {
    let start = disk::now();
    // The disk cache may accept Vary on these two headers because all requests use
    // these exact values for both initial loads and conditional revalidation.
    let mut request = client
        .get(url.clone())
        .header(
            ACCEPT,
            "image/png,image/jpeg,image/webp,image/gif,image/svg+xml",
        )
        .header(ACCEPT_ENCODING, "identity");
    if let Some(m) = old {
        if !m.etag.is_empty() {
            request = request.header("if-none-match", &m.etag);
        } else if !m.modified.is_empty() {
            request = request.header("if-modified-since", &m.modified);
        }
    }
    use crate::diagnostics::{Event, current, millis};
    let started = std::time::Instant::now();
    let response = request.send().map_err(|e| {
        if e.is_timeout() {
            current(Event::HttpTimeout, millis(started));
        }
        "Image download failed"
    })?;
    current(Event::HttpImage, response.status().as_u16() as u64);
    current(Event::HttpHeadersElapsed, millis(started));
    if response.url() != url || response.status().is_redirection() {
        current(Event::HttpRedirected, 0);
    }
    if matches!(response.status().as_u16(), 401 | 403 | 404 | 410) {
        return Err("Image access withdrawn");
    }
    if response.status() == StatusCode::NOT_MODIFIED {
        if old.is_none_or(|m| m.etag.is_empty() && m.modified.is_empty()) {
            return Err("Unexpected validation response");
        }
        return Ok(Reply::Same(disk::Meta::response(
            response.headers(),
            start,
            disk::now(),
            old,
        )));
    }
    if old.is_some() && response.status().is_redirection() {
        return Err("Redirect during validation");
    }
    let mut metadata = disk::Meta::response(response.headers(), start, disk::now(), None);
    metadata.store &= response.url() == url;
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
    current(Event::BodyReady, millis(started));
    Ok(Reply::Body(metadata, bytes.into()))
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

    #[test]
    fn conditional_transfer_prefers_etag_then_last_modified() {
        use std::{io::Write, net::TcpListener};
        for etag in ["\"v1\"", ""] {
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let addr = listener.local_addr().unwrap();
            let worker = std::thread::spawn(move || {
                let (mut peer, _) = listener.accept().unwrap();
                let mut buf = [0; 2048];
                let n = peer.read(&mut buf).unwrap();
                let text = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
                assert_eq!(text.contains("if-none-match: \"v1\""), !etag.is_empty());
                assert_eq!(text.contains("if-modified-since:"), etag.is_empty());
                assert!(!text.contains("referer:") && !text.contains("cookie:"));
                peer.write_all(b"HTTP/1.1 304 Not Modified\r\nCache-Control: max-age=120\r\nConnection: close\r\n\r\n").unwrap();
            });
            let m = disk::Meta {
                etag: etag.into(),
                modified: "Thu, 01 Jan 1970 00:00:01 GMT".into(),
                ..Default::default()
            };
            let url = Url::parse(&format!("http://{addr}/image")).unwrap();
            let client = Client::builder().no_proxy().build().unwrap();
            assert!(
                matches!(transfer(&client,&url,1024,Some(&m)),Ok(Reply::Same(new)) if new.fresh>=disk::now()+118)
            );
            worker.join().unwrap();
        }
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
            assert!(request.contains("accept-encoding: identity"));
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

    fn fixture_image(_: &Url, _: usize) -> Result<Arc<[u8]>, &'static str> {
        Ok(Arc::from(
            include_bytes!("../../../assets/nomder.png").as_slice(),
        ))
    }

    #[test]
    fn ten_max_size_frames_fit_but_an_eleventh_requires_eviction() {
        let bytes = 780 * 780 * 4;
        assert!(!parked_over_budget(9, 9 * bytes, bytes));
        assert!(parked_over_budget(10, 10 * bytes, bytes));
        assert!(parked_over_budget(CACHE_ENTRIES, 0, 4));
    }

    #[test]
    fn closing_last_tab_and_reopening_fresh_image_keeps_decoded_handle() {
        let cache = ImageCache::new(Arc::new(|| {}));
        let mut remote = RemoteImages::default();
        let url = "https://images.example.org/a.png";
        let ticket = Ticket::default();
        let state = ticket.clone();
        remote.document(Some(1));
        remote.begin();
        remote
            .image_with_ticket(url, &cache, ticket, move |url, cap| {
                let now = disk::now();
                state.lock().unwrap().meta = Some(disk::Meta {
                    store: true,
                    stamp: now,
                    fresh: now + 3600,
                    ..Default::default()
                });
                fixture_image(url, cap)
            })
            .unwrap()
            .wait()
            .unwrap();
        remote.end();
        remote.document(None);
        remote.begin();
        remote.end();
        remote.document(Some(2));
        remote.begin();
        let reopened = remote
            .image_with(url, &cache, |_, _| {
                panic!("fresh tab reopened from network")
            })
            .unwrap();
        assert!(
            reopened.frame_count() > 0,
            "reopening must not show the initial decode placeholder"
        );
    }

    #[test]
    fn both_open_tabs_and_closed_tab_reuse_same_frame_only_after_successful_attachment_recheck() {
        use std::sync::atomic::AtomicUsize;
        static RESTORES: AtomicUsize = AtomicUsize::new(0);
        static PERMIT: AtomicUsize = AtomicUsize::new(0);
        fn origin_check(
            _: &Url,
            _: usize,
            old: Option<&disk::Meta>,
        ) -> Result<Reply, &'static str> {
            let seq = RESTORES.fetch_add(1, Ordering::SeqCst) + 1;
            let start = std::time::Instant::now();
            while PERMIT.load(Ordering::SeqCst) < seq {
                assert!(start.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(5))
            }
            Ok(Reply::Same(
                old.expect("cold body previously persisted").clone(),
            ))
        }
        let dir = std::env::temp_dir().join(format!("nomder-tab-reuse-{}", std::process::id()));
        let svc = Service::new(dir.join("cache"), dir.join("prefs"));
        svc.fixture_fetch.set(origin_check).unwrap();
        let mut remote = RemoteImages {
            service: Some(svc.clone()),
            ..Default::default()
        };
        let cache = ImageCache::new(Arc::new(|| {}));
        let u = "https://github.com/user-attachments/assets/00000000-0000-4000-8000-000000000001";
        let initial = Ticket::default();
        let t = initial.clone();
        remote.document(Some(1));
        remote.begin();
        remote
            .image_with_ticket(u, &cache, initial, move |url, cap| {
                svc.load(url, cap, t, |_, _, _| {
                    let m = disk::Meta {
                        store: true,
                        restricted: true,
                        stamp: disk::now(),
                        fresh: disk::now(),
                        object: "1".repeat(64),
                        etag: "\"fixture\"".into(),
                        ..Default::default()
                    };
                    Ok(Reply::Body(
                        m,
                        Arc::from(include_bytes!("../../../assets/nomder.png").as_slice()),
                    ))
                })
            })
            .unwrap()
            .wait()
            .unwrap();
        remote.end();
        for (seq, next_doc) in [(1, Some(2)), (2, None)] {
            remote.document(next_doc);
            remote.begin();
            remote.end();
            remote.document(Some(1));
            remote.begin();
            assert!(
                remote
                    .image_with(u, &cache, |_, _| panic!("unexpected image load"))
                    .is_none()
            );
            let handle_seq = remote.next;
            PERMIT.store(seq, Ordering::SeqCst);
            let start = std::time::Instant::now();
            while !remote.refresh_results(&cache) {
                assert!(start.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(5))
            }
            assert!(
                remote
                    .image_with(u, &cache, |_, _| panic!("unexpected image load"))
                    .unwrap()
                    .frame_count()
                    > 0
            );
            assert_eq!(
                remote.next, handle_seq,
                "304 must not enqueue a replacement decode"
            );
            remote.end();
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn decoded_images_are_shared_across_tabs_until_explicit_reload() {
        use std::sync::atomic::AtomicUsize;
        let cache = ImageCache::new(Arc::new(|| {}));
        let mut remote = RemoteImages::default();
        let calls = Arc::new(AtomicUsize::new(0));
        let mut paint = |source| {
            remote.begin();
            let calls = calls.clone();
            let image = remote
                .image_with(source, &cache, move |url, max| {
                    calls.fetch_add(1, Ordering::SeqCst);
                    fixture_image(url, max)
                })
                .unwrap();
            assert!(image.wait().is_ok());
            remote.end();
            assert_eq!(remote.ready_count(), 1);
        };
        paint("https://images.example.org/a.png");
        paint("https://images.example.org/b.png");
        paint("https://images.example.org/a.png#same-url");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        remote.clear();
        remote.begin();
        let counter = calls.clone();
        assert!(
            remote
                .image_with(
                    "https://images.example.org/a.png",
                    &cache,
                    move |url, max| {
                        counter.fetch_add(1, Ordering::SeqCst);
                        fixture_image(url, max)
                    }
                )
                .unwrap()
                .wait()
                .is_ok()
        );
        remote.end();
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn remote_cache_evicts_oldest_inactive_images_and_drops_failures() {
        let cache = ImageCache::new(Arc::new(|| {}));
        let mut remote = RemoteImages::default();
        let paths = [
            "https://images.example.org/a.png",
            "https://images.example.org/b.png",
            "https://images.example.org/c.png",
        ];
        for path in paths {
            remote.begin();
            assert!(
                remote
                    .image_with(path, &cache, fixture_image)
                    .unwrap()
                    .wait()
                    .is_ok()
            );
            remote.end();
        }
        remote.begin();
        let a = remote.image_with(paths[0], &cache, fixture_image).unwrap();
        assert!(a.is_ready());
        let bad = "https://images.example.org/error.png";
        assert!(
            remote
                .image_with(bad, &cache, |_, _| Err("not found"))
                .unwrap()
                .wait()
                .is_err()
        );
        remote.end();

        // No tab is displaying these URLs: only the most recent successful images stay.
        remote.begin();
        remote.prune(2, usize::MAX);
        assert_eq!(remote.ready_count(), 0);
        assert!(!remote.handles.contains_key(&Url::parse(bad).unwrap()));
        assert!(!remote.handles.contains_key(&Url::parse(paths[1]).unwrap()));
        assert!(remote.handles.contains_key(&Url::parse(paths[2]).unwrap()));
        remote.prune(2, a.decoded_bytes());
        assert_eq!(remote.handles.len(), 1);
        assert!(remote.handles.contains_key(&Url::parse(paths[0]).unwrap()));
    }

    #[test]
    fn switching_away_releases_pending_requests_even_with_a_render_clone() {
        use std::sync::mpsc;
        let cache = ImageCache::new(Arc::new(|| {}));
        let mut remote = RemoteImages::default();
        let (started, seen_start) = mpsc::channel();
        let (proceed, release) = mpsc::channel();
        let url = "https://images.example.org/slow.png";
        remote.begin();
        let previous_render = remote
            .image_with(url, &cache, move |u, max| {
                started.send(()).unwrap();
                release.recv_timeout(Duration::from_secs(3)).unwrap();
                fixture_image(u, max)
            })
            .unwrap();
        remote.end();
        seen_start.recv_timeout(Duration::from_secs(3)).unwrap();
        remote.begin();
        remote.end();
        assert!(remote.handles.is_empty());
        proceed.send(()).unwrap();
        assert!(previous_render.wait().is_err());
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
