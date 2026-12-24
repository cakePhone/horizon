pub use world::placement_modifier_type::{PlacementModifierContext, PlacementModifierType};
mod __private {
    /// The placement modifier types the mods registered, for the executable to hand to the
    /// engine before any world opens.
    pub use crate::world::placement_modifier_type::{
        PlacementModifierTypeDeclaration, placement_modifier_type_declarations,
    };
}
