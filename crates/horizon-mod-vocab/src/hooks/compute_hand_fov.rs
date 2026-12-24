//! The `compute_hand_fov` hook: declarations the mod API generator reads (see `hooks/mod.rs`).

pub trait Hooks {
    /// First-person hand field of view, after normal calculation and before its projection is
    /// made. The world's field of view is `compute_fov`. Not called without a local player.
    /// Only finite values in 1..=179 degrees replace the computed FOV.
    #[hook(side = "client", contract = "listen")]
    fn compute_hand_fov();
}
