//! Headless & interaction-matrix tests for standardized overlay portals, DialogSize presets,
//! toast notifications, tooltip hints, and pointer-vs-keyboard focus-ring hygiene (#200).

use super::dialog::{DialogSize, LAYER_MARGIN};
use super::portal::{MODALS, POPOVERS, TOOLTIPS, host_layers};
use super::toast::{MAX_VISIBLE_TOASTS, ToastKind, ToastQueue};
use super::tooltip::format_hint;
use crate::menu_tests::{Fixture, runtime, settle};
use rune::{Cx, El, Env, Key, KeyEvent, Mods, Runtime, ScrollSpec, col, el};

#[test]
fn dialog_size_presets_clamp_cleanly_across_viewports_and_degenerate_inputs() {
    let presets = [
        DialogSize::Compact,
        DialogSize::Small,
        DialogSize::Normal,
        DialogSize::Tall,
        DialogSize::Medium,
        DialogSize::Wide,
        DialogSize::Large,
        DialogSize::XLarge,
        DialogSize::Fullscreen,
    ];
    for size in presets {
        let (w_wide, h_wide) = size.clamped([1440.0, 900.0]);
        assert!(w_wide.is_finite() && w_wide > 0.0, "{size:?} wide width");
        assert!(w_wide <= 1440.0 - LAYER_MARGIN * 2.0 + 0.01, "{size:?} wide bound");
        if let Some(h) = h_wide {
            assert!(h.is_finite() && h > 0.0 && h <= 900.0 - LAYER_MARGIN * 2.0 + 0.01);
        }

        let (w_narrow, h_narrow) = size.clamped([320.0, 480.0]);
        assert!(
            w_narrow <= 320.0 - LAYER_MARGIN * 2.0 + 0.01,
            "{size:?} narrow width {w_narrow} exceeded available width"
        );
        if let Some(h) = h_narrow {
            assert!(
                h <= 480.0 - LAYER_MARGIN * 2.0 + 0.01,
                "{size:?} narrow height {h} exceeded available height"
            );
        }

        for bad in [[f32::NAN, f32::NAN], [0.0, 0.0], [-100.0, -50.0]] {
            let (w, h) = size.clamped(bad);
            assert!(w.is_finite() && w > 0.0, "{size:?} bad={bad:?} w={w}");
            if let Some(hv) = h {
                assert!(hv.is_finite() && hv > 0.0, "{size:?} bad={bad:?} h={hv}");
            }
        }
    }
}

#[test]
fn portal_host_layers_escape_clipped_scroll_and_respect_escape_band_order() {
    #[derive(Default)]
    struct PortalDemo {
        modal_open: bool,
        popover_open: bool,
        tooltip_open: bool,
        clicks: usize,
    }

    fn demo_view(s: &PortalDemo, _: &mut Cx<PortalDemo>) -> El {
        let mut trigger = el()
            .key("clipped-trigger")
            .role("button")
            .focusable(true)
            .size(80.0, 30.0)
            .on_press(|s: &mut PortalDemo| s.clicks += 1);
        if s.modal_open {
            trigger = trigger.portal(
                MODALS,
                el().key("demo-modal")
                    .absolute(40.0, 40.0)
                    .size(200.0, 120.0)
                    .on_escape(|s: &mut PortalDemo, _| s.modal_open = false),
            );
        }
        if s.popover_open {
            trigger = trigger.portal(
                POPOVERS,
                el().key("demo-popover")
                    .absolute(260.0, 40.0)
                    .size(160.0, 80.0)
                    .on_escape(|s: &mut PortalDemo, _| s.popover_open = false),
            );
        }
        if s.tooltip_open {
            trigger = trigger.portal(
                TOOLTIPS,
                el().key("demo-tooltip")
                    .absolute(440.0, 40.0)
                    .size(120.0, 40.0)
                    .on_escape(|s: &mut PortalDemo, _| s.tooltip_open = false),
            );
        }
        let clipped = col()
            .key("clipped-scroll")
            .size(100.0, 50.0)
            .scroll(ScrollSpec { stick_bottom: false })
            .child(trigger);
        let [m, p, t] = host_layers();
        el().key("root")
            .w_full()
            .h_full()
            .child(clipped)
            .child(m)
            .child(p)
            .child(t)
    }

    let mut rt = Runtime::new(
        PortalDemo {
            modal_open: true,
            popover_open: true,
            tooltip_open: true,
            clicks: 0,
        },
        demo_view,
        (800.0, 600.0),
        Env::default(),
    );
    rt.frame(0.0);

    assert!(rt.portal_warnings().is_empty(), "unexpected portal warnings: {:?}", rt.portal_warnings());
    assert!(rt.find("demo-modal").is_some());
    assert!(rt.find("demo-popover").is_some());
    assert!(rt.find("demo-tooltip").is_some());

    let esc = || KeyEvent { key: Key::Escape, mods: Mods::NONE };
    rt.key(esc());
    rt.frame(0.0);
    assert!(!rt.state.tooltip_open && rt.state.popover_open && rt.state.modal_open);

    rt.key(esc());
    rt.frame(0.0);
    assert!(!rt.state.popover_open && rt.state.modal_open);

    rt.key(esc());
    rt.frame(0.0);
    assert!(!rt.state.modal_open);

    rt.click("clipped-trigger");
    rt.frame(0.0);
    assert_eq!(rt.state.clicks, 1);
}

#[test]
fn toast_queue_dedupes_bounds_preserves_errors_and_expires_cleanly() {
    let mut q = ToastQueue::default();
    let id1 = q.push(ToastKind::Info, "Saved backup", Some("backup"), 10.0, Some(3.0));
    let id1_dup = q.push(ToastKind::Success, "Saved backup again", Some("backup"), 11.0, Some(3.0));
    assert_eq!(id1, id1_dup, "matching dedupe key updates in place");
    assert_eq!(q.items().len(), 1);
    assert_eq!(q.counters().deduped, 1);

    let err_id = q.push(ToastKind::Error, "Critical write failure", None, 11.0, Some(10.0));
    for i in 0..MAX_VISIBLE_TOASTS {
        q.push(ToastKind::Info, format!("Notice {i}"), None, 11.0, Some(2.0));
    }
    assert_eq!(q.items().len(), MAX_VISIBLE_TOASTS);
    assert!(
        q.items().iter().any(|t| t.id == err_id),
        "eviction prefers non-error toasts over error toasts"
    );
    assert!(q.counters().evicted >= 1);

    assert!(!q.poll(12.0));
    assert!(q.poll(13.5));
    assert_eq!(q.items().len(), 1);
    assert_eq!(q.items()[0].id, err_id);
    assert!(q.dismiss(err_id));
    assert!(q.items().is_empty());
    assert_eq!(q.counters().dismissed, 1);
}

#[test]
fn toast_overlay_renders_dismisses_and_never_swallows_critical_status_or_blocks_editor() {
    let f = Fixture::new();
    let doc = f.file("toast.md", "# Title\n\nBody text\n");
    let mut rt = runtime(&[doc]);
    settle(&mut rt);

    let mut toast_id = 0;
    rt.update(|s, _| {
        s.session_warning = Some("Session recovery notice".into());
        toast_id = s.push_toast(ToastKind::Warning, "Background sync delayed", Some("sync"), 1.0);
    });
    settle(&mut rt);

    assert!(rt.find("overlay-toast-region").is_some());
    assert!(rt.find(&format!("toast-item-{toast_id}")).is_some());
    assert!(rt.find("workspace-status").is_some());
    assert!(rt.find("overlay-host-modals").is_some());
    assert!(rt.find("overlay-host-popovers").is_some());
    assert!(rt.find("overlay-host-tooltips").is_some());

    rt.click(&format!("toast-dismiss-{toast_id}"));
    settle(&mut rt);
    assert!(rt.find(&format!("toast-item-{toast_id}")).is_none());
    assert!(rt.find("workspace-status").is_some());

    rt.update(|s, _| {
        let next = !s.is_dark();
        s.set_dark(next);
        s.push_toast(ToastKind::Info, "Theme check", None, 2.0);
    });
    settle(&mut rt);
    assert!(rt.find("overlay-toast-region").is_some());
}

#[test]
fn modal_dialog_matrix_preserves_focus_draft_protection_and_escape_dismissal() {
    let f = Fixture::new();
    let doc = f.file("modal.md", "Before\n\n![Alt](a.png)\n\nAfter\n");
    let mut rt = runtime(&[doc]);
    settle(&mut rt);

    rt.click("mode-live");
    settle(&mut rt);
    rt.click("format-link");
    settle(&mut rt);

    assert!(rt.find("format-insert-dialog").is_some(), "Insert Link dialog mounted");
    assert_eq!(rt.state.active_modal(), Some(crate::workspace::modal::ModalKind::InsertLink));

    let before_source = rt.state.active_doc().unwrap().editor().text.clone();
    for ch in "Hello world".chars() {
        rt.key(KeyEvent { key: Key::Text(ch.to_string()), mods: Mods::NONE });
    }
    settle(&mut rt);
    assert!(rt.find("format-insert-dialog").is_some(), "space must not close Insert Link dialog (#118)");
    assert_eq!(rt.state.active_doc().unwrap().editor().text.clone(), before_source);

    if rt.find("format-insert-scrim").is_some() {
        rt.click("format-insert-scrim");
        settle(&mut rt);
        assert!(rt.find("format-insert-dialog").is_some(), "backdrop click must protect draft");
    }

    rt.key(KeyEvent { key: Key::Escape, mods: Mods::NONE });
    settle(&mut rt);
    assert!(rt.find("format-insert-dialog").is_none());
    assert!(rt.state.active_modal().is_none());
}

#[test]
fn focus_ring_hygiene_suppresses_ring_on_click_and_shows_on_keyboard_navigation() {
    let f = Fixture::new();
    let doc = f.file("focus.md", "# Focus test\n");
    let mut rt = runtime(&[doc]);
    settle(&mut rt);

    rt.click("mode-editor");
    settle(&mut rt);
    assert!(
        !rt.elements().iter().any(|e| e.focus_visible),
        "pointer click must not show spurious keyboard focus ring"
    );

    rt.key(KeyEvent { key: Key::Tab, mods: Mods::NONE });
    settle(&mut rt);
    assert!(
        rt.elements().iter().any(|e| e.focused && e.focus_visible),
        "keyboard Tab must show focus_visible ring"
    );
}

#[test]
fn tooltip_hint_formats_label_and_optional_shortcut() {
    assert_eq!(format_hint("Close diagram", Some("Esc")), "Close diagram (Esc)");
    assert_eq!(format_hint("Open Tabs", None), "Open Tabs");
    assert_eq!(format_hint("Open Tabs", Some("   ")), "Open Tabs");
}
