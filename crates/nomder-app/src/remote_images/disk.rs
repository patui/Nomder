//! Private, bounded storage of encoded HTTPS images. Disk format never contains the resource URL.
use reqwest::{Url, header::HeaderMap};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
const LIMIT: usize = 8 * 1024 * 1024;
pub(super) const BUDGET: u64 = 200 * 1024 * 1024;
static SEQ: AtomicU64 = AtomicU64::new(0);
pub(super) fn now() -> u64 {
    seconds(SystemTime::now())
}
fn seconds(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}
#[derive(Clone, Debug, Default)]
pub(super) struct Meta {
    pub stamp: u64,
    pub fresh: u64,
    pub swr: u64,
    pub restricted: bool,
    pub store: bool,
    pub etag: String,
    pub modified: String,
    pub cc: String,
    pub expires: String,
    pub object: String,
}
fn string(h: &HeaderMap, k: &str) -> Option<String> {
    let v = h.get(k)?.to_str().ok()?;
    (v.len() <= 1024 && v.bytes().all(|b| (32..127).contains(&b))).then(|| v.to_owned())
}
fn date(s: &str) -> Option<u64> {
    httpdate::parse_http_date(s).ok().map(seconds)
}
impl Meta {
    pub fn response(h: &HeaderMap, start: u64, end: u64, old: Option<&Self>) -> Self {
        let old = old.cloned().unwrap_or_default();
        let mut good = true;
        let mut directives = Vec::new();
        for v in h.get_all("cache-control") {
            match v.to_str() {
                Ok(s) if s.len() <= 1024 && !s.contains(['\n', '\r']) => directives.push(s),
                _ => good = false,
            }
        }
        let cc = if directives.is_empty() {
            old.cc
        } else {
            directives.join(",")
        };
        let mut max = None;
        let mut swr = 0;
        let mut no_cache = false;
        let mut must = false;
        for d in cc.split(',') {
            let (k, v) = d.trim().split_once('=').unwrap_or((d.trim(), ""));
            let n = v.trim().trim_matches('"').parse::<u64>().ok();
            match k.trim().to_ascii_lowercase().as_str() {
                "no-store" => good = false,
                "no-cache" => no_cache = true,
                "must-revalidate" => must = true,
                "max-age" => {
                    if max.is_some() || n.is_none() {
                        good = false
                    }
                    max = n
                }
                "stale-while-revalidate" => swr = n.unwrap_or(0),
                _ => (),
            }
        }
        let expires = string(h, "expires").unwrap_or(old.expires);
        let base = string(h, "date").and_then(|s| date(&s)).unwrap_or(end);
        let age = h
            .get("age")
            .map_or(0, |v| {
                v.to_str()
                    .ok()
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(u64::MAX)
            })
            .saturating_add(end.saturating_sub(start))
            .max(end.saturating_sub(base));
        let life = max.unwrap_or_else(|| date(&expires).unwrap_or(0).saturating_sub(base));
        let (fresh, swr) = if no_cache {
            (end, 0)
        } else {
            (
                end.saturating_add(life.saturating_sub(age)),
                if must {
                    0
                } else {
                    life.saturating_add(swr.min(24 * 3600))
                        .saturating_sub(age)
                        .saturating_sub(life.saturating_sub(age))
                },
            )
        };
        Self {
            stamp: end,
            fresh,
            swr,
            restricted: no_cache || must,
            store: good
                && stable_vary(h)
                && !h.contains_key("set-cookie")
                && cc.len() <= 1024
                && !cc.contains("://")
                && !expires.contains("://")
                && !["etag", "last-modified"]
                    .iter()
                    .any(|name| string(h, name).is_some_and(|s| s.contains("://"))),
            etag: string(h, "etag").unwrap_or(old.etag),
            modified: string(h, "last-modified").unwrap_or(old.modified),
            cc,
            expires,
            object: String::new(),
        }
    }
    // Older attachment writes forced restricted/stale even when Cache-Control
    // still allowed reuse. Restore the stored HTTP freshness on read.
    fn restore_forced_freshness(&mut self) {
        if self.object.is_empty() || !self.restricted || self.swr != 0 || self.fresh != self.stamp {
            return;
        }
        let mut max = None;
        let mut swr = 0;
        let mut no_cache = false;
        let mut must = false;
        for d in self.cc.split(',') {
            let (k, v) = d.trim().split_once('=').unwrap_or((d.trim(), ""));
            let n = v.trim().trim_matches('"').parse::<u64>().ok();
            match k.trim().to_ascii_lowercase().as_str() {
                "no-cache" => no_cache = true,
                "must-revalidate" => must = true,
                "max-age" => max = n,
                "stale-while-revalidate" => swr = n.unwrap_or(0),
                _ => (),
            }
        }
        if no_cache || must {
            return;
        }
        let life = max.unwrap_or_else(|| date(&self.expires).unwrap_or(0).saturating_sub(self.stamp));
        if life == 0 {
            return;
        }
        self.restricted = false;
        self.fresh = self.stamp.saturating_add(life);
        self.swr = swr.min(24 * 3600);
    }
}
// Keep this allowlist in sync with the fixed headers in transfer(). No Vary
// wildcard, cookie, authorization, or representation chosen by environment is accepted.
fn stable_vary(headers: &HeaderMap) -> bool {
    headers.get_all("vary").iter().all(|value| {
        value.to_str().is_ok_and(|value| {
            value.split(',').all(|name| {
                let name = name.trim();
                name.eq_ignore_ascii_case("accept") || name.eq_ignore_ascii_case("accept-encoding")
            })
        })
    })
}

#[cfg(test)]
#[test]
fn vary_only_accepts_representation_fields_fixed_by_nomder() {
    use reqwest::header::HeaderValue;
    let mut headers = HeaderMap::new();
    headers.append("vary", HeaderValue::from_static("Accept-Encoding"));
    headers.append("vary", HeaderValue::from_static("accept, ACCEPT-Encoding"));
    let old = Meta::response(&headers, 1, 1, None);
    assert!(old.store);
    for bad in ["*", "Cookie", "Authorization", "Accept-Language", ""] {
        let mut denied = headers.clone();
        denied.append("vary", HeaderValue::from_static(bad));
        assert!(!Meta::response(&denied, 2, 2, Some(&old)).store);
    }
}

#[cfg(test)]
#[test]
fn forced_attachment_freshness_is_restored_from_stored_cache_control() {
    let mut meta = Meta {
        stamp: 100,
        fresh: 100,
        swr: 0,
        restricted: true,
        store: true,
        cc: "max-age=2592000".into(),
        object: "a".repeat(64),
        ..Default::default()
    };
    meta.restore_forced_freshness();
    assert!(!meta.restricted);
    assert_eq!(meta.fresh, 100 + 2_592_000);
    meta.restricted = true;
    meta.fresh = meta.stamp;
    meta.cc = "no-cache".into();
    meta.restore_forced_freshness();
    assert!(meta.restricted);
    assert_eq!(meta.fresh, meta.stamp);
}

pub(super) fn key(u: &Url) -> Option<String> {
    let path = u.path().to_ascii_lowercase();
    // Query-bearing and recognizable path-signed URLs stay ephemeral, even without cache headers.
    let sensitive = [
        "signature=",
        "token=",
        "x-amz-",
        "x-goog-",
        "key-pair-id",
        "/signed/",
        "/private/",
        "/token/",
        "/authenticated/",
        "~hmac=",
        "~acl=",
        "%3d",
        "%3f",
    ];
    if u.query().is_some()
        || !super::public_url(u)
        || sensitive.iter().any(|marker| path.contains(marker))
    {
        return None;
    }
    Some(hex(&rune_sha::sha256(u.as_str().as_bytes())))
}
fn hex(b: &[u8]) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(2 * b.len());
    for x in b {
        write!(&mut s, "{x:02x}").unwrap()
    }
    s
}
fn path(dir: &Path, key: &str) -> Option<PathBuf> {
    (key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| dir.join(format!("{key}.nimg")))
}
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid cached image")
}
fn private_directory(dir: &Path, create: bool) -> io::Result<()> {
    if create {
        let mut b = fs::DirBuilder::new();
        b.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            b.mode(0o700);
        }
        b.create(dir)?;
    }
    let md = fs::symlink_metadata(dir)?;
    if !md.is_dir() {
        return Err(invalid());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if md.uid() != rustix::process::geteuid().as_raw() || md.permissions().mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "cache directory is not private",
            ));
        }
    }
    Ok(())
}
pub(super) fn read(dir: &Path, key: &str) -> io::Result<(Meta, Vec<u8>)> {
    private_directory(dir, false)?;
    let p = path(dir, key).ok_or_else(invalid)?;
    let md = fs::symlink_metadata(&p)?;
    if !md.is_file() || md.len() > LIMIT as u64 + 8192 {
        return Err(invalid());
    }
    let mut v = Vec::new();
    File::open(&p)?
        .take((LIMIT + 8193) as u64)
        .read_to_end(&mut v)?;
    let i = v
        .windows(2)
        .take(8192)
        .position(|s| s == b"\n\n")
        .ok_or_else(invalid)?;
    let mut lines = std::str::from_utf8(&v[..i])
        .map_err(|_| invalid())?
        .split('\n');
    let version = lines.next();
    if !matches!(version, Some("NIMG1" | "NIMG2")) {
        return Err(invalid());
    }
    let nums = lines
        .next()
        .ok_or_else(invalid)?
        .split(' ')
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| invalid())?;
    if nums.len() != 4 {
        return Err(invalid());
    }
    let mut field = || {
        lines
            .next()
            .and_then(|l| l.strip_prefix(':'))
            .map(str::to_owned)
            .ok_or_else(invalid)
    };
    let m = Meta {
        stamp: nums[0],
        fresh: nums[1],
        swr: nums[2],
        restricted: nums[3] != 0,
        store: true,
        etag: field()?,
        modified: field()?,
        cc: field()?,
        expires: field()?,
        object: if version == Some("NIMG2") {
            let id = field()?;
            if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(invalid());
            }
            id
        } else {
            String::new()
        },
    };
    let sum = lines.next().ok_or_else(invalid)?;
    let bytes = &v[i + 2..];
    if bytes.len() > LIMIT || sum != hex(&rune_sha::sha256(bytes)) {
        return Err(invalid());
    }
    let mut m = m;
    m.restore_forced_freshness();
    if let Ok(f) = OpenOptions::new().write(true).open(&p) {
        let _ = f.set_modified(SystemTime::now());
    }
    Ok((m, bytes.to_vec()))
}
pub(super) fn write(dir: &Path, key: &str, m: &Meta, body: &[u8], budget: u64) -> io::Result<()> {
    if !m.store || body.len() > LIMIT {
        return Err(invalid());
    }
    let p = path(dir, key).ok_or_else(invalid)?;
    private_directory(dir, true)?;
    let tmp = dir.join(format!(
        ".nimg-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let mut opt = OpenOptions::new();
    opt.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opt.mode(0o600);
    }
    let result = (|| {
        let mut f = opt.open(&tmp)?;
        write!(
            f,
            "{}\n{} {} {} {}\n:{}\n:{}\n:{}\n:{}\n{}{}\n\n",
            if m.object.is_empty() {
                "NIMG1"
            } else {
                "NIMG2"
            },
            m.stamp,
            m.fresh,
            m.swr,
            m.restricted as u8,
            m.etag,
            m.modified,
            m.cc,
            m.expires,
            if m.object.is_empty() {
                String::new()
            } else {
                format!(":{}\n", m.object)
            },
            hex(&rune_sha::sha256(body))
        )?;
        f.write_all(body)?;
        drop(f);
        fs::rename(&tmp, p)?;
        trim(dir, budget)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
pub(super) fn remove(dir: &Path, k: &str) {
    if private_directory(dir, false).is_err() {
        return;
    }
    if let Some(p) = path(dir, k) {
        let _ = fs::remove_file(p);
    }
}
pub(super) fn trim(dir: &Path, budget: u64) -> io::Result<()> {
    private_directory(dir, false)?;
    let mut files = Vec::new();
    let mut size = 0;
    for e in fs::read_dir(dir)? {
        let e = e?;
        let p = e.path();
        if p.extension().is_none_or(|s| s != "nimg")
            || p.file_stem()
                .and_then(|s| s.to_str())
                .and_then(|s| path(dir, s))
                .as_ref()
                != Some(&p)
        {
            continue;
        }
        let md = fs::symlink_metadata(&p)?;
        if md.is_file() {
            size += md.len();
            files.push((md.modified().unwrap_or(UNIX_EPOCH), p, md.len()));
        }
    }
    files.sort_unstable();
    for (_, p, n) in files {
        if size <= budget {
            break;
        }
        if fs::remove_file(p).is_ok() {
            size -= n;
        }
    }
    Ok(())
}
