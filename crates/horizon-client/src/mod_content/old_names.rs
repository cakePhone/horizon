//! What 26.4 renamed in data files, for content mods written for 26.3. Only the fields the vanilla
//! codecs read are followed, so the same words in custom data, names or a mod's own types stay.
use horizon_assets::resource_source::Resource;
use serde_json::Value;
use std::collections::BTreeMap;

const KINDS: [&str; 5] = [
    "advancement",
    "item_modifier",
    "loot_table",
    "predicate",
    "recipe",
];
const OLD_NAMES: [&str; 5] = [
    "block_state_property",
    "reference",
    "chain",
    "\"tag\"",
    "\"minecraft:tag\"",
];

/// Rewrites the content mods' `files` that use an old name. One that can't be read or is not JSON
/// stays as it is.
pub(super) fn update(files: &mut BTreeMap<String, Resource>) {
    let candidates: Vec<_> = (files.iter())
        .filter_map(|(name, file)| {
            let kind = name.strip_prefix("data/")?.split('/').nth(1)?;
            (name.ends_with(".json") && KINDS.contains(&kind)).then_some((name, kind, file))
        })
        .collect();
    let lanes = crate::parallel::helper_lanes().min(8);
    let updated = crate::parallel::par_map_on(&candidates, 64, lanes, |part, out| {
        out.extend((part.iter()).map(|(_, kind, file)| updated(kind, &file.read().ok()?)));
    });
    let updated: Vec<_> = (candidates.into_iter().zip(updated))
        .filter_map(|((name, _, file), bytes)| Some((name.clone(), file.with_bytes(bytes?))))
        .collect();
    files.extend(updated);
}

/// `bytes`, a file of the registry `kind`, with the new names; none when it has no old one.
fn updated(kind: &str, bytes: &[u8]) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(bytes).ok()?;
    if !OLD_NAMES.iter().any(|name| text.contains(name)) {
        return None;
    }
    let old: Value = serde_json::from_str(text).ok()?;
    let mut new = old.clone();
    match kind {
        "advancement" => advancement(&mut new),
        "item_modifier" => modifier(&mut new),
        "loot_table" => table(&mut new),
        "predicate" => condition(&mut new),
        _ => recipe(&mut new),
    }
    (new != old).then(|| new.to_string().into_bytes())
}

/// A vanilla type's name without its namespace; empty for a mod's own type.
fn kind(value: &Value) -> &str {
    let name = value.get("type").and_then(Value::as_str).unwrap_or("");
    match name.split_once(':') {
        Some(("minecraft", name)) => name,
        Some(_) => "",
        None => name,
    }
}

/// `follow` on the field `name`, when there is one.
fn field(value: &mut Value, name: &str, follow: fn(&mut Value)) {
    if let Some(child) = value.get_mut(name) {
        follow(child);
    }
}

/// `follow` on each value of a list, or on the one that stands for it.
fn each(value: &mut Value, follow: fn(&mut Value)) {
    match value {
        Value::Array(values) => values.iter_mut().for_each(follow),
        value => follow(value),
    }
}

/// A condition where a predicate's id may stand too (`Holder<LootItemCondition>`). One that carries
/// a loader's own field, such as `neoforge:conditions`, stays: an id can't.
fn condition_or_id(value: &mut Value) {
    if kind(value) == "reference"
        && let Some(name) = value.get("name").filter(|name| name.is_string())
        && !(value.as_object()).is_some_and(|fields| fields.keys().any(|key| key.contains(':')))
    {
        *value = name.clone();
    }
    condition(value);
}

fn condition(value: &mut Value) {
    match kind(value) {
        "block_state_property" => {
            if let Value::Object(fields) = value
                && fields.get("block").is_some_and(Value::is_string)
            {
                fields.insert("type".into(), "minecraft:match_block".into());
                for (old, new) in [("block", "blocks"), ("properties", "state")] {
                    if let Some(value) = fields.remove(old) {
                        fields.insert(new.into(), value);
                    }
                }
            }
        }
        "all_of" | "any_of" => field(value, "terms", |terms| each(terms, condition_or_id)),
        "inverted" => field(value, "term", condition_or_id),
        "match_tool" => field(value, "predicate", item_predicate),
        _ => {}
    }
}

fn modifier(value: &mut Value) {
    if let Value::Array(values) = value {
        return values.iter_mut().for_each(modifier);
    }
    if kind(value).is_empty() {
        return;
    }
    field(value, "condition", condition_or_id);
    match kind(value) {
        "sequence" => field(value, "functions", modifier),
        "filtered" => {
            field(value, "item_filter", item_predicate);
            field(value, "on_pass", modifier);
            field(value, "on_fail", modifier);
        }
        "modify_contents" => field(value, "modifier", modifier),
        "set_contents" => field(value, "entries", |entries| each(entries, entry)),
        "set_item" => field(value, "item", item),
        _ => {}
    }
}

fn table(value: &mut Value) {
    field(value, "modifier", modifier);
    field(value, "pools", |pools| {
        each(pools, |pool| {
            field(pool, "condition", condition_or_id);
            field(pool, "modifier", modifier);
            field(pool, "entries", |entries| each(entries, entry));
        });
    });
}

fn entry(value: &mut Value) {
    if kind(value).is_empty() {
        return;
    }
    field(value, "condition", condition_or_id);
    field(value, "modifier", modifier);
    match kind(value) {
        "item" => field(value, "name", item),
        // `TagEntry` took a tag's bare id as `name`; now it takes items or `#tag` as `items`.
        "tag" => {
            if let Value::Object(fields) = value
                && !fields.contains_key("items")
                && let Some(Value::String(tag)) = fields.remove("name")
            {
                fields.insert("items".into(), format!("#{tag}").into());
            }
        }
        "alternatives" | "sequence" | "group" => {
            field(value, "children", |children| each(children, entry));
        }
        "loot_table" => field(value, "value", |tables| {
            each(tables, |inline| {
                if inline.is_object() {
                    table(inline);
                }
            });
        }),
        _ => {}
    }
}

fn advancement(value: &mut Value) {
    let Some(Value::Object(criteria)) = value.get_mut("criteria") else {
        return;
    };
    for criterion in criteria.values_mut() {
        if !matches!(criterion["trigger"].as_str(), Some(name) if vanilla(name)) {
            continue;
        }
        let Some(Value::Object(conditions)) = criterion.get_mut("conditions") else {
            continue;
        };
        for (name, value) in conditions {
            match name.as_str() {
                // The triggers' entity and location fields.
                "player" | "parent" | "partner" | "child" | "zombie" | "villager" | "source"
                | "cause" | "lightning" | "bystander" | "projectile" | "entity" | "location" => {
                    condition_or_id(value);
                }
                "victims" => each(value, condition_or_id),
                "item" | "items" | "ingredients" | "rod" | "fired_from_weapon" => {
                    each(value, item_predicate);
                }
                _ => {}
            }
        }
    }
}

fn recipe(value: &mut Value) {
    if kind(value).is_empty() {
        return;
    }
    for name in [
        "addition",
        "base",
        "ingredient",
        "ingredients",
        "input",
        "material",
        "source",
        "template",
    ] {
        field(value, name, |ingredients| {
            each(ingredients, |ingredient| each(ingredient, item));
        });
    }
    if let Some(Value::Object(key)) = value.get_mut("key") {
        key.values_mut().for_each(|value| each(value, item));
    }
    field(value, "result", |result| match result {
        Value::Object(_) => field(result, "id", item),
        result => item(result),
    });
}

fn item_predicate(value: &mut Value) {
    field(value, "items", |items| each(items, item));
}

fn item(value: &mut Value) {
    if matches!(value.as_str(), Some("minecraft:chain" | "chain")) {
        *value = "minecraft:iron_chain".into();
    }
}

fn vanilla(name: &str) -> bool {
    name.split_once(':')
        .is_none_or(|(namespace, _)| namespace == "minecraft")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn check(kind: &str, old: Value, new: Value) {
        let bytes = updated(kind, old.to_string().as_bytes());
        let found = bytes.map_or(old, |bytes| serde_json::from_slice(&bytes).unwrap());
        assert_eq!(found, new);
    }

    /// The old shapes are those of mcwdoors, regions_unexplored, karak_house and
    /// repurposed_structures, the new ones those of vanilla 26.4: `blocks/oak_door`,
    /// `blocks/stone_slab` and `"condition": "minecraft:tool/can_silk_touch"`.
    #[test]
    fn the_names_26_4_changed_are_updated_where_vanilla_reads_them() {
        let old = |half: &str| {
            json!({"type": "minecraft:block_state_property", "block": "doors:oak",
                "properties": {"half": half}})
        };
        let new = |half: &str| {
            json!({"type": "minecraft:match_block", "blocks": "doors:oak",
                "state": {"half": half}})
        };
        let table = |lower: Value, upper: Value, term: Value, chain: &str| {
            json!({"pools": [{"rolls": 1, "condition": {"type": "minecraft:any_of", "terms": [term]},
                "entries": [{"type": "minecraft:item", "name": chain, "condition": lower,
                    "modifier": [{"type": "minecraft:set_count", "count": 2, "condition": upper}]}]}]})
        };
        let reference = json!({"type": "minecraft:reference", "name": "doors:open"});
        check(
            "loot_table",
            table(
                old("lower"),
                old("upper"),
                reference.clone(),
                "minecraft:chain",
            ),
            table(
                new("lower"),
                new("upper"),
                "doors:open".into(),
                "minecraft:iron_chain",
            ),
        );
        let looking = |seller: Value| {
            json!({"criteria": {"tick": {"trigger": "minecraft:tick", "conditions": {
                "player": {"type": "minecraft:all_of", "terms": [
                    seller.clone(), {"type": "minecraft:inverted", "term": seller}]}}}}})
        };
        check(
            "advancement",
            looking(reference),
            looking("doors:open".into()),
        );
        let recipe = |chain: &str| {
            json!({"type": "minecraft:crafting_shaped", "pattern": ["#"], "key": {"#": chain},
                "result": {"id": chain}})
        };
        check(
            "recipe",
            recipe("minecraft:chain"),
            recipe("minecraft:iron_chain"),
        );
        check("predicate", old("lower"), new("lower"));
        // clutter's `entities/beaver` and vanilla's `chests/trial_chambers/corridor`.
        let tagged = |entry: Value| json!({"pools": [{"rolls": 1, "entries": [entry]}]});
        check(
            "loot_table",
            tagged(json!({"type": "minecraft:tag", "name": "minecraft:logs", "expand": true})),
            tagged(json!({"type": "minecraft:tag", "items": "#minecraft:logs", "expand": true})),
        );
    }

    #[test]
    fn a_loaders_fields_beside_an_old_name_stay() {
        let when = json!([{"type": "neoforge:mod_loaded", "modid": "a"}]);
        check(
            "predicate",
            json!({"type": "minecraft:block_state_property", "block": "a:b",
                "properties": {"half": "lower"}, "neoforge:conditions": when}),
            json!({"type": "minecraft:match_block", "blocks": "a:b",
                "state": {"half": "lower"}, "neoforge:conditions": when}),
        );
        let term = json!({"type": "minecraft:inverted", "term": {"type": "minecraft:reference",
            "name": "a:b", "neoforge:conditions": when}});
        check("predicate", term.clone(), term);
    }

    #[test]
    fn the_same_words_elsewhere_stay() {
        let words = json!({"type": "minecraft:block_state_property", "block": "a:b",
            "items": "minecraft:chain", "name": "minecraft:chain",
            "terms": [{"type": "minecraft:reference", "name": "a:b"}]});
        let table = json!({"pools": [{"rolls": 1, "entries": [
            {"type": "minecraft:tag", "items": "minecraft:chain", "name": "minecraft:chain"},
            {"type": "a:entry", "name": "minecraft:chain", "children": [words.clone()], "condition": words.clone(),
                "modifier": {"type": "minecraft:set_item", "item": "minecraft:chain"}},
            {"type": "minecraft:item", "name": "other:chain", "condition": {"type": "a:all_of",
                "terms": [words.clone()]}, "modifier": [
                {"type": "minecraft:set_custom_data", "tag": words.clone()},
                {"type": "minecraft:set_name", "name": "minecraft:chain"},
                {"type": "a:own", "condition": words.clone()},
                {"type": "minecraft:set_lore", "lore": ["minecraft:chain", words.clone()]},
                {"type": "minecraft:set_components", "components": {"minecraft:custom_data": words.clone()}}]}]}]});
        check("loot_table", table.clone(), table);
        let advancement = json!({"display": {"title": "minecraft:chain", "description": words.clone()},
            "criteria": {"a": {"trigger": "a:own", "conditions": {"player": words.clone(), "item": words.clone()}},
                "minecraft:chain": {"trigger": "minecraft:tick"}}});
        check("advancement", advancement.clone(), advancement);
        let recipe = json!({"type": "a:press", "ingredient": "minecraft:chain", "result": words});
        check("recipe", recipe.clone(), recipe);
    }
}
