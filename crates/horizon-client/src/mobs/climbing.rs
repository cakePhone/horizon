//! `LivingEntity.onClimbable` for mobs: the block a mob stands in, and the mods' say on whether it
//! is a ladder (`native_is_ladder`) and on whether the block under an open trapdoor makes the
//! trapdoor one (`native_makes_open_trapdoor_above_climbable`).
use crate::mobs::{Mob, MobWorld};
use horizon_core::jmath::Floor;
use horizon_core::position::BlockPos;

impl Mob {
    /// What the type's own `onClimbable` answers, whatever block it stands in: a spider's climbing
    /// flag, and a plain false for `AbstractHorse` (no horse, donkey, mule, undead horse, llama,
    /// trader llama, camel or camel husk), `Ghast`, `HappyGhast` and `Phantom`. None for a type
    /// that goes by the block, as `LivingEntity.onClimbable` does.
    pub fn climbs_by_type(&self) -> Option<bool> {
        if self.kind.flags.climber {
            return Some(self.climbing);
        }
        (crate::mobs::equine::is_equine(self.species())
            || matches!(
                self.species(),
                crate::mobs::Species::Ghast
                    | crate::mobs::Species::Phantom
                    | crate::mobs::Species::HappyGhast
            ))
        .then_some(false)
    }
    /// `LivingEntity.onClimbable` (the types that answer for themselves: [`Self::climbs_by_type`]):
    /// the block it stands in is `#minecraft:climbable` (vines, ladders,
    /// scaffolding...) or its mod parts' `is_ladder` says it is, or it is an open trapdoor over
    /// a ladder facing the same way, as the parts of the block below may decide
    /// (`trapdoorUsableAsLadder`). A mob gliding (`isFallFlying`) through a
    /// `#minecraft:can_glide_through` block (vines) is not on it: that test
    /// comes first.
    pub fn on_climbable(&self, w: &MobWorld) -> bool {
        if let Some(climbs) = self.climbs_by_type() {
            return climbs;
        }
        let (x, y, z) = (
            self.position.x.floor_i32(),
            self.position.y.floor_i32(),
            self.position.z.floor_i32(),
        );
        let state = w.world.block(x, y, z);
        let info = w
            .climbing
            .get(state)
            .unwrap_or(horizon_world::climbing::ClimbingState::EMPTY);
        // Almost every block (including air) has no climbing, gliding, or open-trapdoor
        // behavior; when no mod hooks `is_ladder`, short-circuit without touching `BlockFacts`.
        if info.is_empty() && !w.asks_is_ladder {
            return false;
        }
        if self.extra.fall_flying && info.is_glide_through() {
            return false;
        }
        // `IBlockExtension.isLadder`: the block's parts answer after the tag.
        let mut ladder = info.is_climbable();
        if w.asks_is_ladder {
            crate::motion::native_is_ladder(
                w.loop_context,
                self.id,
                BlockPos::new(x, y, z),
                state,
                &mut ladder,
            );
        }
        if ladder {
            return true;
        }
        let Some(facing) = info.open_trapdoor_facing() else {
            return false;
        };
        // `IBlockExtension.makesOpenTrapdoorAboveClimbable`: the parts of the block below answer
        // after vanilla's ladder test.
        let below_state = w.world.block(x, y - 1, z);
        let mut climbable = w
            .climbing
            .get(below_state)
            .is_some_and(|below| below.ladder_facing() == Some(facing));
        crate::motion::ladder::native_makes_open_trapdoor_above_climbable(
            w.loop_context,
            below_state,
            BlockPos::new(x, y - 1, z),
            state,
            &mut climbable,
        );
        climbable
    }
}
