//! Placement modifier types a mod registers, handed over once at startup and looked up when a
//! placed feature's `placement` list names one (`{"type": "modid:height_band", ...}`). A decoded
//! one is a [`PlacementModifier`](super::placement::PlacementModifier) of the chain like
//! vanilla's: it takes one position and gives the positions the next modifier takes, drawing
//! from the feature's random. Like a mod's feature type it runs on the worldgen worker threads,
//! so it keeps no mutable state and has no `Host`, and decoding runs no mod code.
use super::mod_features::{Draws, ModFeatureRandom};
use super::placement::{PlacementContext, PlacementQueryError};
use crate::{heightmap::HeightmapType, registry::BlockRegistry, registry::BlockStateId};
use horizon_core::random::RandomSource;
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

/// A placement modifier type's engine side, as the executable's adapter sees it.
pub trait ModPlacementModifierType: Send + Sync {
    /// One `{"type": "modid:name", ...}` object, as JSON text, into its modifier; `Err` leaves
    /// the placed feature that holds it undecoded. Must not depend on the world it will run in.
    fn decode(&self, json: &str) -> Result<Arc<dyn ModPlacementModifier>, String>;
}

/// A decoded modifier. A panic in it is not caught: it unwinds out of decoration, to the
/// worker's panic policy.
pub trait ModPlacementModifier: Send + Sync {
    /// `PlacementModifier.getPositions`: the positions `origin` becomes, in order; `Err` with
    /// the reason fails the placed feature.
    fn positions(
        &self,
        world: &mut dyn ModPlacementWorld,
        random: &mut dyn ModFeatureRandom,
        origin: [i32; 3],
    ) -> Result<Vec<[i32; 3]>, String>;
}

/// The world a mod modifier reads. Once a read fails, the remaining reads answer `None` and the
/// failure is the placement's result. A query the world can't answer at all answers `None`
/// without failing it.
pub trait ModPlacementWorld {
    /// The block registry the world's state ids belong to; `None` where the world has none.
    fn registry(&self) -> Option<&BlockRegistry>;
    fn block(&mut self, position: [i32; 3]) -> Option<BlockStateId>;
    /// Whether the block at `position` is in the block tag `tag` (`minecraft:logs`).
    fn block_in_tag(&mut self, position: [i32; 3], tag: &str) -> Option<bool>;
    /// Canonical biome id (`minecraft:plains`) at `position`, or `None` when unavailable.
    fn biome(&mut self, position: [i32; 3]) -> Option<&str>;
    fn height(&mut self, kind: HeightmapType, x: i32, z: i32) -> Option<i32>;
    fn seed(&mut self) -> Option<i64>;
    fn dimension(&mut self) -> Option<&str>;
    fn min_y(&mut self) -> Option<i32>;
    fn max_y(&mut self) -> Option<i32>;
}

/// The installed modifier types, `modid:height_band` → type. Set once, before any world opens.
pub type ModPlacementModifierTypes = BTreeMap<String, Arc<dyn ModPlacementModifierType>>;

static TYPES: OnceLock<ModPlacementModifierTypes> = OnceLock::new();

/// Install the process-wide table once; a second installation keeps the first.
pub fn install_mod_placement_modifier_types(
    types: ModPlacementModifierTypes,
) -> Result<(), ModPlacementModifierTypes> {
    TYPES.set(types)
}

/// A decoded mod modifier in a placed feature's chain.
#[derive(Clone)]
pub struct ModPlacementDefinition {
    id: String,
    modifier: Arc<dyn ModPlacementModifier>,
}
impl std::fmt::Debug for ModPlacementDefinition {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModPlacementDefinition")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}
impl ModPlacementDefinition {
    /// The installed type `id`'s decoding of `json`, or `None` when no mod registered `id`.
    /// Vanilla's namespace is never a mod's.
    pub(super) fn decode(id: &str, json: &str) -> Option<Result<Self, super::DecodeError>> {
        if id.starts_with("minecraft:") {
            return None;
        }
        Some(Self::decode_as(TYPES.get()?.get(id)?.as_ref(), id, json))
    }
    fn decode_as(
        ty: &dyn ModPlacementModifierType,
        id: &str,
        json: &str,
    ) -> Result<Self, super::DecodeError> {
        ty.decode(json)
            .map(|modifier| Self {
                id: id.to_owned(),
                modifier,
            })
            .map_err(|e| super::DecodeError::Registry(format!("placement modifier type {id}: {e}")))
    }
    /// The positions `origin` becomes; the first failed read, else the modifier's own failure,
    /// is the result.
    pub(super) fn positions(
        &self,
        world: &mut impl PlacementContext,
        random: &mut impl RandomSource,
        origin: [i32; 3],
    ) -> Result<Vec<[i32; 3]>, PlacementQueryError> {
        let mut access = Access {
            world,
            failed: None,
        };
        let positions = self
            .modifier
            .positions(&mut access, &mut Draws(random), origin);
        match (access.failed, positions) {
            (Some(error), _) => Err(error),
            (None, Ok(positions)) => Ok(positions),
            (None, Err(reason)) => Err(PlacementQueryError::Failed(format!(
                "placement modifier type {}: {reason}",
                self.id
            ))),
        }
    }
}

/// A generic placement world behind the object-safe [`ModPlacementWorld`].
struct Access<'a, W> {
    world: &'a mut W,
    failed: Option<PlacementQueryError>,
}
impl<W: PlacementContext> Access<'_, W> {
    /// `Unavailable` answers `None` without ending the placement; any other failure ends it.
    fn read<T>(
        &mut self,
        read: impl FnOnce(&mut W) -> Result<T, PlacementQueryError>,
    ) -> Option<T> {
        if self.failed.is_some() {
            return None;
        }
        match read(self.world) {
            Ok(value) => Some(value),
            Err(PlacementQueryError::Unavailable) => None,
            Err(error) => {
                self.failed = Some(error);
                None
            }
        }
    }
}
impl<W: PlacementContext> ModPlacementWorld for Access<'_, W> {
    fn registry(&self) -> Option<&BlockRegistry> {
        self.world.block_registry()
    }
    fn block(&mut self, position: [i32; 3]) -> Option<BlockStateId> {
        self.read(|world| world.block_state(position))
    }
    fn block_in_tag(&mut self, position: [i32; 3], tag: &str) -> Option<bool> {
        self.read(|world| world.block_matches_tag(position, tag))
    }
    fn biome(&mut self, position: [i32; 3]) -> Option<&str> {
        let id = self.read(|world| world.biome_identity(position))?;
        self.world.biome_name(id)
    }
    fn height(&mut self, kind: HeightmapType, x: i32, z: i32) -> Option<i32> {
        self.read(|world| world.height(kind, x, z))
    }
    fn seed(&mut self) -> Option<i64> {
        self.read(PlacementContext::world_seed)
    }
    fn dimension(&mut self) -> Option<&str> {
        if self.failed.is_some() {
            return None;
        }
        match self.world.dimension() {
            Ok(name) => Some(name),
            Err(PlacementQueryError::Unavailable) => None,
            Err(error) => {
                self.failed = Some(error);
                None
            }
        }
    }
    fn min_y(&mut self) -> Option<i32> {
        self.read(PlacementContext::min_y)
    }
    fn max_y(&mut self) -> Option<i32> {
        self.read(PlacementContext::max_y)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        anchor::WorldGenerationContext,
        placement::{FeaturePlacementError, FeaturePlacer, PlacementModifier},
    };
    use super::*;
    use horizon_core::random::LegacyRandom;
    use std::convert::Infallible;

    /// `{"type": "testmod:stairs", "steps": n}`: n positions, each one draw of `nextInt(4)`
    /// further along x than the last and one up; reads the block it starts at with `"read"`, and
    /// the dimension with `"dimension"`.
    struct Stairs;
    struct Steps {
        steps: i32,
        read: bool,
        dimension: bool,
    }
    impl ModPlacementModifierType for Stairs {
        fn decode(&self, json: &str) -> Result<Arc<dyn ModPlacementModifier>, String> {
            let value: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
            Ok(Arc::new(Steps {
                steps: value["steps"].as_i64().ok_or("no steps")? as i32,
                read: value["read"].as_bool().unwrap_or(false),
                dimension: value["dimension"].as_bool().unwrap_or(false),
            }))
        }
    }
    impl ModPlacementModifier for Steps {
        fn positions(
            &self,
            world: &mut dyn ModPlacementWorld,
            random: &mut dyn ModFeatureRandom,
            [mut x, y, z]: [i32; 3],
        ) -> Result<Vec<[i32; 3]>, String> {
            if self.read && world.block([x, y, z]).is_none() {
                assert_eq!(world.min_y(), None, "a failed read ends the later ones");
                return Ok(vec![[x, y, z]]);
            }
            if self.dimension {
                assert_eq!(world.dimension(), None);
            }
            if self.steps < 0 {
                return Err("negative steps".into());
            }
            Ok((0..self.steps)
                .map(|step| {
                    x += random.next_int_bound(4);
                    [x, y + step, z]
                })
                .collect())
        }
    }

    fn stairs(json: &str) -> PlacementModifier {
        PlacementModifier::Mod(
            ModPlacementDefinition::decode_as(&Stairs, "testmod:stairs", json).unwrap(),
        )
    }

    const WORLD: WorldGenerationContext = WorldGenerationContext {
        min_y: -64,
        height: 384,
        sea_level: 63,
    };

    /// Positions reach the next modifier in the mod's order, and the mod draws from the stream
    /// the modifiers around it draw from.
    #[test]
    fn a_mod_modifier_runs_in_the_chain_and_shares_its_random() {
        let chain = [
            PlacementModifier::InSquare,
            stairs(r#"{"type":"testmod:stairs","steps":3}"#),
            PlacementModifier::from_json(r#"{"type":"minecraft:offset","x":0,"y":1,"z":0}"#)
                .unwrap(),
        ];
        let mut placed = Vec::new();
        let mut random = LegacyRandom::new(42);
        FeaturePlacer::new()
            .place(&chain, WORLD, &mut random, [0, 70, 0], |_, p| {
                placed.push(p);
                Ok::<_, Infallible>(true)
            })
            .unwrap();

        let mut expected_random = LegacyRandom::new(42);
        let mut x = expected_random.next_int_bound(16).unwrap();
        let z = expected_random.next_int_bound(16).unwrap();
        let expected: Vec<_> = (0..3)
            .map(|step| {
                x += expected_random.next_int_bound(4).unwrap();
                [x, 71 + step, z]
            })
            .collect();
        assert_eq!(placed, expected);
        assert_eq!(random.next_long(), expected_random.next_long());
    }

    /// The mod's own failure and a failed read of the world both fail the placed feature.
    #[test]
    fn a_failing_mod_modifier_fails_the_placement() {
        /// Refuses block reads, as a region does outside what it holds.
        struct Refuses;
        impl PlacementContext for Refuses {
            fn generation(&self) -> WorldGenerationContext {
                WORLD
            }
            fn min_y(&mut self) -> Result<i32, PlacementQueryError> {
                Ok(-64)
            }
            fn height(
                &mut self,
                _: HeightmapType,
                _: i32,
                _: i32,
            ) -> Result<i32, PlacementQueryError> {
                Err(PlacementQueryError::Unavailable)
            }
            fn block_state(&mut self, _: [i32; 3]) -> Result<BlockStateId, PlacementQueryError> {
                Err(PlacementQueryError::Failed("outside".into()))
            }
            fn dimension(&mut self) -> Result<&str, PlacementQueryError> {
                Err(PlacementQueryError::Failed("no dimension".into()))
            }
        }
        for (json, reason) in [
            (
                r#"{"type":"testmod:stairs","steps":-1}"#,
                "placement modifier type testmod:stairs: negative steps",
            ),
            (
                r#"{"type":"testmod:stairs","steps":1,"read":true}"#,
                "outside",
            ),
            (
                r#"{"type":"testmod:stairs","steps":1,"dimension":true}"#,
                "no dimension",
            ),
        ] {
            let failed = FeaturePlacer::new().place_in(
                &[stairs(json)],
                &mut Refuses,
                &mut LegacyRandom::new(1),
                [0, 70, 0],
                |_, _| Ok::<_, Infallible>(true),
            );
            assert!(
                matches!(
                    &failed,
                    Err(FeaturePlacementError::World(PlacementQueryError::Failed(why)))
                        if why == reason
                ),
                "{failed:?}"
            );
        }
    }

    /// A type no mod registered is refused, as any unknown modifier.
    #[test]
    fn an_unregistered_modifier_type_is_not_decoded() {
        assert!(PlacementModifier::from_json(r#"{"type":"testmod:absent"}"#).is_err());
    }
}
