//! Structure placement types a mod registers, handed over once at startup and looked up when a
//! structure set's `placement` names one (`{"type": "modid:once", ...}`): vanilla's
//! `StructurePlacement` as code. The type only names the chunks; the set's frequency, exclusion
//! zones and salt stay the engine's, as `AbstractSpreadingStructurePlacement` keeps them.
use crate::worldgen::DecodeError;
use horizon_core::position::ChunkPos;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, OnceLock};

/// A placement type's engine side, as the executable's adapter sees it.
pub trait ModPlacementType: Send + Sync {
    /// The type's own keys of a set's `placement` ([`SHARED_FIELDS`] and `type` left out), as
    /// JSON text; `Err` refuses the structure set. Runs no mod code.
    fn decode(&self, json: &str) -> Result<Arc<dyn ModPlacement>, String>;
}

/// The set a placement answers for.
#[derive(Clone, Copy, Debug)]
pub struct PlacedSet<'a> {
    pub name: &'a str,
    pub seed: i64,
    pub salt: i32,
}

/// The dimension's noise biomes, by canonical name, at a quart position.
pub type BiomeAt<'a> = dyn FnMut([i32; 3]) -> Option<Arc<str>> + 'a;

/// A decoded placement. Called from the worldgen worker threads, so it keeps no mutable state; a
/// panic in it is not caught.
pub trait ModPlacement: Send + Sync {
    /// Every chunk the set may start in, asked once per dimension; `None` to be asked chunk by
    /// chunk instead.
    fn chunks(&self, set: PlacedSet<'_>, biomes: &mut BiomeAt<'_>) -> Option<Vec<ChunkPos>>;
    /// `StructurePlacement.isPlacementChunk`, when `chunks` gave no list.
    fn is_placement_chunk(&self, set: PlacedSet<'_>, chunk: ChunkPos) -> bool;
}

/// The keys of a `placement` object that every type shares, which the engine reads itself.
pub const SHARED_FIELDS: [&str; 6] = [
    "type",
    "salt",
    "frequency",
    "frequency_reduction_method",
    "exclusion_zone",
    "locate_offset",
];

/// The installed placement types, `modid:once` → type. Set once, before any world opens.
pub type ModPlacementTypes = BTreeMap<String, Arc<dyn ModPlacementType>>;
static TYPES: OnceLock<ModPlacementTypes> = OnceLock::new();

/// Publish the mods' types once; a second installation keeps the first.
pub fn install(types: ModPlacementTypes) -> Result<(), ModPlacementTypes> {
    TYPES.set(types)
}

/// The most chunks a placement may list: the most `ConcentricRingsStructurePlacement` accepts as
/// its `count`.
pub const MAX_LISTED: usize = 4095;

/// The chunks a placement listed, in its order, and the same chunks for a lookup.
struct Listed {
    chunks: Vec<ChunkPos>,
    lookup: HashSet<ChunkPos>,
}

/// A set's decoded mod placement, with the list it gave for the dimension the set belongs to.
pub(super) struct Placed {
    id: String,
    placement: Arc<dyn ModPlacement>,
    /// What `chunks` answered: unset until [`Self::list`] asks.
    listed: OnceLock<Option<Listed>>,
}
impl std::fmt::Debug for Placed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Placed")
            .field("id", &self.id)
            .field("listed", &self.listed())
            .finish_non_exhaustive()
    }
}
impl Placed {
    /// The installed type `id`'s decoding of a set's `placement`, or `None` when no mod
    /// registered `id`. Vanilla's namespace is never a mod's.
    pub(super) fn decode(id: &str, placement: &Value) -> Result<Option<Self>, DecodeError> {
        if id.starts_with("minecraft:") {
            return Ok(None);
        }
        let Some(ty) = TYPES.get().and_then(|types| types.get(id)) else {
            return Ok(None);
        };
        Self::decode_as(ty.as_ref(), id, placement).map(Some)
    }
    pub(super) fn decode_as(
        ty: &dyn ModPlacementType,
        id: &str,
        placement: &Value,
    ) -> Result<Self, DecodeError> {
        let own: serde_json::Map<_, _> = placement
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(key, _)| {
                !SHARED_FIELDS.contains(&key.as_str()) && !key.starts_with("horizon:")
            })
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        ty.decode(&Value::Object(own).to_string())
            .map(|placement| Self {
                id: id.to_owned(),
                placement,
                listed: OnceLock::new(),
            })
            .map_err(|e| DecodeError::Registry(format!("structure placement type {id}: {e}")))
    }
    /// Ask for the list, once, for a set the dimension can generate. Every question about such a
    /// set comes after this.
    ///
    /// # Panics
    /// When the list is longer than [`MAX_LISTED`].
    pub(super) fn list(&self, set: PlacedSet<'_>, biomes: &mut BiomeAt<'_>) {
        self.listed.get_or_init(|| {
            let chunks = self.placement.chunks(set, biomes)?;
            assert!(
                chunks.len() <= MAX_LISTED,
                "structure placement type {} listed {} chunks for {}, more than {MAX_LISTED}: \
                 answer them one by one instead",
                self.id,
                chunks.len(),
                set.name,
            );
            let lookup = chunks.iter().copied().collect();
            Some(Listed { chunks, lookup })
        });
    }
    /// The chunks the placement listed, if it did.
    pub(super) fn listed(&self) -> Option<&[ChunkPos]> {
        Some(&self.listed.get()?.as_ref()?.chunks)
    }
    pub(super) fn holds(&self, set: PlacedSet<'_>, chunk: ChunkPos) -> bool {
        match self.listed.get() {
            Some(Some(listed)) => listed.lookup.contains(&chunk),
            // A set the dimension can't generate is never asked to list, as vanilla makes no
            // rings for one. An exclusion zone still asks about its chunks
            // (`hasStructureChunkInRange`).
            Some(None) | None => self.placement.is_placement_chunk(set, chunk),
        }
    }
}
