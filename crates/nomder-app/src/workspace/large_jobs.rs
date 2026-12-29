//! Separate bounded lanes for bulk indexing and interactive read-only Find.
use std::sync::{OnceLock, mpsc};

type Job = Box<dyn FnOnce() + Send>;
const WAITING: usize = 16;
type Sender = mpsc::SyncSender<Job>;

fn queue(name: &'static str, capacity: usize) -> Result<Sender, String> {
    let (sender, receiver) = mpsc::sync_channel::<Job>(capacity);
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            while let Ok(job) = receiver.recv() {
                job();
            }
        })
        .map_err(|err| err.to_string())?;
    Ok(sender)
}

fn submit(sender: &Sender, job: Job) -> Result<(), String> {
    sender.try_send(job).map_err(|err| match err {
        mpsc::TrySendError::Full(_) => "Large-file work queue is full. Try again shortly.".into(),
        mpsc::TrySendError::Disconnected(_) => "Large-file worker is unavailable.".into(),
    })
}

pub(super) fn enqueue_index(job: impl FnOnce() + Send + 'static) -> Result<(), String> {
    static SENDER: OnceLock<Result<Sender, String>> = OnceLock::new();
    let sender = SENDER.get_or_init(|| queue("nomder-disk-index", WAITING)).as_ref().map_err(Clone::clone)?;
    submit(sender, Box::new(job))
}

pub(super) fn enqueue_find(job: impl FnOnce() + Send + 'static) -> Result<(), String> {
    // Indexing multiple tabs must never block Find in the active document.
    static SENDER: OnceLock<Result<Sender, String>> = OnceLock::new();
    let sender = SENDER.get_or_init(|| queue("nomder-disk-find", WAITING)).as_ref().map_err(Clone::clone)?;
    submit(sender, Box::new(job))
}

pub(super) fn enqueue_viewport(job: impl FnOnce() + Send + 'static) -> Result<(), String> {
    // Viewport reads cannot stall original source Find or the physical scan.
    static SENDER: OnceLock<Result<Sender, String>> = OnceLock::new();
    let sender = SENDER.get_or_init(|| queue("nomder-continuous-read", 3)).as_ref().map_err(Clone::clone)?;
    submit(sender, Box::new(job))
}

/// Offload heavy buffer deallocation (retired strings, outlines, block indexes)
/// off the UI thread. Non-blocking: if the bounded lane is full or unavailable,
/// the payload is dropped on the caller thread instead of stalling or leaking.
pub(super) fn enqueue_dispose(job: impl FnOnce() + Send + 'static) -> bool {
    static SENDER: OnceLock<Result<Sender, String>> = OnceLock::new();
    let Ok(sender) = SENDER.get_or_init(|| queue("nomder-residency-dispose", WAITING)).as_ref() else {
        return false;
    };
    sender.try_send(Box::new(job)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nomder_core::disk_pages::Source;
    use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
    use std::time::Duration;

    #[test]
    fn bounded_queue_skips_cancelled_waiter_and_does_not_block_first_page() {
        let pool = queue("nomder-test-index", 1).unwrap();
        let (started, wait) = mpsc::channel();
        let (release, hold) = mpsc::channel();
        let (first_done, running) = mpsc::channel();
        let stop_running = Arc::new(AtomicBool::new(false));
        let token = Arc::clone(&stop_running);
        submit(&pool, Box::new(move || {
            started.send(()).unwrap();
            hold.recv_timeout(Duration::from_secs(5)).unwrap();
            first_done.send(token.load(Ordering::Relaxed)).unwrap();
        })).unwrap();
        wait.recv_timeout(Duration::from_secs(2)).unwrap();
        let (out, completed) = mpsc::channel();
        let stop_waiter = Arc::new(AtomicBool::new(false));
        let token = Arc::clone(&stop_waiter);
        submit(&pool, Box::new(move || {
            out.send(token.load(Ordering::Relaxed)).unwrap();
        })).unwrap();
        assert!(submit(&pool, Box::new(|| panic!("overflow ran"))).unwrap_err().contains("full"));

        // First-screen reads do not enter the lane and succeed even while full.
        let fixture = crate::menu_tests::Fixture::new();
        let prefix = "# Other first screen\n\n".repeat(nomder_core::paging::PAGE_BYTES / 10);
        let path = fixture.file("other.md", &prefix);
        std::fs::OpenOptions::new().write(true).open(&path).unwrap()
            .set_len(128 * 1024 * 1024).unwrap();
        let source = Source::open(&path).unwrap();
        assert_eq!(source.len(), 128 * 1024 * 1024);
        assert!(source.first().unwrap().1.contains("Other first screen"));
        assert!(completed.try_recv().is_err());
        stop_running.store(true, Ordering::Relaxed);
        stop_waiter.store(true, Ordering::Relaxed);
        release.send(()).unwrap();
        assert!(running.recv_timeout(Duration::from_secs(2)).unwrap());
        assert!(completed.recv_timeout(Duration::from_secs(2)).unwrap());
    }
}
