//! Foreground ownership, bounded fetches and publication for continuous reading.
use super::{Selection, State, continuous::PlanStatus};
use nomder_core::{
    disk_pages::Source,
    semantic_windows::{Kind, Plan, Unit},
};
use rune::Tx;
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

#[derive(Default)]
pub(crate) struct Engine {
    pub(crate) screen: Option<Screen>,
    serial: u64,
    pending: Option<Loading>,
}

pub(crate) struct Screen {
    pub(crate) bytes: BTreeMap<usize, String>,
    pub(crate) anchor: Anchor,
    pub(crate) viewport_offset: f64,
    demand: Range<usize>,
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
    Seek {
        byte: u64,
        row: usize,
        observer: Option<String>,
    },
    Visible,
}

impl Aim {
    pub(crate) fn byte(&self) -> Option<u64> {
        match *self {
            Self::Enter { byte, .. } | Self::Seek { byte, .. } => Some(byte),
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

struct Loading {
    request: Request,
    inbox: mpsc::Receiver<Result<Vec<(usize, String)>, String>>,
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
        value: Plan,
    },
    Read {
        request: Request,
        result: Result<Vec<(usize, String)>, String>,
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
        let (out, inbox) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&stop);
        super::large_jobs::enqueue_viewport(move || {
            let read = || {
                let mut data = Vec::with_capacity(units.len());
                for (index, unit) in units {
                    if cancel.load(Ordering::Relaxed) {
                        return Err("Reading was cancelled.".into());
                    }
                    data.push((index, source.read_semantic_unit(&unit)?));
                }
                Ok(data)
            };
            let result = read();
            if !cancel.load(Ordering::Relaxed)
                && out.send(result).is_ok()
                && let Some(wake) = wake
            {
                wake();
            }
        })?;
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
            let Some(r) = s.active_doc_mut().and_then(|d| d.large.as_mut()) else {
                return;
            };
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

    /// Real source-offset navigation; the experimental replay uses the same
    /// validated intent as a future document-wide outline/find route.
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

    pub(crate) fn note_continuous_view(
        &mut self,
        id: u64,
        epoch: u64,
        range: Range<usize>,
    ) -> bool {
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

    pub(crate) fn note_continuous_scroll(&mut self, id: u64, epoch: u64, y: f64) {
        let Some(d) = self.active_doc_mut().filter(|d| d.id == id) else {
            return;
        };
        let Some(r) = d
            .large
            .as_mut()
            .and_then(|r| r.continuous.as_mut())
            .filter(|r| r.epoch == epoch)
        else {
            return;
        };
        if let Some(screen) = &mut r.engine.screen {
            screen.viewport_offset = y;
        }
    }

    fn requested_reader(&mut self, request: &Request) -> Option<&mut super::document::LargeReader> {
        if self.selection() != request.owner {
            return None;
        }
        let r = self
            .active_doc_mut()
            .filter(|d| d.id == request.doc)?
            .large
            .as_mut()?;
        let reading = r.continuous.as_ref()?;
        (reading.epoch == request.epoch && reading.engine.serial == request.serial).then_some(r)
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
                            reading.status = PlanStatus::Compatibility(
                                nomder_core::semantic_windows::Fallback::Coverage,
                            );
                        }
                        self.status =
                            format!("Continuous view could not verify the source: {error}");
                        return true;
                    }
                };
                if let Aim::Enter { page, .. } = request.aim {
                    tx.read_scroll_offset(
                        format!("scroll-{}", request.doc),
                        move |s: &mut State, pos, tx| {
                            let current = s
                                .requested_reader(&request)
                                .is_some_and(|r| r.current == page && r.hit.is_none());
                            if current && pos.is_some_and(|pos| pos.offset[1].abs() <= 0.5) {
                                s.install_continuous(request, data, tx);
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
        data: Vec<(usize, String)>,
        tx: &mut Tx,
    ) -> bool {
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
            Aim::Seek { byte, row, .. } => (*byte, *row, false),
            Aim::Visible => unreachable!(),
        };
        let Some(unit) = units.get(row) else {
            return false;
        };
        let Some((_, source)) = data.iter().find(|(index, _)| *index == row) else {
            return false;
        };
        let at = (byte - unit.range.start) as usize;
        let mark = if at == 0 {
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
            demand: near(row, units.len()),
        };
        view.extend(data);
        reading.engine.screen = Some(view);
        self.status.clear();
        if mark.is_some() {
            tx.scroll_center_highlight_in_instant(scope, key, rune_kit::Markdown::highlight_key(0));
        } else {
            tx.scroll_key_to(key, 0.);
        }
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
    fn extend(&mut self, data: Vec<(usize, String)>) -> bool {
        if data.is_empty() {
            return false;
        }
        self.bytes.extend(data);
        let mut count = self.bytes.len();
        let mut bytes = self.bytes.values().map(String::len).sum::<usize>();
        while count > CACHE_UNITS || bytes > CACHE_BYTES {
            let within = self.anchor.index;
            let Some(worst) = self
                .bytes
                .keys()
                .copied()
                .filter(|i| *i != within)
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
    if let Some(doc) = s.active_doc_mut()
        && let Some(r) = &mut doc.large
        && let Some(reading) = &mut r.continuous
    {
        if reading.engine.pending.is_none()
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
            demand: 70..74,
        };
        screen.extend((0..80).map(|i| (i, "x".repeat(131_072))).collect());
        let bytes = screen.bytes.values().map(String::len).sum::<usize>();
        assert!(screen.bytes.len() <= CACHE_UNITS && bytes <= CACHE_BYTES);
        assert!(screen.bytes.contains_key(&4));
        assert!((70..74).all(|i| screen.bytes.contains_key(&i)));
        assert!(!screen.bytes.contains_key(&0));
    }
}
