use super::*;
use std::sync::{Arc, Mutex};

static A: Slot<u32> = Slot::new();
static B: Slot<String> = Slot::new();
static POLLED: Slot<u32> = Slot::new_untracked_mut();
static NEVER: Slot<u8> = Slot::new();
static PLAIN: Slot<u8> = Slot::new();

fn panic_location(f: impl FnOnce() + std::panic::UnwindSafe) -> (String, String) {
    static HOOK_LOCK: Mutex<()> = Mutex::new(());
    let _serial = HOOK_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let seen: Arc<Mutex<Option<(String, String)>>> = Arc::new(Mutex::new(None));
    let sink = Arc::clone(&seen);
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        *sink.lock().unwrap() = Some((info.to_string(), location));
    }));
    let result = std::panic::catch_unwind(f);
    std::panic::set_hook(previous);
    assert!(result.is_err(), "expected a panic");
    seen.lock().unwrap().clone().expect("panic hook recorded")
}

#[test]
fn slots_store_typed_values_independently() {
    let mut slots = StateSlots::new();
    slots.register(&A, 1);
    slots.register(&B, "b".to_owned());
    assert_eq!(slots.len(), 2);
    *slots.get_mut(&A) = 7;
    assert_eq!(*slots.get(&A), 7);
    assert_eq!(slots.get(&B), "b");
    assert!(slots.estimated_heap_bytes() > 0);
}

#[test]
fn separate_windows_do_not_share_slot_values() {
    static W: Slot<u32> = Slot::new();
    let mut first = StateSlots::new();
    let mut second = StateSlots::new();
    first.register(&W, 1);
    second.register(&W, 2);
    *first.get_mut(&W) = 10;
    assert_eq!(*second.peek(&W), 2, "writing one window's slot must not leak into another");
}

#[test]
fn missing_slot_panics_at_the_caller() {
    let slots = StateSlots::new();
    let (message, location) = panic_location(std::panic::AssertUnwindSafe(|| {
        let _ = slots.get(&NEVER);
    }));
    assert!(message.contains("not registered"), "{message}");
    assert!(location.contains("state_slots_tests.rs:"), "panic blamed {location}");
}

#[test]
fn duplicate_registration_panics_at_the_caller() {
    static D: Slot<u32> = Slot::new();
    let mut slots = StateSlots::new();
    slots.register(&D, 1);
    let (message, location) = panic_location(std::panic::AssertUnwindSafe(|| {
        slots.register(&D, 2);
    }));
    assert!(message.contains("already registered"), "{message}");
    assert!(location.contains("state_slots_tests.rs:"), "panic blamed {location}");
    assert_eq!(*slots.peek(&D), 1);
}

#[test]
fn tracked_reads_invalidate_only_for_the_slot_read() {
    static X: Slot<u32> = Slot::new();
    static Y: Slot<u32> = Slot::new();
    let mut slots = StateSlots::new();
    slots.register(&X, 0);
    slots.register(&Y, 0);
    let (_, reads_x) = rune::tracked_reads(|| {
        let _ = slots.get(&X);
    });
    *slots.get_mut(&Y) = 5;
    assert!(!reads_x.changed(), "writing another slot must not invalidate this reader");
    *slots.get_mut(&X) = 5;
    assert!(reads_x.changed(), "writing the read slot invalidates its reader");
}

#[test]
fn polling_a_split_slot_does_not_bump_its_version_until_touched() {
    let mut slots = StateSlots::new();
    slots.register(&POLLED, 0);
    let (_, reads) = rune::tracked_reads(|| {
        let _ = slots.get(&POLLED);
    });
    let before = slots.version(&POLLED);
    for i in 0..100 {
        *slots.poll_mut(&POLLED) = i;
    }
    assert_eq!(slots.version(&POLLED), before);
    assert!(!reads.changed(), "steady-state polling must not invalidate readers");
    slots.touch(&POLLED);
    assert!(reads.changed(), "a real change notifies readers");
    assert_eq!(*slots.peek(&POLLED), 99);
}

#[test]
fn untracked_poll_on_a_plain_slot_is_rejected() {
    let mut slots = StateSlots::new();
    slots.register(&PLAIN, 0);
    let (message, _) = panic_location(std::panic::AssertUnwindSafe(|| {
        let _ = slots.poll_mut(&PLAIN);
    }));
    assert!(message.contains("new_untracked_mut"), "{message}");
}

#[test]
fn coarse_clock_changes_only_when_the_second_changes() {
    let mut clock = CoarseClock::from_ms(10_000);
    for ms in [10_001, 10_250, 10_999] {
        assert!(!clock.refresh(ms), "sub-second refresh at {ms} must report no change");
    }
    assert!(clock.refresh(11_000));
    assert_eq!(clock.second_ms(), 11_000);
    assert_eq!(clock.minute_ms(), 0);
    assert!(clock.refresh(60_000));
    assert_eq!(clock.minute_ms(), 60_000);
}

#[test]
fn host_traits_are_object_safe_and_coarse_reads_do_not_invalidate() {
    struct Host {
        now: i64,
        status: String,
        clock: Tracked<i64>,
    }
    impl AppEnv for Host {
        fn now_ms(&self) -> i64 {
            self.now
        }
    }
    impl AppFeedback for Host {
        fn show_status(&mut self, message: String) {
            self.status = message;
        }
    }
    impl AppOverlays for Host {}

    let mut host = Host { now: 125_500, status: String::new(), clock: Tracked::new(0) };
    let (_, reads) = rune::tracked_reads(|| {
        let env: &dyn AppEnv = &host;
        assert_eq!(env.now_minute_ms(), 120_000);
        assert_eq!(env.now_second_ms(), 125_000);
        let _ = &*host.clock;
    });
    let feedback: &mut dyn AppFeedback = &mut host;
    feedback.show_status("saved".into());
    let overlays: &mut dyn AppOverlays = &mut host;
    overlays.on_overlay_opened("settings");
    overlays.on_overlay_closed("settings");
    assert_eq!(host.status, "saved");
    assert!(!reads.changed());
    let env: &dyn AppEnv = &host;
    assert_eq!(env.now_second_ms(), 125_000, "coarse clock reads are pure");
}

#[test]
fn code_copy_pilot_moves_confirmation_out_of_direct_state_fields() {
    let mut s = crate::workspace::State::default();
    assert_eq!(s.slots.len(), 12, "registers the code-copy, overlay toast, narrow layout, motion tracker, experimental window material, search index, residency scheduler, incremental markdown, staged startup, multi-caret, poll cadence, and diagnostics export slots");
    assert!(!s.poll_code_copy(0.0));
    let _ = s.code_copy_mut();
    let _ = s.code_copy();
    let input = crate::app_log::ReportInput {
        autosave: false,
        remote_images: false,
        tabs: 1,
        unavailable_tabs: 0,
        dirty_tabs: 0,
        state_slots: s.slots.len(),
        state_slot_bytes: s.slots.estimated_heap_bytes(),
    };
    let report = crate::app_log::report(None, &input);
    assert!(report.contains("\"state_slots\": {\"count\": 12"), "{report}");
}
