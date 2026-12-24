//! Content mods' data files that aren't JSON. Vanilla refuses a load with such a file in it, which
//! stays right for a world's packs. A player can't repair a mod, so a mod's file is left out.
use horizon_assets::resource_source::Resource;
use std::collections::BTreeMap;

/// Leaves the broken files out of `files`, each with a log line. One that can't be read stays.
pub(super) fn drop_invalid(files: &mut BTreeMap<String, Resource>) {
    let json: Vec<_> = (files.iter())
        .filter(|(name, _)| name.ends_with(".json"))
        .collect();
    let lanes = crate::parallel::helper_lanes().min(8);
    let errors = crate::parallel::par_map_on(&json, 64, lanes, |part, out| {
        out.extend(part.iter().map(|(_, file)| {
            let bytes = file.read().ok()?;
            let error = serde_json::from_slice::<serde::de::IgnoredAny>(&bytes).err()?;
            Some(error.to_string())
        }));
    });
    let broken: Vec<_> = (json.into_iter().zip(errors))
        .filter_map(|((name, _), error)| Some((name.clone(), error?)))
        .collect();
    for (name, error) in broken {
        let file = files.remove(&name);
        let owner = (file.as_ref().and_then(Resource::owner)).unwrap_or("(unknown)");
        log::error!("mod {owner}: invalid data file {name} skipped: {error}");
    }
}
