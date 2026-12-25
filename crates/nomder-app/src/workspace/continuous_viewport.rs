//! Foreground ownership, bounded fetches and publication for continuous reading.
use super::{Selection, State, continuous::{CollectedPlan, PlanStatus}};
use nomder_core::{
    continuous_bookmark::Bookmark,
    disk_pages::Source,
    semantic_windows::{Kind, Outline, Unit},
};
use rune::{PresentedOutcome, ScrollPos, ScrollSource, Tx};
use std::{
    collections::BTreeMap,
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

const WARM_NEIGHBORS: usize = 3;
const VISIBLE_FETCHES: usize = 8;
const CACHE_UNITS: usize = 40;
const CACHE_BYTES: usize = 2 * 1024 * 1024;
pub(crate) const FIND_MARK: &str = "continuous-source-find-active";

#[derive(Default)]
pub(crate) struct Engine {
    pub(crate) screen: Option<Screen>,
    serial: u64,
    pending: Option<Loading>,
    // Remains claimed until the viewport transaction is resolved. Receiving
    // the payload alone does not authorize a second restore in the same poll.
    restoring: Option<u64>,
}

pub(crate) struct Screen {
    pub(crate) bytes: BTreeMap<usize, String>,
    pub(crate) anchor: Anchor,
    pub(crate) viewport_offset: f64,
    pub(crate) find_query: Option<String>,
    mounted: u64,
    demand: Range<usize>,
    // Settings and History unmount the Rune scrollport without changing the
    // reader. This is an in-memory placement in this one screen, not a seek
    // or a new persisted/reopened-session intent.
    route_place: Option<RoutePlace>,
    route_scroll_issued: bool,
    route_generation: u64,
}

#[derive(Clone, Copy)]
struct RoutePlace {
    row: usize,
    byte: u64,
    local: f64,
}

pub(crate) struct Anchor {
    pub(crate) byte: u64,
    pub(crate) index: usize,
    pub(crate) mark: Option<Range<usize>>,
}

#[derive(Clone)]
pub(crate) enum Aim {
    Enter {
        page: usize,
        byte: u64,
        row: usize,
    },
    Resume {
        bookmark: Bookmark,
        row: usize,
        page: usize,
    },
    Seek {
        byte: u64,
        row: usize,
        observer: Option<String>,
    },
    Find {
        span: Range<u64>,
        row: usize,
        page: usize,
        query: String,
        find_request: u64,
        options: nomder_core::find_options::FindOptions,
    },
    Visible,
}

impl Aim {
    fn provisional_page(&self) -> Option<usize> {
        match self {
            Self::Enter { page, .. } | Self::Resume { page, .. } => Some(*page),
            _ => None,
        }
    }

    pub(crate) fn byte(&self) -> Option<u64> {
        match *self {
            Self::Enter { byte, .. } | Self::Seek { byte, .. } => Some(byte),
            Self::Find { ref span, .. } => Some(span.start),
            Self::Resume { bookmark, .. } => Some(bookmark.byte()),
            Self::Visible => None,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Request {
    pub(crate) doc: u64,
    pub(crate) epoch: u64,
    owner: Selection,
    serial: u64,
    pub(crate) aim: Aim,
}

pub(crate) struct Loaded {
    units: Vec<(usize, String)>,
    find_mark: Option<Range<usize>>,
}

struct Loading {
    request: Request,
    inbox: mpsc::Receiver<Result<Loaded, String>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Loading {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub(crate) enum Publication {
    Plan {
        doc: u64,
        epoch: u64,
        value: CollectedPlan,
    },
    Read {
        request: Request,
        result: Result<Loaded, String>,
    },
}

impl Publication {
    pub(crate) fn epoch(&self) -> u64 {
        match self {
            Self::Plan { epoch, .. } => *epoch,
            Self::Read { request, .. } => request.epoch,
        }
    }
}

impl Engine {
    pub(super) fn clear(&mut self) {
        self.serial = self.serial.wrapping_add(1);
        self.pending = None;
        self.restoring = None;
        self.screen = None;
    }

    fn load(
        &mut self,
        mut request: Request,
        source: Arc<Source>,
        units: Vec<(usize, Unit)>,
        wake: Option<rune::Waker>,
    ) -> Result<(), String> {
        self.serial = self.serial.wrapping_add(1);
        request.serial = self.serial;
        self.pending = None;
        self.restoring = None;
        let (out, inbox) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&stop);
        let search = match &request.aim {
            Aim::Find { span, row, query, options, .. } => {
                Some((span.clone(), *row, query.clone(), *options))
            }
            _ => None,
        };
        super::large_jobs::enqueue_viewport(move || {
            let read = || {
                let mut data = Vec::with_capacity(units.len());
                let mut find_mark = None;
                for (index, unit) in units {
                    if cancel.load(Ordering::Relaxed) {
                        return Err("Reading was cancelled.".into());
                    }
                    let text = source.read_semantic_unit(&unit)?;
                    if let Some((span, row, query, options)) = &search
                        && *row == index
                    {
                        find_mark = visible_disk_match(&text, &unit.range, span, query, *options);
                    }
                    data.push((index, text));
                }
                Ok(Loaded { units: data, find_mark })
            };
            let result = read();
            if !cancel.load(Ordering::Relaxed)
                && out.send(result).is_ok()
                && let Some(wake) = wake
            {
                wake();
            }
        })?;
        if matches!(request.aim, Aim::Resume { .. }) {
            self.restoring = Some(request.serial);
        }
        self.pending = Some(Loading {
            request,
            inbox,
            stop,
        });
        Ok(())
    }

    fn take_read(&mut self) -> Option<Publication> {
        let pending = self.pending.as_ref()?;
        let result = match pending.inbox.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("Continuous reader was interrupted.".into())
            }
        };
        let request = self
            .pending
            .take()
            .expect("provider is still current")
            .request
            .clone();
        Some(Publication::Read { request, result })
    }
}

fn index_at(units: &[Unit], point: u64) -> Option<(usize, u64)> {
    let index = units.partition_point(|u| u.range.end <= point);
    let unit = units.get(index)?;
    Some((index, point.max(unit.range.start)))
}

fn exact_row(units: &[Unit], byte: u64) -> Option<usize> {
    units.binary_search_by_key(&byte, |unit| unit.range.start).ok()
}

fn anchor_byte(epoch: u64, key: &str) -> Option<u64> {
    let (actual_epoch, byte) = key.strip_prefix("cr")?.split_once('-')?;
    (u64::from_str_radix(actual_epoch, 16).ok()? == epoch)
        .then(|| u64::from_str_radix(byte, 16).ok()).flatten()
}

fn visible_route_place(
    epoch: u64, units: &[Unit], screen: &Screen, anchors: &[rune::ScrollAnchor],
) -> Option<RoutePlace> {
    anchors.iter().find_map(|anchor| {
        let byte = anchor_byte(epoch, anchor.key())?;
        let row = exact_row(units, byte)?;
        let local = anchor.local_offset();
        (screen.bytes.contains_key(&row) && local.is_finite())
            .then_some(RoutePlace { row, byte, local })
    })
}

fn frame_bookmark(
    source: &Source, epoch: u64, units: &[Unit], screen: &Screen, anchors: &[rune::ScrollAnchor],
) -> Option<Bookmark> {
    let place = visible_route_place(epoch, units, screen, anchors)?;
    Bookmark::new(source.bookmark_revision()?, place.byte, place.local as f32)
}

fn disk_find_span(units: &[Unit], byte: u64, query_len: usize) -> Option<(usize, Range<u64>)> {
    let end = byte.checked_add(u64::try_from(query_len).ok()?)?;
    let (row, original_byte) = index_at(units, byte)?;
    (original_byte == byte && byte < end && end <= units.get(row)?.range.end)
        .then_some((row, byte..end))
}

/// Source Find locates raw bytes. Only show a rich highlight when the existing
/// Markdown renderer's text map exposes that exact raw range as one match.
fn visible_disk_match(
    source: &str,
    unit: &Range<u64>,
    span: &Range<u64>,
    query: &str,
    options: nomder_core::find_options::FindOptions,
) -> Option<Range<usize>> {
    use rune_kit::markdown::{self, Case};
    let local = usize::try_from(span.start.checked_sub(unit.start)?).ok()?
        ..usize::try_from(span.end.checked_sub(unit.start)?).ok()?;
    let bytes = source.get(local.clone())?.as_bytes();
    let same = if options.match_case {
        bytes == query.as_bytes()
    } else {
        bytes.eq_ignore_ascii_case(query.as_bytes())
    };
    if !same {
        return None;
    }
    if options.whole_word {
        let (start, end) = (local.start, local.end);
        // Neighbours outside this unit are unknown here; the disk scan already
        // checked them, so only reject boundaries visible inside the unit.
        let before = source.get(..start).and_then(|s| s.chars().next_back());
        let after = source.get(end..).and_then(|s| s.chars().next());
        if !nomder_core::find_options::whole_word_bounded(query, before, after) {
            return None;
        }
    }
    let case = if options.match_case { Case::Sensitive } else { Case::Insensitive };
    markdown::find_with(source, query, case, crate::ui::preview::dialect())
        .into_iter()
        .any(|fragments| fragments.as_slice() == [local.clone()])
        .then_some(local)
}

fn copy_units(
    units: &[Unit],
    range: Range<usize>,
    omit: impl Fn(usize) -> bool,
    count: usize,
) -> Vec<(usize, Unit)> {
    range
        .filter_map(|i| {
            let u = units.get(i)?;
            (!omit(i)).then(|| {
                (
                    i,
                    Unit {
                        range: u.range.clone(),
                        kind: u.kind,
                    },
                )
            })
        })
        .take(count)
        .collect()
}

fn near(row: usize, count: usize) -> Range<usize> {
    row.saturating_sub(WARM_NEIGHBORS)..(row + WARM_NEIGHBORS + 1).min(count)
}

pub(crate) fn scroll_key(doc: u64, epoch: u64) -> String {
    format!("continuous-scroll-{doc}-{epoch}")
}

pub(crate) fn row_key(epoch: u64, start: u64) -> String {
    format!("cr{epoch:x}-{start:x}")
}

impl State {
    pub(crate) fn show_disk_find_page(&mut self, page: usize, pos: u64, query: String, tx: &mut Tx) {
        let options = self.find_options();
        // Preserve the validated original pager for source text the continuous
        // renderer cannot represent. Do not silently skip a raw source match.
        self.go_to_page(Some(page + 1), tx);
        if self.status.is_empty() && let Some(d) = self.active_doc_mut()
            && let Some(r) = &mut d.large && r.current == page {
            if r.page_has_hit_prefix(pos, &query, options) {
                r.hit = Some((query, pos));
                r.reveal_hit = true;
                tx.wake_after(Duration::from_millis(32));
                self.status = format!("Match on page {}; file byte {}", page + 1, pos + 1);
            } else {
                self.status = "Search result no longer matches this file. Reload and retry.".into();
            }
        }
    }

    /// Reuses the existing source Find and its absolute byte, not a second scan.
    pub(crate) fn queue_continuous_find(
        &mut self, page: usize, byte: u64, query: &str, tx: &mut Tx,
    ) -> bool {
        let owner = self.selection();
        let options = self.find_options();
        let wake = self.continuous_wake.clone();
        let Some(d) = self.active_doc_mut() else { return false };
        let id = d.id;
        let Some(r) = d.large.as_mut() else { return false };
        let Some(reading) = r.continuous.as_mut() else { return false };
        if reading.engine.screen.is_none() { return false; }
        let PlanStatus::Indexed(units) = &reading.status else { return false };
        let Some((row, span)) = disk_find_span(units, byte, query.len()) else { return false };
        let request = Request {
            doc: id, epoch: reading.epoch, owner, serial: 0,
            aim: Aim::Find { span, row, page, query: query.to_owned(), find_request: r.find_request, options },
        };
        let data = copy_units(units, near(row, units.len()), |_| false, CACHE_UNITS);
        if reading.engine.load(request, Arc::clone(&r.source), data, wake).is_err() {
            return false;
        }
        tx.wake_after(Duration::from_millis(25));
        true
    }

    pub(crate) fn open_continuous(&mut self, tx: &mut Tx) {
        let Some(doc) = self.active_doc() else { return };
        let Some(reader) = &doc.large else { return };
        let Some(reading) = &reader.continuous else {
            return;
        };
        let id = doc.id;
        let epoch = reading.epoch;
        let page = reader.current;
        let owner = self.selection();
        tx.read_scroll_offset(format!("scroll-{id}"), move |s: &mut State, pos, tx| {
            if s.selection() != owner {
                return;
            }
            if pos.is_none_or(|pos| pos.offset[1].abs() > 0.5) {
                s.status =
                    "Go to the top of this page to keep the same position in continuous view."
                        .into();
                return;
            }
            let wake = s.continuous_wake.clone();
            let Some(d) = s.active_doc_mut() else { return };
            let Some(r) = d.large.as_mut() else { return };
            let Some(reading) = &mut r.continuous else {
                return;
            };
            if reading.epoch != epoch || r.current != page || r.hit.is_some() {
                return;
            }
            let PlanStatus::Indexed(units) = &reading.status else {
                return;
            };
            let Some((row, byte)) = index_at(units, r.pages[page].start) else {
                s.status = "This page has no continuous reading anchor.".into();
                return;
            };
            d.reading_position.cancel_continuous();
            let request = Request {
                doc: id,
                epoch,
                owner,
                serial: 0,
                aim: Aim::Enter { page, byte, row },
            };
            let data = copy_units(units, near(row, units.len()), |_| false, CACHE_UNITS);
            if let Err(error) = reading
                .engine
                .load(request, Arc::clone(&r.source), data, wake)
            {
                s.status = error;
                return;
            }
            s.status.clear();
            tx.wake_after(Duration::from_millis(25));
        });
    }

    /// A rendered outline row carries the source generation and absolute byte.
    /// Recheck the current complete plan, not the ordinal or localized title.
    pub(crate) fn activate_continuous_heading(&mut self, id: u64, epoch: u64, byte: u64, tx: &mut Tx) {
        let current = self.active_doc().filter(|d| d.id == id)
            .and_then(|d| d.large.as_ref())
            .and_then(|r| r.continuous.as_ref())
            .is_some_and(|reading| {
                reading.epoch == epoch && reading.engine.screen.is_some()
                    && matches!(&reading.outline, Some(Outline::Complete(headings))
                        if headings.binary_search_by_key(&byte, |h| h.byte).is_ok())
                    && matches!(&reading.status, PlanStatus::Indexed(units)
                        if units.binary_search_by_key(&byte, |unit| unit.range.start).ok()
                            .is_some_and(|i| units[i].kind == Kind::Heading))
            });
        if current {
            if let Some(reader) = self.active_doc_mut().and_then(|d| d.large.as_mut()) {
                reader.find = None;
                reader.invalidate_disk_find();
            }
            self.seek_continuous(byte, None, tx);
        }
    }

    /// Real source-offset navigation from the outline or experimental replay.
    pub(crate) fn seek_continuous(&mut self, byte: u64, observer: Option<String>, tx: &mut Tx) {
        let owner = self.selection();
        let wake = self.continuous_wake.clone();
        let Some(doc) = self.active_doc_mut() else {
            return;
        };
        let id = doc.id;
        let Some(r) = &mut doc.large else { return };
        let Some(reading) = &mut r.continuous else {
            return;
        };
        if reading.engine.screen.is_none() || byte >= r.source.len() {
            return;
        }
        let PlanStatus::Indexed(units) = &reading.status else {
            return;
        };
        let Some((row, byte)) = index_at(units, byte) else {
            return;
        };
        let request = Request {
            doc: id,
            epoch: reading.epoch,
            owner,
            serial: 0,
            aim: Aim::Seek {
                byte,
                row,
                observer,
            },
        };
        let source = Arc::clone(&r.source);
        let data = copy_units(units, near(row, units.len()), |_| false, CACHE_UNITS);
        if let Err(error) = reading.engine.load(request, source, data, wake) {
            self.status = error;
        } else {
            tx.wake_after(Duration::from_millis(25));
        }
    }

    fn continuous_route_hidden(&self) -> bool {
        self.settings.is_open() || self.history.workbench.open()
    }

    fn continuous_restore_visible(&self) -> bool {
        self.continuous_preview && !self.continuous_route_hidden() && !self.find_open
    }

    /// Called by actual workspace departure actions, while Rune still holds
    /// the outgoing layout. Leave a pending placement intact when crossing
    /// from one temporary route straight to another without a reader mount.
    pub(crate) fn remember_continuous_route(&mut self, tx: &mut Tx) {
        if self.continuous_route_hidden() { return; }
        let owner = self.selection();
        let Some((id, epoch, mounted)) = self.active_doc().and_then(|d| {
            let reading = d.large.as_ref()?.continuous.as_ref()?;
            let screen = reading.engine.screen.as_ref()?;
            screen.route_place.is_none().then_some((d.id, reading.epoch, screen.mounted))
        }) else { return };
        tx.read_anchors(
            format!("{}/continuous-view", scroll_key(id, epoch)),
            4,
            move |s: &mut State, anchors, tx| {
                tx.live_only();
                if s.selection() != owner || !s.continuous_route_hidden() { return; }
                let Some(d) = s.active_doc_mut().filter(|d| d.id == id) else { return };
                let Some(reader) = d.large.as_mut() else { return };
                let Some(reading) = reader.continuous.as_mut().filter(|r| r.epoch == epoch) else { return };
                let PlanStatus::Indexed(units) = &reading.status else { return };
                let Some(screen) = reading.engine.screen.as_mut()
                    .filter(|s| s.mounted == mounted && s.route_place.is_none()) else { return };
                let Some(place) = visible_route_place(epoch, units, screen, &anchors) else { return };
                screen.route_place = Some(place);
                if let Some(revision) = reader.source.bookmark_revision()
                    && let Some(bookmark) = Bookmark::new(revision, place.byte, place.local as f32)
                {
                    // Persist only the last actual visible row, including when
                    // the user quits directly from the temporary route.
                    d.reading_position.continuous = Some(bookmark);
                }
            },
        );
    }

    /// The scrollport is live again. Rune resolves the key in the newly
    /// mounted viewport before painting, without replaying a source read/seek.
    pub(crate) fn reapply_continuous_route(&mut self, id: u64, epoch: u64, tx: &mut Tx) {
        tx.live_only();
        if self.continuous_route_hidden() { return; }
        let owner = self.selection();
        let Some(reading) = self.active_doc_mut().filter(|d| d.id == id)
            .and_then(|d| d.large.as_mut()).and_then(|r| r.continuous.as_mut())
            .filter(|reading| reading.epoch == epoch) else { return };
        let PlanStatus::Indexed(units) = &reading.status else { return };
        let Some(screen) = reading.engine.screen.as_mut() else { return };
        let Some(place) = screen.route_place else { return };
        if screen.route_scroll_issued { return; }
        if exact_row(units, place.byte) != Some(place.row) || !screen.bytes.contains_key(&place.row) {
            screen.route_place = None;
            return;
        }
        let mounted = screen.mounted;
        screen.route_generation = screen.route_generation.wrapping_add(1);
        let generation = screen.route_generation;
        screen.route_scroll_issued = true;
        tx.scroll_to_anchor(rune::ScrollAnchor::new(row_key(epoch, place.byte), place.local));
        tx.after_presented(move |s: &mut State, outcome, tx| {
            tx.live_only();
            let still_visible = !s.continuous_route_hidden();
            if s.selection() != owner { return; }
            let Some(screen) = s.active_doc_mut().filter(|d| d.id == id)
                .and_then(|d| d.large.as_mut()).and_then(|r| r.continuous.as_mut())
                .filter(|r| r.epoch == epoch).and_then(|r| r.engine.screen.as_mut())
                .filter(|s| s.mounted == mounted && s.route_generation == generation
                    && s.route_scroll_issued) else { return };
            screen.route_scroll_issued = false;
            if still_visible && matches!(outcome, PresentedOutcome::Presented(_)) {
                screen.route_place = None;
            }
        });
    }

    /// A named bookmark can auto-resume only in an explicitly enabled mode,
    /// after the current reader's complete compatible plan. During indexing
    /// the ordinary page remains visible, usable, and able to cancel this.
    pub(crate) fn restore_continuous_position(&mut self, tx: &mut Tx) {
        if !self.continuous_restore_visible() {
            return;
        }
        let owner = self.selection();
        let wake = self.continuous_wake.clone();
        let Some(d) = self.active_doc_mut() else { return };
        if !d.reading_position.resume_continuous { return; }
        let Some(bookmark) = d.reading_position.continuous else { return };
        let Some(reader) = d.large.as_mut().filter(|r| bookmark.matches(r.source.bookmark_revision())) else {
            d.reading_position.cancel_continuous();
            return;
        };
        let Some(reading) = reader.continuous.as_mut() else { return };
        if reading.engine.screen.is_some()
            || reading.engine.pending.is_some()
            || reading.engine.restoring.is_some()
        {
            return;
        }
        let units = match &reading.status {
            PlanStatus::Planning => return,
            PlanStatus::Indexed(units) => units,
            PlanStatus::Compatibility(_) | PlanStatus::Paused => {
                d.reading_position.cancel_continuous();
                return;
            }
        };
        let Some(row) = exact_row(units, bookmark.byte()) else {
            d.reading_position.cancel_continuous();
            return;
        };
        let request = Request {
            doc: d.id,
            epoch: reading.epoch,
            owner,
            serial: 0,
            aim: Aim::Resume { bookmark, row, page: reader.current },
        };
        let data = copy_units(units, near(row, units.len()), |_| false, CACHE_UNITS);
        match reading.engine.load(request, Arc::clone(&reader.source), data, wake) {
            Ok(()) => tx.wake_after(Duration::from_millis(25)),
            Err(error) => {
                d.reading_position.cancel_continuous();
                self.status = error;
            }
        }
    }

    /// Capture a *measured* visible semantic row, not the last seek or an
    /// estimated scroll percentage. The synchronous exit read precedes the
    /// existing atomic session write. Tick/scroll reads also cover tab changes.
    pub(crate) fn capture_continuous_position(&mut self, persist: bool, tx: &mut Tx) -> bool {
        if self.continuous_route_hidden() {
            // These routes unmount the document preview. Keep its last actual
            // bookmark, including when quitting from the history workbench.
            return false;
        }
        let selection = self.selection();
        let witness = self.active_doc().and_then(|d| {
            let reading = d.large.as_ref()?.continuous.as_ref()?;
            let screen = reading.engine.screen.as_ref()?;
            screen.route_place.is_none().then_some((d.id, reading.epoch, screen.mounted))
        });
        let Some((id, epoch, mounted)) = witness else { return false };
        tx.read_anchors(
            format!("{}/continuous-view", scroll_key(id, epoch)),
            4,
            move |s: &mut State, anchors, tx| {
                let outline_visible=crate::ui::outline::shown(s);
                let mut outline_changed=false;
                if s.selection() == selection && !s.continuous_route_hidden()
                    && let Some(d) = s.active_doc_mut().filter(|d| d.id == id)
                    && let Some(reader) = d.large.as_ref()
                    && let Some(reading) = reader.continuous.as_ref().filter(|r| r.epoch == epoch)
                    && let PlanStatus::Indexed(units) = &reading.status
                    && let Some(screen) = reading.engine.screen.as_ref()
                        .filter(|s| s.mounted == mounted && s.route_place.is_none())
                    && let Some(bookmark) = frame_bookmark(&reader.source, epoch, units, screen, &anchors)
                {
                    d.reading_position.continuous = Some(bookmark);
                    if outline_visible&&d.reading_position.outline_follow{
                        d.reading_position.outline_follow=false;
                        outline_changed=crate::ui::outline::mark_byte(d,bookmark.byte());
                        crate::ui::outline::note_reading_scroll(s,id,tx);
                    }
                }
                let saved=persist&&s.persist_session();
                if outline_changed{tx.local_only()}else if !saved{tx.live_only()}
            },
        );
        true
    }

    pub(crate) fn note_continuous_view(
        &mut self,
        id: u64,
        epoch: u64,
        range: Range<usize>,
    ) -> bool {
        if self.continuous_route_hidden() { return false; }
        let Some(d) = self.active_doc_mut().filter(|d| d.id == id) else {
            return false;
        };
        let Some(r) = d
            .large
            .as_mut()
            .and_then(|r| r.continuous.as_mut())
            .filter(|r| r.epoch == epoch)
        else {
            return false;
        };
        if let Some(screen) = &mut r.engine.screen
            && screen.demand != range
        {
            screen.demand = range;
            if let Some(wake) = &self.continuous_wake {
                wake();
            }
        }
        false // viewport movement itself need not rebuild the full workspace
    }

    pub(crate) fn note_continuous_scroll(&mut self, id: u64, epoch: u64, pos: ScrollPos) -> bool {
        if self.continuous_route_hidden() { return false; }
        let outline_visible=crate::ui::outline::shown(self);
        let Some(d) = self.active_doc_mut().filter(|d| d.id == id) else {
            return false;
        };
        let Some(r) = d
            .large
            .as_mut()
            .and_then(|r| r.continuous.as_mut())
            .filter(|r| r.epoch == epoch)
        else {
            return false;
        };
        let Some(screen) = &mut r.engine.screen else { return false };
        if matches!(pos.source,ScrollSource::Direct|ScrollSource::Momentum){
            if outline_visible {d.reading_position.outline_follow=true;}
            else {d.reading_position.outline_follow=false;d.reading_position.outline_heading=None;}
        }
        screen.note_route_scroll(pos)
    }

    fn requested_reader(&mut self, request: &Request) -> Option<&mut super::document::LargeReader> {
        if self.selection() != request.owner {
            return None;
        }
        if let Aim::Find { query, .. } = &request.aim
            && (!self.find_open || self.query.text.as_str() != query.as_str())
        {
            return None;
        }
        if matches!(request.aim, Aim::Resume { .. }) && !self.continuous_restore_visible() {
            return None;
        }
        let d = self.active_doc_mut().filter(|d| d.id == request.doc)?;
        let r = d.large.as_mut()?;
        if let Aim::Resume { bookmark, page, .. } = request.aim
            && (!d.reading_position.resume_continuous
                || d.reading_position.continuous != Some(bookmark)
                || !bookmark.matches(r.source.bookmark_revision())
                || page != r.current || r.hit.is_some())
        {
            return None;
        }
        let reading = r.continuous.as_ref()?;
        if let Aim::Find { find_request, .. } = &request.aim
            && (r.find_request != *find_request || reading.engine.screen.is_none())
        {
            return None;
        }
        (reading.epoch == request.epoch && reading.engine.serial == request.serial).then_some(r)
    }

    fn release_restore_claim(&mut self, request: &Request) {
        if matches!(request.aim, Aim::Resume { .. })
            && self.selection() == request.owner
            && let Some(reading) = self.active_doc_mut().filter(|d| d.id == request.doc)
                .and_then(|d| d.large.as_mut())
                .and_then(|r| r.continuous.as_mut())
            && reading.epoch == request.epoch
            && reading.engine.restoring == Some(request.serial)
        {
            reading.engine.restoring = None;
        }
    }

    pub(crate) fn publish_continuous(&mut self, event: Publication, tx: &mut Tx) -> bool {
        match event {
            Publication::Plan { doc, epoch, value } => {
                let Some(reading) = self
                    .active_doc_mut()
                    .filter(|d| d.id == doc)
                    .and_then(|d| d.large.as_mut())
                    .and_then(|r| r.continuous.as_mut())
                    .filter(|r| r.epoch == epoch && matches!(r.status, PlanStatus::Planning))
                else {
                    return false;
                };
                reading.install_plan(value);
                true
            }
            Publication::Read { request, result } => {
                if self.requested_reader(&request).is_none() {
                    self.release_restore_claim(&request);
                    return false;
                }
                let data = match result {
                    Ok(data) => data,
                    Err(error) => {
                        if let Some(reading) = self
                            .requested_reader(&request)
                            .and_then(|r| r.continuous.as_mut())
                        {
                            reading.engine.clear();
                            reading.outline = None;
                            reading.status = PlanStatus::Compatibility(
                                nomder_core::semantic_windows::Fallback::Coverage,
                            );
                        }
                        self.status =
                            format!("Continuous view could not verify the source: {error}");
                        return true;
                    }
                };
                if let Some(page) = request.aim.provisional_page() {
                    tx.read_scroll_offset(
                        format!("scroll-{}", request.doc),
                        move |s: &mut State, pos, tx| {
                            s.release_restore_claim(&request);
                            let current = s
                                .requested_reader(&request)
                                .is_some_and(|r| r.current == page && r.hit.is_none());
                            if current && pos.is_some_and(|pos| pos.offset[1].abs() <= 0.5) {
                                s.install_continuous(request, data, tx);
                            } else if current && matches!(request.aim, Aim::Resume { .. })
                                && pos.is_some_and(|pos| pos.offset[1].abs() > 0.5)
                                && let Some(d) = s.active_doc_mut()
                            {
                                // Do not move somebody already reading a provisional page.
                                d.reading_position.cancel_continuous();
                            }
                        },
                    );
                    false
                } else {
                    self.install_continuous(request, data, tx)
                }
            }
        }
    }

    fn install_continuous(
        &mut self,
        request: Request,
        loaded: Loaded,
        tx: &mut Tx,
    ) -> bool {
        let Loaded { units: data, find_mark } = loaded;
        if self.requested_reader(&request).is_none() {
            return false;
        }
        if let Aim::Find { span, page, query, .. } = &request.aim
            && find_mark.is_none()
        {
            self.show_disk_find_page(*page, span.start, query.clone(), tx);
            return true;
        }
        let Some(r) = self.requested_reader(&request) else {
            return false;
        };
        let Some(reading) = &mut r.continuous else {
            return false;
        };
        let PlanStatus::Indexed(units) = &reading.status else {
            return false;
        };
        if matches!(request.aim, Aim::Visible) {
            return reading
                .engine
                .screen
                .as_mut()
                .is_some_and(|screen| screen.extend(data));
        }
        let (byte, row, entering) = match &request.aim {
            Aim::Enter { byte, row, .. } => (*byte, *row, true),
            Aim::Resume { bookmark, row, .. } => (bookmark.byte(), *row, true),
            Aim::Seek { byte, row, .. } => (*byte, *row, false),
            Aim::Find { span, row, .. } => (span.start, *row, false),
            Aim::Visible => unreachable!(),
        };
        let Some(unit) = units.get(row) else {
            return false;
        };
        let Some((_, source)) = data.iter().find(|(index, _)| *index == row) else {
            return false;
        };
        let at = (byte - unit.range.start) as usize;
        let find_query = match &request.aim {
            Aim::Find { query, .. } => Some(query.clone()),
            _ => None,
        };
        let mark = if find_query.is_some() {
            find_mark
        } else if at == 0 {
            None
        } else {
            // Until general inline anchor mapping is verified, only an actual
            // UTF-8 character inside a complete code fence can be targeted.
            let Some(end) = code_anchor(source, unit.kind, at) else {
                self.status = "This source position has no exact continuous reading anchor.".into();
                return true;
            };
            Some(at..end)
        };
        let key = row_key(request.epoch, unit.range.start);
        let scope = scroll_key(request.doc, request.epoch);
        let initial_y = if entering {
            0.
        } else {
            reading
                .engine
                .screen
                .as_ref()
                .map_or(0., |s| s.viewport_offset)
        };
        let mut view = Screen {
            bytes: BTreeMap::new(),
            anchor: Anchor {
                byte,
                index: row,
                mark: mark.clone(),
            },
            viewport_offset: initial_y,
            find_query: find_query.clone(),
            mounted: request.serial,
            demand: near(row, units.len()),
            route_place: None,
            route_scroll_issued: false,
            route_generation: 0,
        };
        view.extend(data);
        reading.engine.screen = Some(view);
        if let Some(query) = &find_query {
            r.continuous_find_cursor = Some((query.clone(), byte));
        }
        if let Aim::Resume { bookmark, .. } = request.aim {
            if let Some(d) = self.active_doc_mut() {
                d.reading_position.resume_continuous = false;
                d.reading_position.session = None;
            }
            tx.scroll_to_anchor(rune::ScrollAnchor::new(key, f64::from(bookmark.local_offset())));
        } else if mark.is_some() {
            let mark_key = if find_query.is_some() {
                FIND_MARK.to_owned()
            } else {
                rune_kit::Markdown::highlight_key(0)
            };
            tx.scroll_center_highlight_in_instant(scope, key, mark_key);
        } else {
            tx.scroll_key_to(key, 0.);
        }
        self.status.clear();
        crate::continuous_harness::applied(&request);
        true
    }
}

fn code_anchor(source: &str, kind: Kind, at: usize) -> Option<usize> {
    if kind != Kind::FencedCode {
        return None;
    }
    let first = source.find('\n')? + 1;
    let last = source
        .trim_end_matches(['\r', '\n'])
        .rsplit_once('\n')?
        .0
        .len();
    if at < first || at >= last {
        return None;
    }
    let ch = source.get(at..)?.chars().next()?;
    (!ch.is_whitespace()).then_some(at + ch.len_utf8())
}

impl Screen {
    fn note_route_scroll(&mut self, pos: ScrollPos) -> bool {
        let user = matches!(pos.source, ScrollSource::Direct | ScrollSource::Momentum);
        let cancelled = user && self.route_place.take().is_some();
        if user { self.route_scroll_issued = false; }
        let y = f64::from(pos.offset[1]);
        let moved = self.viewport_offset != y;
        self.viewport_offset = y;
        (moved || cancelled) && self.route_place.is_none()
    }

    fn extend(&mut self, data: Vec<(usize, String)>) -> bool {
        if data.is_empty() {
            return false;
        }
        self.bytes.extend(data);
        let mut count = self.bytes.len();
        let mut bytes = self.bytes.values().map(String::len).sum::<usize>();
        while count > CACHE_UNITS || bytes > CACHE_BYTES {
            let within = self.anchor.index;
            let returning = self.route_place.map(|place| place.row);
            let Some(worst) = self
                .bytes
                .keys()
                .copied()
                .filter(|i| *i != within && Some(*i) != returning)
                .max_by_key(|&i| {
                    if self.demand.contains(&i) {
                        0
                    } else {
                        1 + i.abs_diff(self.demand.start)
                    }
                })
            else {
                break;
            };
            if let Some(removed) = self.bytes.remove(&worst) {
                count -= 1;
                bytes -= removed.len();
            }
        }
        true
    }
}

pub(crate) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let mut changed = false;
    crate::continuous_harness::service(s, tx);
    if let Some(doc) = s.active_doc_mut()
        && let Some(reading) = doc.large.as_mut().and_then(|r| r.continuous.as_mut())
    {
        let plan = reading.take_plan().map(|value| Publication::Plan {
            doc: doc.id,
            epoch: reading.epoch,
            value,
        });
        let read = reading.engine.take_read();
        for event in [plan, read].into_iter().flatten() {
            if let Some(event) = crate::continuous_harness::capture(event) {
                changed |= s.publish_continuous(event, tx);
            }
        }
    }
    let owner = s.selection();
    let wake = s.continuous_wake.clone();
    let viewport_visible = !s.continuous_route_hidden();
    if let Some(doc) = s.active_doc_mut()
        && let Some(r) = &mut doc.large
        && let Some(reading) = &mut r.continuous
    {
        if viewport_visible && reading.engine.pending.is_none()
            && let PlanStatus::Indexed(units) = &reading.status
            && let Some(screen) = &reading.engine.screen
        {
            let range =
                screen.demand.start.saturating_sub(2)..(screen.demand.end + 2).min(units.len());
            let data = copy_units(
                units,
                range,
                |i| screen.bytes.contains_key(&i),
                VISIBLE_FETCHES,
            );
            if !data.is_empty() {
                let request = Request {
                    doc: doc.id,
                    epoch: reading.epoch,
                    owner,
                    serial: 0,
                    aim: Aim::Visible,
                };
                if let Err(error) = reading
                    .engine
                    .load(request, Arc::clone(&r.source), data, wake)
                {
                    s.status = error;
                    return true;
                }
            }
        }
        if reading.awaiting_plan() || reading.engine.pending.is_some() {
            tx.wake_after(Duration::from_millis(25));
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_find_span_rejects_gaps_partial_units_and_overflow() {
        let units = [Unit { range: 3..6, kind: Kind::Paragraph },
                     Unit { range: 8..20, kind: Kind::Paragraph }];
        assert_eq!(disk_find_span(&units, 8, 8), Some((1, 8..16)));
        assert!(disk_find_span(&units, 2, 2).is_none());
        assert!(disk_find_span(&units, 6, 2).is_none());
        assert!(disk_find_span(&units, 4, 4).is_none());
        assert!(disk_find_span(&units, 4, 0).is_none());
        assert!(disk_find_span(&units, u64::MAX, 1).is_none());
    }

    #[test]
    fn only_exact_visible_raw_spans_are_routed() {
        let text = "# Search rotor\n\n***\n";
        let unit = 24..24 + text.len() as u64;
        assert_eq!(visible_disk_match(text, &unit, &(26..32), "search", Default::default()), Some(2..8));
        assert!(visible_disk_match(text, &unit, &(24..25), "#", Default::default()).is_none());
        assert!(visible_disk_match(text, &unit, &(25..31), "search", Default::default()).is_none());
    }

    #[test]
    fn continuous_find_highlight_honors_match_case_and_whole_word() {
        use nomder_core::find_options::FindOptions;
        let text = "Search searching search Searcher search.
";
        let unit = 100..100 + text.len() as u64;
        let case = FindOptions { match_case: true, whole_word: false };
        let word = FindOptions { match_case: false, whole_word: true };
        let at = |needle: &str, from: usize| {
            let i = text[from..].find(needle).unwrap() + from;
            100 + i as u64..100 + (i + needle.len()) as u64
        };
        // Case-insensitive default highlights the capitalized word too.
        assert_eq!(visible_disk_match(text, &unit, &at("Search", 0), "search", Default::default()), Some(0..6));
        assert!(visible_disk_match(text, &unit, &at("Search", 0), "search", case).is_none());
        let lower = at("search", 1);
        let local = (lower.start - 100) as usize..(lower.end - 100) as usize;
        assert_eq!(visible_disk_match(text, &unit, &lower, "search", case), Some(local.clone()));
        // "searching" starts with the query but is not a whole word.
        assert!(visible_disk_match(text, &unit, &lower, "search", word).is_none());
        let whole = at("search Searcher", 0); let whole = { let i = text.find("search Searcher").unwrap(); 100 + i as u64..106 + i as u64 };
        let whole_local = (whole.start - 100) as usize..(whole.start - 100 + 6) as usize;
        assert_eq!(visible_disk_match(text, &unit, &whole, "search", word), Some(whole_local));
    }

    #[test]
    fn document_offsets_are_resolved_without_guessing_an_inside_code_character() {
        let units = [
            Unit {
                range: 0..10,
                kind: Kind::Paragraph,
            },
            Unit {
                range: 12..40,
                kind: Kind::FencedCode,
            },
        ];
        assert_eq!(index_at(&units, 10), Some((1, 12)));
        assert_eq!(index_at(&units, 13), Some((1, 13)));
        assert_eq!(index_at(&units, 41), None);
        let source = "```text\nα marker\n```\n";
        let offset = source.find('α').unwrap();
        assert_eq!(
            code_anchor(source, Kind::FencedCode, offset),
            Some(offset + 2)
        );
        assert_eq!(code_anchor(source, Kind::FencedCode, offset + 1), None);
        assert_eq!(code_anchor(source, Kind::FencedCode, 3), None);
        assert_eq!(code_anchor(source, Kind::Paragraph, offset), None);
    }

    #[cfg(unix)]
    #[test]
    fn bookmark_uses_visible_loaded_source_row_not_last_seek_or_placeholder() {
        let fixture = crate::menu_tests::Fixture::new();
        let path = fixture.file("bookmark.md", "# Aaa

# Bbb

# Ccc
");
        let source = Source::open(&path).unwrap();
        let units = [
            Unit { range: 0..6, kind: Kind::Heading },
            Unit { range: 7..13, kind: Kind::Heading },
            Unit { range: 14..20, kind: Kind::Heading },
        ];
        let screen = Screen {
            bytes: [(0, "# Aaa
".into()), (2, "# Ccc
".into())].into(),
            anchor: Anchor { byte: 0, index: 0, mark: None },
            viewport_offset: 50.,
            find_query: None,
            mounted: 5,
            demand: 1..3,
            route_place: None,
            route_scroll_issued: false,
            route_generation: 0,
        };
        const EPOCH: u64 = 19;
        let stale = rune::ScrollAnchor::new(row_key(EPOCH - 1, 0), 12.);
        let unloaded = rune::ScrollAnchor::new(row_key(EPOCH, 7), 0.);
        let wrong_byte = rune::ScrollAnchor::new(row_key(EPOCH, 6), 0.);
        let mut anchors = vec![stale, unloaded, wrong_byte];
        assert!(frame_bookmark(&source, EPOCH, &units, &screen, &anchors).is_none());
        anchors.push(rune::ScrollAnchor::new(row_key(EPOCH, 14), -13.25));
        let measured = frame_bookmark(&source, EPOCH, &units, &screen, &anchors).unwrap();
        assert_eq!(measured.byte(), 14);
        assert_eq!(measured.local_offset(), -13.25);
    }

    #[test]
    fn cache_drops_offscreen_payloads_without_evicting_the_committed_anchor() {
        let mut screen = Screen {
            bytes: BTreeMap::new(),
            anchor: Anchor {
                byte: 42,
                index: 4,
                mark: None,
            },
            viewport_offset: 10.,
            find_query: None,
            mounted: 0,
            demand: 70..74,
            route_place: Some(RoutePlace { row: 48, byte: 480, local: -22. }),
            route_scroll_issued: true,
            route_generation: 1,
        };
        screen.extend((0..80).map(|i| (i, "x".repeat(131_072))).collect());
        let bytes = screen.bytes.values().map(String::len).sum::<usize>();
        assert!(screen.bytes.len() <= CACHE_UNITS && bytes <= CACHE_BYTES);
        assert!(screen.bytes.contains_key(&4));
        assert!(screen.bytes.contains_key(&48), "protect the measured, not merely sought, unit");
        assert!((70..74).all(|i| screen.bytes.contains_key(&i)));
        assert!(!screen.bytes.contains_key(&0));

        // The reset scroll-position notification may arrive on remount, but
        // must not overwrite the retained position. Direct user input wins.
        assert!(!screen.note_route_scroll(ScrollPos::default()));
        assert_eq!(screen.route_place.map(|p| p.byte), Some(480));
        let mut user = ScrollPos::default();
        user.source = ScrollSource::Direct;
        user.offset[1] = 13.;
        assert!(screen.note_route_scroll(user));
        assert!(screen.route_place.is_none() && !screen.route_scroll_issued);
    }
}
