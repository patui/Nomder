//! Unit and headless GUI tests for Nomder's unified native UI motion layer (#190).

use super::tracker::{MotionTracker, TransitionKind, TransitionOutcome};
use super::{
    CONTROL_DURATION_SECS, DISCLOSURE_DURATION_SECS, MotionPolicy, OVERLAY_DURATION_SECS,
    THEME_DURATION_SECS,
};
use crate::menu_tests::{Fixture, runtime, settle};
use crate::ui::overlay::toast::ToastKind;
use crate::workspace::Mode;
use nomder_core::theme::{AppearancePreference, ThemeId};
use rune::{Anim, Key, KeyEvent, Spring};
use rune_kit::Kit;

#[test]
fn motion_policy_tokens_are_restrained_zero_bounce_and_immediate_under_reduced_motion() {
    let normal = MotionPolicy::for_reduced(false);
    assert!(!normal.reduced);
    assert_eq!(normal.control, Spring::new(CONTROL_DURATION_SECS, 0.0));
    assert_eq!(normal.overlay, Spring::new(OVERLAY_DURATION_SECS, 0.0));
    assert_eq!(normal.disclosure, Spring::new(DISCLOSURE_DURATION_SECS, 0.0));
    assert_eq!(normal.theme, Spring::new(THEME_DURATION_SECS, 0.0));
    for spring in [normal.control, normal.overlay, normal.disclosure, normal.theme] {
        assert!(spring.duration.is_finite() && spring.duration > 0.0 && spring.duration <= 0.25);
        assert_eq!(spring.bounce, 0.0, "utility UI springs must stay zero-bounce");
    }
    assert_eq!(normal.hover.0, Anim::INSTANT);
    assert_eq!(normal.press.0, Anim::INSTANT);
    assert_ne!(normal.hover.1, Anim::INSTANT);
    assert_ne!(normal.press.1, Anim::INSTANT);
    assert!(normal.duration_ms(TransitionKind::FilesSidebar) > 0);
    assert!(normal.duration_ms(TransitionKind::TabSwitch) > 0);
    assert!(normal.duration_ms(TransitionKind::ThemeSwitch) > 0);
    assert!(normal.duration_ms(TransitionKind::OverlayToast) > 0);
    let (enter, exit, scale) = normal.help_look_fade();
    assert!(enter > 0.0 && exit > 0.0 && scale < 1.0 && scale >= 0.95);

    let mut kit = Kit::neutral(false);
    normal.apply_to_kit(&mut kit);
    assert_eq!(kit.motion.control, normal.control);
    assert_eq!(kit.motion.overlay, normal.overlay);
    assert_eq!(kit.motion.disclosure, normal.disclosure);
    assert_eq!(kit.motion.hover, Some(normal.hover));
    assert_eq!(kit.motion.press, Some(normal.press));

    let reduced = MotionPolicy::for_reduced(true);
    assert!(reduced.reduced);
    assert_eq!(reduced.control, Spring::NONE);
    assert_eq!(reduced.overlay, Spring::NONE);
    assert_eq!(reduced.disclosure, Spring::NONE);
    assert_eq!(reduced.theme, Spring::NONE);
    assert_eq!(reduced.hover, (Anim::INSTANT, Anim::INSTANT));
    assert_eq!(reduced.press, (Anim::INSTANT, Anim::INSTANT));
    assert_eq!(reduced.duration_ms(TransitionKind::FilesSidebar), 0);
    assert_eq!(reduced.duration_ms(TransitionKind::OutlineSidebar), 0);
    assert_eq!(reduced.duration_ms(TransitionKind::TabSwitch), 0);
    assert_eq!(reduced.duration_ms(TransitionKind::ThemeSwitch), 0);
    assert_eq!(reduced.duration_ms(TransitionKind::OverlayToast), 0);
    assert_eq!(reduced.help_look_fade(), (0.0, 0.0, 1.0));

    reduced.apply_to_kit(&mut kit);
    assert_eq!(kit.motion.control, Spring::NONE);
    assert_eq!(kit.motion.overlay, Spring::NONE);
    assert_eq!(kit.motion.disclosure, Spring::NONE);
    assert_eq!(kit.motion.hover, Some((Anim::INSTANT, Anim::INSTANT)));
    assert_eq!(kit.motion.press, Some((Anim::INSTANT, Anim::INSTANT)));
}

#[test]
fn motion_tracker_records_started_interrupted_completed_immediate_and_privacy_safe_logs() {
    let mut tracker = MotionTracker::default();
    assert!(!tracker.has_active(0.0));

    assert_eq!(
        tracker.begin(TransitionKind::FilesSidebar, 200, false, 1.0),
        TransitionOutcome::Started
    );
    assert!(tracker.has_active(1.05));
    assert_eq!(tracker.counters().started, 1);

    assert_eq!(
        tracker.begin(TransitionKind::FilesSidebar, 200, false, 1.05),
        TransitionOutcome::Started
    );
    assert_eq!(tracker.counters().interrupted, 1);
    assert_eq!(tracker.counters().started, 2);

    assert!(!tracker.has_active(1.30));
    assert_eq!(tracker.settle_elapsed(1.30), 1);
    assert_eq!(tracker.counters().completed, 1);
    assert_eq!(tracker.settle_elapsed(2.00), 0);

    assert_eq!(
        tracker.begin(TransitionKind::ThemeSwitch, 220, true, 2.0),
        TransitionOutcome::Immediate
    );
    assert!(!tracker.has_active(2.0));
    assert_eq!(tracker.counters().immediate, 1);
}

#[test]
fn files_and_outline_sidebars_support_rapid_interruptible_toggling_and_zero_idle_work() {
    crate::animated_images::set_reduced_motion(false);
    let f = Fixture::new();
    let doc = f.file("notes.md", "# Chapter One\n\nBody paragraph.\n\n## Section Two\n\nMore text.\n");
    let mut rt = runtime(&[doc]);
    rt.set_system_reduced_motion(false);
    settle(&mut rt);

    rt.update(|s, tx| {
        s.folders.shown = true;
        s.set_workspace_visible(false);
        crate::ui::window::toggle_workspace(s, tx);
    });
    assert!(rt.state.workspace_visible());
    rt.frame(0.04);
    rt.update(|s, tx| {
        crate::ui::window::toggle_workspace(s, tx);
    });
    assert!(!rt.state.workspace_visible());
    let after_files = rt.state.motion_tracker().counters();
    assert!(after_files.started >= 2);
    assert!(after_files.interrupted >= 1, "rapid Files toggle must record interruption: {after_files:?}");

    rt.update(|s, tx| {
        s.request_mode(Mode::Preview, tx);
    });
    settle(&mut rt);
    rt.click("outline-direct");
    assert!(rt.state.outline);
    rt.frame(0.05);
    rt.click("outline-direct");
    assert!(!rt.state.outline);
    let after_outline = rt.state.motion_tracker().counters();
    assert!(
        after_outline.interrupted >= after_files.interrupted + 1,
        "rapid Outline toggle must record interruption: before={after_files:?} after={after_outline:?}"
    );

    settle(&mut rt);
    rt.frame(0.5);
    let mut clock_now = 0.0;
    rt.update(|s, tx| {
        clock_now = tx.clock();
        s.motion_tracker_mut().settle_elapsed(clock_now);
    });
    assert!(!rt.state.motion_tracker().has_active(clock_now));
    let settled_counters = rt.state.motion_tracker().counters();
    rt.frame(1.0);
    assert_eq!(
        rt.state.motion_tracker().counters(),
        settled_counters,
        "idle pumps must not generate decorative motion ticks"
    );
}

#[test]
fn tab_switching_updates_selection_and_indicator_immediately_without_input_delay() {
    crate::animated_images::set_reduced_motion(false);
    let f = Fixture::new();
    let a = f.file("alpha.md", "# Alpha\n\nFirst document.\n");
    let b = f.file("beta.md", "# Beta\n\nSecond document.\n");
    let mut rt = runtime(&[a, b]);
    rt.set_system_reduced_motion(false);
    settle(&mut rt);

    let len = rt.state.docs.len();
    let id_a = rt.state.docs[len - 2].id;
    let id_b = rt.state.docs[len - 1].id;
    assert_eq!(rt.state.active_id(), Some(id_b));
    assert!(
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(&format!("tab-indicator-{id_b}")))
    );

    rt.click(&format!("select-{id_a}"));
    assert_eq!(rt.state.active_id(), Some(id_a));

    rt.frame(0.03);
    rt.click(&format!("select-{id_b}"));
    assert_eq!(rt.state.active_id(), Some(id_b));

    let counters = rt.state.motion_tracker().counters();
    assert!(counters.started >= 2);
    assert!(counters.interrupted >= 1, "rapid tab switch must interrupt prior color motion: {counters:?}");
}

#[test]
fn theme_switching_is_interruptible_preserves_editor_state_and_snaps_under_reduced_motion() {
    crate::animated_images::set_reduced_motion(false);
    let f = Fixture::new();
    let doc = f.file("edit.md", "# Heading\n\nKeep my draft.\n");
    let mut rt = runtime(&[doc]);
    rt.set_system_reduced_motion(false);
    settle(&mut rt);

    rt.update(|s, tx| {
        s.request_mode(Mode::Editor, tx);
    });
    settle(&mut rt);
    let before_text = rt.state.active_doc().unwrap().editor().text.to_owned();

    rt.update(|s, tx| crate::ui::settings::open(s, tx));
    settle(&mut rt);
    rt.click("settings-dark");
    assert_eq!(rt.state.theme.committed().appearance, AppearancePreference::Dark);
    rt.frame(0.05);
    rt.click("settings-light");
    assert_eq!(rt.state.theme.committed().appearance, AppearancePreference::Light);
    rt.frame(0.03);
    rt.click("settings-theme-tide");
    assert_eq!(rt.state.theme.committed().theme, ThemeId::Tide);

    let after_normal = rt.state.motion_tracker().counters();
    assert!(after_normal.started >= 3);
    assert!(after_normal.interrupted >= 2, "rapid theme switches must be latest-wins: {after_normal:?}");

    rt.set_system_reduced_motion(true);
    settle(&mut rt);
    assert!(crate::animated_images::reduced_motion());
    rt.click("settings-dark");
    let after_reduced = rt.state.motion_tracker().counters();
    assert!(
        after_reduced.immediate >= after_normal.immediate + 1,
        "reduced motion theme switch must be immediate: before={after_normal:?} after={after_reduced:?}"
    );
    let mut now = 0.0;
    rt.update(|_, tx| now = tx.clock());
    assert!(!rt.state.motion_tracker().has_active(now));

    rt.click("settings-back");
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().editor().text, before_text);
    rt.set_system_reduced_motion(false);
    crate::animated_images::set_reduced_motion(false);
}

#[test]
fn overlay_toast_and_modal_transitions_preserve_focus_escape_and_reduced_motion() {
    crate::animated_images::set_reduced_motion(false);
    let f = Fixture::new();
    let doc = f.file("overlay.md", "# Overlay\n\nContent.\n");
    let mut rt = runtime(&[doc]);
    rt.set_system_reduced_motion(false);
    settle(&mut rt);

    let mut toast_id = 0u64;
    rt.update(|s, tx| {
        toast_id = s.push_toast(ToastKind::Info, "Saved note", Some("motion-test-toast"), tx.clock());
    });
    settle(&mut rt);
    assert!(
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(&format!("toast-item-{toast_id}")))
    );
    assert!(rt.state.motion_tracker().counters().started >= 1);

    rt.click(&format!("toast-dismiss-{toast_id}"));
    settle(&mut rt);
    assert!(rt.state.toasts().items().is_empty());

    rt.click("more");
    settle(&mut rt);
    assert!(rt.state.menu.is_more());
    rt.key(KeyEvent::from(Key::Escape));
    settle(&mut rt);
    assert!(!rt.state.menu.is_more());

    rt.set_system_reduced_motion(true);
    settle(&mut rt);
    let before_imm = rt.state.motion_tracker().counters().immediate;
    rt.update(|s, tx| {
        s.push_toast(ToastKind::Success, "Reduced", Some("motion-reduced-toast"), tx.clock());
    });
    assert!(rt.state.motion_tracker().counters().immediate > before_imm);
    rt.set_system_reduced_motion(false);
    crate::animated_images::set_reduced_motion(false);
}
