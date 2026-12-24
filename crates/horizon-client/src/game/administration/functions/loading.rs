//! Admit a complete candidate before changing the live functions, tables or pack selection.
use super::{DataStore, Game, PackStack, registry_graph};
use horizon_client::{
    crafting::mod_recipes::{SkippedRecipes, check_file},
    items::Items,
};
use horizon_items::recipe_sources::{collect_sources, qualified};
use horizon_world::{conditions::LoadConditions, loot::PackOverlay, pack_filter::PackFilter};
use mod_api::__private::reload::ReloadStageError;
use std::collections::BTreeMap;

/// The lines vanilla logs for a refused registry: an error when a reference does not bind, a
/// warning for the validation problems after it.
fn report_failure(error: &registry_graph::Error) {
    for line in &error.lines {
        if error.binding {
            log::error!("{line}");
        } else {
            log::warn!("{line}");
        }
    }
}

fn slot_source_lines(errors: Vec<(String, String)>) -> impl Iterator<Item = String> {
    (errors.into_iter()).map(|(id, error)| format!("slot_source {id}: {error}"))
}

impl PackStack {
    /// `ReloadableServerRegistries.reload`: bind the selected resources before
    /// publishing the library or running any listener's apply step. The content mods' invalid files
    /// are taken out of `store`.
    pub(in crate::game) fn validate(
        &self,
        game: &Game<'_>,
        store: &mut DataStore,
        conditions: &LoadConditions,
        root: &std::path::Path,
    ) -> Result<(), ReloadStageError> {
        let packs = self.selected_packs();
        let mut errors = Vec::new();
        let mod_data = registry_graph::ModData {
            source: self.content.source(),
            root,
        };
        let mut refused = BTreeMap::new();
        loop {
            let (registries, mut slot_errors) = game.check_slot_sources(store);
            match registry_graph::check(&packs, registries, conditions, &mod_data, &refused) {
                Ok((tags, skipped)) => {
                    // What the mods' files break is gone with them: only the rest is at fault.
                    if !skipped.is_empty() {
                        skipped.repair(store);
                        slot_errors = game.check_slot_sources(store).1;
                    }
                    let known = refused.len();
                    let mods = (slot_errors.iter()).filter(|(id, _)| skipped.slot_sources.contains(id));
                    refused.extend(mods.cloned());
                    if refused.len() > known {
                        continue;
                    }
                    errors.extend(slot_source_lines(slot_errors));
                    self.tags.get_or_init(|| tags);
                    self.skipped_files.get_or_init(|| skipped);
                }
                Err(error) => {
                    errors.extend(slot_source_lines(slot_errors));
                    report_failure(&error);
                    errors.extend(error.lines);
                }
            }
            break;
        }

        // Validate selected recipe files alongside registry binding, without
        // firing mod recipe hooks, so a recipe-only failure is refused before
        // native server-reload listener apply callbacks run on the candidate.
        errors.extend(self.check_recipes(root, conditions, &store.filters, game.res.items()));
        if errors.is_empty() {
            Ok(())
        } else {
            Err(ReloadStageError::DataSource(errors.join("\n")))
        }
    }

    /// Why the selected recipe files refuse the load. A content mod's invalid file does not: it is
    /// skipped, here and in every table built from this stack. A file a pack above the mods
    /// supplies counts as that pack's.
    pub(super) fn check_recipes(
        &self,
        root: &std::path::Path,
        conditions: &LoadConditions,
        hidden: &[PackFilter],
        items: &Items,
    ) -> Vec<String> {
        let (mut packs, above) = self.overlay_layers();
        // The content mods are the highest of the lower layers.
        let content = packs.len() - 1;
        packs.extend(above);
        let DataStore {
            files, suppliers, ..
        } = DataStore::load(&packs);
        let mut files: Vec<_> = files.into_iter().collect();
        let from_mod = |id: &str| {
            let supplier = suppliers.get(&format!("recipe/{id}"));
            supplier.and_then(|places| places.last()) == Some(&content)
        };
        let overlay = PackOverlay {
            files: &files,
            hidden,
            conditions,
        };
        let source = self.content.source();
        let skipped = match SkippedRecipes::find(root, &overlay, items, source, from_mod) {
            Ok(skipped) => self.skipped_recipes.get_or_init(|| skipped),
            Err(error) => return vec![error.to_string()],
        };
        files.retain_mut(|(key, versions)| skipped.retain(key, versions));
        let overlay = PackOverlay {
            files: &files,
            hidden,
            conditions,
        };
        let mut errors = Vec::new();
        match collect_sources(root, &overlay, &mut errors) {
            Ok(files) => errors.extend(
                files
                    .iter()
                    // The mods' recipes that were not skipped just passed.
                    .filter(|(name, _)| {
                        let id = qualified(name);
                        !from_mod(&id) || skipped.contains(&format!("recipe/{id}"))
                    })
                    .filter_map(|(name, file)| check_file(name, file, items).err()),
            ),
            Err(error) => errors.push(error.to_string()),
        }
        errors
    }
}
