//! Whether a native pack's solid terrain takes its depth pre-pass (`DepthPipelines`), measured
//! here. The pre-pass draws the terrain twice so the material shades each pixel once: it pays
//! where the material is dear and the frame has many pixels, and costs where the terrain's
//! vertices are the dearer part. Which it is depends on the pack, the render size, the view and
//! the GPU, and the picture is the same either way.
//!
//! So the two are timed in turns, a few frames each, in the order current, other, other,
//! current: a drifting GPU clock or scene falls on both alike. Each pair of neighbouring turns
//! gives one ratio of medians; the other way is taken only when it was faster in most pairs and
//! by more than `GAIN` in the median one, so two about equal ways never alternate. It is timed
//! again soon after, then ever more rarely while the answer holds, and from the start when the
//! render size, the loaded sections or the sample count changes.

use std::sync::atomic::{AtomicU16, Ordering};
use std::time::{Duration, Instant};

static TRIALS: AtomicU16 = AtomicU16::new(0);

/// Frames of one turn.
const TURN: u32 = 8;
/// Frames of a turn not counted: the GPU still overlaps them with the turn before.
const SKIP: u32 = 2;
/// Pairs of turns in one trial.
const PAIRS: u32 = 16;
const FRAMES: u32 = 2 * PAIRS * TURN;
/// Frames past the trial's last before it is judged without the times still missing.
const LATE: u32 = 32;
/// Pairs that must have both sides timed, and the share of them that must favour a switch.
const MIN_PAIRS: usize = PAIRS as usize / 2;
const AGREE: f32 = 0.7;
/// The other way must be this much faster to be taken.
const GAIN: f32 = 0.02;
/// A new pack, render size or world is timed after this long without another change.
const WARM_UP: Duration = Duration::from_secs(3);
/// Again after this long, doubling while the answer holds, up to `LONGEST`.
const SOON: Duration = Duration::from_secs(30);
const LONGEST: Duration = Duration::from_secs(600);
/// A change of render size or loaded sections by this factor starts over.
const MUCH: f32 = 1.3;

/// What the choice was measured at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    /// The world's pixels.
    pub pixels: f32,
    /// Sections with a mesh here: the view distance's measure, and it grows while the world
    /// loads, which is no state to time.
    pub sections: f32,
    pub msaa: bool,
}

impl Key {
    fn far_from(self, then: Key) -> bool {
        let far = |a: f32, b: f32| a.max(b) > a.min(b) * MUCH;
        far(self.pixels, then.pixels) || far(self.sections, then.sections) || self.msaa != then.msaa
    }
}

struct Trial {
    /// The next frame of it.
    frame: u32,
    /// GPU milliseconds by turn.
    times: Vec<Vec<f32>>,
}

pub struct PrepassTune {
    /// Whether the pre-pass is on outside a trial: what the engine did before, until measured.
    chosen: bool,
    /// Whether this frame draws it.
    now: bool,
    key: Option<Key>,
    trial: Option<Trial>,
    /// The running trial's number, of all packs': a late time of an abandoned one, or of the
    /// pack this one took over from, is dropped.
    serial: u16,
    wait: Duration,
    next: Option<Instant>,
}

impl Default for PrepassTune {
    fn default() -> Self {
        Self {
            chosen: true,
            now: true,
            key: None,
            trial: None,
            serial: 0,
            wait: SOON,
            next: None,
        }
    }
}

/// Whether the turn a trial's `frame` belongs to tries the other way.
fn other(turn: u32) -> bool {
    matches!(turn % 4, 1 | 2)
}

impl PrepassTune {
    /// Whether this frame draws the pre-pass.
    pub fn on(&self) -> bool {
        self.now
    }

    /// Before a frame that draws the pack's terrain and can be timed. Returns the mark its GPU
    /// time comes back with (`sample`), while a trial runs.
    pub fn frame(&mut self, key: Key, now: Instant) -> Option<u32> {
        if self.key.is_none_or(|then| key.far_from(then)) {
            self.key = Some(key);
            self.trial = None;
            self.wait = SOON;
            self.next = Some(now + WARM_UP);
        }
        if self.next.is_some_and(|at| now >= at) {
            self.next = None;
            self.serial = TRIALS.fetch_add(1, Ordering::Relaxed);
            self.trial = Some(Trial {
                frame: 0,
                times: vec![Vec::new(); 2 * PAIRS as usize],
            });
        }
        if self
            .trial
            .as_ref()
            .is_some_and(|t| t.frame >= FRAMES + LATE)
        {
            self.judge(now);
        }
        let Some(trial) = &mut self.trial else {
            self.now = self.chosen;
            return None;
        };
        let frame = trial.frame;
        trial.frame += 1;
        let turn = frame / TURN;
        self.now = self.chosen != (frame < FRAMES && other(turn));
        (frame < FRAMES && frame % TURN >= SKIP).then(|| u32::from(self.serial) << 16 | frame)
    }

    /// The GPU time of the frame `frame` marked.
    pub fn sample(&mut self, mark: u32, ms: f32) {
        if mark >> 16 != u32::from(self.serial) {
            return;
        }
        if let Some(trial) = &mut self.trial
            && let Some(times) = trial.times.get_mut(((mark & 0xffff) / TURN) as usize)
        {
            times.push(ms);
        }
    }

    fn judge(&mut self, now: Instant) {
        let Some(mut trial) = self.trial.take() else {
            return;
        };
        // Turns 2n and 2n + 1 are one of each way.
        let mut ratios: Vec<f32> = (trial.times.as_chunks_mut::<2>().0)
            .iter_mut()
            .enumerate()
            .filter_map(|(pair, turns)| {
                let first = median(&mut turns[0])?;
                let second = median(&mut turns[1])?;
                let (current, tried) = if other(2 * pair as u32) {
                    (second, first)
                } else {
                    (first, second)
                };
                (current > 0.0).then(|| tried / current)
            })
            .collect();
        let pairs = ratios.len();
        let faster = ratios.iter().filter(|r| **r < 1.0).count();
        let ratio = median(&mut ratios);
        let switch = pairs >= MIN_PAIRS
            && faster as f32 >= pairs as f32 * AGREE
            && ratio.is_some_and(|r| r < 1.0 - GAIN);
        log::info!(
            "Horizon: shader pack depth pre-pass {}: the other way took {:.3}x the GPU time, faster in {faster} of {pairs} turns",
            if self.chosen != switch { "on" } else { "off" },
            ratio.unwrap_or(f32::NAN),
        );
        if switch {
            self.chosen = !self.chosen;
            self.wait = SOON;
        }
        self.next = Some(now + self.wait);
        self.wait = (self.wait * 2).min(LONGEST);
    }
}

fn median(values: &mut [f32]) -> Option<f32> {
    values.sort_by(f32::total_cmp);
    values.get(values.len() / 2).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: Key = Key {
        pixels: 2e6,
        sections: 4000.0,
        msaa: false,
    };

    /// Runs `seconds` of frames of 10 ms whose GPU time is `cost(pre-pass, frame)`, delivered
    /// three frames late. Returns how often the choice outside trials changed.
    fn run(
        tune: &mut PrepassTune,
        clock: &mut Instant,
        key: Key,
        seconds: u32,
        cost: impl Fn(bool, u32) -> f32,
    ) -> u32 {
        let mut late = std::collections::VecDeque::new();
        let (mut changes, mut was) = (0, tune.chosen);
        for i in 0..seconds * 100 {
            *clock += Duration::from_millis(10);
            let mark = tune.frame(key, *clock);
            late.push_back((mark, cost(tune.on(), i)));
            if late.len() > 3
                && let Some((Some(mark), ms)) = late.pop_front()
            {
                tune.sample(mark, ms);
            }
            changes += u32::from(tune.chosen != was);
            was = tune.chosen;
        }
        changes
    }

    #[test]
    fn it_takes_the_faster_way_and_again_at_a_new_size() {
        let (mut tune, mut clock) = (PrepassTune::default(), Instant::now());
        // Today's way until measured.
        assert!(tune.frame(KEY, clock).is_none() && tune.on());
        // A GPU clock that drifts by half while the pre-pass costs 15 % more.
        let cost = |pre: bool, i: u32| {
            (if pre { 2.3 } else { 2.0 }) * (1.0 + 0.5 * (i % 700) as f32 / 700.0)
        };
        assert_eq!(run(&mut tune, &mut clock, KEY, 20, cost), 1);
        assert!(!tune.on());
        let big = Key { pixels: 8e6, ..KEY };
        let dear = |pre: bool, _| if pre { 4.0 } else { 5.0 };
        assert_eq!(run(&mut tune, &mut clock, big, 20, dear), 1);
        assert!(tune.on());
    }

    #[test]
    fn about_equal_ways_never_switch() {
        let (mut tune, mut clock) = (PrepassTune::default(), Instant::now());
        // Noise of 10 %, the other way 1 % faster.
        let cost = |pre: bool, i: u32| {
            let noise = 1.0 + 0.1 * ((i.wrapping_mul(2_654_435_761) >> 16) % 100) as f32 / 100.0;
            (if pre { 2.0 } else { 1.98 }) * noise
        };
        assert_eq!(run(&mut tune, &mut clock, KEY, 2000, cost), 0);
        assert!(tune.on());
    }
}
