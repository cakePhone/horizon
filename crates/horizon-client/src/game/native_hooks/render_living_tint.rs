use super::*;

impl Game<'_> {
    /// The colour of a living entity's own model this frame: once a frame for each mob and player
    /// in view, right after its uncanceled `render_living_pre`, with its render state and `tint`
    /// (ARGB, white), which multiplies the model's own tint; an alpha below 255 draws it
    /// translucent.
    pub(in crate::game) fn native_render_living_tint(
        &self,
        entity: &MobRender<'_>,
        tint: &mut u32,
    ) {
        self.fire_render_living_tint(entity, tint);
    }
}
