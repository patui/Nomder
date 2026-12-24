//! Animated GIF, WebP and APNG playback policy shared by local and remote image loads.
//!
//! Rune's scaled loads decode frame 0 only unless the load opts into
//! `ImageLimits::with_stream_animations_over`. With that opt-in, animations whose decoded frames
//! fit within the threshold stay fully decoded in memory, and larger ones stream: they retain
//! frame 0, the encoded bytes and at most two decoded frames.
//!
//! Preview views attach a per-image `AnimationControl` so an animation pauses while it is
//! scrolled off screen and resumes when it comes back. The image viewer draws the same `Image`
//! autonomously, so it keeps playing.
use rune::{AnimationControl, El, Image, ImageLimits, IntersectionSpec, Pixels, Tx};
use std::{
    cell::RefCell,
    collections::HashMap,
    sync::atomic::{AtomicBool, Ordering},
};

/// Animations whose decoded frames exceed this many bytes stream instead of staying in memory.
const STREAM_OVER: u64 = 8 << 20;

static REDUCED_MOTION: AtomicBool = AtomicBool::new(false);

/// Display limits for an animated-capable load. When the system asks for reduced motion, only
/// the composited first frame is decoded.
pub(crate) fn limits(base: ImageLimits) -> ImageLimits {
    if reduced_motion() {
        base.with_first_frame_only(true)
    } else {
        base.with_stream_animations_over(STREAM_OVER)
    }
}

pub(crate) fn reduced_motion() -> bool {
    REDUCED_MOTION.load(Ordering::Relaxed)
}

/// Records the OS reduced-motion preference read by the view. Returns `true` when it changed,
/// so the caller can drop decoded handles and load them again under the new policy.
pub(crate) fn set_reduced_motion(reduced: bool) -> bool {
    REDUCED_MOTION.swap(reduced, Ordering::Relaxed) != reduced
}

struct Playback {
    // Keeps the decoded animation alive while its controlled pixels are cached.
    _image: Image,
    control: AnimationControl,
    pixels: Pixels,
}

thread_local! {
    // Keyed by image id and preview slot, so two copies of one image pause independently.
    static PLAYBACK: RefCell<HashMap<([u8; 32], String), Playback>> = RefCell::default();
}

/// Wraps a ready preview image. Animated images get their own playback control, start paused
/// until the intersection observer reports them on screen, and pause again when scrolled away.
/// Still images are returned unchanged.
pub(crate) fn preview_frame(el: El, image: &Image, slot: String) -> El {
    if !image.is_animated() {
        return el;
    }
    let key = (image.id(), slot);
    let (control, pixels) = PLAYBACK.with(|map| {
        let mut map = map.borrow_mut();
        // Bound retained playback state; clearing restarts animations paused until re-observed.
        if map.len() >= 256 && !map.contains_key(&key) {
            map.clear();
        }
        let entry = map.entry(key.clone()).or_insert_with(|| {
            let control = AnimationControl::new();
            control.pause();
            let pixels = image.controlled(&control);
            Playback { _image: image.clone(), control, pixels }
        });
        (entry.control.clone(), entry.pixels.clone())
    });
    let visibility_control = control.clone();
    el.pixels(&pixels).on_intersection(
        IntersectionSpec::new(),
        move |_: &mut crate::workspace::State, entry, tx: &mut Tx| {
            if entry.is_intersecting {
                visibility_control.play();
            } else {
                visibility_control.pause();
            }
            tx.live_only();
        },
    )
}

#[cfg(test)]
pub(crate) static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduced_motion_decodes_only_the_first_frame() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_reduced_motion(false);
        let animated = limits(ImageLimits::new());
        assert_eq!(animated.stream_animations_over(), Some(STREAM_OVER));
        assert!(!animated.first_frame_only());
        assert!(set_reduced_motion(true));
        assert!(!set_reduced_motion(true));
        let still = limits(ImageLimits::new());
        assert!(still.first_frame_only());
        assert!(set_reduced_motion(false));
    }
}


#[cfg(test)]
mod decode_tests {
    use super::*;
    use std::{path::PathBuf, sync::Arc};

    const GIF: &[u8] = include_bytes!("animated_fixtures/anim.gif");
    const WEBP: &[u8] = include_bytes!("animated_fixtures/anim.webp");
    const APNG: &[u8] = include_bytes!("animated_fixtures/anim.apng");
    const LONG_GIF: &[u8] = include_bytes!("animated_fixtures/long.gif");

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nomder-anim-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn local(name: &str, ext: &str, bytes: &[u8]) -> rune::Image {
        let path = dir(name).join(format!("anim.{ext}"));
        std::fs::write(&path, bytes).unwrap();
        let cache = rune::ImageCache::new(Arc::new(|| {}));
        let image = crate::local_images::load(&cache, path);
        image.wait().unwrap();
        image
    }

    fn remote(name: &str, bytes: &'static [u8]) -> rune::Image {
        let cache = rune::ImageCache::new(Arc::new(|| {}));
        let mut remote = crate::remote_images::RemoteImages::default();
        remote.begin();
        let image = remote
            .image_with(&format!("https://images.example.org/{name}"), &cache, move |_, _| {
                Ok(Arc::from(bytes))
            })
            .unwrap();
        image.wait().unwrap();
        image
    }

    #[test]
    fn local_gif_webp_and_apng_decode_as_animations() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_reduced_motion(false);
        for (ext, bytes) in [("gif", GIF), ("webp", WEBP), ("png", APNG)] {
            let image = local(&format!("local-{ext}"), ext, bytes);
            assert!(image.is_animated(), "local .{ext} should animate");
            assert!(image.frame_count() >= 3, "local .{ext} frames {}", image.frame_count());
        }
    }

    #[test]
    fn remote_gif_webp_and_apng_decode_as_animations() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_reduced_motion(false);
        for (name, bytes) in [("a.gif", GIF), ("a.webp", WEBP), ("a.png", APNG)] {
            let image = remote(name, bytes);
            assert!(image.is_animated(), "remote {name} should animate");
            assert!(image.frame_count() >= 3, "remote {name} frames {}", image.frame_count());
        }
    }

    #[test]
    fn reduced_motion_shows_only_the_first_frame() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_reduced_motion(true);
        let l = local("reduced-local", "gif", GIF);
        let r = remote("reduced.gif", GIF);
        set_reduced_motion(false);
        for (label, image) in [("local", l), ("remote", r)] {
            assert!(!image.is_animated(), "{label} GIF must be still under reduced motion");
            assert_eq!(image.frame_count(), 1, "{label}");
        }
    }

    #[test]
    fn long_animation_streams_within_a_bounded_decoded_size() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_reduced_motion(false);
        let eager = {
            let cache = rune::ImageCache::new(Arc::new(|| {}));
            let image = cache.load(LONG_GIF.to_vec());
            image.wait().unwrap();
            image
        };
        assert_eq!(eager.frame_count(), 60);
        let streamed = local("long-local", "gif", LONG_GIF);
        assert!(streamed.is_animated());
        assert_eq!(streamed.frame_count(), 60);
        let remote_streamed = remote("long.gif", LONG_GIF);
        assert!(remote_streamed.is_animated());
        // Streaming keeps frame 0, the encoded bytes and at most two decoded frames, far below
        // the fully decoded animation.
        eprintln!(
            "eager={} streamed_local={} streamed_remote={}",
            eager.decoded_bytes(),
            streamed.decoded_bytes(),
            remote_streamed.decoded_bytes()
        );
        assert!(streamed.decoded_bytes() * 3 < eager.decoded_bytes());
        assert!(remote_streamed.decoded_bytes() * 3 < eager.decoded_bytes());
    }
}
