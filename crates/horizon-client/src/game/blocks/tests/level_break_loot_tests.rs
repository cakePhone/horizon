//! `Block.dropResources` hands the block entity to the loot table whoever
//! breaks the block: a player, a command, a piston.
use super::*;
use horizon_core::nbt::Tag;
use horizon_core::position::ChunkPos;
use std::sync::Arc;

const TABLE: &str = r#"{"type":"minecraft:block","pools":[{"rolls":1,"entries":[{
    "type":"minecraft:item","name":"minecraft:barrel","modifier":{
        "type":"minecraft:copy_components","source":"block_entity",
        "include":["minecraft:custom_data"]}}]}]}"#;

const BIN: &str = "level_break_probe:bin";

/// A block entity that saves nothing and adds one component to what it collects.
struct Bin;

#[mod_api::horizon_part]
impl mod_api::BlockPart for Bin {}

#[mod_api::horizon_part]
impl mod_api::BlockEntityPart for Bin {
    fn block_entity(
        &self,
        _: mod_api::LevelSide<'_>,
        _: &mut mod_api::BlockEntityEvent<'_>,
    ) -> Option<horizon_core::nbt::Compound> {
        Some(horizon_core::nbt::Compound::new())
    }
    fn block_entity_collect_components(
        &self,
        _: &mut mod_api::BlockEntityCollectComponentsEvent<'_>,
    ) -> Option<horizon_core::nbt::Compound> {
        let kept = Tag::compound([("kept", Tag::Int(3))]);
        Some([("minecraft:custom_data".into(), kept)].into())
    }
}

struct Probe;

#[mod_api::__subscriptions]
impl mod_api::Hooks for Probe {
    fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
        let kind = r.block_entity_type("bin").blocks(&[BIN]).build();
        r.block_entity_part(&kind, Bin).unwrap();
    }
    fn blocks(&self, _: &mod_api::RegistrationContext, event: &mut mod_api::BlocksEvent<'_>) {
        event
            .blocks
            .push(mod_api::Block::new(BIN, "minecraft:stone"));
    }
}

/// `BlockEntity.collectImplicitComponents` joins the components a table copies, whoever breaks
/// the block.
#[test]
#[ignore = "daily"]
fn a_level_break_copies_what_a_mods_block_entity_adds() {
    use crate::game::native_entity_refs::tests::{run_fresh_cases, with_game_at};
    if run_fresh_cases(
        "game::spill::level_break_loot_tests::a_level_break_copies_what_a_mods_block_entity_adds",
        "HORIZON_LEVEL_BREAK_COMPONENTS_CHILD",
        &["game"],
    ) {
        return;
    }
    let mods: mod_api::Mods =
        vec![mod_api::ModEntry::new("level_break_probe", Box::new(Probe))].into();
    mod_platform::__private::install(mods.clone());
    crate::game::api_values::install_parts(&mods).unwrap();
    let base = std::path::PathBuf::from(std::env::var_os("HORIZON_TEST_RESOURCES").unwrap());
    let root = crate::game::mods::content_root(&base, &Default::default())
        .unwrap()
        .prepared()
        .to_path_buf();
    with_game_at(root, |game| {
        let files = [(
            format!("loot_table/{}", BIN.replace(':', ":blocks/")),
            vec![TABLE.as_bytes().to_vec()],
        )];
        let loot = horizon_world::loot::LootData::load(
            &game.options.resources,
            &horizon_world::loot::PackOverlay {
                files: &files,
                ..horizon_world::loot::PackOverlay::NONE
            },
            game.res.item_defaults(),
        )
        .unwrap();
        let mut items = game.items().clone();
        items.set_loot_tables(loot.tables().clone());
        game.server_items = Some(Arc::new(items));
        game.build_registries();
        game.set_allow_commands(true);
        game.world
            .chunks
            .insert((0, 0), Arc::new(horizon_client::chunk::Chunk::empty(0, 0)));
        game.block_ticks
            .add_empty_chunk(ChunkPos::new(0, 0))
            .unwrap();
        assert!(game.run_command(&format!("setblock 4 200 4 {BIN}")));
        let pos = BlockPos::new(4, 200, 4);
        let state = game.world.block(4, 200, 4);
        let asked = game.with_level(|_, level, _| level.block_drops_of(pos, state, None, None));
        assert!(game.run_command("setblock 4 200 4 air destroy"));
        let kept = |stack: &ItemStack| {
            let saved = horizon_client::save::item_to_nbt(stack);
            let data = saved.get("components")?.get("minecraft:custom_data")?;
            data.get("kept").cloned()
        };
        let dropped: Vec<_> = game.dropped.iter().map(|d| kept(&d.stack)).collect();
        assert_eq!(dropped, [Some(Tag::Int(3))], "/setblock destroy");
        let asked: Vec<_> = asked.iter().map(kept).collect();
        assert_eq!(asked, [Some(Tag::Int(3))], "Block.getDrops");
    });
}

#[test]
#[ignore = "daily"]
fn a_level_break_copies_the_block_entity_as_a_player_break_does() {
    crate::game::native_entity_refs::tests::with_game(|game| {
        game.build_registries();
        game.set_allow_commands(true);
        game.world
            .chunks
            .insert((0, 0), Arc::new(horizon_client::chunk::Chunk::empty(0, 0)));
        game.block_ticks
            .add_empty_chunk(ChunkPos::new(0, 0))
            .unwrap();
        game.world_root =
            std::env::temp_dir().join(format!("horizon-level-break-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&game.world_root);
        let pack = game.world_root.join("datapacks/copies");
        let tables = pack.join("data/minecraft/loot_table/blocks");
        std::fs::create_dir_all(&tables).unwrap();
        std::fs::write(
            pack.join("pack.mcmeta"),
            r#"{"pack":{"description":"copies"}}"#,
        )
        .unwrap();
        std::fs::write(tables.join("barrel.json"), TABLE).unwrap();
        std::fs::write(
            game.world_root.join("datapacks.json"),
            r#"{"enabled":["vanilla","file/copies"],"disabled":[]}"#,
        )
        .unwrap();
        let stack = game.reload_datapacks(false, &[]).unwrap();
        game.world_tables = game
            .stage_world_tables(&stack, false, &game.options.resources.clone())
            .unwrap()
            .0;
        game.ensure_datapacks();
        let barrel = |kept: &str| {
            format!("barrel{{components:{{\"minecraft:custom_data\":{{kept:{kept}}}}}}}")
        };
        assert!(game.run_command(&format!("setblock 4 200 4 {}", barrel("1"))));
        assert!(game.run_command("setblock 4 200 4 air destroy"));
        assert!(game.run_command(&format!("setblock 8 200 4 {}", barrel("2"))));
        let pos = BlockPos::new(8, 200, 4);
        let state = game.world.block(8, 200, 4);
        let asked = game.with_level(|_, level, _| level.block_drops_of(pos, state, None, None));
        let kept = |stack: &ItemStack| {
            let saved = horizon_client::save::item_to_nbt(stack);
            let data = saved.get("components")?.get("minecraft:custom_data")?;
            data.get("kept").cloned()
        };
        let dropped: Vec<_> = game.dropped.iter().map(|d| kept(&d.stack)).collect();
        assert_eq!(dropped, [Some(Tag::Int(1))], "/setblock destroy");
        let asked: Vec<_> = asked.iter().map(kept).collect();
        assert_eq!(asked, [Some(Tag::Int(2))], "Block.getDrops");
        std::fs::remove_dir_all(&game.world_root).unwrap();
    });
}
