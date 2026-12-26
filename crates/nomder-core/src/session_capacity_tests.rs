//! Codec-only safety acceptance for the proposed bounded v5 session format.
//! No file payloads are created or opened; each fixture uses a private profile.
use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

const V4: &[u8] = b"Nomder open tabs v4";
const V5: &[u8] = b"Nomder open tabs v5";
const RECORD_LIMIT: usize = 2048;
const BYTE_LIMIT: usize = 8 * 1024 * 1024;
const PATH_LIMIT: usize = 64 * 1024;

struct Profile(PathBuf);
impl Profile {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "nomder-session-v5-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(fs::canonicalize(dir).unwrap())
    }

    fn session(&self) -> PathBuf {
        self.0.join("open-tabs-v5")
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn target(dir: &Profile, i: usize) -> Target {
    Target::Named(dir.0.join(format!("section-{i:04}-中文.md")))
}

fn tab(target: Target, i: usize) -> Tab {
    Tab {
        target,
        view: [View::Preview, View::Editor, View::Split][i % 3],
        caret: i as u32,
        pinned: i < 12,
        reading: (i % 9 == 0).then_some(Reading {
            offset_q: (250 + i) as u32,
            width_q: 3920,
            fraction: 800_000,
            layout: 2,
            file_len: 14_000,
            source_stamp: 30_000 + i as u64,
            page_start: None,
            anchor: Some(((i + 4) as u32, -8)),
        }),
        continuous: None,
    }
}

fn ordinary(dir: &Profile, count: usize) -> Snapshot {
    let active = target(dir, count - 1);
    Snapshot::new((0..count).map(|i| tab(target(dir, i), i)), Some(&active))
}

#[test]
fn v5_roundtrips_999_1000_and_1001_ordered_tabs() {
    let profile = Profile::new();
    let path = profile.session();
    for count in [999, 1000, 1001] {
        let mut store = Session::load_v5(path.clone());
        let last = target(&profile, count - 1);
        let snapshot = Snapshot::new(
            (0..count).map(|i| {
                let key = if i % 113 == 42 {
                    Target::Untitled(Untitled {
                        id: 0x1000 + i as u128,
                        number: 1 + i as u64,
                    })
                } else {
                    target(&profile, i)
                };
                tab(key, i)
            }),
            Some(&last),
        );
        store
            .save(snapshot.clone())
            .unwrap_or_else(|e| panic!("normal {count}-tab session must not fail: {e}"));
        let bytes = fs::read(&path).unwrap();
        assert!(
            bytes.starts_with(V5),
            "enlarged capacity needs a new format"
        );
        assert!(bytes.len() < BYTE_LIMIT);
        let restored = Session::load_v5(path.clone());
        assert!(restored.has_saved_snapshot());
        assert_eq!(*restored.snapshot(), snapshot);
        assert_eq!(restored.snapshot().active(), Some(count - 1));
        assert_eq!(
            restored
                .snapshot()
                .tabs()
                .iter()
                .filter(|t| t.pinned)
                .count(),
            12
        );
        assert!(
            !profile.0.join("section-0001-中文.md").exists(),
            "codec must not write document files"
        );
    }
}

#[test]
fn v5_record_ceiling_never_overwrites_last_successful_session() {
    let profile = Profile::new();
    let path = profile.session();
    let mut store = Session::load_v5(path.clone());
    let prior = ordinary(&profile, RECORD_LIMIT);
    store
        .save(prior.clone())
        .expect("last legal short-metadata session");
    let before = fs::read(&path).unwrap();
    assert!(store.save(ordinary(&profile, RECORD_LIMIT + 1)).is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(*store.snapshot(), prior);
    assert_eq!(*Session::load_v5(path).snapshot(), prior);
}

#[test]
fn v5_total_bytes_limit_is_independent_of_record_count() {
    let profile = Profile::new();
    let path = profile.session();
    let mut store = Session::load_v5(path.clone());
    let prior = ordinary(&profile, 3);
    store.save(prior.clone()).unwrap();
    let before = fs::read(&path).unwrap();

    // Lexical path metadata only: it deliberately does not create giant paths.
    let long_dir = profile.0.join("x".repeat(16_384));
    let sample = long_dir.join("a.md");
    let per_path = encode_path(&sample).len();
    assert!(per_path < PATH_LIMIT && per_path * 600 > BYTE_LIMIT);
    let overweight = Snapshot::new(
        (0..600).map(|i| tab(Target::Named(long_dir.join(format!("{i}.md"))), i)),
        None,
    );
    assert_eq!(overweight.tabs().len(), 600);
    let err = store
        .save(overweight)
        .expect_err("each path and the count fit, but their sum exceeds the limit");
    assert!(
        err.contains("metadata"),
        "report the byte guard, not tabs: {err}"
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(*store.snapshot(), prior);
}

#[test]
fn v5_bad_path_is_rejected_at_save_even_if_snapshot_construction_is_bypassed() {
    let profile = Profile::new();
    let path = profile.session();
    let mut store = Session::load_v5(path.clone());
    let prior = ordinary(&profile, 2);
    store.save(prior.clone()).unwrap();
    let before = fs::read(&path).unwrap();
    let hostile = profile.0.join(format!("{}.md", "x".repeat(PATH_LIMIT + 1)));
    let malformed = Snapshot {
        tabs: vec![tab(Target::Named(hostile), 0)],
        active: Some(0),
    };
    assert!(
        store.save(malformed).is_err(),
        "the encoder must not write an unreadable snapshot"
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(*store.snapshot(), prior);
}

// Independent golden writer: do not reuse current MAGIC or current limits.
fn v4_example(profile: &Profile, count: u32) -> Vec<u8> {
    let mut bytes = V4.to_vec();
    bytes.extend(count.to_le_bytes());
    bytes.extend((count - 1).to_le_bytes());
    for i in 0..count {
        let Target::Named(path) = target(profile, i as usize) else {
            unreachable!()
        };
        let raw = encode_path(&path);
        bytes.extend([2, u8::from(i == 0)]); // split mode; first tab pinned
        bytes.extend(i.to_le_bytes());
        bytes.push(0);
        bytes.extend((raw.len() as u32).to_le_bytes());
        bytes.extend(raw);
        bytes.push(0);
    }
    bytes
}

#[test]
fn permits_valid_legacy_256_without_reinterpreting_oversized_v4_as_v5() {
    let profile = Profile::new();
    let old = decode(&v4_example(&profile, 256)).unwrap();
    assert_eq!(old.tabs().len(), 256);
    assert_eq!(old.active(), Some(255));
    assert!(old.tabs()[0].pinned);
    assert_eq!(old.tabs()[255].caret, 255);
    assert!(decode(&v4_example(&profile, 257)).is_none());
}

#[test]
fn v5_rejects_bad_selection_and_extra_bytes() {
    let profile = Profile::new();
    let path = profile.session();
    let mut store = Session::load_v5(path.clone());
    store.save(ordinary(&profile, 1)).unwrap();
    let bytes = fs::read(path).unwrap();
    assert!(bytes.starts_with(V5));
    let mut bad_selection = bytes.clone();
    bad_selection[V5.len() + 4..V5.len() + 8].copy_from_slice(&1u32.to_le_bytes());
    assert!(decode(&bad_selection).is_none());
    let mut extra = bytes;
    extra.push(1);
    assert!(decode(&extra).is_none());
    extra.truncate(extra.len() - 2);
    assert!(decode(&extra).is_none());
}

// Exercise the aggregate V4 limit with individually valid targets. Windows
// stores ASCII path components as UTF-16, so count encoded bytes, not chars.
fn over_v4_byte_budget(profile: &Profile) -> Snapshot {
    let unit = encode_path(Path::new("y")).len();
    let long_dir = profile.0.join("y".repeat(32_768 / unit));
    assert!(encode_path(&long_dir.join("139.md")).len() <= PATH_LIMIT);
    let snapshot = Snapshot::new(
        (0..140).map(|i| tab(Target::Named(long_dir.join(format!("{i}.md"))), i)),
        None,
    );
    assert_eq!(snapshot.tabs().len(), 140, "no target should be filtered");
    snapshot
}

#[test]
fn v5_reader_keeps_the_legacy_byte_ceiling() {
    let profile = Profile::new();
    let snapshot = over_v4_byte_budget(&profile);
    let mut data = encode(&snapshot, Format::V5).unwrap();
    assert_eq!(decode(&data).unwrap(), snapshot);
    assert!(data.len() > MAX_FILE && data.len() < BYTE_LIMIT);
    data[..V4.len()].copy_from_slice(V4);
    assert!(decode(&data).is_none(), "v4 byte ceiling is unchanged");
}

#[test]
fn v5_writer_rejects_duplicate_draft_identity_and_invalid_selection() {
    let profile = Profile::new();
    let path = profile.session();
    let mut store = Session::load_v5(path.clone());
    let prior = ordinary(&profile, 2);
    store.save(prior.clone()).unwrap();
    let before = fs::read(&path).unwrap();
    let mut invalid = prior.clone();
    invalid.active = Some(2);
    assert!(store.save(invalid).is_err());

    let reusing_draft = |number| tab(Target::Untitled(Untitled { id: 7, number }), 0);
    let invalid = Snapshot {
        tabs: vec![reusing_draft(3), reusing_draft(5)],
        active: Some(0),
    };
    assert!(store.save(invalid.clone()).is_err());
    // Written independently with the historical exact (id, number) equality.
    let mut data = encode(&invalid, Format::V4).unwrap();
    data[..V5.len()].copy_from_slice(V5);
    assert!(decode(&data).is_none());
    assert_eq!(fs::read(path).unwrap(), before);
    assert_eq!(store.snapshot(), &prior);
}

#[test]
fn opted_in_codec_does_not_change_the_legacy_writer_or_open_document_payloads() {
    let profile = Profile::new();
    let legacy = profile.0.join("open-tabs-v1");
    let snapshot = ordinary(&profile, 3);
    let mut store = Session::load(legacy.clone());
    store.save(snapshot.clone()).unwrap();
    assert!(fs::read(&legacy).unwrap().starts_with(V4));
    let mut opted_in = Session::load_v5(legacy.clone());
    assert_eq!(opted_in.snapshot(), &snapshot);
    opted_in.save(ordinary(&profile, 4)).unwrap();
    assert!(fs::read(&legacy).unwrap().starts_with(V5));
    assert!(!Session::load(legacy).has_saved_snapshot());
    assert_eq!(fs::read_dir(&profile.0).unwrap().count(), 1);
}

// The managed loader is the profile policy, not the explicit codec
// opt-in above. Exercise just the production file path independently.
fn managed(profile: &Profile) -> (PathBuf, Session) {
    let file = profile.0.join("open-tabs-v1");
    let session = Session::load_managed(file.clone());
    (file, session)
}

#[test]
fn managed_session_promotes_by_need_and_does_not_resurrect_closed_tabs() {
    let profile = Profile::new();
    let (file, mut store) = managed(&profile);
    let old = ordinary(&profile, 256);
    store.save(old.clone()).unwrap();
    let old_bytes = fs::read(&file).unwrap();
    assert!(old_bytes.starts_with(V4));
    let (_, mut store) = managed(&profile);
    assert_eq!(store.snapshot(), &old);
    let expanded = ordinary(&profile, 257);
    store.save(expanded.clone()).unwrap();
    assert!(fs::read(&file).unwrap().starts_with(V5));
    let (_, mut reopened) = managed(&profile);
    assert_eq!(reopened.snapshot(), &expanded);

    // No second old-session filename is ever an automatic recovery source.
    fs::write(profile.0.join("open-tabs-v4.before-v5"), old_bytes).unwrap();
    reopened.save(Snapshot::default()).unwrap();
    assert!(fs::read(&file).unwrap().starts_with(V5));
    let (_, empty) = managed(&profile);
    assert!(empty.has_saved_snapshot());
    assert!(empty.snapshot().tabs().is_empty());
}

#[test]
fn managed_session_promotes_when_old_byte_budget_fills_before_record_count() {
    let profile = Profile::new();
    let (file, mut store) = managed(&profile);
    let snapshot = over_v4_byte_budget(&profile);
    store.save(snapshot.clone()).unwrap();
    assert!(fs::read(&file).unwrap().starts_with(V5));
    assert_eq!(managed(&profile).1.snapshot(), &snapshot);
    assert_eq!(fs::read_dir(&profile.0).unwrap().count(), 1);
}

#[test]
fn malformed_or_future_managed_session_remains_available_for_recovery() {
    let profile = Profile::new();
    let (file, _) = managed(&profile);
    let snapshot = ordinary(&profile, 3);
    let mut data = encode(&snapshot, Format::V5).unwrap();
    data.pop();
    for bad in [data, b"Nomder open tabs v6some future state".to_vec()] {
        fs::write(&file, &bad).unwrap();
        let (_, mut store) = managed(&profile);
        assert!(!store.has_saved_snapshot());
        assert!(store.load_error().is_some());
        assert!(store.save(Snapshot::default()).is_err());
        assert!(store.save(snapshot.clone()).is_err());
        assert_eq!(fs::read(&file).unwrap(), bad);
    }
    fs::remove_file(&file).unwrap();
    let (_, mut first_run) = managed(&profile);
    assert!(!first_run.has_saved_snapshot());
    assert!(first_run.load_error().is_none());
    first_run.save(Snapshot::default()).unwrap();
    assert!(managed(&profile).1.has_saved_snapshot());
}

#[cfg(unix)]
#[test]
fn unreadable_profile_entry_is_not_a_missing_session() {
    let profile = Profile::new();
    let (file, _) = managed(&profile);
    let untouched = profile.0.join("elsewhere");
    fs::write(&untouched, v4_example(&profile, 1)).unwrap();
    std::os::unix::fs::symlink(&untouched, &file).unwrap();
    let (_, mut store) = managed(&profile);
    assert!(!store.has_saved_snapshot());
    assert!(store.save(Snapshot::default()).is_err());
    assert!(fs::symlink_metadata(&file).unwrap().is_symlink());
    assert_eq!(fs::read(untouched).unwrap(), v4_example(&profile, 1));
}
