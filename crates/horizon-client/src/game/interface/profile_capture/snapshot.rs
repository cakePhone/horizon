//! A capture's memory snapshots, taken over several frames so none of them waits for the server thread.
use super::super::memory::ColumnWalk;
use super::{Game, MEMORY_EVERY_S, MemoryPart};
use horizon_perf_format::v1::{BenchResult, StopReason};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// How long a memory snapshot waits for the server thread's part before going without it.
pub(super) const MEMORY_ANSWER_WAIT: Duration = Duration::from_secs(2);

/// How long a frame spends on a waiting snapshot's columns.
const WALK_PER_FRAME: Duration = Duration::from_micros(500);

/// A memory snapshot waiting, over later frames, for the server thread's part and then its
/// walk of the columns.
pub(super) struct MemoryPending {
    pub(super) label: String,
    /// When it was asked for, the snapshot's time.
    pub(super) t: f64,
    pub(super) answer: Option<Receiver<MemoryPart>>,
    pub(super) since: Instant,
    /// The server thread's part once it answered, or `None` once the wait for it is over.
    pub(super) server: Option<Option<MemoryPart>>,
    pub(super) walk: Option<ColumnWalk>,
    /// The stop that takes place once this snapshot, and the stop's own, are written.
    pub(super) stop: Option<(StopReason, Vec<BenchResult>)>,
}

impl Game<'_> {
    pub(super) fn write_memory_snapshot(
        &mut self,
        t: f64,
        label: &str,
        server: Option<MemoryPart>,
        walk: Option<ColumnWalk>,
    ) {
        let rows =
            horizon_client::spans::time("perf_memory", || self.capture_memory_rows(server, walk));
        self.profile.perf.memory_snapshot(t, label, &rows);
    }

    /// Asks for a snapshot's server part; [`Game::poll_memory_snapshot`] writes it once it arrives.
    pub(super) fn ask_memory_snapshot(
        &mut self,
        label: &str,
        stop: Option<(StopReason, Vec<BenchResult>)>,
    ) {
        let answer = if self.export_server_calls_blocked() {
            None
        } else {
            self.ask_server_side()
        };
        self.profile.memory_pending = Some(MemoryPending {
            label: label.to_owned(),
            t: self.profile.perf.now(),
            answer,
            since: Instant::now(),
            server: None,
            walk: None,
            stop,
        });
    }

    /// Once the server thread answered, walks a few more columns; once all are walked, writes the
    /// waiting snapshot, then stops the capture if it asked for that.
    pub(super) fn finish_memory_snapshot(&mut self) {
        let Some(mut pending) = self.profile.memory_pending.take() else {
            return;
        };
        if pending.server.is_none() {
            pending.server = match pending.answer.as_ref().map(Receiver::try_recv) {
                Some(Ok(server)) => Some(Some(server)),
                Some(Err(TryRecvError::Empty)) if pending.since.elapsed() < MEMORY_ANSWER_WAIT => {
                    None
                }
                _ => Some(None),
            };
        }
        let walked = pending.server.as_ref().is_some_and(|server| {
            horizon_client::spans::time("perf_memory", || {
                self.walk_columns(&mut pending.walk, server.as_ref(), Some(WALK_PER_FRAME))
            })
        });
        if !walked {
            self.profile.memory_pending = Some(pending);
            return;
        }
        let server = pending.server.flatten();
        self.write_memory_snapshot(pending.t, &pending.label, server, pending.walk);
        let Some((reason, bench)) = pending.stop else {
            return;
        };
        if pending.label != "stop" {
            return self.ask_memory_snapshot("stop", Some((reason, bench)));
        }
        if let Err(e) = self.end_capture(reason, bench) {
            log::warn!("Horizon: the capture did not stop: {e}");
        }
    }

    /// Writes the waiting snapshot at once if its server part came and the frame ending at `t` closes
    /// the capture's window: a closed capture takes no more rows.
    pub(super) fn finish_memory_before_window_ends(&mut self, t: f64) {
        if !self.profile.perf.window_over(t) {
            return;
        }
        if let Some(mut pending) = self.profile.memory_pending.take()
            && let Some(server) = pending.server
        {
            self.walk_columns(&mut pending.walk, server.as_ref(), None);
            self.write_memory_snapshot(pending.t, &pending.label, server, pending.walk);
        }
    }

    /// A capture's memory snapshots: one as it starts, then every `MEMORY_EVERY_S`.
    pub(super) fn poll_memory_snapshot(&mut self) {
        if !self.profile.perf.capturing() {
            self.profile.memory_due = None;
            self.profile.memory_pending = None;
            return;
        }
        if self.profile.memory_pending.is_some() {
            return self.finish_memory_snapshot();
        }
        if self.export_server_calls_blocked() {
            return;
        }
        let now = self.profile.perf.now();
        match self.profile.memory_due {
            None => {
                self.ask_memory_snapshot("start", None);
                self.profile.memory_due = Some((now + MEMORY_EVERY_S, 0));
            }
            Some((due, taken)) if now >= due => {
                let taken = taken + 1;
                let label = format!("{}s", u64::from(taken) * MEMORY_EVERY_S as u64);
                self.ask_memory_snapshot(&label, None);
                self.profile.memory_due = Some((due + MEMORY_EVERY_S, taken));
            }
            Some(_) => {}
        }
    }
}
