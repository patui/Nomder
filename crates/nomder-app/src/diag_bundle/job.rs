//! Runs a diagnostic bundle export off the UI thread and reports its outcome (#204).
use super::{Outcome, redact::Redactor};
use crate::{
    app_log::{self, Level, ReportInput, Value},
    workspace::State,
};
use std::{
    io,
    sync::mpsc::{Receiver, TryRecvError, sync_channel},
    time::{Duration, Instant},
};

#[derive(Default)]
pub(crate) struct ExportJob {
    receiver: Option<(Receiver<io::Result<Outcome>>, Instant)>,
}

/// Polled every tick, so a split slot whose idle polls do not bump its version.
static DIAG_EXPORT: crate::state_slots::Slot<ExportJob> = crate::state_slots::Slot::new_untracked_mut();

pub(crate) fn register_slots(slots: &mut crate::state_slots::StateSlots) {
    slots.register(&DIAG_EXPORT, ExportJob::default());
}

pub(crate) const RUNNING: &str = "Exporting diagnostics…";
pub(crate) const BUSY: &str = "A diagnostics export is already running.";
pub(crate) const FAILED: &str = "Could not save the diagnostics bundle.";

impl State {
    pub(crate) fn diagnostics_export_running(&self) -> bool {
        self.slots.peek(&DIAG_EXPORT).receiver.is_some()
    }

    /// Start a user-requested export into the diagnostics folder. Returns false when one is
    /// already running or no folder is available.
    pub(crate) fn start_diagnostics_export(&mut self, input: ReportInput, tx: &mut rune::Tx) -> bool {
        if self.diagnostics_export_running() {
            self.status = BUSY.into();
            return false;
        }
        let Some(dir) = app_log::dir() else {
            self.status = "Diagnostics folder unavailable.".into();
            return false;
        };
        let (send, receive) = sync_channel(1);
        let started = std::thread::Builder::new().name("nomder-diag-export".into()).spawn(move || {
            let _ = send.send(super::export(&dir, &input, &Redactor::for_current_user()));
        });
        if started.is_err() {
            self.status = FAILED.into();
            return false;
        }
        self.slots.get_mut(&DIAG_EXPORT).receiver = Some((receive, Instant::now()));
        self.status = RUNNING.into();
        tx.wake_after(Duration::from_millis(50));
        true
    }

    /// Collect a finished export. Never blocks.
    pub(crate) fn poll_diagnostics_export(&mut self, tx: &mut rune::Tx) -> bool {
        let job = self.slots.poll_mut(&DIAG_EXPORT);
        let Some((receiver, started)) = job.receiver.as_ref() else {
            return false;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => {
                tx.wake_after(Duration::from_millis(100));
                return false;
            }
            Err(TryRecvError::Disconnected) => Err(io::Error::other("export worker ended")),
        };
        let elapsed = started.elapsed().as_millis() as u64;
        job.receiver = None;
        self.slots.touch(&DIAG_EXPORT);
        self.status = finish(result, elapsed);
        true
    }
}

/// Log the typed outcome (never the destination path or archive contents) and build the notice.
pub(crate) fn finish(result: io::Result<Outcome>, elapsed_ms: u64) -> String {
    match result {
        Ok(o) => {
            let s = &o.stats;
            app_log::app_log!(Level::Info, "diagnostics", "bundle_export_ok",
                "bytes" => Value::Count(s.bytes as u64),
                "entries" => Value::Count(s.entries as u64),
                "kept_lines" => Value::Count(s.kept_lines),
                "dropped_lines" => Value::Count(s.dropped_lines),
                "redactions" => Value::Count(s.redactions),
                "truncated_files" => Value::Count(s.truncated_files),
                "omitted_files" => Value::Count(s.omitted_files),
                "crash_summary" => Value::Flag(s.crash_summary),
                "duration_ms" => Value::Count(o.duration_ms.max(elapsed_ms)),
            );
            format!("Diagnostics bundle saved to the diagnostics folder: {}", o.name)
        }
        Err(error) => {
            app_log::app_log!(Level::Error, "diagnostics", "bundle_export_failed",
                "reason" => Value::Code(app_log::classify(&error.to_string())),
                "duration_ms" => Value::Count(elapsed_ms),
            );
            FAILED.into()
        }
    }
}
