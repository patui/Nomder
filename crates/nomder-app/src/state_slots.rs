//! Tracked state slots, coarse host clocks, and object-safe host boundaries (#199).
//!
//! Subsystems can keep their own state in a per-window [`StateSlots`] table instead of
//! adding fields to `workspace::State`. Each slot is addressed by a `static` [`Slot<T>`]
//! handle whose dense index is assigned once per process, so access is a `Vec` index with
//! no hashing. Every stored value is backed by a `rune::Tracked` cell, so a read inside a
//! Rune `region` or `rune::tracked_reads` subscribes to that slot only, and a tracked
//! write invalidates only the regions that read it.
//!
//! Slots declared with [`Slot::new_untracked_mut`] split the value from its tracked cell:
//! steady-state polling can borrow `&mut T` through [`StateSlots::poll_mut`] without
//! bumping the slot version, while real changes still notify subscribers through
//! [`StateSlots::touch`].
//!
//! The host capability traits ([`AppEnv`], [`AppFeedback`], [`AppOverlays`]) are
//! object-safe, so subsystem code can take `&dyn AppEnv` instead of being generic over the
//! whole application state.

use std::any::{Any, type_name};
use std::fmt;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use rune::Tracked;
use crate::workspace::State;

const UNASSIGNED: usize = usize::MAX;
static NEXT_SLOT: AtomicUsize = AtomicUsize::new(0);

/// Static typed handle for one slot in every window's [`StateSlots`].
pub(crate) struct Slot<T: 'static> {
    index: AtomicUsize,
    split: bool,
    _marker: PhantomData<fn(T) -> T>,
}

impl<T: 'static> Slot<T> {
    /// A slot whose value lives inside its `Tracked<T>` cell.
#[allow(dead_code)]
    pub(crate) const fn new() -> Self {
        Self { index: AtomicUsize::new(UNASSIGNED), split: false, _marker: PhantomData }
    }

    /// A slot for polled state: the value is stored apart from its tracked cell so
    /// [`StateSlots::poll_mut`] can mutate it without bumping the version.
    pub(crate) const fn new_untracked_mut() -> Self {
        Self { index: AtomicUsize::new(UNASSIGNED), split: true, _marker: PhantomData }
    }

    fn index(&self) -> usize {
        let idx = self.index.load(Ordering::Relaxed);
        if idx != UNASSIGNED {
            return idx;
        }
        let candidate = NEXT_SLOT.fetch_add(1, Ordering::Relaxed);
        match self.index.compare_exchange(UNASSIGNED, candidate, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => candidate,
            Err(existing) => existing,
        }
    }
}

impl<T: 'static> fmt::Debug for Slot<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let idx = self.index.load(Ordering::Relaxed);
        f.debug_struct("Slot")
            .field("type", &type_name::<T>())
            .field("index", &(idx != UNASSIGNED).then_some(idx))
            .finish()
    }
}

enum Entry {
    Tracked(Box<dyn Any>),
    Split { value: Box<dyn Any>, cell: Tracked<()> },
}

impl Entry {
    fn new<T: 'static>(slot: &Slot<T>, value: T) -> Self {
        if slot.split {
            Entry::Split { value: Box::new(value), cell: Tracked::new(()) }
        } else {
            Entry::Tracked(Box::new(Tracked::new(value)))
        }
    }

    /// Shared read that records a tracked dependency.
    fn read<T: 'static>(&self) -> &T {
        match self {
            Entry::Tracked(cell) => &**downcast::<Tracked<T>>(cell.as_ref()),
            Entry::Split { value, cell } => {
                let _record: &() = cell;
                downcast::<T>(value.as_ref())
            }
        }
    }

    /// Shared read without recording a dependency.
#[allow(dead_code)]
    fn peek<T: 'static>(&self) -> &T {
        match self {
            Entry::Tracked(cell) => Tracked::untracked(downcast::<Tracked<T>>(cell.as_ref())),
            Entry::Split { value, .. } => downcast::<T>(value.as_ref()),
        }
    }

    /// Mutable borrow that bumps the tracked version.
    fn write<T: 'static>(&mut self) -> &mut T {
        match self {
            Entry::Tracked(cell) => &mut **downcast_mut::<Tracked<T>>(cell.as_mut()),
            Entry::Split { value, cell } => {
                Tracked::touch(cell);
                downcast_mut::<T>(value.as_mut())
            }
        }
    }

    fn touch<T: 'static>(&mut self) {
        match self {
            Entry::Tracked(cell) => {
                let _bump: &mut Tracked<T> = downcast_mut::<Tracked<T>>(cell.as_mut());
            }
            Entry::Split { cell, .. } => Tracked::touch(cell),
        }
    }

#[allow(dead_code)]
    fn version<T: 'static>(&self) -> u64 {
        match self {
            Entry::Tracked(cell) => Tracked::version(downcast::<Tracked<T>>(cell.as_ref())),
            Entry::Split { cell, .. } => Tracked::version(cell),
        }
    }
}

fn downcast<T: 'static>(value: &dyn Any) -> &T {
    value.downcast_ref::<T>().unwrap_or_else(|| unreachable!("slot index maps to a different type"))
}

fn downcast_mut<T: 'static>(value: &mut dyn Any) -> &mut T {
    value.downcast_mut::<T>().unwrap_or_else(|| unreachable!("slot index maps to a different type"))
}

#[cold]
#[inline(never)]
#[track_caller]
fn missing<T>(idx: usize) -> ! {
    panic!("StateSlots: slot `{}` (index {idx}) is not registered in this window", type_name::<T>())
}

#[cold]
#[inline(never)]
#[track_caller]
fn duplicate<T>(idx: usize) -> ! {
    panic!("StateSlots: slot `{}` (index {idx}) is already registered in this window", type_name::<T>())
}

#[cold]
#[inline(never)]
#[track_caller]
fn split_required<T>() -> ! {
    panic!("StateSlots: untracked mutable access to slot `{}` requires Slot::new_untracked_mut()", type_name::<T>())
}

/// Per-window table of subsystem state.
#[derive(Default)]
pub(crate) struct StateSlots {
    entries: Vec<Option<Entry>>,
}

impl StateSlots {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Registers `slot` with `value`. Panics (at the caller) if it is already registered.
    #[track_caller]
    pub(crate) fn register<T: 'static>(&mut self, slot: &'static Slot<T>, value: T) {
        let idx = slot.index();
        if self.entries.get(idx).is_some_and(Option::is_some) {
            duplicate::<T>(idx);
        }
        if idx >= self.entries.len() {
            self.entries.resize_with(idx + 1, || None);
        }
        let entry = Entry::new(slot, value);
        self.entries[idx] = Some(entry);

    }

    #[inline]
    #[track_caller]
    fn entry<T: 'static>(&self, slot: &'static Slot<T>) -> &Entry {
        let idx = slot.index();
        match self.entries.get(idx).and_then(Option::as_ref) {
            Some(entry) => entry,
            None => missing::<T>(idx),
        }
    }

    #[inline]
    #[track_caller]
    fn entry_mut<T: 'static>(&mut self, slot: &'static Slot<T>) -> &mut Entry {
        let idx = slot.index();
        match self.entries.get_mut(idx).and_then(Option::as_mut) {
            Some(entry) => entry,
            None => missing::<T>(idx),
        }
    }

    /// Tracked shared read: subscribes the active region to this slot.
    #[track_caller]
    pub(crate) fn get<T: 'static>(&self, slot: &'static Slot<T>) -> &T {
        self.entry(slot).read::<T>()
    }

    /// Shared read that records no dependency (polling, diagnostics).
    #[track_caller]
#[allow(dead_code)]
    pub(crate) fn peek<T: 'static>(&self, slot: &'static Slot<T>) -> &T {
        self.entry(slot).peek::<T>()
    }

    /// Tracked mutable borrow: bumps this slot's version.
    #[track_caller]
    pub(crate) fn get_mut<T: 'static>(&mut self, slot: &'static Slot<T>) -> &mut T {
        self.entry_mut(slot).write::<T>()
    }

    /// Mutable borrow for polling a `Slot::new_untracked_mut` slot without bumping its version.
    #[track_caller]
    pub(crate) fn poll_mut<T: 'static>(&mut self, slot: &'static Slot<T>) -> &mut T {
        if !slot.split {
            split_required::<T>();
        }
        match self.entry_mut(slot) {
            Entry::Split { value, .. } => downcast_mut::<T>(value.as_mut()),
            Entry::Tracked(_) => split_required::<T>(),
        }
    }

    /// Marks `slot` changed so regions that read it rebuild.
    #[track_caller]
    pub(crate) fn touch<T: 'static>(&mut self, slot: &'static Slot<T>) {
        self.entry_mut(slot).touch::<T>();
    }

    /// Current tracked version of `slot` (for tests).
    #[cfg(test)]
    #[track_caller]
    pub(crate) fn version<T: 'static>(&self, slot: &'static Slot<T>) -> u64 {
        self.entry(slot).version::<T>()
    }

    /// Number of registered slots.
    pub(crate) fn len(&self) -> usize {
        self.entries.iter().flatten().count()
    }

    /// Estimated heap bytes held by the slot table and its boxed values (no user data).
    pub(crate) fn estimated_heap_bytes(&self) -> usize {
        self.entries.capacity() * size_of::<Option<Entry>>()
            + self
                .entries
                .iter()
                .flatten()
                .map(|entry| match entry {
                    Entry::Tracked(_) => size_of::<usize>() * 2,
                    Entry::Split { .. } => size_of::<usize>() * 2,
                })
                .sum::<usize>()
    }
}

impl fmt::Debug for StateSlots {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StateSlots").field("len", &self.len()).finish()
    }
}

/// Coarse wall-clock snapshot kept apart from per-frame clocks.
///
/// `refresh` advances the stored second/minute only when that unit changes and reports
/// whether anything a label could show has changed, so callers never need to wake or
/// invalidate views every frame just to keep coarse labels current.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) struct CoarseClock {
    second_ms: i64,
    minute_ms: i64,
}

#[allow(dead_code)]
impl CoarseClock {
    pub(crate) fn from_ms(now_ms: i64) -> Self {
        Self { second_ms: floor_to(now_ms, 1_000), minute_ms: floor_to(now_ms, 60_000) }
    }

    /// Updates the coarse values; returns `true` only if the second or minute changed.
    pub(crate) fn refresh(&mut self, now_ms: i64) -> bool {
        let next = Self::from_ms(now_ms);
        let changed = next != *self;
        *self = next;
        changed
    }

    pub(crate) fn second_ms(&self) -> i64 {
        self.second_ms
    }

    pub(crate) fn minute_ms(&self) -> i64 {
        self.minute_ms
    }
}

#[allow(dead_code)]
fn floor_to(value: i64, unit: i64) -> i64 {
    value.div_euclid(unit) * unit
}

/// Wall-clock milliseconds since the Unix epoch.
#[allow(dead_code)]
fn wall_now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Read-only host environment. Object-safe.
#[allow(dead_code)]
pub(crate) trait AppEnv {
    /// Raw wall clock in milliseconds; reading it records no reactive dependency.
    fn now_ms(&self) -> i64 {
        wall_now_ms()
    }
    /// Minute-granularity wall clock for relative labels.
    fn now_minute_ms(&self) -> i64 {
        floor_to(self.now_ms(), 60_000)
    }
    /// Second-granularity wall clock for elapsed labels.
    fn now_second_ms(&self) -> i64 {
        floor_to(self.now_ms(), 1_000)
    }
    fn reduced_motion(&self) -> bool {
        false
    }
}

/// User feedback capability (status line). Object-safe.
pub(crate) trait AppFeedback {
    fn show_status(&mut self, message: String);
}

/// Overlay lifecycle notifications. Object-safe.
#[allow(dead_code)]
pub(crate) trait AppOverlays {
    fn on_overlay_opened(&mut self, _id: &'static str) {}
    fn on_overlay_closed(&mut self, _id: &'static str) {}
}

/// Host capability boundaries (#199). `State` is the single host implementation;
/// subsystem code can depend on `&dyn AppEnv`, `&mut dyn AppFeedback` or
/// `&mut dyn AppOverlays` instead of the whole `State`.
impl crate::state_slots::AppEnv for State {
    fn reduced_motion(&self) -> bool {
        crate::animated_images::reduced_motion()
    }
}

impl crate::state_slots::AppFeedback for State {
    fn show_status(&mut self, message: String) {
        self.status = message;
    }
}

impl crate::state_slots::AppOverlays for State {}

#[cfg(test)]
#[path = "state_slots_tests.rs"]
mod tests;
