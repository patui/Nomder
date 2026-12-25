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
// Append to crates/nomder-app/src/remote_images/swr_ui.rs.
// Run cargo test --locked -p nomder --features rune/tooling stale_pixels_never_flash -- --ignored --nocapture.
#[test]
#[ignore = "requires Rune tooling and a headless GPU API backend"]
fn stale_pixels_never_flash() {
    use std::time::Instant;
    static PHASE: AtomicUsize = AtomicUsize::new(0);
    static STARTED: AtomicUsize = AtomicUsize::new(0);
    static RELEASE: AtomicUsize = AtomicUsize::new(0);
    static FINISHED: AtomicUsize = AtomicUsize::new(0);
    const RED:&[u8]=br##"<svg xmlns="http://www.w3.org/2000/svg" width="180" height="120"><rect width="180" height="120" fill="#dd1622"/></svg>"##;
    const GREEN:&[u8]=br##"<svg xmlns="http://www.w3.org/2000/svg" width="180" height="120"><rect width="180" height="120" fill="#13b132"/></svg>"##;
    fn fixture(_: &Url, _: usize, old: Option<&disk::Meta>) -> Result<Reply, &'static str> {
        let phase = PHASE.load(Ordering::SeqCst);
        STARTED.store(phase, Ordering::SeqCst);
        // Hold the mock response until the test releases it. A wall-clock limit here
        // races slow software-GPU frames: the stale pixels can already be on screen
        // while the held response is still correct, and a panic on this worker kills
        // revalidation before the test can release it. The test thread bounds the wait.
        while RELEASE.load(Ordering::SeqCst) < phase {
            std::thread::sleep(Duration::from_millis(3));
        }
        let outcome = match phase {
            1 => Ok(Reply::Same(old.unwrap().clone())),
            2 => Ok(Reply::Body(old.unwrap().clone(), Arc::from(GREEN))),
            3 => Err("simulated timeout"),
            5 => Ok(Reply::Body(
                old.unwrap().clone(),
                Arc::from(&b"broken-image"[..]),
            )),
            _ => panic!("offline performed HTTP"),
        };
        FINISHED.store(phase, Ordering::SeqCst);
        outcome
    }
    fn has_color(bytes: &[u8], red: bool) -> bool {
        bytes
            .chunks_exact(4)
            .filter(|p| {
                if red {
                    p[0] > 175 && p[1] < 65 && p[2] < 80
                } else {
                    p[0] < 65 && p[1] > 135 && p[2] < 90
                }
            })
            .take(100)
            .count()
            == 100
    }
    let f = Fixture::new();
    let u = Url::parse("https://images.example.invalid/cache.svg").unwrap();
    let a = f.file("SWR.md", &format!("![Solid fixture]({u})"));
    let dir = f.0.join("images");
    for phase in 1..=5 {
        PHASE.store(phase, Ordering::SeqCst);
        let now = disk::now() - 3;
        let m = disk::Meta {
            store: true,
            stamp: now,
            fresh: now,
            swr: 60,
            etag: "\"v1\"".into(),
            cc: "max-age=0, stale-while-revalidate=60".into(),
            ..Default::default()
        };
        disk::write(&dir, &disk::key(&u).unwrap(), &m, RED, disk::BUDGET).unwrap();
        let service = Service::new(dir.clone(), f.0.join("prefs"));
        service.fixture_fetch.set(fixture).unwrap();
        if phase == 4 {
            service.offline.store(true, Ordering::SeqCst);
        }
        // Config's type is not exported by the rune facade; infer it from the constructor.
        let mut rt = crate::app::build()
            .with_state(crate::workspace::State::default())
            .headless_stepper(Default::default())
            .unwrap();
        rt.update(|s, _| {
            s.images = Some(std::rc::Rc::new(ImageCache::new(Arc::new(|| {}))));
            s.remote_images.borrow_mut().service = Some(service);
            s.open(std::slice::from_ref(&a));
        });
        // Bound by rendered frames, not wall time. Under software Vulkan a single
        // headless frame can exceed several seconds when the machine is busy, which
        // made the old 8 s deadline fail even though the cached pixels draw while
        // the response is held. The pixel check itself is unchanged.
        const MAX_HELD_FRAMES: usize = 120;
        let started_wait = Instant::now();
        let mut frames = 0usize;
        let mut saw_red = false;
        loop {
            let (frame, _) = rt.step_and_read_rgba().unwrap();
            frames += 1;
            saw_red |= has_color(&frame.bytes, true);
            if has_color(&frame.bytes, true)
                && (phase == 4 || STARTED.load(Ordering::SeqCst) == phase)
            {
                break;
            }
            assert!(
                frames < MAX_HELD_FRAMES,
                "phase {phase}: stale pixels did not draw with response held after {frames} frames ({:?}); red_seen={saw_red}; revalidation_started={}; revalidation_finished={}",
                started_wait.elapsed(),
                STARTED.load(Ordering::SeqCst),
                FINISHED.load(Ordering::SeqCst),
            );
            std::thread::sleep(Duration::from_millis(4));
        }
        assert!(FINISHED.load(Ordering::SeqCst) < phase);
        for _ in 0..5 {
            assert!(has_color(&rt.step_and_read_rgba().unwrap().0.bytes, true));
        }
        let initial = rt.state().remote_images.borrow().next;
        RELEASE.store(phase, Ordering::SeqCst);
        let mut replaced = false;
        for _ in 0..40 {
            let (frame, _) = rt.step_and_read_rgba().unwrap();
            if phase == 2 && has_color(&frame.bytes, false) {
                replaced = true;
                break;
            }
            assert!(
                has_color(&frame.bytes, true),
                "phase {phase}: old pixels disappeared"
            );
            std::thread::sleep(Duration::from_millis(4));
        }
        if phase == 2 {
            assert!(replaced);
            assert_eq!(rt.state().remote_images.borrow().next, initial + 1);
        } else {
            assert_eq!(rt.state().remote_images.borrow().next, initial);
        }
        if phase != 4 {
            assert_eq!(FINISHED.load(Ordering::SeqCst), phase);
        } else {
            assert_eq!(STARTED.load(Ordering::SeqCst), 3);
        }
    }
}
// Append to crates/nomder-app/src/remote_images/swr_ui.rs.
#[test]
#[ignore = "manual cache timing sample"]
fn measure_cache_read_verify_and_raster() {
    use std::time::Instant;
    let f = Fixture::new();
    let dir = f.0.join("cache");
    let now = disk::now();
    let meta = disk::Meta {
        store: true,
        stamp: now,
        fresh: now + 60,
        ..Default::default()
    };
    let png = include_bytes!("../../../../assets/nomder.png");
    let keys = (0..10)
        .map(|i| {
            disk::key(&Url::parse(&format!("https://images.example.invalid/{i}.png")).unwrap())
                .unwrap()
        })
        .collect::<Vec<_>>();
    for key in &keys {
        disk::write(&dir, key, &meta, png, disk::BUDGET).unwrap();
    }
    for _ in 0..5 {
        let start = Instant::now();
        let blobs = keys
            .iter()
            .map(|k| disk::read(&dir, k).unwrap().1)
            .collect::<Vec<_>>();
        let read = start.elapsed();
        let start = Instant::now();
        for b in blobs {
            std::hint::black_box(rune::raster_rgba_contain(&b, 780, 780, LIMITS).unwrap());
        }
        println!(
            "10x PNG read+verify+recency {} us; isolated raster {} us",
            read.as_micros(),
            start.elapsed().as_micros()
        );
    }
}
