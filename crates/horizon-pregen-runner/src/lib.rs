//! The `/pregen` task runner (`docs/pregeneration.md`), living beside `horizon-client` and
//! registered before `horizon_client::entry::prepare()` (`docs/layers.md`, `#18047`).
//!
//! Editing this crate recompiles only this crate, `horizon-mod-host`, and links the executable,
//! without recompiling `horizon-client` or `horizon-client-lib`.
#![forbid(unsafe_code)]

use horizon_hooks::TooLate;
use horizon_hooks::pregen::{Action, Host, Message, Outcome, Runner, Task};
use std::time::{Duration, Instant};

/// How often the progress is reported.
const REPORT_EVERY: Duration = Duration::from_secs(5);
/// How long the band may stay put before the task looks for what holds it.
const STALL: Duration = Duration::from_secs(30);

pub static RUNNER: PregenRunner = PregenRunner;

pub struct PregenRunner;

/// Registers the `/pregen` task runner with `horizon-hooks`.
pub fn register() -> Result<(), TooLate> {
    horizon_hooks::pregen::register(&RUNNER)
}

struct PregenTask {
    paused: bool,
    /// Time spent running, up to the last pause, and when it last resumed.
    ran: Duration,
    resumed: Instant,
    reported: Instant,
    /// When the band last moved, to notice a task that stopped advancing.
    moved: Instant,
    /// The player who started it, told the progress too (a guest's connection).
    owner: Option<u32>,
}

impl PregenTask {
    fn running_for(&self) -> Duration {
        if self.paused {
            self.ran
        } else {
            self.ran + self.resumed.elapsed()
        }
    }

    fn progress(&self, host: &dyn Host) -> String {
        let seconds = self.running_for().as_secs_f64();
        let done = host.done();
        let total = host.total();
        let rate = done as f64 / seconds.max(1e-3);
        let left = total - done;
        let eta = if rate > 0.0 {
            duration(left as f64 / rate)
        } else {
            "unknown".into()
        };
        format!(
            "Pregenerating {}: {done} of {total} chunks ({:.1}%), {rate:.1} chunks/s, {} left",
            host.dim_id(),
            100.0 * done as f64 / total.max(1) as f64,
            if done == total { "nothing".into() } else { eta },
        )
    }
}

/// `1h 02m 03s`.
fn duration(seconds: f64) -> String {
    let s = seconds.round() as u64;
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, 0, s) => format!("{s}s"),
        (0, m, s) => format!("{m}m {s:02}s"),
        (h, m, s) => format!("{h}h {m:02}m {s:02}s"),
    }
}

impl Runner for PregenRunner {
    fn start(&self, action: Action, host: &mut dyn Host) -> Result<(Box<dyn Task>, i32), String> {
        let Action::Start {
            center: [x, z],
            radius,
            circle,
            owner,
        } = action
        else {
            return Err("No pregeneration is running".into());
        };
        let now = Instant::now();
        let total = host.total();
        let message = format!(
            "Pregenerating {total} chunks of {}: a {} of radius {radius} around {x} {z}",
            host.dim_id(),
            if circle { "circle" } else { "square" },
        );
        host.feedback(&message);
        let task = PregenTask {
            paused: false,
            ran: Duration::ZERO,
            resumed: now,
            reported: now,
            moved: now,
            owner,
        };
        Ok((Box::new(task), total as i32))
    }
}

impl Task for PregenTask {
    fn paused(&self) -> bool {
        self.paused
    }

    fn command(&mut self, action: Action, host: &mut dyn Host) -> Result<Outcome, String> {
        match action {
            Action::Start { .. } => {
                Err("Pregeneration is already running: /pregen cancel stops it".into())
            }
            Action::Pause | Action::Continue => {
                let pause = action == Action::Pause;
                if self.paused != pause {
                    self.paused = pause;
                    if pause {
                        self.ran += self.resumed.elapsed();
                    } else {
                        self.resumed = Instant::now();
                    }
                }
                let progress = self.progress(host);
                if pause {
                    host.release_band();
                }
                host.feedback(&format!(
                    "{}{progress}",
                    if pause { "Paused. " } else { "Continuing. " }
                ));
                Ok(Outcome::Keep(1))
            }
            Action::Cancel => {
                host.release_band();
                host.feedback(&format!("Cancelled. {}", self.progress(host)));
                Ok(Outcome::Remove(host.done() as i32))
            }
            Action::Status => {
                let progress = self.progress(host);
                let done = host.done() as i32;
                host.feedback(&progress);
                Ok(Outcome::Keep(done))
            }
        }
    }

    fn tick(&mut self, host: &mut dyn Host) -> bool {
        if self.paused || !host.in_task_dim() {
            return false;
        }
        // A row is done once its chunks are lit and post-processed (`postprocess_chunks`, on
        // the tick), as vanilla's are by the time they are FULL: then they may unload and be
        // saved.
        if host.advance() {
            self.moved = Instant::now();
        }
        host.sync_band();
        if self.moved.elapsed() >= STALL {
            // Nothing advanced for a while: say what the first row waits for, and queue light
            // again for chunks that lost their job.
            self.moved = Instant::now();
            let row = host.first_row();
            let stall = host.unstick_row(&row);
            host.warn(&format!(
                "Horizon: pregeneration waits on row {:?}: {} not loaded, {} being lit, \
                 {} unlit with no light job (queued again), {} not post-processed; {}",
                row.first(),
                stall.missing,
                stall.lighting,
                stall.unlit,
                stall.waiting,
                stall.stages,
            ));
        }
        let finished = host.finished();
        if finished || self.reported.elapsed() >= REPORT_EVERY {
            self.reported = Instant::now();
            let mut text = self.progress(host);
            if finished {
                text = format!("Done. {text}");
            }
            host.report(
                self.owner,
                Message {
                    text,
                    done: finished,
                },
            );
        }
        finished
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use horizon_hooks::pregen::StallReport;

    struct FakeHost {
        dim: &'static str,
        in_task_dim: bool,
        ready: bool,
        done: u64,
        total: u64,
        synced: usize,
        released: usize,
        feedback: Vec<String>,
        reports: Vec<(Option<u32>, Message)>,
    }

    impl FakeHost {
        fn new(dim: &'static str, in_task_dim: bool, ready: bool) -> Self {
            Self {
                dim,
                in_task_dim,
                ready,
                done: 0,
                total: 9,
                synced: 0,
                released: 0,
                feedback: Vec::new(),
                reports: Vec::new(),
            }
        }
    }

    impl Host for FakeHost {
        fn dim_id(&self) -> &str {
            self.dim
        }
        fn in_task_dim(&self) -> bool {
            self.in_task_dim
        }
        fn done(&self) -> u64 {
            self.done
        }
        fn total(&self) -> u64 {
            self.total
        }
        fn advance(&mut self) -> bool {
            if !self.finished() && self.ready {
                self.done = self.total;
                return true;
            }
            false
        }
        fn sync_band(&mut self) {
            self.synced += 1;
        }
        fn release_band(&mut self) {
            self.released += 1;
        }
        fn finished(&self) -> bool {
            self.done >= self.total
        }
        fn first_row(&self) -> Vec<(i32, i32)> {
            if self.finished() {
                Vec::new()
            } else {
                vec![(0, 0)]
            }
        }
        fn unstick_row(&mut self, _row: &[(i32, i32)]) -> StallReport {
            StallReport {
                missing: 1,
                lighting: 0,
                unlit: 0,
                waiting: 0,
                stages: "fake".into(),
            }
        }
        fn warn(&mut self, _message: &str) {}
        fn feedback(&mut self, message: &str) {
            self.feedback.push(message.into());
        }
        fn report(&mut self, owner: Option<u32>, message: Message) {
            self.reports.push((owner, message));
        }
    }

    #[test]
    fn duration_formats_seconds_minutes_and_hours() {
        assert_eq!(duration(0.0), "0s");
        assert_eq!(duration(42.4), "42s");
        assert_eq!(duration(65.0), "1m 05s");
        assert_eq!(duration(3723.0), "1h 02m 03s");
    }

    #[test]
    fn start_pause_continue_cancel_and_status_behave_as_before() {
        let mut host = FakeHost::new("minecraft:the_nether", true, false);
        assert_eq!(
            RUNNER.start(Action::Status, &mut host).err().as_deref(),
            Some("No pregeneration is running")
        );
        let (mut task, total) = RUNNER
            .start(
                Action::Start {
                    center: [0, 0],
                    radius: 16,
                    circle: false,
                    owner: Some(7),
                },
                &mut host,
            )
            .unwrap();
        assert_eq!(total, 9);
        assert_eq!(
            host.feedback.last().map(String::as_str),
            Some(
                "Pregenerating 9 chunks of minecraft:the_nether: a square of radius 16 around 0 0"
            )
        );
        assert!(
            task.command(
                Action::Start {
                    center: [0, 0],
                    radius: 16,
                    circle: false,
                    owner: None,
                },
                &mut host,
            )
            .is_err()
        );
        assert_eq!(task.command(Action::Pause, &mut host), Ok(Outcome::Keep(1)));
        assert!(task.paused());
        assert_eq!(host.released, 1);
        assert!(host.feedback.last().unwrap().starts_with("Paused. "));
        assert!(!task.tick(&mut host));
        assert_eq!(
            task.command(Action::Continue, &mut host),
            Ok(Outcome::Keep(1))
        );
        assert!(!task.paused());
        assert!(host.feedback.last().unwrap().starts_with("Continuing. "));
        assert_eq!(
            task.command(Action::Status, &mut host),
            Ok(Outcome::Keep(0))
        );
        assert_eq!(
            task.command(Action::Cancel, &mut host),
            Ok(Outcome::Remove(0))
        );
        assert_eq!(host.released, 2);
        assert!(host.feedback.last().unwrap().starts_with("Cancelled. "));
    }

    #[test]
    fn tick_advances_finishes_and_reports_completion() {
        let mut host = FakeHost::new("minecraft:overworld", false, true);
        let (mut task, _) = RUNNER
            .start(
                Action::Start {
                    center: [0, 0],
                    radius: 16,
                    circle: true,
                    owner: Some(3),
                },
                &mut host,
            )
            .unwrap();
        assert!(!task.tick(&mut host));
        assert!(host.reports.is_empty());
        assert_eq!(host.synced, 0);
        host.in_task_dim = true;
        assert!(task.tick(&mut host));
        assert_eq!(host.synced, 1);
        assert_eq!(host.reports.len(), 1);
        assert_eq!(host.reports[0].0, Some(3));
        assert!(host.reports[0].1.done);
        assert!(host.reports[0].1.text.starts_with("Done. Pregenerating "));
    }
}
