//! Unified non-blocking toast notifications (#200).
//!
//! Stored in `StateSlots` (split slot) so per-tick expiry polling does not bump the tracked
//! version during steady state. Renders into a bottom-right click-through overlay region so
//! toasts never obscure active editing controls, steal focus, or swallow critical notices
//! (`session_warning` and `conflict::banner` remain dedicated inline banners).

use crate::app_log::{Level, Value, app_log};
use crate::state_slots::{Slot, StateSlots};
use crate::workspace::State;
use rune::{Color, Cursor, El, LiveRegion, col, el, row, text};
use rune_kit::Kit;

/// Maximum simultaneous visible toasts; oldest non-error toast is evicted when full.
pub(crate) const MAX_VISIBLE_TOASTS: usize = 4;
/// Default auto-dismiss duration for info/success toasts (seconds).
pub(crate) const DEFAULT_TTL_SECS: f64 = 4.5;
/// Longer auto-dismiss duration for warning/error toasts (seconds).
pub(crate) const WARNING_TTL_SECS: f64 = 7.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

impl ToastKind {
    pub(crate) const fn as_code(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Success => "success",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }

    const fn default_ttl(self) -> f64 {
        match self {
            Self::Info | Self::Success => DEFAULT_TTL_SECS,
            Self::Warning | Self::Error => WARNING_TTL_SECS,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToastNotice {
    pub(crate) id: u64,
    pub(crate) kind: ToastKind,
    pub(crate) message: String,
    pub(crate) dedupe_key: Option<&'static str>,
    pub(crate) expires_at: Option<f64>,
}

/// Privacy-safe bounded diagnostic counters for the toast subsystem.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ToastCounters {
    pub(crate) pushed: u64,
    pub(crate) deduped: u64,
    pub(crate) dismissed: u64,
    pub(crate) expired: u64,
    pub(crate) evicted: u64,
}

#[derive(Default)]
pub(crate) struct ToastQueue {
    next_id: u64,
    items: Vec<ToastNotice>,
    counters: ToastCounters,
}

impl ToastQueue {
    pub(crate) fn items(&self) -> &[ToastNotice] {
        &self.items
    }

    /// No visible toasts and nothing waiting to expire.
    pub(crate) fn is_idle(&self) -> bool {
        self.items.is_empty()
    }

    pub(crate) fn counters(&self) -> ToastCounters {
        self.counters
    }

    pub(crate) fn push(
        &mut self,
        kind: ToastKind,
        message: impl Into<String>,
        dedupe_key: Option<&'static str>,
        now: f64,
        ttl_secs: Option<f64>,
    ) -> u64 {
        let message = message.into();
        let ttl = ttl_secs.unwrap_or_else(|| kind.default_ttl());
        let expires_at = if ttl.is_finite() && ttl > 0.0 && now.is_finite() {
            Some(now + ttl)
        } else {
            None
        };
        if let Some(key) = dedupe_key
            && let Some(existing) = self.items.iter_mut().find(|t| t.dedupe_key == Some(key))
        {
            existing.kind = kind;
            existing.message = message;
            existing.expires_at = expires_at;
            let id = existing.id;
            self.counters.deduped = self.counters.deduped.saturating_add(1);
            app_log!(
                Level::Info,
                "overlay",
                "toast_dedupe",
                "kind" => Value::Code(kind.as_code()),
                "active" => Value::Count(self.items.len() as u64)
            );
            return id;
        }
        if self.items.len() >= MAX_VISIBLE_TOASTS {
            let evict_idx = self
                .items
                .iter()
                .position(|t| t.kind != ToastKind::Error)
                .unwrap_or(0);
            self.items.remove(evict_idx);
            self.counters.evicted = self.counters.evicted.saturating_add(1);
        }
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let id = self.next_id;
        self.items.push(ToastNotice {
            id,
            kind,
            message,
            dedupe_key,
            expires_at,
        });
        self.counters.pushed = self.counters.pushed.saturating_add(1);
        app_log!(
            Level::Info,
            "overlay",
            "toast_push",
            "kind" => Value::Code(kind.as_code()),
            "active" => Value::Count(self.items.len() as u64)
        );
        id
    }

    pub(crate) fn dismiss(&mut self, id: u64) -> bool {
        let Some(pos) = self.items.iter().position(|t| t.id == id) else {
            return false;
        };
        let removed = self.items.remove(pos);
        self.counters.dismissed = self.counters.dismissed.saturating_add(1);
        app_log!(
            Level::Info,
            "overlay",
            "toast_dismiss",
            "kind" => Value::Code(removed.kind.as_code()),
            "active" => Value::Count(self.items.len() as u64)
        );
        true
    }

    pub(crate) fn poll(&mut self, now: f64) -> bool {
        if !now.is_finite() {
            return false;
        }
        let before = self.items.len();
        self.items
            .retain(|t| t.expires_at.is_none_or(|due| now < due));
        let expired = before - self.items.len();
        if expired > 0 {
            self.counters.expired = self.counters.expired.saturating_add(expired as u64);
            app_log!(
                Level::Info,
                "overlay",
                "toast_expire",
                "expired" => Value::Count(expired as u64),
                "active" => Value::Count(self.items.len() as u64)
            );
            true
        } else {
            false
        }
    }
}

static TOASTS: Slot<ToastQueue> = Slot::new_untracked_mut();

pub(crate) fn register_slots(slots: &mut StateSlots) {
    slots.register(&TOASTS, ToastQueue::default());
}

impl State {
    pub(crate) fn toasts(&self) -> &ToastQueue {
        self.slots.get(&TOASTS)
    }

    #[allow(dead_code)]
    pub(crate) fn push_toast(
        &mut self,
        kind: ToastKind,
        message: impl Into<String>,
        dedupe_key: Option<&'static str>,
        now: f64,
    ) -> u64 {
        let id = self
            .slots
            .get_mut(&TOASTS)
            .push(kind, message, dedupe_key, now, None);
        crate::ui::motion::record_overlay_transition(
            self,
            crate::ui::motion::TransitionKind::OverlayToast,
            now,
        );
        id
    }

    #[allow(dead_code)]
    pub(crate) fn push_toast_with_ttl(
        &mut self,
        kind: ToastKind,
        message: impl Into<String>,
        dedupe_key: Option<&'static str>,
        now: f64,
        ttl_secs: Option<f64>,
    ) -> u64 {
        let id = self
            .slots
            .get_mut(&TOASTS)
            .push(kind, message, dedupe_key, now, ttl_secs);
        crate::ui::motion::record_overlay_transition(
            self,
            crate::ui::motion::TransitionKind::OverlayToast,
            now,
        );
        id
    }

    pub(crate) fn dismiss_toast(&mut self, id: u64) -> bool {
        self.slots.get_mut(&TOASTS).dismiss(id)
    }

    /// Per-tick expiry poll. Steady-state polls do not bump the tracked slot version.
    pub(crate) fn poll_toasts(&mut self, now: f64) -> bool {
        if self.slots.poll_mut(&TOASTS).poll(now) {
            self.slots.touch(&TOASTS);
            true
        } else {
            false
        }
    }
}

fn accent_bar(kind: ToastKind, k: &Kit) -> Color {
    match kind {
        ToastKind::Info => k.c.border_focus,
        ToastKind::Success => k.c.success.fg,
        ToastKind::Warning => k.c.warning.fg,
        ToastKind::Error => k.c.danger.fg,
    }
}

/// Renders active toasts in a non-blocking bottom-right overlay stack that never steals focus
/// or blocks editing controls.
pub(crate) fn render(s: &State, k: &Kit, window: [f32; 2], overlays: &mut Vec<El>) {
    let items = s.toasts().items();
    if items.is_empty() {
        return;
    }
    let max_w = (window[0] - 32.0).clamp(220.0, 360.0);
    let mut stack = col()
        .key("overlay-toast-region")
        .role("region")
        .label("Notifications")
        .live_region(LiveRegion::Polite)
        .w(max_w)
        .gap(8.0);
    for notice in items {
        let id = notice.id;
        let accent = accent_bar(notice.kind, k);
        let dismiss = row()
            .key(format!("toast-dismiss-{id}"))
            .role("button")
            .label("Dismiss notification")
            .help("Dismiss")
            .focusable(true)
            .cursor(Cursor::Pointer)
            .size(22.0, 22.0)
            .items_center()
            .justify_center()
            .radius(4.0)
            .hover(k.c.hover)
            .press(k.c.pressed)
            .child(text("×").font(k.ty.ui).color(k.c.text_muted))
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                if s.dismiss_toast(id) {
                    crate::ui::motion::record_overlay_transition(
                        s,
                        crate::ui::motion::TransitionKind::OverlayToast,
                        tx.clock(),
                    );
                }
            });
        let dismiss = crate::ui::motion::press_feedback(super::focus::apply_ring(dismiss, k));
        let card = row()
            .key(format!("toast-item-{id}"))
            .role(if matches!(notice.kind, ToastKind::Error | ToastKind::Warning) {
                "alert"
            } else {
                "status"
            })
            .w_full()
            .items_center()
            .gap(10.0)
            .px(12.0)
            .py(9.0)
            .radius(8.0)
            .fill(k.c.layer_02)
            .border(1.0, k.c.border_base)
            .child(el().w(3.0).h(18.0).radius(1.5).fill(accent))
            .child(
                text(notice.message.clone())
                    .font(k.ty.small)
                    .color(k.c.text_base)
                    .grow(1.0)
                    .min_w(0.0)
                    .wrap(),
            )
            .child(dismiss);
        let motion = crate::ui::motion::MotionPolicy::current();
        stack = stack.child(
            k.elevate(card, &k.elevation.floating)
                .transition(motion.toast_transition())
                .token_motion(k.motion.overlay),
        );
    }
    overlays.push(
        el().key("overlay-toast-host")
            .pin(None, Some(16.0), Some(42.0), None)
            .child(stack),
    );
}
