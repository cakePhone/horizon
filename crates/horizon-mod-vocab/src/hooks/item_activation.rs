//! The `item_activation` hook: declarations the mod API generator reads (see `hooks/mod.rs`).

pub trait Hooks {
    /// Before the item activation animation starts on this client (`GameRenderer.displayItemActivation`,
    /// drawn by `ScreenEffectRenderer.renderItemActivationAnimation`): the item that flies up to the
    /// screen when a totem of undying saves the player. `stack` arrives as the item the game would
    /// show (the totem used up, or another item with `death_protection`): change it to show another
    /// item, or set `canceled` to skip the animation. A replacement the game refuses (a count or
    /// damage above the item's maximum) is logged and leaves the item the game chose shown. The particles, the sound and the rumble of the
    /// totem still happen. Asked once per animation, not for one a mod starts with
    /// `ClientHost::show_item_activation`. Client-side.
    #[notes = r##"## Item activation animation

`item_activation(stack, canceled)` is asked once before the item activation animation starts: the totem of undying flying up to the screen after it saved the player (`GameRenderer.displayItemActivation`). Change `stack` to show another item, or cancel it to skip the animation; the totem's particles, sound and rumble are not part of it. `entity_event_received` still hears event 35.

`ClientHost::show_item_activation(stack)` plays the animation with any item, as Java mods do with `GameRenderer.displayItemActivation`; it is not asked through `item_activation`. With no listener the totem pays one `listened` check."##]
    #[hook(
        side = "client",
        contract = "cancel",
        out = "canceled",
        neoforge = "none (vanilla GameRenderer.displayItemActivation; Java mods mix into it)",
        cancellable = true
    )]
    fn item_activation(stack: &mut ItemStack, canceled: &mut bool);
}
