//! Deterministic draw-while-validating test through Nomder's real UI, with only HTTP replaced.
use super::*;
use crate::menu_tests::{Fixture, runtime};
use std::sync::atomic::{AtomicUsize, Ordering};
#[test]
fn stale_preview_stays_painted_through_delayed_304_and_replacement_200() {
    static STAGE: AtomicUsize = AtomicUsize::new(0);
    static RELEASE: AtomicUsize = AtomicUsize::new(0);
    fn response(_: &Url, _: usize, old: Option<&disk::Meta>) -> Result<Reply, &'static str> {
        let n = STAGE.fetch_add(1, Ordering::SeqCst) + 1;
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while RELEASE.load(Ordering::SeqCst) < n {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(3))
        }
        let mut m = old.unwrap().clone();
        m.stamp = disk::now();
        m.fresh = m.stamp;
        m.swr = 3600;
        Ok(if n == 1 {
            Reply::Same(m)
        } else {
            m.etag = "\"v2\"".into();
            Reply::Body(
                m,
                Arc::from(include_bytes!("../../../../tests/sample.svg").as_slice()),
            )
        })
    }
    let f = Fixture::new();
    let u = Url::parse("https://images.example.invalid/test.png").unwrap();
    let a = f.file("A.md", &format!("![Cached frame]({u})"));
    let svc = Service::new(f.0.join("imgs"), f.0.join("prefs"));
    svc.fixture_fetch.set(response).unwrap();
    let now = disk::now() - 4;
    let m = disk::Meta {
        store: true,
        stamp: now,
        fresh: now,
        swr: 3600,
        etag: "\"v1\"".into(),
        cc: "max-age=0, stale-while-revalidate=3600".into(),
        ..Default::default()
    };
    disk::write(
        &f.0.join("imgs"),
        &disk::key(&u).unwrap(),
        &m,
        include_bytes!("../../../../assets/nomder.png"),
        disk::BUDGET,
    )
    .unwrap();
    for stage in 1..=2 {
        let mut rt = runtime(&[]);
        let svc = svc.clone();
        rt.update(|s, _| {
            s.images = Some(std::rc::Rc::new(ImageCache::new(Arc::new(|| {}))));
            s.remote_images.borrow_mut().service = Some(svc);
            s.open(std::slice::from_ref(&a));
        });
        let rect = |rt: &rune::Runtime<crate::workspace::State>| {
            rt.elements()
                .into_iter()
                .find(|e| {
                    e.role == "image"
                        && e.label.as_deref() == Some("Cached frame")
                        && e.rect[3] > 25.
                })
                .map(|e| e.rect)
        };
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        let before = loop {
            rt.frame(0.03);
            if let Some(r) = rect(&rt) {
                if STAGE.load(Ordering::SeqCst) == stage {
                    break r;
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "stale frame not painted before HTTP"
            );
            std::thread::sleep(Duration::from_millis(3));
        };
        let before_key = rt.state.remote_images.borrow().next;
        for _ in 0..6 {
            rt.frame(0.03);
            assert_eq!(rect(&rt).unwrap(), before);
        }
        RELEASE.store(stage, Ordering::SeqCst);
        if stage == 1 {
            for _ in 0..30 {
                rt.frame(0.03);
                assert_eq!(rect(&rt).unwrap(), before);
                std::thread::sleep(Duration::from_millis(3));
            }
            assert_eq!(
                rt.state.remote_images.borrow().next,
                before_key,
                "304 must not decode again"
            );
        } else {
            loop {
                rt.frame(0.03);
                let current = rect(&rt).expect("old image disappeared before replacement painted");
                if current[3] / current[2] < (before[3] / before[2]) * 0.7 {
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "replacement never painted"
                );
                std::thread::sleep(Duration::from_millis(3));
            }
            assert_eq!(rt.state.remote_images.borrow().next, before_key + 1);
        }
    }
}
