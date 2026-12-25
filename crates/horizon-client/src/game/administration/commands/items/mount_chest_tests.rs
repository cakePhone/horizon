//! `/item` on a donkey's, mule's or llama's chest: `AbstractChestedHorse.getSlot`
//! and `AbstractHorse.getSlot`.
use super::*;
use horizon_client::mobs::Mob;
use horizon_core::geometry::Vec3;

#[test]
fn horse_slot_names_reach_the_chest_and_the_slots_the_inventory_has() {
    // A donkey's 15 slots, a strength 1 llama's 3, none without a chest.
    assert_eq!(mount_slots("horse.0", 15), (false, vec![0]));
    assert_eq!(mount_slots("horse.14", 15), (false, vec![14]));
    assert_eq!(mount_slots("horse.*", 15), (false, (0..15).collect()));
    assert_eq!(mount_slots("horse.*", 3), (false, vec![0, 1, 2]));
    assert_eq!(mount_slots("horse.3", 3), (false, vec![]));
    assert_eq!(mount_slots("horse.0", 0), (false, vec![]));
    // The chest itself is there to put on before the mount has one.
    assert_eq!(mount_slots("horse.chest", 0), (true, vec![]));
    // `getSlot` gets a number: the names that share one reach the same slot.
    assert_eq!(mount_slots("player.cursor", 15), (true, vec![]));
    assert_eq!(mount_slots("player.crafting.3", 15), (false, vec![3]));
    // The equipment and container names are other slots.
    for name in ["armor.body", "saddle", "container.0", "weapon.mainhand"] {
        assert_eq!(mount_slots(name, 15), (false, vec![]), "{name}");
    }
}

#[test]
#[ignore = "daily"]
fn item_commands_put_a_chest_on_a_donkey_fill_it_and_take_it_off() {
    let mut resources = None;
    let mut game = crate::game::game_tests::tests::server_game(&mut resources);
    game.build_registries();
    game.set_allow_commands(true);
    let feet = Vec3::new(4.5, 64.0, 4.5);
    game.player = Some(horizon_client::motion::PlayerMotion::new(game.motion, feet).unwrap());
    let kind = game
        .res
        .mob_types()
        .get("minecraft:donkey")
        .unwrap()
        .clone();
    let mut donkey = Mob::new(40, kind, feet, 0.0);
    donkey.extra.tame = true;
    game.mobs.push(donkey);
    let run = |game: &mut Game<'_>, slot: &str, item: &str| {
        game.run_command(&format!(
            "item replace entity @e[type=donkey] {slot} with {item}"
        ))
    };
    assert!(
        !run(&mut game, "horse.0", "diamond 5"),
        "no chest, no slots"
    );
    assert!(!run(&mut game, "horse.chest", "stone"), "only a chest fits");
    assert!(!game.mobs[0].extra.chested);
    assert!(run(&mut game, "horse.chest", "chest"));
    assert!(game.mobs[0].extra.chested);

    // With the menu open, the write must survive closing it.
    game.open_mount_menu(0);
    assert!(run(&mut game, "horse.14", "diamond 5"));
    game.mount_closed();
    let last = game.mobs[0].extra.items[14].as_ref().unwrap();
    assert_eq!((&*last.item, last.count), ("minecraft:diamond", 5));

    assert!(run(&mut game, "horse.chest", "air"));
    assert!(!game.mobs[0].extra.chested);
    assert!(run(&mut game, "horse.chest", "chest"));
    assert!(
        game.mobs[0].extra.items.iter().all(Option::is_none),
        "the old contents went with the old chest"
    );
}

/// `LootCommand.setSlots` counts slot ids on: 499 is the chest, 500 its first slot.
#[test]
#[ignore = "daily"]
fn counted_loot_goes_on_from_the_chest_into_its_slots() {
    crate::game::native_guest_turn_tests::with_guests(|game| {
        donkey(game, false);
        game.build_registries();
        game.set_allow_commands(true);
        assert!(game.run_command(
            r#"loot replace entity @e[type=donkey] horse.chest 2 loot {"pools":[{"rolls":1,"entries":[{"type":"minecraft:item","name":"minecraft:chest"}]},{"rolls":1,"entries":[{"type":"minecraft:item","name":"minecraft:diamond"}]}]}"#
        ));
        assert!(game.mobs[0].extra.chested);
        let first = game.mobs[0].extra.items[0].as_ref().unwrap();
        assert_eq!(&*first.item, "minecraft:diamond");
    });
}

/// The host's menu is put aside while a guest acts: closing it afterwards must
/// not put the old cargo back over the guest's write.
#[test]
#[ignore = "daily"]
fn a_guests_write_survives_the_hosts_open_menu() {
    crate::game::native_guest_turn_tests::with_guests(|game| {
        donkey(game, true);
        game.open_mount_menu(0);
        let written = game.for_player(Target::Guest(12), |g| {
            g.slot_set(
                &Slot::Mount(40, 0),
                Some(ItemStack::new("minecraft:diamond", 5)),
            )
        });
        assert_eq!(written, Some(true));
        game.mount_closed();
        let first = game.mobs[0].extra.items[0].as_ref().unwrap();
        assert_eq!((&*first.item, first.count), ("minecraft:diamond", 5));
    });
}

fn donkey(game: &mut Game<'_>, chested: bool) {
    let kind = game
        .res
        .mob_types()
        .get("minecraft:donkey")
        .unwrap()
        .clone();
    let mut donkey = Mob::new(40, kind, Vec3::new(3.0, 64.0, 6.0), 0.0);
    donkey.extra.tame = true;
    donkey.extra.chested = chested;
    game.mobs.push(donkey);
}
