use super::{
    PollCadence, QuietStamp, WakeReason, QUIET_FULL_INTERVAL, decide, linux_rss_anon_kb,
};
use crate::state_slots::CoarseClock;
use crate::workspace::{Mode, State};
use std::time::{Duration, Instant};

fn base_stamp() -> QuietStamp {
    QuietStamp::default()
}

fn armed_at(stamp: QuietStamp, t0: Instant, now_ms: i64) -> PollCadence {
    let mut cadence = PollCadence::default();
    cadence.last_stamp = stamp;
    cadence.last_full = Some(t0);
    cadence.coarse = CoarseClock::from_ms(now_ms);
    cadence
}

#[test]
fn quiet_frames_skip_maintenance_until_interval_or_stamp_change() {
    let cadence = PollCadence::default();
    let stamp = base_stamp();
    let t0 = Instant::now();
    let plan = decide(&cadence, stamp, t0, 1_000);
    assert!(plan.run_maintenance);
    assert_eq!(plan.wake, WakeReason::Stamp);

    let armed = armed_at(stamp, t0, 1_000);
    let soon = t0 + Duration::from_millis(10);
    let skipped = decide(&armed, stamp, soon, 1_000);
    assert!(!skipped.run_maintenance, "unchanged quiet stamp inside interval must skip");
    assert_eq!(skipped.wake, WakeReason::Quiet);

    let later = t0 + QUIET_FULL_INTERVAL;
    let due = decide(&armed, stamp, later, 1_000);
    assert!(due.run_maintenance, "quiet interval elapsed forces a full pass");
}

#[test]
fn urgent_autosave_and_recovery_never_skip() {
    let t0 = Instant::now();
    let cadence = armed_at(base_stamp(), t0, 1_000);

    let mut autosave = base_stamp();
    autosave.autosave_armed = true;
    let plan = decide(&cadence, autosave, t0 + Duration::from_millis(5), 1_000);
    assert!(plan.run_maintenance);
    assert_eq!(plan.wake, WakeReason::Autosave);

    let mut recovery = base_stamp();
    recovery.pending_reload = true;
    let plan = decide(&cadence, recovery, t0 + Duration::from_millis(5), 1_000);
    assert!(plan.run_maintenance);
    assert_eq!(plan.wake, WakeReason::Recovery);
}

#[test]
fn startup_blocking_and_find_workers_stay_urgent() {
    let t0 = Instant::now();
    let cadence = armed_at(base_stamp(), t0, 1_000);

    let mut startup = base_stamp();
    startup.startup_blocking = true;
    assert_eq!(
        decide(&cadence, startup, t0 + Duration::from_millis(1), 1_000).wake,
        WakeReason::Startup
    );

    let mut find = base_stamp();
    find.find_worker = true;
    assert_eq!(
        decide(&cadence, find, t0 + Duration::from_millis(1), 1_000).wake,
        WakeReason::Index
    );
}

#[test]
fn second_boundary_forces_full_poll_without_stamp_change() {
    let stamp = base_stamp();
    let t0 = Instant::now();
    let cadence = armed_at(stamp, t0, 1_000);
    let plan = decide(&cadence, stamp, t0 + Duration::from_millis(5), 2_000);
    assert!(plan.run_maintenance);
    assert_eq!(plan.wake, WakeReason::Second);
}

#[test]
fn stamp_capture_is_content_free_and_tracks_mode() {
    let mut s = State::default();
    s.startup_mark_active_doc_ready();
    let stamp = QuietStamp::capture(&s);
    assert_eq!(stamp.docs_len, s.docs.len() as u32);
    assert!(!stamp.find_open);
    assert!(!stamp.autosave_armed);
    if let Some(d) = s.active_doc() {
        let expected = match d.mode {
            Mode::Live => 1,
            Mode::Editor => 2,
            Mode::Split => 3,
            Mode::Preview => 4,
        };
        assert_eq!(stamp.mode, expected);
    }
}

#[test]
fn begin_poll_cadence_counts_skips_then_runs_on_stamp_change() {
    let mut s = State::default();
    s.startup_begin_launch(crate::startup::gpu_policy::GpuPolicy::for_target(
        crate::startup::gpu_policy::PlatformTarget::Linux,
        None,
    ));
    s.startup_mark_active_doc_ready();
    // Drive startup through real frames so #176 deferred work is allowed and the
    // cadence slot has already been exercised by runtime polls.
    {
        let mut rt = crate::app::build()
            .with_state(std::mem::take(&mut s))
            .headless_runtime((1080., 760.), rune::Env::new(false, 1.));
        rt.frame(0.0);
        crate::menu_tests::settle(&mut rt);
        s = std::mem::take(&mut rt.state);
    }
    assert!(
        s.startup_allows_deferred_work(),
        "fixture must reach interactive ready so idle skips are observable"
    );

    let t0 = Instant::now();
    // Stamp change forces a full maintenance pass even if settle just polled.
    s.find_open = true;
    let opened = s.begin_poll_cadence(t0);
    assert!(opened.run_maintenance);
    assert_eq!(opened.wake, WakeReason::Find);
    let (skips0, fulls0, _) = s.poll_cadence_snapshot();
    assert!(fulls0 >= 1);

    // Closing find changes the stamp again → another full pass, then idle skips.
    s.find_open = false;
    let closed = s.begin_poll_cadence(t0 + Duration::from_millis(1));
    assert!(closed.run_maintenance);
    assert_eq!(closed.wake, WakeReason::Stamp);
    let (_, fulls1, _) = s.poll_cadence_snapshot();
    assert!(fulls1 > fulls0);

    let stamp = QuietStamp::capture(&s);
    assert!(!stamp.urgent(), "interactive idle stamp must not be urgent");
    let skipped = s.begin_poll_cadence(t0 + Duration::from_millis(5));
    assert!(!skipped.run_maintenance);
    let (skips1, fulls2, wake) = s.poll_cadence_snapshot();
    assert!(skips1 > skips0);
    assert_eq!(fulls2, fulls1);
    assert_eq!(wake, WakeReason::Quiet);
}

#[test]
fn linux_rss_anon_is_optional_and_never_fabricated_elsewhere() {
    let rss = linux_rss_anon_kb();
    #[cfg(target_os = "linux")]
    {
        if let Some(kb) = rss {
            assert!(kb > 0);
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        assert!(rss.is_none(), "non-Linux must not invent RssAnon");
    }
}
