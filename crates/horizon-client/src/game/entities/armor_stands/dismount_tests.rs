//! `LivingEntity.stopRiding` for an armor stand (#28273). The positions are what vanilla 26.4.1 reads for the
//! same commands (`tools/command_exec_groups/stand_dismount.py`).
use horizon_core::geometry::Vec3;

fn assert_at(at: Vec3, expected: [f64; 3], what: &str) {
    for (a, b) in [at.x, at.y, at.z].into_iter().zip(expected) {
        assert!(
            (a - b).abs() < 1.0e-9,
            "{what}: {at:?}, vanilla {expected:?}"
        );
    }
}

/// Seats a stand on `vehicle` at 8.5 200 8.5 above a stone floor, runs `leave`, and returns where it stands.
fn leaves(game: &mut crate::game::Game<'_>, vehicle: &str, leave: &str) -> Vec3 {
    for command in [
        "kill @e[type=!player]",
        "fill 0 199 0 15 199 15 stone",
        &format!("summon {vehicle} 8.5 200 8.5 {{NoAI:1b,Tags:[\"v\"]}}"),
        "summon armor_stand 4.5 200 8.5 {Tags:[\"s\"]}",
        "ride @e[tag=s,limit=1] mount @e[tag=v,limit=1]",
    ] {
        // Nothing to kill, or a floor that is there already, is no failure here.
        let ran = game.run_command(command);
        assert!(
            ran || command.starts_with("kill") || command.starts_with("fill"),
            "{command}"
        );
    }
    game.position_riders();
    assert!(game.run_command(leave), "{leave}");
    let stand = game
        .armor_stands
        .iter()
        .find(|stand| stand.position.y > 0.0)
        .unwrap();
    assert_eq!(stand.vehicle, None, "{vehicle}: {leave}");
    stand.position
}

#[test]
#[ignore = "daily"]
fn a_stand_gets_off_beside_its_vehicle() {
    let mut resources = None;
    let mut game = super::loaded_stand_game(&mut resources);
    assert!(game.run_command("difficulty easy"));
    let dismount = "ride @e[tag=s,limit=1] dismount";
    for (vehicle, expected) in [
        ("minecart", [8.5, 200.0, 7.5]),
        ("oak_boat", [8.5, 200.0, 9.722276800041072]),
        ("pig", [7.5, 200.0, 8.5]),
        ("horse", [7.551752812500126, 200.0, 8.5]),
        ("zombie", [8.5, 201.95000004768372, 8.5]),
        ("interaction", [8.5, 201.0, 8.5]),
    ] {
        let at = leaves(&mut game, vehicle, dismount);
        assert_at(at, expected, vehicle);
    }
}

#[test]
#[ignore = "daily"]
fn a_stand_leaves_a_removed_minecart_above_the_floor() {
    let mut resources = None;
    let mut game = super::loaded_stand_game(&mut resources);
    let at = leaves(&mut game, "minecart", "kill @e[tag=v,limit=1]");
    // The seat: a cart at 200, 0.1875 up to the stand.
    assert_at(at, [8.5, 200.1875, 8.5], "a removed minecart");
}

#[test]
#[ignore = "daily"]
fn a_mods_stop_riding_gets_a_stand_and_its_rider_off() {
    let mut resources = None;
    let mut game = super::loaded_stand_game(&mut resources);
    assert!(game.run_command("difficulty easy"));
    for command in [
        "summon minecart 8.5 200 8.5 {Tags:[\"v\"]}",
        "summon armor_stand 4.5 200 8.5 {Tags:[\"s\"]}",
        "summon pig 4.5 200 4.5 {NoAI:1b,Tags:[\"r\"]}",
        "ride @e[tag=s,limit=1] mount @e[tag=v,limit=1]",
        "ride @e[tag=r,limit=1] mount @e[tag=s,limit=1]",
    ] {
        assert!(game.run_command(command), "{command}");
    }
    game.run_command("fill 0 199 0 15 199 15 stone");
    game.position_riders();
    let id = game.armor_stands.iter().next().unwrap().id;
    let stand = game.entity(id).unwrap();
    assert!(game.entity_stop_riding(stand));
    assert!(!game.entity_stop_riding(stand), "it rides nothing now");
    let stand = game.armor_stands.iter().next().unwrap();
    assert_eq!(stand.vehicle, None);
    assert_at(stand.position, [8.5, 200.0, 7.5], "the stand");
    let pig = game.mobs.iter().next().unwrap().position;
    assert_eq!([pig.x, pig.z], [8.5, 7.5], "the pig on it");
}

/// `NewMinecartBehavior.getMotionDirection` is the cart's own facing: south at yaw 0, so its right is west.
#[test]
#[ignore = "daily"]
fn a_stand_gets_off_to_the_right_of_an_experimental_minecart() {
    let mut resources = None;
    let mut game = super::loaded_stand_game(&mut resources);
    game.level.enabled_features = vec![
        "minecraft:vanilla".to_owned(),
        "minecraft:minecart_improvements".to_owned(),
    ]
    .into();
    let at = leaves(&mut game, "minecart", "ride @e[tag=s,limit=1] dismount");
    assert_at(at, [7.5, 200.0, 8.5], "the experimental minecart");
}

/// Keeps every rider on, and notes who asked to get off what.
struct KeepOn(std::sync::Arc<std::sync::Mutex<Vec<[String; 2]>>>);

#[mod_api::__subscriptions]
impl mod_api::Hooks for KeepOn {
    fn entity_mount(
        &self,
        _: &mut dyn mod_api::ServerHost,
        event: &mut mod_api::EntityMountEvent<'_>,
    ) -> mod_api::Flow {
        if event.mounting {
            return mod_api::Flow::Continue;
        }
        let kinds = [event.kind.to_owned(), event.vehicle_kind.to_owned()];
        self.0.lock().unwrap().push(kinds);
        mod_api::Flow::Cancel
    }
}

/// NeoForge's `EntityMountEvent`: a mod that cancels it keeps the stand where it is.
#[test]
#[ignore = "daily"]
fn a_mod_can_keep_a_stand_on_its_vehicle() {
    let heard = std::sync::Arc::default();
    let keep = KeepOn(std::sync::Arc::clone(&heard));
    let mods: mod_api::Mods = vec![mod_api::ModEntry::new("keep_on", Box::new(keep))].into();
    mod_platform::testing::with_mods(mods, || {
        let mut resources = None;
        let mut game = super::loaded_stand_game(&mut resources);
        game.options.dedicated = Some(Vec::new());
        for command in [
            "summon minecart 8.5 200 8.5 {Tags:[\"v\"]}",
            "summon armor_stand 4.5 200 8.5 {Tags:[\"s\"]}",
            "ride @e[tag=s,limit=1] mount @e[tag=v,limit=1]",
        ] {
            assert!(game.run_command(command), "{command}");
        }
        game.position_riders();
        let read = |game: &crate::game::Game<'_>| {
            let stand = game.armor_stands.iter().next().unwrap();
            (stand.id, stand.vehicle, stand.position)
        };
        let before = read(&game);
        assert!(before.1.is_some());
        let stand = game.entity(before.0).unwrap();
        assert!(!game.entity_stop_riding(stand));
        assert_eq!(read(&game), before);
    });
    let heard = heard.lock().unwrap();
    assert_eq!(*heard, [["minecraft:armor_stand", "minecraft:minecart"]]);
}
