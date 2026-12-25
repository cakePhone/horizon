//! `LevelChunk.setBlockState` drops the old block's entity with all that belongs to it: the next
//! block entity there starts with none of it.
use horizon_client::chunk::PendingContainerLoot;
use horizon_client::containers::{BlockEntity, ModBlockEntity};
use horizon_core::nbt::Tag;
use std::sync::Arc;

#[test]
#[ignore = "daily"]
fn a_command_leaves_nothing_of_a_replaced_mod_block_entity() {
    crate::game::native_entity_refs::tests::with_game(|game| {
        game.build_registries();
        game.set_allow_commands(true);
        game.world
            .chunks
            .insert((0, 0), Arc::new(horizon_client::chunk::Chunk::empty(0, 0)));
        for (x, command) in [
            (2, "setblock 2 200 4 barrel"),
            (4, "setblock 4 200 4 barrel strict"),
            (6, "fill 6 200 4 6 200 4 barrel"),
        ] {
            let key = (x, 200, 4);
            assert!(game.run_command(&format!("setblock {x} 200 4 stone")));
            let kept = Tag::compound([
                ("lock", Tag::compound([("count", Tag::Int(1))])),
                ("components", Tag::compound([("a:b", Tag::Int(1))])),
            ]);
            let entity = ModBlockEntity::new("a:cupboard".into(), Default::default());
            game.world
                .block_entities
                .insert(key, BlockEntity::Mod(Box::new(entity)));
            game.world.set_block_entity_metadata(key, &kept);
            game.world
                .set_block_name(key, Some(Tag::String("Cupboard".into())));
            game.world.with_chunk_extras(key, |extras| {
                extras.pending_loot.insert(
                    key,
                    PendingContainerLoot {
                        table: Tag::String("minecraft:chests/simple_dungeon".into()),
                        seed: Some(Tag::Long(42)),
                    },
                );
            });
            assert!(game.world.block_lock(key).is_some());
            assert!(game.run_command(command));
            assert!(matches!(
                game.world.block_entities.get(&key),
                Some(BlockEntity::Chest(_))
            ));
            assert_eq!(game.world.block_lock(key), None, "{command}: lock");
            assert_eq!(game.world.block_name(key), None, "{command}: name");
            assert!(
                game.world.block_entity_extras(key).source.is_none(),
                "{command}: components"
            );
            let data = game.block_entity_nbt([x, 200, 4]).unwrap();
            for field in ["LootTable", "LootTableSeed"] {
                assert_eq!(data.get(field), None, "{command}: {field}");
            }
        }
    });
}

/// `CopperChestBlock` keeps its block entity as it ages or is waxed, and with it the lock and the name.
#[test]
#[ignore = "daily"]
fn a_copper_chest_waxed_by_a_command_keeps_its_lock_and_name() {
    crate::game::native_entity_refs::tests::with_game(|game| {
        game.build_registries();
        game.set_allow_commands(true);
        game.world
            .chunks
            .insert((0, 0), Arc::new(horizon_client::chunk::Chunk::empty(0, 0)));
        let key = (2, 200, 4);
        assert!(game.run_command("setblock 2 200 4 copper_chest"));
        let kept = Tag::compound([("lock", Tag::compound([("count", Tag::Int(1))]))]);
        game.world.set_block_entity_metadata(key, &kept);
        game.world
            .set_block_name(key, Some(Tag::String("Vault".into())));
        let lock = game.world.block_lock(key).cloned();
        let name = game.world.block_name(key).cloned();
        assert!(lock.is_some() && name.is_some());
        assert!(game.run_command("setblock 2 200 4 waxed_copper_chest strict"));
        assert_eq!(game.world.block_lock(key), lock.as_ref());
        assert_eq!(game.world.block_name(key), name.as_ref());
    });
}

/// `CloneCommands` copies a block entity with `saveCustomOnly` and its components, also onto itself.
#[test]
#[ignore = "daily"]
fn a_cloned_mod_block_entity_brings_its_lock_and_components() {
    crate::game::native_entity_refs::tests::with_game(|game| {
        game.build_registries();
        game.set_allow_commands(true);
        game.world
            .chunks
            .insert((0, 0), Arc::new(horizon_client::chunk::Chunk::empty(0, 0)));
        let key = (2, 200, 4);
        assert!(game.run_command("setblock 2 200 4 stone"));
        let entity = ModBlockEntity::new("a:cupboard".into(), Default::default());
        game.world
            .block_entities
            .insert(key, BlockEntity::Mod(Box::new(entity)));
        let lock = Tag::compound([("count", Tag::Int(1))]);
        let components = Tag::compound([("a:b", Tag::Int(1))]);
        let kept = Tag::compound([("lock", lock.clone()), ("components", components.clone())]);
        game.world.set_block_entity_metadata(key, &kept);
        for (command, to) in [
            ("clone 2 200 4 2 200 4 2 200 4 replace force", key),
            ("clone 2 200 4 2 200 4 6 200 4", (6, 200, 4)),
        ] {
            assert!(game.run_command(command), "{command}");
            assert_eq!(game.world.block_lock(to), Some(&lock), "{command}");
            let source = game.world.block_entity_extras(to).source.unwrap();
            assert_eq!(source.get("components"), Some(&components), "{command}");
        }
    });
}
