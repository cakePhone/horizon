use super::*;
use horizon_client::chunk::Chunk;
use horizon_core::nbt::Tag;
use horizon_core::position::ChunkPos;
use std::sync::Arc;

#[test]
#[ignore = "daily"]
fn loaded_air_is_discarded_on_first_actual_game_tick() {
    crate::game::native_entity_refs::tests::with_game(|game| {
        game.build_registries();
        game.set_allow_commands(true);
        game.world
            .chunks
            .insert((0, 0), Arc::new(Chunk::empty(0, 0)));
        game.block_ticks
            .add_empty_chunk(ChunkPos::new(0, 0))
            .unwrap();
        game.load_ticking_neighbourhood(0, 0);
        assert!(game.run_command("forceload add 0 0"));
        assert!(game.run_command("fill 0 199 0 15 199 15 stone"));
        assert!(game.res.facts().is_air(game.world.block(4, 204, 4)));
        assert!(game.res.facts().is_air(game.world.block(8, 204, 4)));
        for (last, state, x) in [(1, "air", 4), (2, "sand", 8)] {
            assert!(game.run_command(&format!(
                "summon falling_block {x}.5 204 4.5 {{UUID:[I;97,0,0,{last}],BlockState:\"minecraft:{state}\",Time:0,NoGravity:1b,Motion:[0d,0d,0d]}}"
            )));
        }
        assert_eq!(
            game.falling.len(),
            2,
            "both actual command loads must be admitted"
        );
        let keys = [(0, 0)].into_iter().collect();
        let ids: Vec<_> = game.falling.iter().map(|f| f.id).collect();
        for (i, state) in ["minecraft:air", "minecraft:sand"].into_iter().enumerate() {
            let f = &game.falling[i];
            assert_eq!(&*game.res.facts().get(f.state).name, state);
            assert_eq!(f.age, 0);
            assert!(f.no_gravity);
            assert_eq!(f.velocity, Vec3::ZERO);
            assert_eq!(
                f.position,
                Vec3::new(if i == 0 { 4.5 } else { 8.5 }, 204.0, 4.5)
            );
            assert_eq!(game.uuid_for(ids[i]), [97, 0, 0, i as i32 + 1]);
            let (_, saved) = game.save_falling(i, &keys).expect("actual saved state");
            assert_eq!(saved.get("BlockState"), Some(&Tag::String(state.into())));
            assert_eq!(saved.get("Time"), Some(&Tag::Int(0)));
        }
        assert!(!game.res.facts().is_air(game.world.block(4, 199, 4)));
        let clock = game.world.game_time;
        game.tick().unwrap();
        assert_eq!(game.world.game_time, clock + 1);
        let sand = game
            .falling
            .iter()
            .find(|f| f.id == ids[1])
            .expect("nonair control survives");
        assert_eq!(&*game.res.facts().get(sand.state).name, "minecraft:sand");
        assert_eq!(sand.age, 1);
        assert!(sand.no_gravity);
        assert_eq!(sand.position, Vec3::new(8.5, 204.0, 4.5));
        assert_eq!(sand.velocity, Vec3::ZERO);
        assert!(
            !game.falling.iter().any(|f| f.id == ids[0]),
            "admitted air must disappear on its first tick"
        );
    });
}

thread_local! {
    /// The lanes [`share_this_thread`]'s pool offers this thread; 1 for every other test.
    static LANES: std::cell::Cell<usize> = const { std::cell::Cell::new(1) };
}
static SHARED_PARTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Gives this thread's frame loops a pool of four threads, as a window's game has.
fn share_this_thread() {
    horizon_client::par::set_frame_pool(horizon_client::par::FramePool {
        lanes: || LANES.get(),
        run: |parts, run| {
            SHARED_PARTS.fetch_add(parts, std::sync::atomic::Ordering::Relaxed);
            std::thread::scope(|scope| {
                for first in 0..4 {
                    scope.spawn(move || (first..parts).step_by(4).for_each(run));
                }
            });
        },
    });
    LANES.set(4);
}

/// The client's tick of its falling blocks, shared with the frame's pool, leaves each as
/// `fall_step` alone would, for blocks that fall freely, land, and rest.
#[test]
#[ignore = "daily"]
fn client_falling_blocks_tick_as_the_per_block_step_does() {
    crate::game::native_entity_refs::tests::with_game(|game| {
        game.build_registries();
        game.set_allow_commands(true);
        game.world
            .chunks
            .insert((0, 0), Arc::new(Chunk::empty(0, 0)));
        game.block_ticks
            .add_empty_chunk(ChunkPos::new(0, 0))
            .unwrap();
        game.load_ticking_neighbourhood(0, 0);
        assert!(game.run_command("forceload add 0 0"));
        assert!(game.run_command("fill 0 199 0 15 199 15 stone"));
        // Enough blocks to be shared with the pool: on the floor, about to land and high up.
        for y in [200.0, 201.3, 230.0] {
            for x in 1..15 {
                for z in 1..15 {
                    assert!(game.run_command(&format!(
                        "summon falling_block {x}.5 {y} {z}.5 {{BlockState:\"minecraft:sand\",Time:1}}"
                    )));
                }
            }
        }
        share_this_thread();
        let mut expected: Vec<_> = game.falling.iter().map(|f| (**f).clone()).collect();
        assert_eq!(expected.len(), 588);
        for _ in 0..40 {
            for f in &mut expected {
                if let FallStep::Landed(_) = game.fall_step(f, false, &[]).unwrap() {
                    let drag = f64::from(0.98_f32);
                    f.velocity = Vec3::new(f.velocity.x * drag, 0.0, f.velocity.z * drag);
                }
            }
            game.tick_remote_projectiles(|_, at| at);
            assert_eq!(game.falling.len(), expected.len());
            for (got, want) in game.falling.iter().zip(&expected) {
                assert_eq!(got.position, want.position);
                assert_eq!(got.previous, want.previous);
                assert_eq!(got.velocity, want.velocity);
                assert_eq!(got.age, want.age);
                assert_eq!(got.on_ground, want.on_ground);
                assert_eq!(got.fall_distance, want.fall_distance);
                assert_eq!(got.support, want.support);
            }
        }
        assert!(expected[0].on_ground, "the lowest block has landed");
        assert!(
            SHARED_PARTS.load(std::sync::atomic::Ordering::Relaxed) > 0,
            "the pool ran the blocks' moves"
        );
        // A server can send any velocity: a sweep too long to walk is left to `fall_step` at
        // once.
        let mut fast = game.falling[game.falling.len() - 1].clone();
        fast.velocity = Vec3::new(1.0e9, 1.0e9, 1.0e9);
        assert!(game.air_moves(&[fast])[0].is_none());
        LANES.set(1);
    });
}
