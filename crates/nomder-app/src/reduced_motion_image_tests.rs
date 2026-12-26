//! #60: reduced motion shows the still first frame of animated images at its real size.
use crate::menu_tests::{Fixture, runtime, settle};

const GIF: &[u8] = include_bytes!("animated_fixtures/anim.gif");
const WEBP: &[u8] = include_bytes!("animated_fixtures/anim.webp");
const APNG: &[u8] = include_bytes!("animated_fixtures/anim.apng");

fn image_rect(rt: &rune::Runtime<crate::workspace::State>) -> Option<[f32; 4]> {
    rt.elements()
        .into_iter()
        .find(|e| e.role == "image" && e.label.as_deref() == Some("Frame reference"))
        .map(|e| e.rect)
}

fn wait_ready(rt: &mut rune::Runtime<crate::workspace::State>, path: &std::path::Path) {
    for _ in 0..200 {
        rt.frame(0.03);
        if rt
            .state
            .image_handles
            .borrow()
            .get(path)
            .is_some_and(|h| h.is_ready())
        {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("image never became ready");
}

fn check_local(ext: &str, bytes: &[u8]) {
    let f = Fixture::new();
    let image_path = f.0.join(format!("anim.{ext}"));
    std::fs::write(&image_path, bytes).unwrap();
    let image_path = image_path.canonicalize().unwrap();
    let doc = f.file("doc.md", &format!("# Frames\n\n![Frame reference](anim.{ext})\n\nAfter\n"));
    let mut rt = runtime(&[doc]);
    rt.update(|s, _| {
        s.images = Some(std::rc::Rc::new(rune::ImageCache::new(std::sync::Arc::new(|| {}))));
    });
    rt.click("mode-preview");
    settle(&mut rt);
    wait_ready(&mut rt, &image_path);
    settle(&mut rt);
    let before = image_rect(&rt).expect("image element");
    assert!(before[3] > 25., "{ext}: animated image laid out before reduced motion: {before:?}");
    let old_id = rt.state.image_handles.borrow().get(&image_path).unwrap().id();

    rt.set_system_reduced_motion(true);
    // The frame that observes the preference change drops decoded handles and must
    // forget the readiness count, otherwise the reloaded first frame can settle on
    // the same count and never be published (#60).
    rt.frame(0.03);
    let forgotten = rt.state.images_ready.get() == usize::MAX;
    let mut published = false;
    for _ in 0..200 {
        rt.frame(0.03);
        std::thread::sleep(std::time::Duration::from_millis(5));
        let ready = rt.state.images_ready.get();
        if ready != usize::MAX && ready > 0 {
            published = true;
            break;
        }
    }
    settle(&mut rt);
    assert!(
        forgotten || published,
        "{ext}: reduced-motion reload did not invalidate image readiness"
    );
    assert!(published, "{ext}: reloaded first frame never counted as ready");
    let handle = rt
        .state
        .image_handles
        .borrow()
        .get(&image_path)
        .cloned()
        .expect("reloaded handle");
    assert!(handle.is_ready(), "{ext}");
    assert!(!handle.is_animated(), "{ext}: reduced motion decodes a still first frame");
    assert_eq!(handle.frame_count(), 1, "{ext}");
    assert_ne!(handle.id(), old_id, "{ext}: handle reloaded under the new policy");
    let after = image_rect(&rt).expect("image element after reduced motion");
    assert_eq!(after, before, "{ext}: first frame keeps the image dimensions");
    rt.set_system_reduced_motion(false);
    settle(&mut rt);
    crate::animated_images::set_reduced_motion(false);
}

#[test]
fn reduced_motion_transition_publishes_local_gif_first_frame() {
    let _guard = crate::animated_images::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    check_local("gif", GIF);
}

#[test]
fn reduced_motion_transition_publishes_local_webp_first_frame() {
    let _guard = crate::animated_images::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    check_local("webp", WEBP);
}

#[test]
fn reduced_motion_transition_publishes_local_apng_first_frame() {
    let _guard = crate::animated_images::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    check_local("png", APNG);
}

#[test]
fn reduced_motion_change_forgets_the_previous_ready_count() {
    let _guard = crate::animated_images::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    crate::animated_images::set_reduced_motion(false);
    let f = Fixture::new();
    let doc = f.file("plain.md", "# Title\n\nBody\n");
    let mut rt = runtime(&[doc]);
    settle(&mut rt);
    rt.state.images_ready.set(3);
    rt.set_system_reduced_motion(true);
    rt.frame(0.0);
    let seen = rt.state.images_ready.get();
    rt.set_system_reduced_motion(false);
    rt.update(|_, _| {});
    crate::animated_images::set_reduced_motion(false);
    assert_eq!(seen, usize::MAX, "preference change must forget the old ready count");
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Writes a fresh NIMG1 cache entry in the on-disk format used by remote images.
fn seed_remote_cache(cache_dir: &std::path::Path, url: &str, body: &[u8]) {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(cache_dir).unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(cache_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let key = hex(&rune_sha::sha256(url.as_bytes()));
    let mut bytes = format!(
        "NIMG1\n{now} {now} 86400 0\n:\"v1\"\n:\n:max-age=86400\n:\n{}\n\n",
        hex(&rune_sha::sha256(body))
    )
    .into_bytes();
    bytes.extend_from_slice(body);
    let path = cache_dir.join(format!("{key}.nimg"));
    std::fs::write(&path, bytes).unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
}

#[test]
fn reduced_motion_transition_publishes_cached_remote_gif_first_frame() {
    let _guard = crate::animated_images::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    crate::animated_images::set_reduced_motion(false);
    let f = Fixture::new();
    let url = "https://images.example.org/cached-anim.gif";
    seed_remote_cache(&f.0.join("image-cache"), url, GIF);
    let doc = f.file("remote.md", &format!("# Frames\n\n![Frame reference]({url})\n\nAfter\n"));
    let mut rt = runtime(&[]);
    let dir = f.0.clone();
    rt.update(|s, _| {
        s.images = Some(std::rc::Rc::new(rune::ImageCache::new(std::sync::Arc::new(|| {}))));
        s.remote_images.borrow_mut().test_storage(&dir);
        s.remote_images_enabled = true;
        s.open(std::slice::from_ref(&doc));
    });
    rt.click("mode-preview");
    let mut before = None;
    for _ in 0..300 {
        rt.frame(0.03);
        std::thread::sleep(std::time::Duration::from_millis(5));
        if let Some(r) = image_rect(&rt)
            && r[3] > 25.
            && rt.state.remote_images.borrow().ready_count() > 0
        {
            before = Some(r);
            break;
        }
    }
    let before = before.expect("cached remote GIF laid out before reduced motion");
    settle(&mut rt);

    rt.set_system_reduced_motion(true);
    rt.frame(0.03);
    let forgotten = rt.state.images_ready.get() == usize::MAX;
    let mut published = false;
    for _ in 0..300 {
        rt.frame(0.03);
        std::thread::sleep(std::time::Duration::from_millis(5));
        let ready = rt.state.images_ready.get();
        if ready != usize::MAX && rt.state.remote_images.borrow().ready_count() > 0 {
            published = true;
            break;
        }
    }
    settle(&mut rt);
    assert!(forgotten, "cached remote GIF: preference change must forget the old ready count");
    assert!(published, "cached remote GIF: reloaded first frame never became ready");
    let after = image_rect(&rt).expect("image element after reduced motion");
    assert_eq!(after, before, "cached remote GIF: first frame keeps the image dimensions");
    rt.set_system_reduced_motion(false);
    settle(&mut rt);
    crate::animated_images::set_reduced_motion(false);
}
