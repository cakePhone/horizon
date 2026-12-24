//! What a damage hook writes through `HitHost` reaches the world: on a canceled hit, on a hit
//! on a server player, and on players who are not the one being hurt.
#![cfg(test)]
use super::Game;
use super::native_entity_refs::tests::with_game;
use super::native_item_places::tests::open_to_lan;
use super::native_sound_refs::tests::guest;
use horizon_client::lan::Out;
use horizon_client::mobs::Mob;
use horizon_client::motion::PlayerMotion;
use horizon_core::geometry::Vec3;
use horizon_protocol::packets::play::Clientbound as C;
use mod_api::{
    ActiveEffect, EntityRef, Flow, Hooks, LevelRandomHost, LivingIncomingDamageEvent,
    LivingKnockbackEvent, LivingRef, ModEntry, SoundSource, WorldEpoch,
};
use std::sync::mpsc::Receiver;

const MOB: u32 = 101;
const GUEST: u32 = 21;
const AT: [f64; 3] = [1.5, 64.0, 1.5];

/// Pushes the victim up, throws the attacker back, gives both a hidden effect and plays a
/// sound; then cancels the hit, or lets it land.
struct Writer {
    cancel: bool,
}

#[mod_api::__subscriptions]
impl Hooks for Writer {
    fn living_incoming_damage(
        &self,
        level: &mut dyn LevelRandomHost,
        _: &mut LivingIncomingDamageEvent<'_>,
    ) -> Flow {
        let hit = level.hit().expect("the hit host is lent");
        let victim = hit.victim().expect("victim").entity();
        let causing = hit.causing().expect("attacker").entity();
        let effect = ActiveEffect::from(mod_api::__private::built::ActiveEffect {
            id: mod_api::__private::effect_key("minecraft:speed").unwrap(),
            duration: 40,
            amplifier: 1,
            ambient: false,
            visible: false,
            show_icon: false,
        });
        let host = level.hit_mut().expect("writable hit host");
        let stale = EntityRef::new(WorldEpoch::new(victim.epoch().get() + 1), victim.id());
        assert!(!host.entity_push(stale, [0.0, 9.0, 0.0]));
        assert!(!host.entity_push(victim, [0.0, f64::NAN, 0.0]));
        assert!(!host.level_play_sound("No sound", AT, SoundSource::Players, 1.0, 1.0));
        assert!(host.entity_push(victim, [0.0, 0.75, 0.0]));
        assert!(host.entity_set_velocity(causing, [0.0, 0.5, -1.0]));
        assert!(host.living_add_effect(LivingRef::new(victim), &effect));
        assert!(host.living_add_effect(LivingRef::new(causing), &effect));
        assert!(host.level_play_sound(
            "minecraft:entity.player.burp",
            AT,
            SoundSource::Players,
            1.0,
            1.0
        ));
        if self.cancel {
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }
    fn living_knockback(
        &self,
        level: &mut dyn LevelRandomHost,
        _: &mut LivingKnockbackEvent<'_>,
    ) -> Flow {
        assert!(level.hit().is_some());
        assert!(level.hit_mut().is_none(), "nothing takes a write made here");
        Flow::Continue
    }
}

/// A server with one cow and one player next to each other, and `Writer` listening.
fn with_hit(cancel: bool, test: impl FnOnce(&mut Game<'_>, &Receiver<Out>)) {
    let mods = vec![ModEntry::new("hit-writes", Box::new(Writer { cancel }))].into();
    mod_platform::testing::with_mods(mods, || {
        crate::game::api_values::register_game_keys(std::iter::empty());
        with_game(|game| {
            open_to_lan(game);
            game.build_registries();
            // On Peaceful a mob's hit on a player is zeroed before any hook hears it.
            game.world.health_rules.difficulty = horizon_world::food::Difficulty::Normal;
            let (mut player, rx) = guest(GUEST, 21, AT);
            player.loaded = true;
            player.load_timeout = 0;
            player.health = 20.0;
            let [x, y, z] = AT;
            player.motion = Some(Box::new(
                PlayerMotion::new(game.motion, Vec3::new(x, y, z)).unwrap(),
            ));
            game.lan.as_mut().unwrap().hub.guests.push(player);
            let kind = game.res.mob_types().get("minecraft:cow").unwrap().clone();
            game.mobs
                .push(Mob::new(MOB, kind, Vec3::new(2.5, 64.0, 1.5), 0.0));
            test(game, &rx);
        });
    });
}

/// Runs what the hit left for the mob tick's event pass, then sends the queued sounds.
fn settle(game: &mut Game<'_>) {
    let events = std::mem::take(&mut game.mobs[0].outbox);
    game.handle_mob_events(events).unwrap();
    game.flush_native_sounds();
}

fn sent(rx: &Receiver<Out>) -> Vec<C> {
    rx.try_iter()
        .flat_map(|out| match out {
            Out::Packet(body) => vec![body],
            Out::Packets(bodies) => bodies,
            Out::Disconnect(_) => panic!("unexpected disconnect"),
        })
        .filter_map(|body| {
            let mut reader = horizon_protocol::buf::Reader::new(&body);
            let id = reader.varint().ok()?;
            C::decode(id, reader.rest()).ok()
        })
        .collect()
}

fn sounds(packets: &[C]) -> usize {
    packets.iter().filter(|p| matches!(p, C::Sound(_))).count()
}

fn hidden_speed(game: &Game<'_>) -> (bool, bool) {
    let guest = &game.lan.as_ref().unwrap().hub.guests[0];
    (
        game.mobs[0]
            .extra
            .effects
            .iter()
            .any(|e| e.id.ends_with("speed") && e.amplifier == 1 && !e.show_icon),
        guest
            .effects
            .list
            .iter()
            .any(|e| e.id.ends_with("speed") && e.amplifier == 1 && !e.visible && !e.show_icon),
    )
}

fn hurt_cow_by_player(cancel: bool) {
    with_hit(cancel, |game, rx| {
        let (cow, player) = (game.entity(MOB).unwrap(), game.entity(GUEST).unwrap());
        // A player's blow lands in the player's own turn, where the game knows the attacker.
        game.for_player(super::commands::Target::Guest(GUEST), |game| {
            cow.hurt(
                game,
                "minecraft:player_attack",
                4.0,
                Some(player),
                Some(player),
            );
            settle(game);
        });
        assert_eq!(
            game.mobs[0].health < 10.0,
            !cancel,
            "whether the hit landed"
        );
        assert!(game.mobs[0].velocity.y >= 0.75, "the cow is pushed up");
        assert_eq!(hidden_speed(game), (true, true), "both get the effect");
        let packets = sent(rx);
        let told: Vec<_> = packets
            .iter()
            .filter_map(|p| match p {
                C::SetEntityMotion(m) if m.id == GUEST as i32 => Some(m.velocity),
                _ => None,
            })
            .collect();
        // The packet carries a low-precision velocity (`LpVec3`, 15 bits an axis).
        assert!(
            told.iter().any(|v| {
                v.iter()
                    .zip([0.0, 0.5, -1.0])
                    .all(|(got, want)| (got - want).abs() < 1.0e-4)
            }),
            "the attacking player's client is told its velocity: {told:?}"
        );
        assert_eq!(
            sounds(&packets),
            1,
            "the player hears the hook's sound once"
        );
    });
}

/// A dodge: the hook cancels the hit and its writes still happen.
#[test]
#[ignore = "daily"]
fn a_canceled_hit_keeps_what_its_hook_wrote() {
    hurt_cow_by_player(true);
}

/// A hit that lands writes to a player who is not the acting one.
#[test]
#[ignore = "daily"]
fn a_landed_hits_writes_reach_the_attacking_player() {
    hurt_cow_by_player(false);
}

fn hurt_player_by_cow(cancel: bool) {
    with_hit(cancel, |game, rx| {
        let (cow, player) = (game.entity(MOB).unwrap(), game.entity(GUEST).unwrap());
        player.hurt(game, "minecraft:mob_attack", 4.0, Some(cow), Some(cow));
        settle(game);
        let guest = &game.lan.as_ref().unwrap().hub.guests[0];
        let motion = guest.motion.as_ref().unwrap();
        assert_eq!(
            motion.health.health() < 20.0,
            !cancel,
            "whether the hit landed"
        );
        assert!(motion.velocity.y >= 0.75, "the player is pushed up");
        assert_eq!(game.mobs[0].velocity.z, -1.0, "the cow is thrown back");
        assert_eq!(hidden_speed(game), (true, true), "both get the effect");
        assert_eq!(
            sounds(&sent(rx)),
            1,
            "the hurt player hears the hook's sound once"
        );
    });
}

/// A hit on a server player runs in stages, each on a level of its own: what the incoming hook
/// wrote in the first is not lost.
#[test]
#[ignore = "daily"]
fn a_hit_on_a_player_applies_what_its_incoming_hook_wrote() {
    hurt_player_by_cow(false);
}

/// The same when the hook refuses the hit.
#[test]
#[ignore = "daily"]
fn a_canceled_hit_on_a_player_applies_what_its_hook_wrote() {
    hurt_player_by_cow(true);
}
