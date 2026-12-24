//! `ServerPlayer.fallDamageResettingHack`'s view of the player and its world.
use super::MotionWorld;
use horizon_core::{
    geometry::{Aabb, Vec3, VoxelShape},
    position::BlockPos,
};
use horizon_world::{
    fluid::{FluidKind, FluidState},
    registry::BlockStateId,
    world_ray::FallResetHackWorld,
};

pub(super) struct ServerFallResets<'m, 'p, 'w, 'r> {
    pub(super) m: &'m mut MotionWorld<'p, 'w, 'r>,
    pub(super) portal_is_instant: bool,
}
impl ServerFallResets<'_, '_, '_, '_> {
    fn is(&self, state: BlockStateId, name: &str) -> bool {
        (self.m.assets.registry.state(state)).is_some_and(|s| s.name == name)
    }
}
impl FallResetHackWorld for ServerFallResets<'_, '_, '_, '_> {
    type Error = Box<dyn std::error::Error>;
    type Block = BlockStateId;
    type Fluid = FluidState;
    fn player_box(&self, at: Vec3) -> Aabb {
        self.m.player.dimensions.bounds(at)
    }
    fn block_state(&mut self, p: BlockPos) -> crate::Result<BlockStateId> {
        Ok(self.m.block(p))
    }
    fn is_end_portal(&mut self, state: BlockStateId) -> crate::Result<bool> {
        Ok(self.is(state, "minecraft:end_portal"))
    }
    fn is_end_gateway(&mut self, state: BlockStateId) -> crate::Result<bool> {
        Ok(self.is(state, "minecraft:end_gateway"))
    }
    fn is_nether_portal(&mut self, state: BlockStateId) -> crate::Result<bool> {
        Ok(self.is(state, "minecraft:nether_portal"))
    }
    fn nether_portal_delay_is_zero(&mut self) -> crate::Result<bool> {
        Ok(self.portal_is_instant)
    }
    fn fall_reset_tag(&mut self, state: BlockStateId) -> crate::Result<bool> {
        let tag = &self.m.resources.fall_reset;
        Ok((self.m.assets.registry.state(state)).is_some_and(|s| tag.contains(&s.name)))
    }
    fn entity_inside_shape(
        &mut self,
        _state: BlockStateId,
        _at: BlockPos,
    ) -> crate::Result<VoxelShape> {
        // Every block vanilla puts in the tag keeps the default, the whole block.
        Ok(VoxelShape::block())
    }
    fn fluid_of(&mut self, state: BlockStateId) -> crate::Result<FluidState> {
        Ok(self.m.resources.fluids.fluid(state))
    }
    fn fluid_bounding_box(
        &mut self,
        fluid: FluidState,
        at: BlockPos,
    ) -> crate::Result<Option<Aabb>> {
        if fluid.kind() == FluidKind::Empty {
            return Ok(None);
        }
        let height = fluid.height_at(self.m, [at.x, at.y, at.z])?;
        Ok(Some(crate::block_contact::FallCell::fluid_box(at, height)))
    }
    fn visited_fluid_during_movement(&mut self, fluid: FluidState) -> crate::Result<()> {
        (self.m.player.fluids.interaction).visited_fluid_during_movement(fluid.kind());
        Ok(())
    }
    fn reset_fall_distance(&mut self) -> crate::Result<()> {
        self.m.player.fall_distance = 0.0;
        Ok(())
    }
}
