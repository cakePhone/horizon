use super::*;

#[test]
#[ignore = "daily"]
fn steps_crack_brittle_ice_once_per_24_ticks_until_it_breaks_and_cracks_its_neighbours() {
    let mut w = world!();
    let (at, beside) = (BlockPos::new(0, 1, 0), BlockPos::new(1, 1, 0));
    let ice = |w: &World, age: &str| w.id("brittle_ice", &[("age", age)]);
    w.set(at, ice(&w, "0"));
    w.set(beside, ice(&w, "0"));
    let step = |w: &mut World| {
        let b = &w.f.behaviours;
        b.brittle_ice_step(&mut w.level, &mut w.ticks, at);
    };
    for age in ["1", "2", "3"] {
        step(&mut w);
        step(&mut w);
        assert_eq!(w.get(at), ice(&w, age), "one crack while a tick waits");
        for _ in 0..24 {
            w.tick();
        }
    }
    assert_eq!(w.get(beside), ice(&w, "0"));
    step(&mut w);
    assert_eq!(w.get(at), w.b().air(), "it breaks without leaving water");
    assert_eq!(w.get(beside), ice(&w, "1"));
}

#[test]
#[ignore = "daily"]
fn water_beside_blue_ice_becomes_brittle_ice_that_mines_to_air() {
    let mut w = world!();
    w.floor(0, 4, "stone");
    let at = BlockPos::new(0, 1, 0);
    w.set(BlockPos::new(1, 1, 0), w.id("blue_ice", &[]));
    w.set(at, w.id("water", &[]));
    let ice = w.id("brittle_ice", &[("age", "0")]);
    assert_eq!(w.get(at), ice);

    let air = w.b().air();
    w.set(at, air);
    let b = &w.f.behaviours;
    b.ice_destroyed_by_player(&mut w.level, &mut w.ticks, at, ice, false);
    assert_eq!(w.get(at), air);
}
