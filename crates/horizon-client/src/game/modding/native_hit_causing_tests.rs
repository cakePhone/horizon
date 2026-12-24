//! `HitHost::causing` names the player behind a hit at the sites that build their level with
//! `damage_level_of!`: on a mob, in that player's turn and outside it, and on a guest, who is
//! hurt in their own turn.
#![cfg(test)]
use super::Game;
use super::native_entity_refs::tests::with_game;
use super::native_item_places::tests::open_to_lan;
use super::native_sound_refs::tests::guest;
use super::{
    dragon::FightWho,
    potions::{PotionOwner, Victim},
};
use horizon_client::health::Attack;
use horizon_client::items::ItemStack;
use horizon_client::mobs::{Mob, Who};
use horizon_client::motion::PlayerMotion;
use horizon_client::text::Text;
use horizon_core::geometry::Vec3;
use mod_api::{Flow, Hooks, LevelRandomHost, LivingIncomingDamageEvent, ModEntry};
use std::sync::{Arc, Mutex};

const VICTIM: u32 = 101;
const GUEST: u32 = 21;
/// Another guest, whom the first one or the host hurts.
const OTHER: u32 = 22;
/// The host's entity id and health.
const HOST: (u32, f32) = (7, 17.0);
const AT: [f64; 3] = [1.5, 64.0, 1.5];

/// A hit as its listener saw it.
#[derive(Clone)]
struct Heard {
    entity: i32,
    /// The entity id of its source's direct entity.
    direct: i32,
    /// The id and the health of the causing entity.
    causing: Option<(u32, f32)>,
}

struct Listener(Arc<Mutex<Vec<Heard>>>);

#[mod_api::__subscriptions]
impl Hooks for Listener {
    fn living_incoming_damage(
        &self,
        level: &mut dyn LevelRandomHost,
        event: &mut LivingIncomingDamageEvent<'_>,
    ) -> Flow {
        let hit = level.hit().expect("the hit host is lent");
        let causing = hit
            .causing()
            .map(|by| (by.entity().id(), by.health().unwrap()));
        self.0.lock().unwrap().push(Heard {
            entity: event.entity,
            direct: event.source.direct,
            causing,
        });
        Flow::Continue
    }
}

/// The causing entities the listener saw while `hit` hurt a cow or a guest, beside a guest at 13
/// health.
fn seen_by(hit: impl FnOnce(&mut Game<'_>)) -> Vec<Option<(u32, f32)>> {
    heard_by(hit)
        .into_iter()
        .map(|heard| heard.causing)
        .collect()
}

fn heard_by(hit: impl FnOnce(&mut Game<'_>)) -> Vec<Heard> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mods = vec![ModEntry::new(
        "hit-causing",
        Box::new(Listener(seen.clone())),
    )]
    .into();
    mod_platform::testing::with_mods(mods, || {
        crate::game::api_values::register_game_keys(std::iter::empty());
        with_game(|game| {
            open_to_lan(game);
            game.build_registries();
            let body = |game: &Game<'_>, health| {
                let [x, y, z] = AT;
                let mut motion = PlayerMotion::new(game.motion, Vec3::new(x, y, z)).unwrap();
                motion.set_health(health, false).unwrap();
                motion
            };
            let mut host = body(game, HOST.1);
            host.entity_id = HOST.0 as i32;
            // Only the others are hurt here.
            host.invulnerable = true;
            game.player = Some(host);
            // As joining does: a handle to the host finds them.
            game.bind_local_player_residency();
            let mut kept = Vec::new();
            for (conn, health) in [(GUEST, 13.0), (OTHER, 19.0)] {
                let (mut player, rx) = guest(conn, u128::from(conn), AT);
                kept.push(rx);
                player.loaded = true;
                player.load_timeout = 0;
                player.motion = Some(Box::new(body(game, health)));
                player.health = health;
                game.lan.as_mut().unwrap().hub.guests.push(player);
            }
            let kind = game.res.mob_types().get("minecraft:cow").unwrap().clone();
            game.mobs
                .push(Mob::new(VICTIM, kind, Vec3::new(2.5, 64.0, 1.5), 0.0));
            hit(game);
        });
    });
    let seen = seen.lock().unwrap();
    seen.clone()
}

fn hurt(game: &mut Game<'_>, by: Option<u32>) {
    let cow = game.entity(VICTIM).unwrap();
    let by = by.map(|id| game.entity(id).unwrap());
    let kind = if by.is_some() {
        "minecraft:player_attack"
    } else {
        "minecraft:generic"
    };
    assert_eq!(cow.hurt(game, kind, 4.0, by, by), Some(true), "it lands");
}

#[test]
#[ignore = "daily"]
fn a_guests_hit_in_their_turn_lends_the_guest() {
    let seen = seen_by(|game| {
        game.for_player(super::commands::Target::Guest(GUEST), |game| {
            hurt(game, Some(GUEST));
        });
    });
    assert_eq!(seen, [Some((GUEST, 13.0))]);
}

#[test]
#[ignore = "daily"]
fn a_guests_hit_outside_their_turn_lends_the_guest() {
    assert_eq!(
        seen_by(|game| hurt(game, Some(GUEST))),
        [Some((GUEST, 13.0))]
    );
}

#[test]
#[ignore = "daily"]
fn a_hit_nobody_caused_lends_nobody() {
    assert_eq!(seen_by(|game| hurt(game, None)), [None]);
}

/// The harming cloud of `owner` (the host for None) on `victim`.
fn cloud(game: &mut Game<'_>, owner: Option<u32>, victim: Victim) {
    game.cloud_affect(
        victim,
        &[("instant_damage", 1, 0)],
        (&[], &[], 1.0),
        AT,
        &Text::literal("cloud"),
        (Some(Who::Player), owner),
    );
}

#[test]
#[ignore = "daily"]
fn a_players_cloud_lends_them_to_a_hit_on_a_mob() {
    assert_eq!(
        seen_by(|game| cloud(game, Some(GUEST), Victim::Mob(VICTIM))),
        [Some((GUEST, 13.0))]
    );
    assert_eq!(
        seen_by(|game| cloud(game, None, Victim::Mob(VICTIM))),
        [Some(HOST)]
    );
}

#[test]
#[ignore = "daily"]
fn a_players_cloud_lends_them_to_a_hit_on_a_guest() {
    let other = Victim::Player(FightWho::Guest(OTHER));
    assert_eq!(
        seen_by(|game| cloud(game, Some(GUEST), other)),
        [Some((GUEST, 13.0))]
    );
    assert_eq!(seen_by(|game| cloud(game, None, other)), [Some(HOST)]);
}

/// A harming potion the player `owner` (the host for None) threw beside the guests. `projectile_hit`
/// lets it land in its thrower's attack; one that ends its flight in its own tick has none.
fn splash(game: &mut Game<'_>, owner: Option<u32>, in_attack: bool) {
    game.mobs.clear();
    let thrower = game.potion_owner(Some(Who::Player), owner);
    let attack = if in_attack {
        game.attack_of(owner.unwrap_or(HOST.0) as i32)
    } else {
        Attack::default()
    };
    game.with_attack(attack, |game| land(game, &thrower));
}

fn land(game: &mut Game<'_>, thrower: &PotionOwner) {
    let mut potion = ItemStack::new("minecraft:splash_potion", 1);
    potion.data_mut().potion = Some("minecraft:harming".into());
    let [x, y, z] = AT;
    let at = Vec3::new(x, y, z);
    game.splash(&potion, at, None, None, 3, thrower, true, Vec3::ZERO);
}

#[test]
#[ignore = "daily"]
fn a_players_splash_potion_lends_them_to_a_hit_on_a_guest() {
    for in_attack in [true, false] {
        assert_eq!(
            seen_by(|game| splash(game, None, in_attack)),
            [Some(HOST), Some(HOST)]
        );
        // Its own thrower is hurt too, first.
        let seen = seen_by(|game| splash(game, Some(GUEST), in_attack));
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[1], Some((GUEST, 7.0)));
    }
}

#[test]
#[ignore = "daily"]
fn a_potion_nobody_threw_is_still_what_hurts_the_host() {
    const POTION: i32 = 55;
    let heard = heard_by(|game| {
        game.player.as_mut().unwrap().invulnerable = false;
        let attack = Attack {
            projectile: Some(POTION),
            ..Default::default()
        };
        let nobody = game.potion_owner(None, None);
        game.with_attack(attack, |game| land(game, &nobody));
    });
    let host = heard.iter().find(|hit| hit.entity == HOST.0 as i32);
    let host = host.expect("the potion hurts the host");
    assert_eq!((host.direct, host.causing), (POTION, None));
}

/// A blast of the player `owner` (the host for None) beside the guests, with the cow away.
fn blast(game: &mut Game<'_>, owner: Option<u32>) {
    game.mobs.clear();
    game.combat.blast_owner = Some((owner.unwrap_or(HOST.0), Text::literal("owner")));
    game.combat.blast_owner_player = true;
    game.combat.blast_guest = owner;
    let [x, y, z] = AT;
    let keep = super::explosion::BlockInteraction::Keep;
    game.server_explode([x + 2.0, y, z], 2.0, keep, false)
        .unwrap();
}

#[test]
#[ignore = "daily"]
fn a_players_blast_lends_them_to_a_hit_on_a_guest() {
    // The blast's own maker is hurt first, then the other guest.
    assert_eq!(seen_by(|game| blast(game, Some(GUEST))).len(), 2);
    assert_eq!(
        seen_by(|game| blast(game, Some(GUEST)))[1].map(|(id, _)| id),
        Some(GUEST)
    );
    assert_eq!(seen_by(|game| blast(game, None)), [Some(HOST), Some(HOST)]);
}

#[test]
#[ignore = "daily"]
fn a_mods_hit_on_a_guest_lends_its_causing_player_also_from_their_turn() {
    fn strike(game: &mut Game<'_>, by: u32) {
        let other = game.entity(OTHER).unwrap();
        let by = Some(game.entity(by).expect("the attacker is in the level"));
        assert_eq!(
            other.hurt(game, "minecraft:player_attack", 1.0, by, by),
            Some(true)
        );
    }
    assert_eq!(seen_by(|game| strike(game, HOST.0)), [Some(HOST)]);
    assert_eq!(seen_by(|game| strike(game, GUEST)), [Some((GUEST, 13.0))]);
    assert_eq!(
        seen_by(|game| {
            game.for_player(super::commands::Target::Guest(GUEST), |game| {
                strike(game, GUEST);
            });
        }),
        [Some((GUEST, 13.0))]
    );
}
