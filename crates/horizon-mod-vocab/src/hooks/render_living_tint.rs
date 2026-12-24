//! The `render_living_tint` hook: declarations the mod API generator reads (see `hooks/mod.rs`).

pub trait Hooks {
    /// The colour of a living entity's own model, as it is drawn this frame: asked once a frame
    /// for each mob and player in view, this window's own included, right after
    /// `render_living_pre` when neither it nor a player's `render_player_pre` canceled. `entity`
    /// is its render state, as `render_living_pre` has it. `tint` (ARGB) starts white
    /// (`0xFFFFFFFF`) and multiplies the colour vanilla draws the model in
    /// (`LivingEntityRenderer.getModelTint`, `ARGB.multiply`): a tropical fish's base colour, a
    /// wolf's. An alpha below 255 draws the model translucent, as vanilla draws an invisible
    /// teammate's; on a body already drawn see-through it multiplies that alpha. Only the model
    /// takes it, with its emissive overlay: its armour, held items, other layers and the mods'
    /// layers keep their colours (`render_worn_equipment` tints what it wears and holds), and a
    /// type drawn by a mod's registered renderer draws its own. It is a hook of its own rather
    /// than a field of `RenderLivingPreEvent` so that wasm mods built before it keep loading.
    #[hook(
        side = "client",
        contract = "listen",
        neoforge = "none (vanilla LivingEntityRenderer.getModelTint; Java mods mix into it)"
    )]
    fn render_living_tint();
}
