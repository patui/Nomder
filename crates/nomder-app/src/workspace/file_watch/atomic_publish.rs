//! Linux inotify hints: a rename is not, by itself, proof that writing ended.
//! Accept only a newly created sibling observed through one open-for-write
//! lifetime, followed by its matching From, To, and Both notifications.
use notify::{
    Event, EventKind,
    event::{AccessKind, AccessMode, CreateKind, DataChange, MetadataKind, ModifyKind, RenameMode},
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const SOURCE_LIMIT: usize = 128;
const CLOSE_FRESH: Duration = Duration::from_secs(1);
const PAIR_FRESH: Duration = Duration::from_millis(100);

#[derive(Clone, Copy)]
pub(super) enum Hint {
    Ordinary,
    UnpairedTo(usize),
    VerifiedPair(usize),
}

#[derive(Clone, Copy)]
enum Source {
    Created,
    Open,
    Closed(Instant),
}

struct Moving {
    source: PathBuf,
    from: Instant,
    tracker: usize,
    destination: Option<PathBuf>,
}

#[derive(Default)]
pub(super) struct Evidence {
    sources: HashMap<PathBuf, Source>,
    moving: Option<Moving>,
}

impl Evidence {
    pub(super) fn observe(
        &mut self,
        event: &Event,
        now: Instant,
        opened: &HashSet<PathBuf>,
    ) -> Hint {
        if event.paths.is_empty() {
            *self = Self::default();
            return Hint::Ordinary;
        }
        if self
            .moving
            .as_ref()
            .is_some_and(|entry| now.saturating_duration_since(entry.from) > PAIR_FRESH)
        {
            self.moving = None;
        }

        match (event.kind, event.paths.as_slice()) {
            (EventKind::Modify(ModifyKind::Name(RenameMode::From)), [source]) => {
                let closed = self.sources.remove(source);
                self.moving = match (closed, event.tracker()) {
                    (Some(Source::Closed(at)), Some(tracker))
                        if !opened.contains(source)
                            && now.saturating_duration_since(at) <= CLOSE_FRESH =>
                    {
                        Some(Moving {
                            source: source.clone(),
                            from: now,
                            tracker,
                            destination: None,
                        })
                    }
                    _ => None,
                };
            }
            (EventKind::Modify(ModifyKind::Name(RenameMode::To)), [destination]) => {
                // Do not retain old evidence if another inode moves into this name.
                self.sources.remove(destination);
                if let Some(entry) = &mut self.moving
                    && event.tracker() == Some(entry.tracker)
                    && entry.destination.is_none()
                    && &entry.source != destination
                    && entry.source.parent() == destination.parent()
                    && opened.contains(destination)
                {
                    entry.destination = Some(destination.clone());
                    return Hint::UnpairedTo(entry.tracker);
                }
                self.moving = None;
            }
            (EventKind::Modify(ModifyKind::Name(RenameMode::Both)), [source, destination]) => {
                if let Some(entry) = self.moving.take()
                    && event.tracker() == Some(entry.tracker)
                    && source == &entry.source
                    && entry.destination.as_ref() == Some(destination)
                    && opened.contains(destination)
                    && !opened.contains(source)
                {
                    return Hint::VerifiedPair(entry.tracker);
                }
                self.sources.remove(source);
                self.sources.remove(destination);
            }
            (_, paths) => {
                if self.moving.as_ref().is_some_and(|entry| {
                    paths.iter().any(|path| {
                        path == &entry.source || entry.destination.as_ref() == Some(path)
                    })
                }) {
                    self.moving = None;
                }
                for path in paths {
                    self.observe_path(event.kind, path, now, opened);
                }
            }
        }
        Hint::Ordinary
    }

    fn observe_path(
        &mut self,
        kind: EventKind,
        path: &Path,
        now: Instant,
        opened: &HashSet<PathBuf>,
    ) {
        match (kind, self.sources.get(path).copied()) {
            (EventKind::Create(CreateKind::File), None)
                if !opened.contains(path)
                    && path.parent().is_some_and(|parent| {
                        opened.iter().any(|opened| opened.parent() == Some(parent))
                    }) =>
            {
                if self.sources.len() >= SOURCE_LIMIT {
                    // Overflow only discards speed hints, never a real refresh.
                    self.sources.clear();
                }
                self.sources.insert(path.to_path_buf(), Source::Created);
            }
            (EventKind::Access(AccessKind::Open(_)), Some(Source::Created)) => {
                self.sources.insert(path.to_path_buf(), Source::Open);
            }
            (
                EventKind::Modify(ModifyKind::Data(
                    DataChange::Any | DataChange::Content | DataChange::Size,
                )),
                Some(Source::Open),
            )
            | (EventKind::Modify(ModifyKind::Metadata(_)), Some(Source::Open))
            | (EventKind::Access(AccessKind::Read), _)
            | (EventKind::Modify(ModifyKind::Metadata(MetadataKind::AccessTime)), _) => {}
            (EventKind::Access(AccessKind::Close(AccessMode::Write)), Some(Source::Open)) => {
                self.sources.insert(path.to_path_buf(), Source::Closed(now));
            }
            // A second open, a late edit, or an ambiguous event invalidates the proof.
            (_, Some(_)) => {
                self.sources.remove(path);
            }
            (_, None) => {}
        }
    }
}
