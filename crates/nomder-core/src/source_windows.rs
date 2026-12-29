//! Bounded byte-range windows for a future read-only viewport.
//!
//! This indexes source bytes, not Markdown grammar or layout. It deliberately does not
//! interpret the existing pager's literal hint as a proof that two chunks parse independently.
use crate::{
    disk_pages::{MAX_DISK_BYTES, Page, Source},
    paging::PAGE_BYTES,
};
use std::{
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// Up to 128 KiB of source text per request, independent of file size.
pub const MAX_WINDOW_PAGES: usize = 4;

// Scan gives priority to boundaries in the latter half of the page. For any non-final
// page, at most 3 UTF-8 bytes and one CR can be left for the next page. Account for
// this before sizing the index, instead of assuming exactly PAGE_BYTES per range.
const MIN_NONFINAL_RANGE: usize = PAGE_BYTES / 2 - 2;
const MAX_INDEX_RANGES: usize = (MAX_DISK_BYTES as usize).div_ceil(MIN_NONFINAL_RANGE);
const _: () = assert!(MAX_INDEX_RANGES * std::mem::size_of::<Page>() <= 2 * 1024 * 1024);
const _: () = assert!(MAX_WINDOW_PAGES * PAGE_BYTES <= 128 * 1024);

/// Which range owns an anchor at an internal boundary. A byte inside a range has the
/// same owner either way. At EOF both biases resolve to the last range.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Bias {
    Before,
    After,
}

#[derive(Debug, Eq, PartialEq)]
pub enum Error {
    Source(String),
    OutOfRange,
    Empty,
    WindowBudget,
    IndexBudget,
    Cancelled,
    StaleGeneration,
}

/// Coarse source metadata for one validated open/reload generation.
/// Build off the UI thread before publishing the completed index: this scans to EOF.
pub struct Ranges {
    source: Source,
    epoch: Arc<()>,
    pages: Box<[Page]>,
}

/// A worker result must pass through the current generation's `accept` before use.
/// This deliberately does not expose source text until that check succeeds.
pub struct PendingWindow {
    epoch: Arc<()>,
    parts: Vec<(Range<u64>, String)>,
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), Error> {
    if cancel.load(Ordering::Relaxed) {
        return Err(Error::Cancelled);
    }
    Ok(())
}

impl Ranges {
    pub fn build(source: Source, cancel: &AtomicBool) -> Result<Self, Error> {
        check_cancel(cancel)?;
        let mut pages = Vec::new();
        // Source has already checked the BOM. No slicing or normalization of the
        // original text here: each entry retains its absolute offsets.
        let mut next = u64::from(source.bom()) * 3;
        {
            let mut scan = source.scan().map_err(Error::Source)?;
            loop {
                check_cancel(cancel)?;
                let Some((page, _)) = scan.next_page_ref().map_err(Error::Source)? else {
                    break;
                };
                if page.start != next || page.end <= page.start || page.end > source.len() {
                    return Err(Error::Source("Non-contiguous source ranges.".into()));
                }
                if pages.len() == MAX_INDEX_RANGES {
                    return Err(Error::IndexBudget);
                }
                if pages.len() == pages.capacity() {
                    let next_capacity = pages.len().max(16).saturating_mul(2).min(MAX_INDEX_RANGES);
                    pages
                        .try_reserve_exact(next_capacity - pages.len())
                        .map_err(|_| Error::IndexBudget)?;
                }
                next = page.end;
                pages.push(page);
            }
        }
        check_cancel(cancel)?;
        if next != source.len() {
            return Err(Error::Source("Source ranges did not reach EOF.".into()));
        }
        Ok(Self {
            source,
            epoch: Arc::new(()),
            pages: pages.into_boxed_slice(),
        })
    }

    /// Source offsets include any original BOM, which is excluded from the text ranges.
    pub fn ranges(&self) -> impl ExactSizeIterator<Item = Range<u64>> + '_ {
        self.pages.iter().map(|p| p.start..p.end)
    }

    /// Locate a byte in the source without interpreting or rewriting it. A byte inside a
    /// UTF-8 code point still identifies the containing range, not a string slice boundary.
    pub fn locate(&self, byte: u64, bias: Bias) -> Result<usize, Error> {
        let start = u64::from(self.source.bom()) * 3;
        if byte < start || byte > self.source.len() {
            return Err(Error::OutOfRange);
        }
        if self.pages.is_empty() {
            return Err(Error::Empty);
        }
        if byte == self.source.len() {
            return Ok(self.pages.len() - 1);
        }
        Ok(match bias {
            Bias::Before => self.pages.partition_point(|p| p.end < byte),
            Bias::After => self.pages.partition_point(|p| p.end <= byte),
        })
    }

    /// Return the requested neighborhood in source order. An out-of-budget request is
    /// rejected before I/O even near BOF/EOF; a valid request simply clips to the file ends.
    pub fn read(
        &self,
        byte: u64,
        bias: Bias,
        before: usize,
        after: usize,
        cancel: &AtomicBool,
    ) -> Result<PendingWindow, Error> {
        check_cancel(cancel)?;
        let count = before
            .checked_add(after)
            .and_then(|sum| sum.checked_add(1))
            .filter(|count| *count <= MAX_WINDOW_PAGES)
            .ok_or(Error::WindowBudget)?;
        let center = self.locate(byte, bias)?;
        let begin = center.saturating_sub(before);
        let end = (center + after + 1).min(self.pages.len());
        let mut parts = Vec::with_capacity(count);
        for &page in &self.pages[begin..end] {
            check_cancel(cancel)?;
            // Inherits Source's existing validation before and after reading each range.
            let text = self.source.read_page(page).map_err(Error::Source)?;
            parts.push((page.start..page.end, text));
        }
        check_cancel(cancel)?;
        Ok(PendingWindow {
            epoch: Arc::clone(&self.epoch),
            parts,
        })
    }

    /// Check on the publication side against the *current* index. Comparing only file
    /// path/mtime or a reused numeric id would accept some completions from a reloaded tab.
    /// This does no I/O: a watcher must first invalidate or replace a superseded index.
    pub fn accept(&self, window: PendingWindow) -> Result<Vec<(Range<u64>, String)>, Error> {
        if !Arc::ptr_eq(&self.epoch, &window.epoch) {
            return Err(Error::StaleGeneration);
        }
        Ok(window.parts)
    }
}

#[cfg(test)]
#[path = "source_windows_tests.rs"]
mod tests;
