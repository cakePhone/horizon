//! The `slot_highlight_draw` hook: declarations the mod API generator reads (see `hooks/mod.rs`).

pub trait Hooks {
    /// The highlight of a hovered slot on a container screen, asked for its back part (behind
    /// the item, `front` false) and its front part (over it). `menu` is the open menu's type,
    /// `inventory` for the player's own, or `creative` for the creative tabs' grid and hotbar.
    /// `slot` is that menu's slot index (`creative`: 0 to 44 the grid, 45 to 53 the hotbar), or
    /// -1 for a slot with no index. `bounds` is the 16 x 16 item box as
    /// `[left, top, right, bottom]` in GUI pixels. Draw with `draw` and return `Flow::Cancel`
    /// to suppress vanilla's sprite for this part. `Flow::Continue` leaves the sprite to draw
    /// on top. Client-side.
    #[hook(side = "client", contract = "cancel", out = "canceled")]
    fn slot_highlight_draw();
}
