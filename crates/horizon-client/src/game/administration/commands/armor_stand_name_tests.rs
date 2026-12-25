//! The name of an armor stand, as commands and the save see it.
use super::*;
use horizon_client::{chunk::Chunk, items::ItemStack, motion::PlayerMotion};
use horizon_core::{geometry::Vec3, nbt::Tag};
use std::sync::Arc;

/// `NameTagItem.interactLivingEntity` calls `Entity.setCustomName`: `@e[name=]`
/// finds the new name only, and the save writes a plain name as a string. On
/// the vanilla server, `execute if entity` counts 1 for the new name and fails
/// for the old one, and `CustomName` is `"fz"`.
#[test]
#[ignore = "daily"]
fn a_name_tag_renames_a_summoned_stand_for_commands_and_the_save() {
    crate::game::native_entity_refs::tests::with_game(|game| {
        game.world
            .chunks
            .insert((0, 0), Arc::new(Chunk::empty(0, 0)));
        game.player = Some(PlayerMotion::new(game.motion, Vec3::new(0.5, 64.0, 0.5)).unwrap());
        game.build_registries();
        game.set_allow_commands(true);
        let summon = r#"summon minecraft:armor_stand 2.5 64 2.5 {CustomName:"old"}"#;
        assert!(game.run_command(summon));
        let mut tag = ItemStack::new("minecraft:name_tag", 1);
        tag.data_mut().custom_name = Some(Tag::String("fz".into()));
        assert!(game.armor_stands[0].name_with_tag(&tag));
        assert!(game.run_command("execute if entity @e[name=fz]"));
        assert!(!game.run_command("execute if entity @e[name=old]"));
        let id = game.armor_stands[0].id;
        assert_eq!(game.target_name(Target::Stand(id)).plain(), "fz");
        let raw = game.persist_raw(id).cloned();
        let saved = horizon_client::entity_nbt::armor_stand_to_nbt(
            &game.armor_stands[0],
            [0, 0, 0, 1],
            raw.as_ref(),
        );
        assert_eq!(saved.get("CustomName"), Some(&Tag::String("fz".into())));
        // A loaded name keeps its literal `§`: `Component.getString` returns it.
        let summon = r#"summon minecraft:armor_stand 3.5 64 2.5 {CustomName:"§6Hello"}"#;
        assert!(game.run_command(summon));
        assert!(game.run_command(r#"execute if entity @e[name="§6Hello"]"#));
        assert!(!game.run_command("execute if entity @e[name=Hello]"));
    });
}
