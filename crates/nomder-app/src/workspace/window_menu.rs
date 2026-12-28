//! One non-modal document menu per window. Rune keeps callbacks from a rendered
//! tree until the next commit, so the menu kind alone cannot identify an opening.
use crate::app_log::{Level, Value, app_log};
use std::sync::atomic::{AtomicU64, Ordering};

// Only the serial counter is shared. A callback from another window must
// never match, even when both windows have opened More for the first time.
static NEXT_OPENING: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
enum Kind {
    #[default]
    Closed,
    More,
    Recent,
}

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub(crate) struct WindowMenu {
    kind: Kind,
    serial: u64,
}

impl WindowMenu {
    pub(crate) fn is_more(self) -> bool {
        self.kind == Kind::More
    }

    pub(crate) fn is_recent(self) -> bool {
        self.kind == Kind::Recent
    }

    pub(crate) fn is_open(self) -> bool {
        self.kind != Kind::Closed
    }

    fn log(self, event: &'static str, reason: &'static str) {
        let menu = match self.kind {
            Kind::More => "more",
            Kind::Recent => "recent",
            Kind::Closed => "closed",
        };
        app_log!(Level::Info, "window_menu", event,
            "menu" => Value::Code(menu), "opening" => Value::Count(self.serial),
            "reason" => Value::Code(reason));
    }

    fn open(&mut self, kind: Kind) {
        self.close("handoff");
        self.kind = kind;
        self.serial = NEXT_OPENING.fetch_add(1, Ordering::Relaxed);
        self.log("opened", "request");
    }

    pub(crate) fn toggle_more(&mut self, rendered: Self) -> bool {
        if *self != rendered {
            rendered.log("refused", "stale_trigger");
            return false;
        }
        if self.is_more() {
            self.close("toggle");
        } else {
            self.open(Kind::More);
        }
        true
    }

    pub(crate) fn show_recent(&mut self) {
        self.open(Kind::Recent);
    }

    /// Synchronous context changes act on the current opening. Retain the
    /// serial when closed so an earlier trigger cannot reopen a later frame.
    pub(crate) fn close(&mut self, reason: &'static str) -> bool {
        if !self.is_open() {
            return false;
        }
        let old = *self;
        self.kind = Kind::Closed;
        old.log("closed", reason);
        true
    }

    /// Consume before dispatch. The command may open the next menu itself.
    pub(crate) fn select(&mut self, rendered: Self) -> bool {
        if *self != rendered || !rendered.is_open() {
            rendered.log("refused", "stale_selection");
            return false;
        }
        self.close("select")
    }

    pub(crate) fn dismiss(&mut self, rendered: Self) {
        if *self == rendered && rendered.is_open() {
            self.close("dismiss");
        } else {
            rendered.log("refused", "stale_dismiss");
        }
    }
}
