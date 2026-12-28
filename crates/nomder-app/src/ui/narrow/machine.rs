//! Pure narrow-window layout state machine (#206).
//!
//! Modeled on OpenCode `features/narrow` (`Mode`, exclusive drawers, Escape
//! dismissal) without importing OpenCode's mobile/agent view tabs or motion.

/// Enter Narrow when width is strictly below this CSS/window point size.
pub(crate) const ENTER_NARROW: f32 = 768.0;
/// Leave Narrow only at or above this size (hysteresis against edge flicker).
pub(crate) const EXIT_WIDE: f32 = 800.0;

/// Coarse, content-free resize buckets for diagnostics (matches acceptance widths).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResizeBucket {
    Ge1260,
    Ge1000,
    Ge800,
    Ge720,
    Ge580,
    Lt580,
}

impl ResizeBucket {
    pub(crate) fn from_width(width: f32) -> Self {
        let w = if width.is_finite() { width.max(0.0) } else { 0.0 };
        if w >= 1260.0 {
            Self::Ge1260
        } else if w >= 1000.0 {
            Self::Ge1000
        } else if w >= 800.0 {
            Self::Ge800
        } else if w >= 720.0 {
            Self::Ge720
        } else if w >= 580.0 {
            Self::Ge580
        } else {
            Self::Lt580
        }
    }

    pub(crate) const fn as_code(self) -> &'static str {
        match self {
            Self::Ge1260 => "ge_1260",
            Self::Ge1000 => "ge_1000",
            Self::Ge800 => "ge_800",
            Self::Ge720 => "ge_720",
            Self::Ge580 => "ge_580",
            Self::Lt580 => "lt_580",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LayoutMode {
    #[default]
    Wide,
    Narrow,
}

impl LayoutMode {
    pub(crate) const fn is_narrow(self) -> bool {
        matches!(self, Self::Narrow)
    }

    pub(crate) const fn as_code(self) -> &'static str {
        match self {
            Self::Wide => "wide",
            Self::Narrow => "narrow",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DrawerKind {
    Files,
    Outline,
}

impl DrawerKind {
    pub(crate) const fn as_code(self) -> &'static str {
        match self {
            Self::Files => "files",
            Self::Outline => "outline",
        }
    }

    pub(crate) const fn focus_return(self) -> &'static str {
        match self {
            Self::Files => "workspace-toggle",
            Self::Outline => "outline-direct",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CloseReason {
    Escape,
    Outside,
    Explicit,
    /// Leaving Narrow closes any open drawer without mutating Wide prefs.
    ModeExit,
    /// Another drawer took exclusivity.
    Exclusive,
}

impl CloseReason {
    pub(crate) const fn as_code(self) -> &'static str {
        match self {
            Self::Escape => "escape",
            Self::Outside => "outside",
            Self::Explicit => "explicit",
            Self::ModeExit => "mode_exit",
            Self::Exclusive => "exclusive",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum NarrowEvent {
    Measured { width: f32 },
    Open(DrawerKind),
    Close { reason: CloseReason },
    Toggle(DrawerKind),
    Escape,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NarrowEffect {
    ModeCrossed {
        from: LayoutMode,
        to: LayoutMode,
        bucket: ResizeBucket,
    },
    DrawerChanged {
        kind: DrawerKind,
        open: bool,
        reason: CloseReason,
    },
    FocusReturn(&'static str),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct NarrowLayout {
    pub(crate) mode: LayoutMode,
    pub(crate) drawer: Option<DrawerKind>,
    /// Last observed finite width; `None` until the first measurement.
    last_width: Option<u32>,
}

impl NarrowLayout {
    pub(crate) fn is_narrow(self) -> bool {
        self.mode.is_narrow()
    }

    pub(crate) fn drawer_open(self, kind: DrawerKind) -> bool {
        self.drawer == Some(kind)
    }

    pub(crate) fn step(self, event: NarrowEvent) -> (Self, Vec<NarrowEffect>) {
        let mut next = self;
        let mut effects = Vec::new();
        match event {
            NarrowEvent::Measured { width } => {
                let bucket = ResizeBucket::from_width(width);
                let quantized = if width.is_finite() && width > 0.0 {
                    Some(width.round().clamp(0.0, u32::MAX as f32) as u32)
                } else {
                    Some(0)
                };
                if quantized == next.last_width {
                    return (next, effects);
                }
                next.last_width = quantized;
                let want_narrow = match next.mode {
                    LayoutMode::Wide => width.is_finite() && width < ENTER_NARROW,
                    LayoutMode::Narrow => !(width.is_finite() && width >= EXIT_WIDE),
                };
                let new_mode = if want_narrow {
                    LayoutMode::Narrow
                } else {
                    LayoutMode::Wide
                };
                if new_mode != next.mode {
                    let from = next.mode;
                    next.mode = new_mode;
                    effects.push(NarrowEffect::ModeCrossed {
                        from,
                        to: new_mode,
                        bucket,
                    });
                    if let Some(kind) = next.drawer.take() {
                        effects.push(NarrowEffect::DrawerChanged {
                            kind,
                            open: false,
                            reason: CloseReason::ModeExit,
                        });
                    }
                } else if new_mode == LayoutMode::Wide {
                    if let Some(kind) = next.drawer.take() {
                        effects.push(NarrowEffect::DrawerChanged {
                            kind,
                            open: false,
                            reason: CloseReason::ModeExit,
                        });
                    }
                }
            }
            NarrowEvent::Open(kind) => {
                if next.mode != LayoutMode::Narrow {
                    return (next, effects);
                }
                if next.drawer == Some(kind) {
                    return (next, effects);
                }
                if let Some(previous) = next.drawer.take() {
                    effects.push(NarrowEffect::DrawerChanged {
                        kind: previous,
                        open: false,
                        reason: CloseReason::Exclusive,
                    });
                }
                next.drawer = Some(kind);
                effects.push(NarrowEffect::DrawerChanged {
                    kind,
                    open: true,
                    reason: CloseReason::Explicit,
                });
            }
            NarrowEvent::Close { reason } => {
                if let Some(kind) = next.drawer.take() {
                    effects.push(NarrowEffect::DrawerChanged {
                        kind,
                        open: false,
                        reason,
                    });
                    if matches!(reason, CloseReason::Escape | CloseReason::Outside) {
                        effects.push(NarrowEffect::FocusReturn(kind.focus_return()));
                    }
                }
            }
            NarrowEvent::Toggle(kind) => {
                if next.mode != LayoutMode::Narrow {
                    return (next, effects);
                }
                if next.drawer == Some(kind) {
                    next.drawer = None;
                    effects.push(NarrowEffect::DrawerChanged {
                        kind,
                        open: false,
                        reason: CloseReason::Explicit,
                    });
                    effects.push(NarrowEffect::FocusReturn(kind.focus_return()));
                } else {
                    if let Some(previous) = next.drawer.take() {
                        effects.push(NarrowEffect::DrawerChanged {
                            kind: previous,
                            open: false,
                            reason: CloseReason::Exclusive,
                        });
                    }
                    next.drawer = Some(kind);
                    effects.push(NarrowEffect::DrawerChanged {
                        kind,
                        open: true,
                        reason: CloseReason::Explicit,
                    });
                }
            }
            NarrowEvent::Escape => {
                if let Some(kind) = next.drawer.take() {
                    effects.push(NarrowEffect::DrawerChanged {
                        kind,
                        open: false,
                        reason: CloseReason::Escape,
                    });
                    effects.push(NarrowEffect::FocusReturn(kind.focus_return()));
                }
            }
        }
        (next, effects)
    }
}
