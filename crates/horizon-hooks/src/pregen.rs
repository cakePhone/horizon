//! Extension point for the `/pregen` task runner (`docs/layers.md`, `#18047`).
//!
//! A platform crate registers a `&'static dyn Runner` before the game runs; the slot is sealed
//! when the engine starts ([`crate::engine::seal`]). With nothing registered, checking for a
//! runner is a single atomic load and no task is allocated.
use crate::TooLate;
use crate::input::Slot;

/// Counts reported by [`Host::unstick_row`] when a pregeneration row stalls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StallReport {
    pub missing: usize,
    pub lighting: usize,
    pub unlit: usize,
    pub waiting: usize,
    pub stages: String,
}

/// What a `/pregen` command asks of the runner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Start {
        center: [i32; 2],
        radius: i32,
        circle: bool,
        owner: Option<u32>,
    },
    Pause,
    Continue,
    Cancel,
    Status,
}

/// Whether the game should keep or remove the running task after a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Keep(i32),
    Remove(i32),
}

/// A progress or completion report sent to the console and owning player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub text: String,
    pub done: bool,
}

/// Engine services the `/pregen` runner calls during a command or tick.
///
/// The engine holds the task's dimension and strip plan so chunk-readiness iteration stays
/// monomorphized in the engine and `tick` allocates nothing when nothing is reported.
pub trait Host {
    fn dim_id(&self) -> &str;
    fn in_task_dim(&self) -> bool;
    fn done(&self) -> u64;
    fn total(&self) -> u64;
    fn advance(&mut self) -> bool;
    fn sync_band(&mut self);
    fn release_band(&mut self);
    fn finished(&self) -> bool;
    fn first_row(&self) -> Vec<(i32, i32)>;
    fn unstick_row(&mut self, row: &[(i32, i32)]) -> StallReport;
    fn warn(&mut self, message: &str);
    fn feedback(&mut self, message: &str);
    fn report(&mut self, owner: Option<u32>, message: Message);
}

/// A running `/pregen` task held by the engine.
pub trait Task: Send {
    fn paused(&self) -> bool;
    fn command(&mut self, action: Action, host: &mut dyn Host) -> Result<Outcome, String>;
    /// Advances the task for one level update. Returns `true` when finished and ready to clear.
    fn tick(&mut self, host: &mut dyn Host) -> bool;
}

/// Factory registered once before the game runs.
pub trait Runner: Sync {
    fn start(&self, action: Action, host: &mut dyn Host) -> Result<(Box<dyn Task>, i32), String>;
}

static RUNNER: Slot<dyn Runner> = Slot::new();

/// Registers the `/pregen` runner before the game starts.
pub fn register(runner: &'static dyn Runner) -> Result<(), TooLate> {
    RUNNER.register(runner)
}

/// The registered runner, sealing the slot on the first call.
pub fn get() -> Option<&'static dyn Runner> {
    RUNNER.get()
}

pub(crate) fn seal() {
    let _ = RUNNER.get();
}
