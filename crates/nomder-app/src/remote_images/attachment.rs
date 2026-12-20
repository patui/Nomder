//! Two independent resources: an uncached GitHub route and the PNG/GIF object it authorizes.
//! Resolve the route on every reuse; do not store signed URLs, cookies, or permit offline reuse.
use super::*;
use reqwest::header::{CACHE_CONTROL, HeaderMap, LOCATION};

const BUCKET: &str = "github-production-user-asset-6210df.s3.amazonaws.com";
fn uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                c == b'-'
            } else {
                c.is_ascii_hexdigit()
            }
        })
}
pub(super) fn is_origin(u: &Url) -> bool {
    u.scheme() == "https"
        && u.host_str() == Some("github.com")
        && u.port().is_none()
        && u.username().is_empty()
        && u.password().is_none()
        && u.query().is_none()
        && u.fragment().is_none()
        && u.path()
            .strip_prefix("/user-attachments/assets/")
            .is_some_and(uuid)
}
fn identity(u: &Url) -> Option<String> {
    if u.scheme() != "https"
        || u.host_str() != Some(BUCKET)
        || u.port().is_some()
        || !u.username().is_empty()
        || u.password().is_some()
        || u.fragment().is_some()
        || !u
            .path()
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/-._".contains(&b))
        || u.path().len() <= 1
    {
        return None;
    }
    let mut bare = u.clone();
    bare.set_query(None);
    // Strip only transient signature fields. All representation selectors (including S3
    // versionId or response header overrides) are part of the identity hash, never stored.
    let stable: Vec<_> = u
        .query_pairs()
        .filter(|(k, _)| {
            !matches!(
                k.as_ref(),
                "X-Amz-Algorithm"
                    | "X-Amz-Credential"
                    | "X-Amz-Date"
                    | "X-Amz-Expires"
                    | "X-Amz-SignedHeaders"
                    | "X-Amz-Signature"
                    | "X-Amz-Security-Token"
            )
        })
        .collect();
    if !stable.is_empty() {
        bare.query_pairs_mut()
            .extend_pairs(stable.iter().map(|(k, v)| (k.as_ref(), v.as_ref())));
    }

    Some(
        rune_sha::sha256(bare.as_str().as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    )
}
fn protected(h: &HeaderMap) -> bool {
    h.get_all(CACHE_CONTROL).iter().any(|v| {
        v.to_str().map_or(true, |s| {
            s.split(',').any(|d| {
                matches!(
                    d.trim()
                        .split('=')
                        .next()
                        .unwrap_or("")
                        .trim()
                        .to_ascii_lowercase()
                        .as_str(),
                    "private" | "no-store"
                )
            })
        })
    })
}
fn strong(etag: &str) -> bool {
    etag.len() >= 2
        && etag.len() <= 256
        && etag.starts_with('"')
        && etag.ends_with('"')
        && etag[1..etag.len() - 1]
            .bytes()
            .all(|b| b != b'"' && (0x21..=0x7e).contains(&b))
}
fn bound(m: &mut disk::Meta, id: String, allowed: bool) {
    m.store &= allowed
        && strong(&m.etag)
        && !m.cc.split(',').any(|d| {
            d.trim()
                .split('=')
                .next()
                .is_some_and(|k| k.trim().eq_ignore_ascii_case("private"))
        });
    m.object = id;
    m.restricted = true;
    m.fresh = m.stamp;
    m.swr = 0;
}
pub(super) fn load(
    client: &Client,
    origin: &Url,
    max: usize,
    old: Option<&disk::Meta>,
) -> Result<Reply, &'static str> {
    // This client never follows redirects and never sends cookies or an origin validator.
    use crate::diagnostics::{Event, current, millis};
    let t = std::time::Instant::now();
    let r = client
        .get(origin.clone())
        .header(
            ACCEPT,
            "image/png,image/jpeg,image/webp,image/gif,image/svg+xml",
        )
        .header(ACCEPT_ENCODING, "identity")
        .send()
        .map_err(|e| {
            if e.is_timeout() {
                current(Event::HttpTimeout, millis(t));
            }
            "Image route unavailable"
        })?;
    current(Event::HttpRoute, r.status().as_u16() as u64);
    current(Event::HttpRouteElapsed, millis(t));
    if matches!(r.status().as_u16(), 401 | 403 | 404 | 410) {
        return Err("Image access withdrawn");
    }
    if r.status() != StatusCode::FOUND {
        return Err(if r.status().is_success() || r.status().is_redirection() {
            "Unsupported attachment route"
        } else {
            "Image route unavailable"
        });
    }
    let target = r
        .headers()
        .get(LOCATION)
        .and_then(|s| s.to_str().ok())
        .and_then(|s| Url::parse(s).ok())
        .ok_or("Image location unavailable")?;
    if !public_url(&target) {
        return Err("Image destination unavailable");
    }
    let id = identity(&target);
    if id.is_none() {
        return Err("Unsupported attachment route");
    }
    let allowed = !protected(r.headers());
    drop(r);
    resolve(&target, id, allowed, old, |url, m| {
        transfer(client, url, max, m)
    })
}
fn resolve(
    target: &Url,
    id: Option<String>,
    allowed: bool,
    old: Option<&disk::Meta>,
    mut get: impl FnMut(&Url, Option<&disk::Meta>) -> Result<Reply, &'static str>,
) -> Result<Reply, &'static str> {
    let old =
        old.filter(|m| allowed && id.as_ref().is_some_and(|id| id == &m.object) && strong(&m.etag));
    let mut out = get(target, old)?;
    // A changed strong validator or newly disallowed storage cannot authorize the old
    // representation. Read the current representation once without any validators.
    if let Reply::Same(m) = &out {
        let mut check = m.clone();
        bound(&mut check, id.clone().unwrap_or_default(), allowed);
        if !check.store || old.is_none_or(|prev| prev.etag != m.etag) {
            out = get(target, None)?;
            if matches!(out, Reply::Same(_)) {
                return Err("Unexpected validation response");
            }
        }
    }
    let m = match &mut out {
        Reply::Body(m, _) | Reply::Same(m) => m,
    };
    let trusted = id.is_some();
    bound(m, id.unwrap_or_default(), trusted && allowed);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }
    fn meta(policy: &str, etag: &str) -> disk::Meta {
        let mut h = HeaderMap::new();
        h.insert("cache-control", policy.parse().unwrap());
        h.insert("etag", etag.parse().unwrap());
        disk::Meta::response(&h, 100, 100, None)
    }
    fn cdn(path: &str, query: &str) -> Url {
        url(&format!("https://{BUCKET}/{path}?{query}"))
    }
    #[test]
    fn scopes_route_and_validator_without_saving_signed_target() {
        let origin =
            url("https://github.com/user-attachments/assets/00000000-0000-4000-8000-000000000001");
        assert!(is_origin(&origin));
        for x in ["?secret=x", "/other", "#x"] {
            assert!(!is_origin(&url(&format!("{origin}{x}"))))
        }
        let target = cdn("13/image", "X-Amz-Signature=one");
        let next = cdn("13/image", "X-Amz-Signature=two");
        let id = identity(&target).unwrap();
        assert_eq!(id.len(), 64);
        assert_eq!(identity(&next).unwrap(), id);
        assert_ne!(
            identity(&cdn("13/image", "X-Amz-Signature=three&versionId=another")).unwrap(),
            id
        );
        let mut initial = meta("max-age=2592000", "\"v1\"");
        bound(&mut initial, id.clone(), true);
        assert!(initial.store && initial.restricted);
        assert_eq!((initial.fresh, initial.swr), (initial.stamp, 0));
        for (target, want_conditional) in [
            (next, true),
            (cdn("13/different", "X-Amz-Signature=two"), false),
            (
                url("https://example.org/13/image?X-Amz-Signature=two"),
                false,
            ),
        ] {
            let bound = identity(&target);
            let result = resolve(&target, bound, true, Some(&initial), |_, prior| {
                assert_eq!(prior.is_some(), want_conditional);
                let m = meta("max-age=30", "\"v1\"");
                Ok(if prior.is_some() {
                    Reply::Same(m)
                } else {
                    Reply::Body(m, Arc::from(&b"x"[..]))
                })
            })
            .unwrap();
            assert_eq!(matches!(result, Reply::Same(_)), want_conditional);
        }
    }
    #[test]
    fn changed_or_forbidden_304_requires_full_body() {
        let t = cdn("13/img", "q=one");
        let id = identity(&t).unwrap();
        let mut old = meta("max-age=60", "\"v1\"");
        bound(&mut old, id.clone(), true);
        for (policy, tag, store) in [
            ("no-store", "\"v1\"", false),
            ("private", "\"v1\"", false),
            ("max-age=99", "\"v2\"", true),
        ] {
            let mut n = 0;
            let result = resolve(&t, Some(id.clone()), true, Some(&old), |_, m| {
                n += 1;
                assert_eq!(m.is_some(), n == 1);
                let h = meta(policy, tag);
                Ok(if n == 1 {
                    Reply::Same(h)
                } else {
                    Reply::Body(h, Arc::from(&b"new"[..]))
                })
            })
            .unwrap();
            assert_eq!(n, 2);
            assert!(matches!(result,Reply::Body(ref m,_) if m.store==store && m.restricted));
        }
        assert!(!strong("W/\"v1\""));
    }
    #[test]
    fn actual_preview_switch_keeps_same_open_frame_without_new_request() {
        use crate::menu_tests::{Fixture, runtime, settle};
        use std::sync::atomic::{AtomicUsize, Ordering};
        static REQUESTS: AtomicUsize = AtomicUsize::new(0);
        static RELEASE: AtomicBool = AtomicBool::new(false);
        fn wire(_: &Url, _: usize, old: Option<&disk::Meta>) -> Result<Reply, &'static str> {
            let n = REQUESTS.fetch_add(1, Ordering::SeqCst);
            if n == 0 {
                assert!(old.is_none());
                let mut m = meta("max-age=100", "\"v1\"");
                bound(&mut m, "a".repeat(64), true);
                return Ok(Reply::Body(
                    m,
                    Arc::from(include_bytes!("../../../../assets/nomder.png").as_slice()),
                ));
            }
            assert_eq!(n, 1);
            let deadline = std::time::Instant::now() + Duration::from_secs(8);
            while !RELEASE.load(Ordering::SeqCst) {
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(3))
            }
            Ok(Reply::Same(old.unwrap().clone()))
        }
        let f = Fixture::new();
        let a=f.file("A.md","![Verified frame](https://github.com/user-attachments/assets/00000000-0000-4000-8000-000000000001)");
        let b = f.file("B.md", "# Other doc");
        let mut rt = runtime(&[]);
        let s = Service::new(f.0.join("imgs"), f.0.join("prefs"));
        s.fixture_fetch.set(wire).unwrap();
        rt.update(|st, _| {
            st.images = Some(std::rc::Rc::new(ImageCache::new(Arc::new(|| {}))));
            st.remote_images.borrow_mut().service = Some(s.clone());
            st.open(&[a.clone(), b]);
        });
        settle(&mut rt);
        let visible = |r: &rune::Runtime<crate::workspace::State>| {
            r.elements().iter().any(|e| {
                e.role == "image"
                    && e.label.as_deref() == Some("Verified frame")
                    && e.rect[3] >= 30.
            })
        };
        rt.click("select-1");
        let start = std::time::Instant::now();
        while !visible(&rt) {
            assert!(
                start.elapsed() < Duration::from_secs(6),
                "first paint never arrived"
            );
            rt.frame(0.05);
            std::thread::sleep(Duration::from_millis(5))
        }
        let first_seq = rt.state.remote_images.borrow().next;
        rt.click("select-2");
        settle(&mut rt);
        assert!(!visible(&rt));
        rt.click("select-1");
        for _ in 0..12 {
            rt.frame(1. / 60.);
            assert!(visible(&rt), "switch introduced a placeholder");
        }
        assert_eq!(rt.state.remote_images.borrow().next, first_seq);
        assert_eq!(REQUESTS.load(Ordering::SeqCst), 1);
        rt.update(|st, _| st.close(st.active));
        settle(&mut rt);
        rt.update(|st, _| st.open(std::slice::from_ref(&a)));
        settle(&mut rt);
        assert!(!visible(&rt), "closed tab incorrectly reused a live frame");
        let start = std::time::Instant::now();
        while REQUESTS.load(Ordering::SeqCst) < 2 {
            assert!(start.elapsed() < Duration::from_secs(5));
            rt.frame(0.03);
            std::thread::sleep(Duration::from_millis(3));
        }
        RELEASE.store(true, Ordering::SeqCst);
        while !visible(&rt) {
            assert!(start.elapsed() < Duration::from_secs(5));
            rt.frame(0.03);
            std::thread::sleep(Duration::from_millis(3));
        }
        assert_eq!(REQUESTS.load(Ordering::SeqCst), 2);
    }
    #[test]
    fn no_store_origin_never_sends_old_validator() {
        let t = cdn("13/img", "q=one");
        let id = identity(&t).unwrap();
        let mut old = meta("max-age=60", "\"v1\"");
        bound(&mut old, id.clone(), true);
        let out = resolve(&t, Some(id), false, Some(&old), |_, prev| {
            assert!(prev.is_none());
            Ok(Reply::Body(old.clone(), Arc::from(&b"x"[..])))
        })
        .unwrap();
        assert!(matches!(out,Reply::Body(ref m,_) if !m.store));
    }
}
