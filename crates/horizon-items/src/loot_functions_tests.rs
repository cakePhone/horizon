//! The functions the items engine leaves to the world's loot engine, against what vanilla
//! 26.4.1's `/loot` gave with them; tools/test_items_loot_functions_parity.py runs both games.
use crate::items::{ItemStack, Items, has_pending_map, take_pending_map};
use horizon_core::random::{LegacyRandom, RandomSource};
use horizon_world::loot::{LootData, PackOverlay};
use serde_json::{Value, json};
use std::{fs, sync::Arc};

/// What `item` becomes under `modifier`, and the random after the roll. `None` when nothing is left.
fn rolled(name: &str, item: &str, modifier: Value) -> (Option<ItemStack>, LegacyRandom) {
    let root = std::env::temp_dir().join(format!("items-loot-fn-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let four = json!({"type": "minecraft:set_count", "count": 4});
    for (path, value) in [
        (
            "data/minecraft/loot_table/test.json",
            json!({"type": "minecraft:chest", "pools": [{"rolls": 1, "entries": [
                {"type": "minecraft:item", "name": format!("minecraft:{item}"), "modifier": modifier}]}]}),
        ),
        ("data/example/item_modifier/four.json", four),
        (
            "data/example/item_modifier/itself.json",
            json!(["example:itself", "example:itself", lore("a")]),
        ),
        (
            "data/example/tags/item_modifier/all.json",
            json!({"values": ["example:four"]}),
        ),
        (
            "data/minecraft/recipe/steak.json",
            json!({"type": "minecraft:smelting", "ingredient": "minecraft:beef",
                "result": {"id": "minecraft:cooked_beef"}}),
        ),
        ("items.json", json!({})),
    ] {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, value.to_string()).unwrap();
    }
    // Each names the one before it twice, so a walk of the last one visits the first 2^30 times.
    for i in (1..=30).filter(|_| name == "map-chain") {
        let before = format!("example:chain_{}", i - 1);
        let chain = json!({"type": "minecraft:sequence", "functions": [before, before]});
        let path = format!("data/example/item_modifier/chain_{i}.json");
        fs::write(root.join(path), chain.to_string()).unwrap();
        let first = root.join("data/example/item_modifier/chain_0.json");
        fs::write(first, lore("a").to_string()).unwrap();
    }
    let defaults = horizon_world::item_defaults::shared(&root).unwrap();
    let items = Items::catalog(&root, &PackOverlay::NONE, &defaults).unwrap();
    let loot = Arc::new(LootData::load(&root, &PackOverlay::NONE, &defaults).unwrap());
    let _ = fs::remove_dir_all(&root);
    // A copy made before the world loads its loot data reads it too.
    let copy = items.clone();
    items.set_loot_data(&loot);
    let mut random = LegacyRandom::new(1);
    let mut drops = copy.loot_table("minecraft:test", false, None, &mut random);
    assert!(drops.len() < 2);
    (drops.pop(), random)
}

fn stack(value: Value) -> Option<ItemStack> {
    Some(crate::item_data::stack_from_hover(&value).unwrap())
}

fn lore(line: &str) -> Value {
    json!({"type": "minecraft:set_lore", "lore": [line], "mode": "append"})
}

#[test]
fn a_table_runs_the_functions_the_items_engine_lacks() {
    let discard = json!({"type": "minecraft:discard"});
    let only = |item: &str, on_pass: Value, on_fail: Value| {
        json!({"type": "minecraft:filtered", "item_filter": {"items": item},
            "on_pass": on_pass, "on_fail": on_fail})
    };
    for (name, item, modifier, want) in [
        (
            "lore",
            "diamond",
            json!([lore("a"), lore("b")]),
            stack(json!({"id": "diamond", "components": {"lore": ["a", "b"]}})),
        ),
        ("discard", "diamond", discard.clone(), None),
        (
            "pass",
            "diamond",
            only("minecraft:diamond", lore("a"), discard.clone()),
            stack(json!({"id": "diamond", "components": {"lore": ["a"]}})),
        ),
        (
            "fail",
            "diamond",
            only("minecraft:stick", lore("a"), discard),
            None,
        ),
        (
            "sequence",
            "diamond",
            json!({"type": "minecraft:sequence", "functions": ["example:four", lore("a")]}),
            stack(json!({"id": "diamond", "count": 4, "components": {"lore": ["a"]}})),
        ),
        (
            "tag",
            "diamond",
            json!("#example:all"),
            stack(json!({"id": "diamond", "count": 4})),
        ),
        (
            "item",
            "diamond",
            json!([lore("a"), {"type": "minecraft:set_item", "item": "minecraft:stick"}]),
            stack(json!({"id": "stick", "components": {"lore": ["a"]}})),
        ),
        (
            "smelt",
            "beef",
            json!([{"type": "minecraft:set_count", "count": 3}, {"type": "minecraft:furnace_smelt"}]),
            stack(json!({"id": "cooked_beef", "count": 3})),
        ),
        (
            "data",
            "diamond",
            json!({"type": "minecraft:set_custom_data", "tag": "{a:1b}"}),
            {
                let mut diamond = ItemStack::new("minecraft:diamond", 1);
                let tag = horizon_core::nbt::parse_snbt("{a:1b}").unwrap().0;
                diamond
                    .data_mut()
                    .set_other("minecraft:custom_data", Some(tag));
                Some(diamond)
            },
        ),
        (
            "levels",
            "diamond_sword",
            json!({"type": "minecraft:set_enchantments", "enchantments": {"minecraft:sharpness": 3}}),
            Some(ItemStack::new("minecraft:diamond_sword", 1)).map(|mut sword| {
                sword.enchant("minecraft:sharpness", 3);
                sword
            }),
        ),
    ] {
        assert_eq!(rolled(name, item, modifier).0, want, "{name}");
    }
}

/// Vanilla refuses a pack with such a modifier.
#[test]
fn a_modifier_that_names_itself_runs_once() {
    let map = json!({"type": "minecraft:exploration_map", "destination": "#minecraft:village"});
    let filter = json!({"type": "minecraft:filtered",
        "item_filter": {"predicates": {"minecraft:map_id": {}}}, "on_fail": "example:itself"});
    let (once, _) = rolled("itself", "diamond", json!("example:itself"));
    let want = json!({"id": "diamond", "components": {"lore": ["a"]}});
    assert_eq!(once, stack(want));
    let (kept, _) = rolled("itself-map", "map", json!([map, filter]));
    assert!(!take_pending_map(&mut kept.unwrap()).unwrap().required);
}

/// `SetOminousBottleAmplifierFunction.run` draws from the roll's own random.
#[test]
fn a_shared_function_draws_from_the_rolls_random() {
    let level = json!({"type": "minecraft:set_ominous_bottle_amplifier",
        "amplifier": {"type": "minecraft:uniform", "min": 1, "max": 4}});
    let (_, mut before) = rolled("draw-none", "ominous_bottle", json!([]));
    let (bottle, mut after) = rolled("draw-one", "ominous_bottle", level);
    let level = 1 + before.next_int_bound(4).unwrap();
    assert_eq!(
        bottle.unwrap().data().unwrap().ominous_amplifier,
        Some(level as u8)
    );
    assert_eq!(before.next_int(), after.next_int());
}

/// `ExplorationMapFunction.run` searches during the roll. Here the search waits on the stack:
/// later functions leave it there, and a `filtered` that needs the map marks it required.
#[test]
fn a_map_search_waits_for_the_game() {
    let map = json!({"type": "minecraft:exploration_map", "destination": "#minecraft:village"});
    let found = json!({"type": "minecraft:filtered",
        "item_filter": {"predicates": {"minecraft:map_id": {}}},
        "on_fail": {"type": "minecraft:discard"}});
    let data = json!({"type": "minecraft:set_custom_data", "tag": "{a:1}"});
    let (kept, _) = rolled("map", "map", json!([map, data, lore("a")]));
    let mut kept = kept.unwrap();
    let pending = take_pending_map(&mut kept).unwrap();
    assert_eq!(pending.destination, "minecraft:village");
    assert!(!pending.required);
    assert_eq!(
        kept,
        stack(json!({"id": "map", "components": {"custom_data": {"a": 1}, "lore": ["a"]}}))
            .unwrap()
    );
    let (filtered, _) = rolled("map-filtered", "map", json!([map, found]));
    assert!(take_pending_map(&mut filtered.unwrap()).unwrap().required);
    let otherwise = |on_fail: Value| {
        json!({"type": "minecraft:filtered",
            "item_filter": {"predicates": {"minecraft:map_id": {}}}, "on_fail": on_fail})
    };
    let discard = json!({"type": "minecraft:discard"});
    let both = json!({"type": "minecraft:filtered", "item_filter": {}, "on_pass": discard, "on_fail": discard});
    for (name, on_fail, required) in [
        ("map-both", both, true),
        ("map-chain", json!("example:chain_30"), false),
    ] {
        let (kept, _) = rolled(name, "map", json!([map, otherwise(on_fail)]));
        let pending = take_pending_map(&mut kept.unwrap()).unwrap();
        assert_eq!(pending.required, required, "{name}");
    }
    // `ItemStack.applyComponentsAndValidate` takes back a patch that leaves two in a stack of one.
    let refused = json!([{"type": "minecraft:set_count", "count": 2}, map, {"type": "minecraft:set_components",
        "components": {"minecraft:map_id": 7, "minecraft:max_stack_size": 1}}]);
    assert!(has_pending_map(
        &rolled("map-refused", "map", refused).0.unwrap()
    ));
    assert_eq!(rolled("no-map", "map", found).0, None);
    let stick = json!({"type": "minecraft:set_item", "item": "minecraft:stick"});
    let removed =
        json!({"type": "minecraft:set_components", "components": {"!minecraft:map_id": {}}});
    let (removed, _) = rolled("map-removed", "map", json!([map, removed]));
    assert!(!has_pending_map(&removed.unwrap()));
    let (other, _) = rolled("map-item", "map", json!([map, stick]));
    assert!(has_pending_map(&other.unwrap()));
}
