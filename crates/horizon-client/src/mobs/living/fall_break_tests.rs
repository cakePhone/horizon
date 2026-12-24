//! What the landing move itself passes through breaks a mob's fall (26.4's `checkInsideBlocks`
//! before `updateFallDistanceAndCheckFallDamage`).
use super::*;
use crate::mobs::world::with_built_test_world;
use std::sync::Arc;

/// A zombified piglin that has fallen 8 blocks already drops the rest, from `above` over a stone
/// floor to its landing, in one tick (#27644). Bare stone hurts it for floor(8 + `above` - 3)
/// (`LivingEntity.calculateFallDamage`). The shallowest flowing water (1/9 high) zeroes the whole
/// fall, although the tick started above it; a cobweb forgets the 8 blocks.
#[test]
#[ignore = "daily"]
fn water_or_a_web_first_touched_by_the_landing_move_breaks_the_fall() {
    for (above, bare) in [(0.2, 5.0), (0.9, 5.0), (2.5, 7.0)] {
        for (block, level, hurt) in [
            ("minecraft:air", None, bare),
            ("minecraft:water", Some("7"), 0.0),
            ("minecraft:cobweb", None, 0.0),
        ] {
            let build =
                |world: &mut crate::world::World,
                 registry: &horizon_world::registry::BlockRegistry| {
                    world
                        .chunks
                        .insert((0, 0), Arc::new(crate::chunk::Chunk::empty(0, 0)));
                    let mut state = registry
                        .state(registry.default_state(block).unwrap())
                        .unwrap()
                        .clone();
                    if let Some(level) = level {
                        state.properties.insert("level".into(), level.into());
                    }
                    let state = registry.resolve(&state).unwrap();
                    let stone = registry.default_state("minecraft:stone").unwrap();
                    for x in 0..3 {
                        for z in 0..3 {
                            world.set(x, 0, z, stone).unwrap();
                            world.set(x, 1, z, state).unwrap();
                        }
                    }
                };
            let mut seen = None;
            with_built_test_world(&[], build, |w, types| {
                let kind = Arc::new(types.types["minecraft:zombified_piglin"].clone());
                let mut m = Mob::new(1, kind, Vec3::new(1.5, 1.0 + above, 1.5), 0.0);
                m.update_fluids(w, &mut Vec::new());
                assert!(!m.fluids.in_water, "the tick starts above the water");
                m.fall_distance = 8.0;
                m.velocity = Vec3::new(0.0, -above - 0.1, 0.0);
                let start = m.health;
                let mut level = crate::health::TestLevel::new(0);
                m.do_move(w, &mut level.level(), &mut Vec::new(), &mut MoveGate::new());
                seen = Some((m.on_ground, start - m.health));
            });
            if let Some(seen) = seen {
                assert_eq!(
                    seen,
                    (true, hurt),
                    "{block}, {above} blocks above the floor"
                );
            }
        }
    }
}
