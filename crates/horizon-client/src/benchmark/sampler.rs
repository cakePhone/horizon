//! What a benchmark run watches from beside the game: its memory, and the CPU's heat limit.

use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{Duration, Instant};

use horizon_system::power::Thermal;

/// The share of the run, in percent, that the OS held the CPU below full speed to cool it, of the
/// samples that say. None when none does (`Thermal::Unknown`: every system but macOS, and a Mac
/// whose `pmset` gives no limit), so a report never claims a cool run nobody measured.
pub(super) fn throttled_pct(samples: &[Thermal]) -> Option<f64> {
    let known = samples.iter().filter(|&&t| t != Thermal::Unknown).count();
    let limited = samples.iter().filter(|t| t.limited()).count();
    (known > 0).then(|| 100.0 * limited as f64 / known as f64)
}

/// What [`Sampler`] saw over the run.
#[derive(Default)]
pub(super) struct Samples {
    pub(super) rss: Vec<(Instant, u64)>,
    pub(super) thermal: Vec<Thermal>,
}

/// Samples the process's resident memory four times a second, as `tools/perf_bench.py` does, and
/// with it what the game's power thread last heard about the CPU's heat (`horizon_system::power`,
/// which asks a Mac every 30 s: reading its snapshot costs the run nothing).
pub(super) struct Sampler {
    stop: Sender<()>,
    thread: thread::JoinHandle<Samples>,
}

impl Sampler {
    pub(super) fn start(pid: u32) -> Self {
        let (stop, stopped) = mpsc::channel();
        let thread = thread::spawn(move || {
            let mut samples = Samples::default();
            while let Err(mpsc::RecvTimeoutError::Timeout) =
                stopped.recv_timeout(Duration::from_millis(250))
            {
                let rss = horizon_bench::rss_bytes(pid);
                samples.rss.extend(rss.map(|b| (Instant::now(), b)));
                samples
                    .thermal
                    .push(horizon_system::power::sample().thermal);
            }
            samples
        });
        Self { stop, thread }
    }
    pub(super) fn stop(self) -> Samples {
        let _ = self.stop.send(());
        self.thread.join().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Samples the OS doesn't answer count for nothing, and with no answer there is no figure.
    #[test]
    fn the_throttled_share_is_of_the_samples_the_os_answered() {
        use Thermal::{Limited, Nominal, Unknown};
        let run = [Unknown, Nominal, Limited(62), Nominal, Nominal];
        assert_eq!(throttled_pct(&run), Some(25.0));
        assert_eq!(throttled_pct(&[Nominal]), Some(0.0));
        assert_eq!(throttled_pct(&[Unknown, Unknown]), None);
    }
}
