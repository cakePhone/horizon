//! `execute as`, `at`, `positioned as`, `rotated as`, `facing entity` and `on` with an entity of
//! another level than the source's (`ExecuteCommand`): a selector with no place in it finds the
//! entities of every loaded level, and each keeps its own position, rotation and level.
use crate::game::Dim;
use crate::game::native_entity_refs::tests::with_game;

/// A cow in the Nether, named from the Overworld. Each row runs its command, then its test.
#[test]
#[ignore = "daily"]
fn an_execute_runs_for_an_entity_of_another_level() {
    const COW: &str = "summon cow 3.5 70 -2.5 {Tags:[\"far\"],NoAI:1b,NoGravity:1b,Rotation:[90f,0f],Passengers:[{id:\"minecraft:armor_stand\",Tags:[\"rider\"]}]}";
    // A tag the command gives the cow, or a marker it leaves in the Overworld.
    let rows = [
        (
            "execute as @e[tag=far] run tag @s add named",
            "execute if entity @e[tag=far,tag=named]",
        ),
        (
            "execute as @e[tag=far] if entity @s[type=cow] run tag @s add tested",
            "execute if entity @e[tag=far,tag=tested]",
        ),
        (
            "execute as @e[tag=far] at @s run tag @e[tag=far,distance=..1] add stood",
            "execute if entity @e[tag=far,tag=stood]",
        ),
        (
            "execute at @e[tag=far] run tag @e[tag=far,distance=..1] add placed",
            "execute if entity @e[tag=far,tag=placed]",
        ),
        (
            "tag @e[tag=far] add aimed",
            "execute if entity @e[tag=far,tag=aimed]",
        ),
        (
            "execute as @e[tag=far] run data modify entity @s CustomName set value \"Bess\"",
            "execute if entity @e[tag=far,name=Bess]",
        ),
        (
            "execute as @e[tag=far] run data modify storage far:test pos set from entity @s Pos",
            "execute if data storage far:test pos[1]",
        ),
        (
            "execute as @e[tag=far] on passengers run tag @s add rode",
            "execute if entity @e[tag=rider,tag=rode]",
        ),
        (
            "execute positioned as @e[tag=far] run summon marker ~ ~ ~ {Tags:[\"as\"]}",
            "execute positioned 3.5 70 -2.5 if entity @e[tag=as,distance=..0.1]",
        ),
        (
            "execute rotated as @e[tag=far] positioned 8 80 8 positioned ^ ^ ^5 run summon marker ~ ~ ~ {Tags:[\"turned\"]}",
            "execute positioned 3 80 8 if entity @e[tag=turned,distance=..0.1]",
        ),
        (
            "execute positioned 8.5 70 -2.5 facing entity @e[tag=far] feet positioned ^ ^ ^2 run summon marker ~ ~ ~ {Tags:[\"faced\"]}",
            "execute positioned 6.5 70 -2.5 if entity @e[tag=faced,distance=..0.1]",
        ),
        (
            "execute at @e[tag=far] at @e[tag=far] run tp @e[tag=goer] ~ ~ ~1",
            "execute in the_nether positioned 3.5 70 -1.5 if entity @e[tag=goer,distance=..0.1]",
        ),
        // A cow's eyes are 1.3 above its feet, and the marker stays in the Overworld.
        (
            "execute as @e[tag=far] positioned as @s anchored eyes run summon marker ^ ^ ^ {Tags:[\"eyes\"]}",
            "execute positioned 3.5 71.3 -2.5 if entity @e[tag=eyes,distance=..0.1]",
        ),
        (
            "execute as @e[tag=far] positioned 8.5 70 -2.5 anchored eyes facing 8.5 71.3 5 run summon marker ^ ^ ^2 {Tags:[\"level\"]}",
            "execute positioned 8.5 71.3 -0.5 if entity @e[tag=level,distance=..0.1]",
        ),
    ];
    with_game(|game| {
        game.native_lifecycle.world_open_ready().unwrap();
        game.build_registries();
        game.set_allow_commands(true);
        game.enter_level(Dim::Nether).unwrap();
        assert!(game.run_command(COW));
        game.enter_level(Dim::Overworld).unwrap();
        game.lan_assign_ids();
        assert!(game.run_command("summon armor_stand 8.5 80 8.5 {Tags:[\"goer\"],NoGravity:1b}"));
        assert!(game.run_command("execute if entity @e[tag=far]"));
        assert!(!game.run_command("execute if entity @e[tag=far,distance=0..]"));
        let missed: Vec<_> = rows
            .into_iter()
            .filter(|(command, test)| {
                game.run_command(command);
                !game.run_command(test)
            })
            .map(|(command, _)| command)
            .collect();
        assert!(missed.is_empty(), "did nothing:\n{}", missed.join("\n"));
        assert_eq!(game.dim, Dim::Overworld);
    });
}
