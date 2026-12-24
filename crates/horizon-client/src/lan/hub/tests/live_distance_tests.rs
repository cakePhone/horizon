//! A running server given another view and simulation distance (`config set`, the management
//! protocol, a mod): the players a region holds are told, and follow it as the server's own do.
use super::*;

/// What the player was told since the last look: each chunk radius, then each simulation distance.
fn told(rx: &std::sync::mpsc::Receiver<crate::lan::Out>) -> (Vec<i32>, Vec<i32>) {
    let (mut radius, mut simulation) = (Vec::new(), Vec::new());
    for packet in sent(rx) {
        match packet {
            C::SetChunkCacheRadius(p) => radius.push(p.distance),
            C::SetSimulationDistance(p) => simulation.push(p.distance),
            _ => {}
        }
    }
    (radius, simulation)
}

#[test]
fn a_regions_players_follow_the_servers_changed_distances() {
    let (mut server, rx) = hub_with_a_guest();
    server.guests.update(0, |g| g.info.view_distance = 8);
    server.set_view_distance(4);
    server.set_simulation_distance(4);
    let mut region = server.region_shell();
    region.guests.extend(server.lend_guest(1));
    while rx.try_recv().is_ok() {}
    server.set_view_distance(10);
    server.set_simulation_distance(6);
    assert_eq!(told(&rx), (vec![], vec![]), "the region holds the player");
    region.copy_region_settings(&server);
    assert_eq!(told(&rx), (vec![10], vec![6]));
    // As far as the player's client asked for, below what the server allows.
    assert_eq!(region.guests[0].view_distance, 8);
    // The region reads the settings every tick: the same ones again tell the player nothing.
    region.copy_region_settings(&server);
    assert_eq!(told(&rx), (vec![], vec![]));
}

/// A player on the way between two hubs while the distances change is in neither when they are told: the hub
/// that takes the player over tells them, once.
#[test]
fn a_player_moving_between_hubs_during_a_change_is_told_on_arrival() {
    let (mut server, rx) = hub_with_a_guest();
    let known = server.distances();
    server.guests.update(0, |g| g.distances_told = Some(known));
    let (mut from, mut to) = (server.region_shell(), server.region_shell());
    from.guests.extend(server.lend_guest(1));
    while rx.try_recv().is_ok() {}
    let moving = from.hand_guests(&[1]);
    server.set_view_distance(5);
    server.set_simulation_distance(6);
    from.copy_region_settings(&server);
    to.copy_region_settings(&server);
    assert_eq!(told(&rx), (vec![], vec![]), "on the way");
    to.guests.extend(moving);
    to.copy_region_settings(&server);
    assert_eq!(told(&rx), (vec![5], vec![6]));
    assert_eq!(to.guests[0].view_distance, 5);
    to.copy_region_settings(&server);
    assert_eq!(told(&rx), (vec![], vec![]));

    // Back to the server's own hub, which changed them meanwhile.
    let moving = to.hand_guests(&[1]);
    server.set_view_distance(7);
    server.guests.extend(moving);
    let mut world = World::new(horizon_world::registry::BlockStateId(0), 0);
    let mut next_entity = 2;
    let border = crate::worldborder::WorldBorder::default();
    let mut ctx = make_ctx(&mut world, &mut next_entity, &border);
    server.poll(&mut ctx);
    assert_eq!(told(&rx), (vec![7], vec![]));
    assert_eq!(server.guests[0].view_distance, 7);
}
