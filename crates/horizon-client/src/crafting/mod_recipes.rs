//! Invalid recipes of content mods. Vanilla refuses a load that holds one, which stays right for a
//! world's packs. A player can't repair a mod, so a mod's file is left out alone, before any table
//! reads the pack files: the crafting tables, the stations, the book and the network copy agree.
use super::{Ingredient, Items, mod_kinds};
use crate::Result;
use horizon_assets::resource_source::ResourceSource;
use horizon_items::recipe_sources::{invalid_files, source_path};
use horizon_world::loot::PackOverlay;
use serde_json::Value;
use std::collections::BTreeSet;

/// One parsed recipe file as the registry load checks it, without firing any mod's recipe hook.
pub fn check_file(name: &str, file: &Value, items: &Items) -> std::result::Result<(), String> {
    let Some(kind) = file["type"].as_str() else {
        return Err(format!(
            "recipe {}: missing serializer type",
            source_path(name)
        ));
    };
    mod_kinds::recipe_type(name, kind)?;
    if kind.starts_with("minecraft:") {
        Ingredient::validate_recipe(file, items, name)?;
    }
    Ok(())
}

/// The mods' recipe files a load leaves out, by their `recipe/<ns>:<path>` key.
#[derive(Default)]
pub struct SkippedRecipes(BTreeSet<String>);

impl SkippedRecipes {
    /// Checks the recipe files of `overlay` that `from_mod` says `content` (the content mods' data)
    /// supplies, and logs each invalid one with its mod.
    pub fn find(
        root: &std::path::Path,
        overlay: &PackOverlay,
        items: &Items,
        content: &ResourceSource,
        from_mod: impl Fn(&str) -> bool,
    ) -> Result<Self> {
        let invalid = invalid_files(root, overlay, from_mod, |id, file| {
            check_file(id, file, items)
        })?;
        Ok(Self(
            invalid
                .into_iter()
                .map(|(id, reason)| {
                    let path = source_path(&id);
                    let owner = content.owner_of(&path).unwrap_or("(unknown)");
                    horizon_mod_package::skipped_data::report(owner, &path, &reason);
                    format!("recipe/{id}")
                })
                .collect(),
        ))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn contains(&self, key: &str) -> bool {
        self.0.contains(key)
    }

    /// Takes the mod's version, the last one, from a skipped file's `versions`; false when no
    /// version is left.
    pub fn retain(&self, key: &str, versions: &mut Vec<Vec<u8>>) -> bool {
        if self.contains(key) {
            versions.pop();
        }
        !versions.is_empty()
    }
}
