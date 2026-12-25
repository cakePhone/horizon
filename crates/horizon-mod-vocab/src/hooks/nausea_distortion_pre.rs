//! The `nausea_distortion_pre` hook: declarations the mod API generator reads (see `hooks/mod.rs`).

pub trait Hooks {
    /// Before Nausea bends the view, once a frame for each of `Spin` (the level's spin in
    /// `GameRenderer.renderLevel`) and `Overlay` (the green swirl of
    /// `Hud.extractConfusionOverlay`) that would show. `strength` comes in as what the game would
    /// use, above 0 and at most 1: for `Spin`, Nausea's blend factor, before Distortion Effects
    /// and before the larger of it and the portal's is taken; for `Overlay`, the blend factor
    /// times one minus Distortion Effects. Lower it to fade that part, or set `canceled` to
    /// leave it out. An answer outside 0 to 1 is clamped and one that is not a number is
    /// ignored. The effect, the options and the portal's own spin stay as they are.
    /// `Overlay` is not asked while a portal's overlay shows. Client-side.
    #[hook(
        side = "client",
        contract = "cancel",
        out = "canceled",
        neoforge = "none (vanilla GameRenderer.renderLevel and Hud.extractConfusionOverlay; Java mods mix into them)",
        cancellable = true
    )]
    fn nausea_distortion_pre(
        part: mod_api::NauseaDistortion,
        strength: &mut f32,
        canceled: &mut bool,
    );
}
