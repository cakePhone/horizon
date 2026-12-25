use super::*;
use crate::game::native_entity_refs::tests::with_game;
use mod_api::{EnderPearlTeleportEvent, EntityTeleportEvent, Flow, Hooks, ModEntry, ServerHost};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU8, Ordering},
};

struct PearlProbe {
    mode: Arc<AtomicU8>,
    owners: Arc<Mutex<Vec<u32>>>,
    command_teleports: Arc<Mutex<Vec<u32>>>,
}
#[mod_api::__subscriptions]
impl Hooks for PearlProbe {
    fn entity_teleport(&self, _: &mut dyn ServerHost, event: &mut EntityTeleportEvent<'_>) {
        self.command_teleports.lock().unwrap().push(event.entity);
    }

    fn ender_pearl_teleport(
        &self,
        host: &mut dyn ServerHost,
        event: &mut EnderPearlTeleportEvent<'_>,
    ) -> Flow {
        self.owners.lock().unwrap().push(event.owner.id());
        assert_eq!(event.owner.position(host), Some(event.from));
        assert_eq!(
            event.damage, 0.0,
            "non-player owners take no vanilla fall damage"
        );
        match self.mode.load(Ordering::SeqCst) {
            0 => Flow::Cancel,
            1 => {
                *event.target = [12.0, 80.0, -4.0];
                Flow::Continue
            }
            2 => {
                assert!(event.owner.teleport_to(host, [3.0, 70.0, 3.0], None));
                *event.target = [12.0, 80.0, -4.0];
                Flow::Continue
            }
            3 => {
                assert!(event.owner.discard(host));
                Flow::Continue
            }
            _ => unreachable!(),
        }
    }
}

struct PlayerPearlProbe(Arc<AtomicU8>, Option<u32>);
#[mod_api::__subscriptions]
impl Hooks for PlayerPearlProbe {
    fn ender_pearl_teleport(
        &self,
        host: &mut dyn ServerHost,
        event: &mut EnderPearlTeleportEvent<'_>,
    ) -> Flow {
        assert_eq!(
            host.players().acting_player().unwrap().entity(),
            event.owner
        );
        assert_eq!(event.damage, 5.0);
        if let Some(pearl) = self.1 {
            assert_eq!(event.pearl, pearl);
        }
        if self.0.load(Ordering::SeqCst) == 5 {
            assert_eq!(event.hit_entity, Some(111));
            event.damage = 40.0;
            return Flow::Continue;
        }
        // What the pearl hit: the block and its face, no entity.
        assert_eq!(event.hit_entity, None);
        assert_eq!(
            (event.hit_block, event.hit_face, event.hit_at),
            ([6, 75, 6], [0, 1, 0], [6.0, 75.0, 6.0])
        );
        match self.0.load(Ordering::SeqCst) {
            0 => return Flow::Cancel,
            3 => {
                self.0.store(4, Ordering::SeqCst);
                return Flow::Continue;
            }
            2 => assert!(event.owner.teleport_to(host, [3.0, 70.0, 3.0], None)),
            _ => {}
        }
        *event.target = [12.0, 80.0, -4.0];
        event.damage = 0.0;
        Flow::Continue
    }
}

/// `ThrownEnderpearl.onHit` emits 32 PORTAL particles before the owner and
/// teleport checks, so even an ownerless pearl bursts at its impact point.
#[test]
#[ignore = "daily"]
fn a_landed_ender_pearl_bursts_into_portal_particles() {
    with_game(|game| {
        game.ui.difficulty = 0;
        game.particles.requested = Some(Vec::new());
        let pearl = Projectile::new(ProjectileKind::EnderPearl, Vec3::new(6.0, 75.0, 6.0), None);
        let hit = Hit::Block {
            pos: [6, 75, 6],
            at: pearl.position,
            face: [0, 1, 0],
        };
        game.projectile_hit(&pearl, hit).unwrap();
        let portals = game
            .particles
            .requested
            .take()
            .unwrap_or_default()
            .iter()
            .filter(|(options, _, _)| options.ty == horizon_client::particles::ParticleType::Portal)
            .count();
        assert_eq!(portals, 32, "the impact must burst into 32 portal sparks");
    });
}

#[test]
#[ignore = "daily"]
fn player_pearl_keeps_acting_context_cancellation_and_mutable_damage() {
    use horizon_client::motion::PlayerMotion;
    let mode = Arc::new(AtomicU8::new(0));
    let mods: mod_api::Mods = vec![ModEntry::new(
        "player-pearl-proof",
        Box::new(PlayerPearlProbe(Arc::clone(&mode), None)),
    )]
    .into();
    mod_platform::testing::with_mods(mods, || {
        with_game(|game| {
            let from = Vec3::new(0.0, 65.0, 0.0);
            game.player = Some(PlayerMotion::new(game.motion, from).unwrap());
            game.lan_acting = Some(12);
            game.lan_acting_uuid = Some(7);
            crate::game::native_entity_refs::tests::bind_local_player(game, 2, 7);
            game.lan_acting_name = Some("PearlTest".into());
            game.lan_acting_permission = Some(4);
            game.lan_acting_entity = Some(2);
            crate::game::native_entity_refs::tests::bind_acting_guest(game);
            game.ui.difficulty = 0;
            let pearl = Projectile::new(
                ProjectileKind::EnderPearl,
                Vec3::new(6.0, 75.0, 6.0),
                Some(Who::Player),
            );
            let hit = || Hit::Block {
                pos: [6, 75, 6],
                at: pearl.position,
                face: [0, 1, 0],
            };
            let mut expected_random = game.world.random.clone();
            let health = game.player.as_ref().unwrap().health.health();
            game.projectile_hit(&pearl, hit()).unwrap();
            assert_eq!(game.player.as_ref().unwrap().position, from);
            assert_eq!(game.player.as_ref().unwrap().health.health(), health);
            assert_eq!(game.world.random.next_long(), expected_random.next_long());
            mode.store(1, Ordering::SeqCst);
            // The endermite roll is the pearl's own random (`this.random`), not the level's.
            expected_random = game.world.random.clone();
            game.projectile_hit(&pearl, hit()).unwrap();
            let player = game.player.as_ref().unwrap();
            assert_eq!(player.position, Vec3::new(12.0, 80.0, -4.0));
            assert_eq!(
                player.health.health(),
                health,
                "listener suppressed player fall damage"
            );
            assert_eq!(player.fall_distance, 0.0);
            assert_eq!(game.world.random.next_long(), expected_random.next_long());
            mode.store(2, Ordering::SeqCst);
            expected_random = game.world.random.clone();
            game.projectile_hit(&pearl, hit()).unwrap();
            let player = game.player.as_ref().unwrap();
            assert_eq!(
                player.position,
                Vec3::new(3.0, 70.0, 3.0),
                "a listener's direct move is not overwritten by the pearl target"
            );
            assert_eq!(player.health.health(), health);
            assert_eq!(
                game.world.random.next_long(),
                expected_random.next_long(),
                "a stale player move makes no endermite draw"
            );
        })
    });
}

#[test]
#[ignore = "daily"]
fn mob_pearls_use_the_hook_and_recheck_listener_writes_without_player_side_effects() {
    let mode = Arc::new(AtomicU8::new(0));
    let owners = Arc::new(Mutex::new(Vec::new()));
    let command_teleports = Arc::new(Mutex::new(Vec::new()));
    let mods: mod_api::Mods = vec![ModEntry::new(
        "mob-pearl-proof",
        Box::new(PearlProbe {
            mode: Arc::clone(&mode),
            owners: Arc::clone(&owners),
            command_teleports: Arc::clone(&command_teleports),
        }),
    )]
    .into();
    mod_platform::testing::with_mods(mods, || {
        with_game(|game| {
            game.options.dedicated = Some(Vec::new());
            for action in 0..4 {
                mode.store(action, Ordering::SeqCst);
                let id = 40 + u32::from(action);
                let from = Vec3::new(0.0, 65.0, 0.0);
                let ty = game.res.mob_types().get("minecraft:cow").unwrap().clone();
                let mut mob = Mob::new(id, ty, from, 37.0);
                mob.head_pitch = -12.0;
                mob.previous_yaw = -10.0;
                mob.previous_head_pitch = 20.0;
                mob.velocity = Vec3::new(0.5, -0.25, 0.75);
                mob.fall_distance = 9.0;
                let health = mob.health;
                game.mobs.push(mob);
                let mut pearl = Projectile::new(
                    ProjectileKind::EnderPearl,
                    Vec3::new(6.0, 75.0, 6.0),
                    Some(Who::Mob(id)),
                );
                pearl.id = 100 + id;
                let mut expected_random = game.world.random.clone();
                game.projectile_hit(
                    &pearl,
                    Hit::Block {
                        pos: [6, 75, 6],
                        at: pearl.position,
                        face: [0; 3],
                    },
                )
                .unwrap();
                assert_eq!(
                    game.world.random.next_long(),
                    expected_random.next_long(),
                    "mob pearl handling makes no player endermite draw"
                );
                let mob = game.mobs.iter().find(|m| m.id == id && !m.removed);
                match action {
                    0 => {
                        let m = mob.unwrap();
                        assert_eq!(m.position, from);
                        assert_eq!(m.fall_distance, 9.0);
                    }
                    1 => {
                        let m = mob.unwrap();
                        assert_eq!(m.position, Vec3::new(12.0, 80.0, -4.0));
                        assert_eq!(m.velocity, Vec3::ZERO);
                        assert_eq!(m.fall_distance, 0.0);
                        assert_eq!((m.yaw, m.head_pitch), (37.0, -12.0));
                        assert_eq!((m.previous_yaw, m.previous_head_pitch), (37.0, -12.0));
                        assert_eq!(m.health, health);
                    }
                    2 => assert_eq!(mob.unwrap().position, Vec3::new(3.0, 70.0, 3.0)),
                    3 => assert!(mob.is_none()),
                    _ => unreachable!(),
                }
                assert!(!game.mobs.iter().any(|m| m.species() == Species::Endermite));
                assert_eq!(
                    *command_teleports.lock().unwrap(),
                    if action < 2 { vec![] } else { vec![42] },
                    "only the listener's explicit teleport emits the command notification"
                );
            }
            assert_eq!(*owners.lock().unwrap(), [40, 41, 42, 43]);
        })
    });
}

#[test]
#[ignore = "daily"]
fn the_throwers_region_honors_pearl_cancellation_and_redirect() {
    let mode = Arc::new(AtomicU8::new(0));
    let mods: mod_api::Mods = vec![ModEntry::new(
        "far-pearl",
        Box::new(PlayerPearlProbe(mode.clone(), Some(70))),
    )]
    .into();
    let at = Vec3::new(6.0, 75.0, 6.0);
    let prepare = |game: &mut crate::game::Game<'_>| {
        game.ui.difficulty = 0;
        game.lan
            .as_mut()
            .unwrap()
            .hub
            .update_guest(12, |g| {
                g.loaded = true;
                g.load_timeout = 0;
            })
            .unwrap();
        game.as_guest(12, |g| {
            g.set_game_mode(horizon_client::command::args::GameMode::Creative);
            g.set_game_mode(horizon_client::command::args::GameMode::Survival);
        })
        .unwrap();
    };
    crate::game::native_guest_turn_tests::with_guests(|game| {
        prepare(game);
        game.as_guest(12, |g| {
            g.player.as_mut().unwrap().set_health(5.0, false).unwrap()
        })
        .unwrap();
        game.send_far_pearl(12, at, false);
        game.run_region_tasks();
        let guest = game.lan.as_ref().unwrap().hub.guest(12).unwrap();
        assert!(guest.motion.as_ref().unwrap().health.dead_or_dying());
        assert_eq!(guest.position, [6.0, 75.0, 6.0]);
    });

    mod_platform::testing::with_mods(mods, || {
        crate::game::native_guest_turn_tests::with_guests(|game| {
            prepare(game);
            let mut pearl = Projectile::new(ProjectileKind::EnderPearl, at, Some(Who::Player));
            pearl.id = 70;
            pearl.previous = at;
            let block = Hit::Block {
                pos: [6, 75, 6],
                at,
                face: [0, 1, 0],
            };
            for (step, want) in [
                (0, [3.0, 64.0, 5.0]),
                (1, [12.0, 80.0, -4.0]),
                (3, [12.0, 80.0, -4.0]),
            ] {
                if step == 3 {
                    game.as_guest(12, |g| g.sleeping = Some([12, 80, -4]))
                        .unwrap();
                }
                mode.store(step, Ordering::SeqCst);
                game.land_far_pearl(&pearl, block, 12).unwrap();
                game.run_region_tasks();
                if step == 3 {
                    assert_eq!(mode.load(Ordering::SeqCst), 4, "sleeping thrower's hook");
                }
                let guest = game.lan.as_ref().unwrap().hub.guest(12).unwrap();
                assert_eq!(guest.position, want);
                assert_eq!(guest.motion.as_ref().unwrap().health.health(), 20.0);
            }

            // A crystal vanishes on impact. The hook still sees its ID and
            // sets lethal damage. The owner dies at the landing spot.
            game.as_guest(12, |g| g.sleeping = None).unwrap();
            mode.store(5, Ordering::SeqCst);
            game.crystals
                .push(crate::game::dragon::Crystal::new(111, at, false, 0));
            let hit = Hit::Entity {
                who: Who::Mob(crate::game::dragon::CRYSTAL_IDS),
                at,
            };
            game.land_far_pearl(&pearl, hit, 12).unwrap();
            assert!(game.crystals.is_empty());
            game.run_region_tasks();
            let guest = game.lan.as_ref().unwrap().hub.guest(12).unwrap();
            assert!(guest.motion.as_ref().unwrap().health.dead_or_dying());
            assert_eq!(guest.position, [6.0, 75.0, 6.0]);
        });
    });
}

/// A destroyed crystal's collision slot can resolve to a different live crystal.
/// The local teleport event must keep the original impact's entity id.
#[test]
#[ignore = "daily"]
fn a_local_pearl_reports_the_crystal_it_destroyed() {
    use horizon_client::motion::PlayerMotion;

    type Heard = Arc<Mutex<Vec<(u32, u32, Option<u32>, [i32; 3], [i32; 3], [f64; 3])>>>;
    struct Probe(Heard);
    #[mod_api::__subscriptions]
    impl Hooks for Probe {
        fn ender_pearl_teleport(
            &self,
            _: &mut dyn ServerHost,
            event: &mut EnderPearlTeleportEvent<'_>,
        ) -> Flow {
            self.0.lock().unwrap().push((
                event.owner.id(),
                event.pearl,
                event.hit_entity,
                event.hit_block,
                event.hit_face,
                event.hit_at,
            ));
            Flow::Cancel
        }
    }

    let from = Vec3::new(0.0, 65.0, 0.0);
    let at = Vec3::new(40.0, 75.0, 40.0);
    let prepare = |game: &mut crate::game::Game<'_>| {
        game.player = Some(PlayerMotion::new(game.motion, from).unwrap());
        game.lan_acting = Some(12);
        game.lan_acting_uuid = Some(7);
        crate::game::native_entity_refs::tests::bind_local_player(game, 2, 7);
        game.lan_acting_name = Some("PearlTest".into());
        game.lan_acting_permission = Some(4);
        game.lan_acting_entity = Some(2);
        crate::game::native_entity_refs::tests::bind_acting_guest(game);
        game.ui.difficulty = 0;
        game.crystals
            .push(crate::game::dragon::Crystal::new(111, at, false, 0));
        game.crystals.push(crate::game::dragon::Crystal::new(
            222,
            Vec3::new(70.0, 75.0, 70.0),
            false,
            0,
        ));
    };
    let hit = Hit::Entity {
        who: Who::Mob(crate::game::dragon::CRYSTAL_IDS),
        at,
    };
    let heard = Heard::default();
    let mods: mod_api::Mods = vec![ModEntry::new(
        "local-crystal-pearl",
        Box::new(Probe(heard.clone())),
    )]
    .into();
    mod_platform::testing::with_mods(mods, || {
        with_game(|game| {
            prepare(game);
            let mut pearl = Projectile::new(ProjectileKind::EnderPearl, at, Some(Who::Player));
            pearl.id = 70;
            let health = game.player.as_ref().unwrap().health.health();
            game.projectile_hit(&pearl, hit).unwrap();
            assert_eq!(
                game.crystals.iter().map(|c| c.id).collect::<Vec<_>>(),
                [222]
            );
            assert_eq!(game.player.as_ref().unwrap().position, from);
            assert_eq!(game.player.as_ref().unwrap().health.health(), health);
        });
        with_game(|game| {
            prepare(game);
            game.options.dedicated = Some(Vec::new());
            let ty = game.res.mob_types().get("minecraft:cow").unwrap().clone();
            let mob = Mob::new(40, ty, from, 0.0);
            let health = mob.health;
            game.mobs.push(mob);
            let mut pearl = Projectile::new(ProjectileKind::EnderPearl, at, Some(Who::Mob(40)));
            pearl.id = 71;
            game.projectile_hit(&pearl, hit).unwrap();
            assert_eq!(
                game.crystals.iter().map(|c| c.id).collect::<Vec<_>>(),
                [222]
            );
            let owner = game.mobs.iter().find(|m| m.id == 40).unwrap();
            assert_eq!(owner.position, from);
            assert_eq!(owner.health, health);
        });
    });
    assert_eq!(
        *heard.lock().unwrap(),
        [
            (2, 70, Some(111), [40, 75, 40], [0; 3], [40.0, 75.0, 40.0]),
            (40, 71, Some(111), [40, 75, 40], [0; 3], [40.0, 75.0, 40.0]),
        ],
        "both local owners' hooks name the struck crystal, not the next slot",
    );

    // Without a listener the ordinary impact and teleport still happen.
    with_game(|game| {
        prepare(game);
        let mut pearl = Projectile::new(ProjectileKind::EnderPearl, at, Some(Who::Player));
        pearl.id = 72;
        game.projectile_hit(&pearl, hit).unwrap();
        assert_eq!(
            game.crystals.iter().map(|c| c.id).collect::<Vec<_>>(),
            [222]
        );
        assert_eq!(game.player.as_ref().unwrap().position, pearl.previous);
    });
}

/// Vanilla ticks its entities one after the other and `EndCrystal.hurtServer` removes the
/// crystal at once, so the second pearl of a tick never meets it (`Entity.canBeHitByProjectile`):
/// it flies on, and the crystal that takes over the slot is not hit.
#[test]
#[ignore = "daily"]
fn two_pearls_on_one_crystal_in_a_tick_destroy_only_that_one() {
    struct Probe(Arc<Mutex<Vec<(u32, Option<u32>)>>>);
    #[mod_api::__subscriptions]
    impl Hooks for Probe {
        fn ender_pearl_teleport(
            &self,
            _: &mut dyn ServerHost,
            event: &mut EnderPearlTeleportEvent<'_>,
        ) -> Flow {
            self.0.lock().unwrap().push((event.pearl, event.hit_entity));
            Flow::Cancel
        }
    }

    let heard = Arc::default();
    let mods: mod_api::Mods = vec![ModEntry::new(
        "two-pearls",
        Box::new(Probe(Arc::clone(&heard))),
    )]
    .into();
    mod_platform::testing::with_mods(mods, || {
        with_game(|game| {
            game.options.dedicated = Some(Vec::new());
            for x in 0..2 {
                let chunk = horizon_client::chunk::Chunk::empty(x, 0);
                game.world.chunks.insert((x, 0), Arc::new(chunk));
            }
            let ty = game.res.mob_types().get("minecraft:cow").unwrap().clone();
            let owner = Vec3::new(2.5, 100.0, 12.5);
            game.mobs.push(Mob::new(40, ty, owner, 0.0));
            for (id, x) in [(111, 8.5), (222, 24.5)] {
                let at = Vec3::new(x, 75.0, 8.5);
                game.crystals
                    .push(crate::game::dragon::Crystal::new(id, at, false, 0));
            }
            for id in [70, 71] {
                let from = Vec3::new(5.5, 76.0, 8.5);
                let mut pearl =
                    Projectile::new(ProjectileKind::EnderPearl, from, Some(Who::Mob(40)));
                pearl.id = id;
                pearl.velocity = Vec3::new(3.0, 0.0, 0.0);
                game.creatures.projectiles.push(pearl);
            }
            game.tick_projectiles().unwrap();
            let crystals: Vec<_> = game.crystals.iter().map(|c| c.id).collect();
            assert_eq!(crystals, [222]);
            let flying: Vec<_> = game.creatures.projectiles.iter().map(|p| p.id).collect();
            assert_eq!(flying, [71], "the second pearl flies on");
        });
    });
    assert_eq!(*heard.lock().unwrap(), [(70, Some(111))]);
}
