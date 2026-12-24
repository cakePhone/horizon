//! Content mods' broken data files: what isn't JSON, and registry definitions their codec refuses.
//! Vanilla refuses a load with such a file in it, which stays right for a world's packs. A player
//! can't repair a mod, so a mod's file is left out.
use horizon_assets::resource_source::Resource;
use horizon_mod_package::skipped_data;
use std::collections::BTreeMap;

/// Leaves the broken files out of `files`, each with a log line. One that can't be read stays.
pub(super) fn drop_invalid(files: &mut BTreeMap<String, Resource>) {
    let json: Vec<_> = (files.iter())
        .filter(|(name, _)| name.ends_with(".json"))
        .collect();
    let broken = check(&json, |_, bytes| {
        let error = serde_json::from_slice::<serde::de::IgnoredAny>(bytes).err()?;
        Some(error.to_string())
    });
    leave_out(files, broken);
}

/// Leaves out the definitions that their registry's load refuses by themselves. Ones that don't fit
/// the others are found when the world binds them (`Definitions::leave_out`).
pub(super) fn drop_refused(files: &mut BTreeMap<String, Resource>) {
    let checked: Vec<_> = (files.iter())
        .filter(|(name, _)| {
            definition(name).is_some_and(|(kind, _)| crate::lan::data::checked_alone(kind))
        })
        .collect();
    let broken = check(&checked, |name, bytes| {
        let (kind, id) = definition(name)?;
        crate::lan::data::check_alone(kind, &id, bytes).err()
    });
    leave_out(files, broken);
}

/// The registry folder and the id of the definition a file `name` holds, for the folders in
/// `checked_alone`.
fn definition(name: &str) -> Option<(&str, String)> {
    let (namespace, path) = name
        .strip_prefix("data/")?
        .strip_suffix(".json")?
        .split_once('/')?;
    let (kind, path) = match path.strip_prefix("worldgen/") {
        Some(rest) => {
            let (kind, _) = rest.split_once('/')?;
            path.split_at_checked("worldgen/".len() + kind.len())
                .map(|(kind, path)| (kind, &path[1..]))?
        }
        None => path.split_once('/')?,
    };
    Some((kind, format!("{namespace}:{path}")))
}

/// What `problem` finds in each of the `files`; a file that can't be read has none.
fn check(
    files: &[(&String, &Resource)],
    problem: impl Fn(&str, &[u8]) -> Option<String> + Sync,
) -> Vec<(String, String)> {
    let lanes = crate::parallel::helper_lanes().min(8);
    let errors = crate::parallel::par_map_on(files, 64, lanes, |part, out| {
        out.extend((part.iter()).map(|(name, file)| problem(name, &file.read().ok()?)));
    });
    (files.iter().zip(errors))
        .filter_map(|((name, _), error)| Some(((*name).clone(), error?)))
        .collect()
}

fn leave_out(files: &mut BTreeMap<String, Resource>, broken: Vec<(String, String)>) {
    for (name, error) in broken {
        let file = files.remove(&name);
        let owner = (file.as_ref().and_then(Resource::owner)).unwrap_or("(unknown)");
        skipped_data::report(owner, &name, &error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each folder's file is one its codec refuses; the rest of the mod's data stays.
    #[test]
    fn a_definition_its_registry_refuses_is_left_out_and_named() {
        let broken = [
            ("banner_pattern", r#"{"asset_id":"Not An Id"}"#),
            ("block_transformer", "{}"),
            ("chat_type", "{}"),
            (
                "damage_type",
                r#"{"message_id":"cold","scaling":"sometimes","exhaustion":0.1}"#,
            ),
            ("decorated_pot_pattern", "{}"),
            ("instrument", "{}"),
            (
                "painting_variant",
                r#"{"asset_id":"demo:a","width":0,"height":1}"#,
            ),
            ("sulfur_cube_archetype", "[]"),
            ("test_environment", "3"),
            ("test_instance", "[]"),
            ("timeline", "[]"),
            ("worldgen/biome", "[]"),
        ];
        let name = |kind: &str, file: &str| format!("data/demo/{kind}/{file}.json");
        let file = |text: &str| Resource::bytes(text.into()).owned_by("repair_demo".into());
        let good = [
            (
                name("damage_type", "good"),
                file(r#"{"message_id":"cold","scaling":"never","exhaustion":0.1}"#),
            ),
            // Not a registry this load reads by itself, whatever it holds.
            (name("demo_machine", "press"), file("[]")),
            (name("tags/damage_type", "all"), file("[]")),
            (name("worldgen/biome", "nested/good"), file("{}")),
        ];
        let kept: Vec<_> = good.iter().map(|(name, _)| name.clone()).collect();
        let mut files: BTreeMap<_, _> = good.into();
        files.extend(broken.map(|(kind, text)| (name(kind, "bad"), file(text))));
        drop_refused(&mut files);
        assert!(files.keys().eq(&kept), "{:?}", files.keys());
        let named = skipped_data::of("repair_demo");
        assert!(
            (named.iter().map(|(file, _)| file)).eq(&broken.map(|(kind, _)| name(kind, "bad")))
        );
        assert!(named.iter().all(|(_, reason)| !reason.is_empty()));
    }
}
