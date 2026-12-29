use super::{
    StartupStage,
    gpu_policy::{
        GpuPolicy, HandoverOutcome, PlatformTarget, WINDOWS_CPU_FIRST, launch_color_scheme,
        parse_cpu_first_env,
    },
};
use crate::{
    menu_tests::{Fixture, key, settle},
    workspace::{Mode, State},
};
use nomder_core::session::{Session, Snapshot, Tab, Target, View};
use rune::{Key, Runtime};
use std::fs;

fn build_staged_runtime(state: State) -> Runtime<State> {
    crate::app::build()
        .with_state(state)
        .headless_runtime((1080., 760.), rune::Env::new(false, 1.))
}

#[test]
fn gpu_policy_restores_windows_cpu_first_with_kill_switch_and_keeps_linux_macos() {
    // #86: Windows opens on a CPU first frame again; the staged reveal patch handles the hand-over.
    assert_eq!(WINDOWS_CPU_FIRST, rune::CpuFirst::Auto);

    let arm64 = GpuPolicy::for_target(PlatformTarget::WindowsArm64, None);
    assert_eq!(arm64.default_cpu_first, rune::CpuFirst::Auto);
    assert_eq!(arm64.effective_cpu_first, rune::CpuFirst::Auto);
    assert_eq!(arm64.resize_sync, rune::ResizeSync::On);
    assert!(!arm64.arm64_safe_fallback);
    assert_eq!(arm64.policy_code(), "win_arm64_cpu_first_staged");
    assert_eq!(arm64.initial_handover_outcome(), HandoverOutcome::Pending);

    let x64 = GpuPolicy::for_target(PlatformTarget::WindowsX64, None);
    assert_eq!(x64.default_cpu_first, rune::CpuFirst::Auto);
    assert_eq!(x64.effective_cpu_first, rune::CpuFirst::Auto);
    assert_eq!(x64.resize_sync, rune::ResizeSync::On);
    assert!(!x64.arm64_safe_fallback);
    assert_eq!(x64.policy_code(), "win_x64_cpu_first_staged");
    assert_eq!(x64.initial_handover_outcome(), HandoverOutcome::Pending);

    // Linux and macOS are unchanged: Rune's GPU first frame, no resize sync.
    let linux = GpuPolicy::for_target(PlatformTarget::Linux, None);
    assert_eq!(linux.default_cpu_first, rune::CpuFirst::Off);
    assert_eq!(linux.resize_sync, rune::ResizeSync::Off);
    assert!(!linux.arm64_safe_fallback);
    assert_eq!(linux.policy_code(), "linux_gpu_first");
    assert_eq!(linux.initial_handover_outcome(), HandoverOutcome::NotApplicableDirectGpu);

    let mac = GpuPolicy::for_target(PlatformTarget::MacOs, None);
    assert_eq!(mac.default_cpu_first, rune::CpuFirst::Off);
    assert_eq!(mac.resize_sync, rune::ResizeSync::Off);
    assert_eq!(mac.policy_code(), "macos_gpu_first");

    // Kill-switch: RUNE_CPU_FIRST=0/off returns to the PR #88 pure GPU first frame.
    for raw in ["0", "off", " OFF "] {
        let off = GpuPolicy::for_target(PlatformTarget::WindowsArm64, Some(raw));
        assert_eq!(off.effective_cpu_first, rune::CpuFirst::Off, "{raw:?}");
        assert!(off.arm64_safe_fallback);
        assert_eq!(off.policy_code(), "env_override_off");
        assert_eq!(off.initial_handover_outcome(), HandoverOutcome::NotApplicableDirectGpu);
        let off_x64 = GpuPolicy::for_target(PlatformTarget::WindowsX64, Some(raw));
        assert_eq!(off_x64.effective_cpu_first, rune::CpuFirst::Off);
        assert!(!off_x64.arm64_safe_fallback);
    }

    let gpu = GpuPolicy::for_target(PlatformTarget::WindowsX64, Some("gpu"));
    assert_eq!(gpu.effective_cpu_first, rune::CpuFirst::Gpu);
    assert_eq!(gpu.policy_code(), "env_override_gpu");
    assert_eq!(gpu.initial_handover_outcome(), HandoverOutcome::Pending);

    let only = GpuPolicy::for_target(PlatformTarget::WindowsArm64, Some("only"));
    assert_eq!(only.effective_cpu_first, rune::CpuFirst::Only);
    assert_eq!(only.initial_handover_outcome(), HandoverOutcome::FallbackCpuOnly);

    // An unknown value keeps the platform default.
    let junk = GpuPolicy::for_target(PlatformTarget::WindowsArm64, Some("invalid"));
    assert_eq!(junk.effective_cpu_first, rune::CpuFirst::Auto);
    assert_eq!(junk.env_override, None);

    assert_eq!(parse_cpu_first_env("0"), Some(rune::CpuFirst::Off));
    assert_eq!(parse_cpu_first_env("prefer-gpu"), Some(rune::CpuFirst::Gpu));
    assert_eq!(parse_cpu_first_env("invalid"), None);
}

#[test]
fn launch_color_scheme_follows_the_saved_appearance_before_the_window_exists() {
    use nomder_core::theme::{AppearancePreference, ThemeState};
    assert_eq!(launch_color_scheme(AppearancePreference::System), rune::ColorScheme::System);
    assert_eq!(launch_color_scheme(AppearancePreference::Light), rune::ColorScheme::Light);
    assert_eq!(launch_color_scheme(AppearancePreference::Dark), rune::ColorScheme::Dark);

    // The scheme comes from the persisted preference, the same store init() loads for frame 1.
    let f = Fixture::new();
    let path = f.0.join("theme-store");
    let mut theme = ThemeState::load(path.clone());
    let mut pref = theme.committed();
    pref.appearance = AppearancePreference::Dark;
    assert!(theme.apply(pref).is_ok());
    let reloaded = ThemeState::load(path);
    assert_eq!(reloaded.committed().appearance, AppearancePreference::Dark);
    assert_eq!(launch_color_scheme(reloaded.committed().appearance), rune::ColorScheme::Dark);
}

#[test]
fn staged_startup_empty_workspace_reaches_interactive_ready_with_real_first_frame() {
    let mut s = State::default();
    s.startup_begin_launch(GpuPolicy::for_target(PlatformTarget::Linux, None));
    s.startup_mark_active_doc_ready();

    assert_eq!(s.startup_state().stage(), StartupStage::Stage0PreFirstFrame);
    assert!(s.active_doc().is_some(), "active doc must be ready on frame 1 (no blank splash)");
    assert!(!s.startup_allows_deferred_work());

    let mut rt = build_staged_runtime(s);
    // First frame renders real content and notes first_frame_seen.
    rt.frame(0.0);
    assert!(rt.state.startup_state().first_frame_seen.get());

    // Drive bounded post-first-frame ticks until Stage 3.
    settle(&mut rt);
    assert_eq!(rt.state.startup_state().stage(), StartupStage::Stage3InteractiveReady);
    assert!(rt.state.startup_state().first_frame_recorded());
    assert!(rt.state.startup_state().active_doc_ready_recorded());
    assert!(rt.state.startup_allows_deferred_work());

    // Steady-state Stage 3 poll is a no-op (zero idle wake overhead).
    let mut changed = true;
    rt.update(|s, tx| {
        changed = s.poll_startup(tx);
    });
    assert!(!changed, "Stage 3 must not schedule extra idle work");
}

#[test]
fn restored_many_tabs_keeps_inactive_parked_and_promotes_immediately_on_switch() {
    let f = Fixture::new();
    let session_file = f.0.join("session.json");
    let mut paths = Vec::new();
    for i in 0..16 {
        paths.push(f.file(&format!("doc-{i:02}.md"), &format!("# Heading {i}

Body {i}
")));
    }

    let tabs = paths.iter().map(|p| Tab {
        target: Target::Named(p.clone()),
        view: View::Preview,
        caret: 0,
        pinned: false,
        reading: None,
        continuous: None,
    });
    let mut seed = Session::load(session_file.clone());
    seed.save(Snapshot::new(tabs, Some(&Target::Named(paths[0].clone())))).unwrap();

    let mut s = State::default();
    s.session = Session::load(session_file);
    s.startup_begin_launch(GpuPolicy::for_target(PlatformTarget::WindowsX64, None));
    s.restore_session();
    s.startup_mark_active_doc_ready();

    assert_eq!(s.docs.len(), 16);
    assert!(s.active_doc().is_some(), "active tab must be hydrated before frame 1");
    assert_eq!(s.docs.iter().filter(|d| d.resident()).count(), 1);
    assert_eq!(s.startup_state().pending_deferred_tabs(), 15);

    // Switch immediately to tab #12 BEFORE deferred startup completes!
    let target_id = s.docs[12].id;
    assert!(!s.docs[12].resident());
    assert!(s.activate_tab(target_id));
    assert_eq!(s.active_id(), Some(target_id));
    assert!(s.docs[12].resident(), "on-demand tab switch must hydrate immediately");
    assert!(s.docs[12].editor().text.contains("Heading 12"));
    assert_eq!(s.startup_state().promoted_on_demand_count(), 1);
    assert_eq!(s.startup_state().pending_deferred_tabs(), 14);
    assert!(s.startup_state().first_input_recorded());

    // Now render first frame and settle deferred stages.
    let mut rt = build_staged_runtime(s);
    settle(&mut rt);

    assert_eq!(rt.state.startup_state().stage(), StartupStage::Stage3InteractiveReady);
    assert_eq!(rt.state.startup_state().pending_deferred_tabs(), 0);
    assert!(
        rt.state.startup_state().deferred_ticks() >= 3,
        "deferred work must span bounded ticks, got {}",
        rt.state.startup_state().deferred_ticks()
    );
    // Inactive tabs must STILL stay parked (no eager full disk reads during startup).
    let resident = rt.state.docs.iter().filter(|d| d.resident()).count();
    assert_eq!(resident, 2, "only initial active + promoted tab should be resident, got {resident}");
}

#[test]
fn immediate_typing_resize_and_early_shutdown_preserve_edits_and_session_tabs() {
    let f = Fixture::new();
    let session_file = f.0.join("early-close-session.json");
    let p0 = f.file("first.md", "# First
");
    let p1 = f.file("second.md", "# Second
");
    let p2 = f.file("third.md", "# Third
");

    let tabs = [&p0, &p1, &p2].into_iter().map(|p| Tab {
        target: Target::Named(p.clone()),
        view: View::Editor,
        caret: 0,
        pinned: false,
        reading: None,
        continuous: None,
    });
    let mut seed = Session::load(session_file.clone());
    seed.save(Snapshot::new(tabs, Some(&Target::Named(p0.clone())))).unwrap();

    let mut s = State::default();
    s.session = Session::load(session_file.clone());
    s.startup_begin_launch(GpuPolicy::for_target(PlatformTarget::WindowsArm64, None));
    s.restore_session();
    s.startup_mark_active_doc_ready();

    let mut rt = build_staged_runtime(s);
    // Render frame 1, resize during startup, and immediately type before Stage 3 completes.
    rt.frame(0.0);
    rt.update(|s, tx| {
        s.set_mode(Mode::Editor, tx);
        crate::ui::narrow::sync_width(s, 720.0);
        let _ = crate::ui::narrow::flush_noted_width(s);
    });
    let active_id = rt.state.active_id().unwrap();
    rt.frame(0.0);
    rt.click(&format!("source-{active_id}"));
    key(&mut rt, Key::Text("typed-early".into()));
    rt.frame(0.0);

    let active_text = rt.state.active_doc().unwrap().editor().text.clone();
    assert!(active_text.contains("typed-early"), "early typing must not be lost: {active_text:?}");
    assert!(rt.state.active_doc().unwrap().dirty(), "early typing must mark document dirty");

    // Simulate closing BEFORE Stage 3 completes: persist session and verify no lost/duplicated tabs.
    rt.update(|s, _| {
        s.startup_on_shutdown();
        s.persist_session();
    });

    // Reload session from disk and verify exact 3 tabs with zero duplication.
    let mut reloaded = State::default();
    reloaded.session = Session::load(session_file);
    reloaded.restore_session();
    assert_eq!(reloaded.docs.len(), 3, "early close must preserve all 3 session tabs without duplication");
    assert_eq!(
        reloaded.active_doc().and_then(|d| d.path.as_ref()).and_then(|p| p.file_name()),
        p0.file_name()
    );
}

#[test]
fn deferred_startup_warms_quick_open_index_after_first_frame_and_logs_zero_secrets() {
    let f = Fixture::new();
    let root = f.0.join("secret-canary-workspace-dir");
    fs::create_dir_all(&root).unwrap();
    let secret_path = root.join("CANARY_SECRET_FILENAME_99182.md");
    let secret_body = "# CANARY_BODY_PAYLOAD_77412

https://canary-secret-url.invalid/token=88213
";
    fs::write(&secret_path, secret_body).unwrap();

    let start_log = crate::app_log::captured().len();

    let mut s = State::default();
    s.startup_begin_launch(GpuPolicy::for_target(PlatformTarget::Linux, None));
    s.open(std::slice::from_ref(&secret_path));
    s.startup_mark_active_doc_ready();

    let mut rt = build_staged_runtime(s);
    // Mount workspace root so Stage 2 warms the Quick Open path index.
    rt.update(|s, tx| {
        s.folders.begin(root.clone(), tx);
    });
    for _ in 0..80 {
        settle(&mut rt);
        if rt.state.startup_state().stage() == StartupStage::Stage3InteractiveReady {
            break;
        }
    }
    assert_eq!(rt.state.startup_state().stage(), StartupStage::Stage3InteractiveReady);
    assert!(rt.state.startup_state().search_warmed(), "Stage 2 should warm Quick Open index when roots exist");

    // Also test explicit GPU handover fallback recording.
    rt.update(|s, _| {
        s.startup_note_first_input("keyboard");
        s.startup_record_handover(HandoverOutcome::HandedOverToGpu, "gpu_ready");
        assert_eq!(s.startup_state().handover_outcome(), HandoverOutcome::HandedOverToGpu);
        s.startup_record_handover(HandoverOutcome::FallbackCpuOnly, "gpu_init_failed");
    });
    assert_eq!(rt.state.startup_state().handover_outcome(), HandoverOutcome::FallbackCpuOnly);

    let logs: Vec<String> = crate::app_log::captured()[start_log..].to_vec();
    let startup_logs: Vec<&String> = logs.iter().filter(|l| l.contains("startup")).collect();
    for expected in [
        "launch",
        "gpu_policy",
        "active_doc_ready",
        "first_frame",
        "deferred_stage_start",
        "deferred_stage_done",
        "first_input",
        "handover",
    ] {
        assert!(
            startup_logs.iter().any(|l| l.contains(expected)),
            "missing startup event `{expected}` in logs: {startup_logs:?}"
        );
    }

    // Privacy canary: NONE of the logs may contain document text, filenames, paths, or URLs.
    for canary in [
        "CANARY_SECRET_FILENAME_99182",
        "CANARY_BODY_PAYLOAD_77412",
        "canary-secret-url.invalid",
        "secret-canary-workspace-dir",
        "token=88213",
    ] {
        assert!(
            !logs.iter().any(|l| l.contains(canary)),
            "privacy leak: canary `{canary}` found in app_log!"
        );
    }
}
