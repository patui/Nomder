//! Pure portable-name checks kept out of `image_assets.rs` (legacy size ceiling).
use super::*;

#[test]
fn portable_local_destination_rejects_fragment_percent_and_non_portable_names() {
    for good in ["assets/logo.svg", "assets/inside logo.png", "assets/a&copy;b.png", "图 片.png", "a(1).png"] {
        assert!(portable_local_destination(good), "rejected {good:?}");
    }
    for bad in ["assets/logo#1.png", "assets/100%.png", "assets/a?b.png", "assets/a:b.png", "../x.png", "assets/a\u{202e}b.png"] {
        assert!(!portable_local_destination(bad), "accepted {bad:?}");
    }
}

#[test]
fn question_mark_stem_is_sanitized_to_a_portable_hashed_name() {
    let bytes = b"png-question".as_slice();
    let stem = sanitize_stem("a?b.png".rsplit_once('.').unwrap().0);
    assert_eq!(stem, "a-b");
    let name = candidate(&stem, &short_content_hash(bytes), "png", 0);
    assert_eq!(name, format!("a-b-{}.png", short_content_hash(bytes)));
    assert!(portable_local_destination(&format!("assets/{name}")));
    assert!(!portable_local_destination("assets/a?b.png"));
}
