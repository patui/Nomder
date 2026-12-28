//! Pure state-machine coverage for #206: threshold crossings, Escape, exclusivity,
//! and Wide → Narrow → Wide preference preservation (layout machine only).

use super::machine::{
    CloseReason, DrawerKind, ENTER_NARROW, EXIT_WIDE, LayoutMode, NarrowEffect, NarrowEvent,
    NarrowLayout, ResizeBucket,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ShellPrefs {
    files: bool,
    outline: bool,
    /// Stand-ins for document residency / selection / undo tokens the layout
    /// machine must never own or mutate.
    residency: u64,
    active_tab: u64,
    selection: u64,
    reading_anchor: u64,
    undo: u64,
}

fn apply_pref_effects(prefs: &mut ShellPrefs, effects: &[NarrowEffect]) {
    for effect in effects {
        if let NarrowEffect::DrawerChanged { kind, open, reason } = *effect {
            match (kind, open) {
                (DrawerKind::Files, true) => prefs.files = true,
                (DrawerKind::Files, false)
                    if !matches!(reason, CloseReason::ModeExit | CloseReason::Exclusive) =>
                {
                    prefs.files = false;
                }
                (DrawerKind::Outline, true) => prefs.outline = true,
                (DrawerKind::Outline, false)
                    if !matches!(reason, CloseReason::ModeExit | CloseReason::Exclusive) =>
                {
                    prefs.outline = false;
                }
                _ => {}
            }
        }
    }
}

fn step(layout: NarrowLayout, event: NarrowEvent) -> (NarrowLayout, Vec<NarrowEffect>) {
    layout.step(event)
}

#[test]
fn resize_buckets_match_acceptance_widths() {
    assert_eq!(ResizeBucket::from_width(1260.0), ResizeBucket::Ge1260);
    assert_eq!(ResizeBucket::from_width(1000.0), ResizeBucket::Ge1000);
    assert_eq!(ResizeBucket::from_width(800.0), ResizeBucket::Ge800);
    assert_eq!(ResizeBucket::from_width(720.0), ResizeBucket::Ge720);
    assert_eq!(ResizeBucket::from_width(580.0), ResizeBucket::Ge580);
    assert_eq!(ResizeBucket::from_width(579.0), ResizeBucket::Lt580);
}

#[test]
fn threshold_crossings_use_hysteresis() {
    let mut layout = NarrowLayout::default();
    assert_eq!(layout.mode, LayoutMode::Wide);

    let (next, effects) = step(layout, NarrowEvent::Measured { width: 1000.0 });
    assert_eq!(next.mode, LayoutMode::Wide);
    assert!(effects.is_empty());
    layout = next;

    let (next, effects) = step(layout, NarrowEvent::Measured { width: ENTER_NARROW });
    assert_eq!(next.mode, LayoutMode::Wide, "768 stays Wide until strictly below");
    assert!(effects.is_empty());
    layout = next;

    let (next, effects) = step(layout, NarrowEvent::Measured {
        width: ENTER_NARROW - 1.0,
    });
    assert_eq!(next.mode, LayoutMode::Narrow);
    assert!(effects.iter().any(|e| matches!(
        e,
        NarrowEffect::ModeCrossed {
            from: LayoutMode::Wide,
            to: LayoutMode::Narrow,
            ..
        }
    )));
    layout = next;

    let (next, effects) = step(layout, NarrowEvent::Measured { width: 790.0 });
    assert_eq!(next.mode, LayoutMode::Narrow, "hysteresis keeps Narrow below 800");
    assert!(effects.is_empty());
    layout = next;

    let (next, effects) = step(layout, NarrowEvent::Measured { width: EXIT_WIDE });
    assert_eq!(next.mode, LayoutMode::Wide);
    assert!(effects.iter().any(|e| matches!(
        e,
        NarrowEffect::ModeCrossed {
            from: LayoutMode::Narrow,
            to: LayoutMode::Wide,
            ..
        }
    )));
    let _ = next;
}

#[test]
fn escape_dismisses_open_drawer_and_requests_focus_return() {
    let mut layout = NarrowLayout::default();
    let (next, _) = step(layout, NarrowEvent::Measured {
        width: ENTER_NARROW - 20.0,
    });
    layout = next;
    let (next, _) = step(layout, NarrowEvent::Open(DrawerKind::Files));
    layout = next;
    assert!(layout.drawer_open(DrawerKind::Files));

    let (next, effects) = step(layout, NarrowEvent::Escape);
    assert!(next.drawer.is_none());
    assert!(effects.contains(&NarrowEffect::DrawerChanged {
        kind: DrawerKind::Files,
        open: false,
        reason: CloseReason::Escape,
    }));
    assert!(effects.contains(&NarrowEffect::FocusReturn("workspace-toggle")));
}

#[test]
fn drawers_are_exclusive() {
    let mut layout = NarrowLayout::default();
    let (next, _) = step(layout, NarrowEvent::Measured {
        width: ENTER_NARROW - 20.0,
    });
    layout = next;
    let (next, _) = step(layout, NarrowEvent::Open(DrawerKind::Files));
    layout = next;
    let (next, effects) = step(layout, NarrowEvent::Open(DrawerKind::Outline));
    assert_eq!(next.drawer, Some(DrawerKind::Outline));
    assert!(effects.contains(&NarrowEffect::DrawerChanged {
        kind: DrawerKind::Files,
        open: false,
        reason: CloseReason::Exclusive,
    }));
    assert!(effects.contains(&NarrowEffect::DrawerChanged {
        kind: DrawerKind::Outline,
        open: true,
        reason: CloseReason::Explicit,
    }));
}

#[test]
fn wide_to_narrow_to_wide_preserves_shell_prefs_and_document_tokens() {
    let mut layout = NarrowLayout::default();
    let mut prefs = ShellPrefs {
        files: true,
        outline: true,
        residency: 11,
        active_tab: 22,
        selection: 33,
        reading_anchor: 44,
        undo: 55,
    };
    let before = prefs;

    let (next, effects) = step(layout, NarrowEvent::Measured { width: 1260.0 });
    apply_pref_effects(&mut prefs, &effects);
    layout = next;
    assert_eq!(layout.mode, LayoutMode::Wide);

    let (next, effects) = step(layout, NarrowEvent::Measured {
        width: ENTER_NARROW - 1.0,
    });
    apply_pref_effects(&mut prefs, &effects);
    layout = next;
    assert_eq!(layout.mode, LayoutMode::Narrow);
    assert!(layout.drawer.is_none(), "entering Narrow does not auto-open drawers");
    assert_eq!(prefs.files, true, "ModeExit must not clear Files preference");
    assert_eq!(prefs.outline, true);

    let (next, effects) = step(layout, NarrowEvent::Open(DrawerKind::Files));
    apply_pref_effects(&mut prefs, &effects);
    layout = next;
    assert!(layout.drawer_open(DrawerKind::Files));

    let (next, effects) = step(layout, NarrowEvent::Measured { width: 1000.0 });
    apply_pref_effects(&mut prefs, &effects);
    layout = next;
    assert_eq!(layout.mode, LayoutMode::Wide);
    assert!(layout.drawer.is_none(), "leaving Narrow closes drawers");
    assert_eq!(prefs.files, true, "ModeExit keeps Files preference for Wide restore");
    assert_eq!(prefs.outline, true);

    assert_eq!(prefs.residency, before.residency);
    assert_eq!(prefs.active_tab, before.active_tab);
    assert_eq!(prefs.selection, before.selection);
    assert_eq!(prefs.reading_anchor, before.reading_anchor);
    assert_eq!(prefs.undo, before.undo);
}

#[test]
fn wide_ignores_drawer_events() {
    let layout = NarrowLayout::default();
    let (next, effects) = step(layout, NarrowEvent::Open(DrawerKind::Files));
    assert_eq!(next, layout);
    assert!(effects.is_empty());
}

#[test]
fn toggle_opens_and_closes() {
    let mut layout = NarrowLayout::default();
    let (next, _) = step(layout, NarrowEvent::Measured {
        width: ENTER_NARROW - 40.0,
    });
    layout = next;
    let (next, effects) = step(layout, NarrowEvent::Toggle(DrawerKind::Outline));
    assert!(next.drawer_open(DrawerKind::Outline));
    assert!(effects.iter().any(|e| matches!(
        e,
        NarrowEffect::DrawerChanged {
            kind: DrawerKind::Outline,
            open: true,
            ..
        }
    )));
    layout = next;
    let (next, effects) = step(layout, NarrowEvent::Toggle(DrawerKind::Outline));
    assert!(next.drawer.is_none());
    assert!(effects.contains(&NarrowEffect::FocusReturn("outline-direct")));
}
