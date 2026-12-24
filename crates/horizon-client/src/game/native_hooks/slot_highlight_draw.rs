use super::*;

impl Game<'_> {
    pub(in crate::game) fn native_slot_highlight_draw(
        &self,
        menu: &str,
        slot: i32,
        bounds: [i32; 4],
        front: bool,
        draw: &mut HudBatch,
        canceled: &mut bool,
    ) {
        self.fire_slot_highlight_draw(menu, slot, bounds, front, draw, canceled);
    }
}
