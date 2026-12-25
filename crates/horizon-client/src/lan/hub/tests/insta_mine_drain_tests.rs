//! Insta-mining while walking (#28642): `ServerGamePacketListenerImpl` handles every packet a
//! tick brings, so each block's START reaches `handleBlockBreakAction` in the tick it came in.
use super::*;

fn action(action: i32, x: i32, sequence: i32) -> S {
    S::PlayerAction(play::PlayerAction {
        action,
        pos: [x, 66, 2],
        direction: 0,
        sequence,
    })
}

/// A dig left for one-hit blocks: once the client has started a dig that takes time (dirt
/// under a pickaxe), `MultiPlayerGameMode.startDestroyBlock` keeps sending the ABORT of that
/// dig before each instant START (an instant break leaves `destroyBlockPos` and
/// `isDestroying` as they were). Each client tick sends its dig packets, the arm swing, a move
/// and its end; every START is handed to the game in the tick it arrives, the move behind it
/// waiting for the next one as before.
#[test]
fn every_start_of_a_walking_insta_miner_is_handled_the_tick_it_arrives() {
    let (mut hub, _rx) = hub_with_a_guest();
    hub.guests.update(0, |g| g.load_timeout = 0);
    let mut world = floor_at(1);
    let [x, y, z] = hub.guests[0].position;
    // The dirt dig the client left: block 2 of the line.
    let dirt = 2;
    for tick in 0..10 {
        let mut sent = Vec::new();
        if tick > dirt {
            sent.push(action(2, dirt, 0));
        }
        sent.push(action(0, tick, tick + 1));
        sent.push(S::Punch(horizon_protocol::packets::Empty));
        sent.push(S::MovePlayerPos(play::MovePlayerPos {
            x: x + 0.2 * f64::from(tick + 1),
            y,
            z,
            flags: 1,
        }));
        sent.push(S::ClientTickEnd(horizon_protocol::packets::Empty));
        hub.guests.update(0, |g| {
            for packet in sent {
                g.inbox.push_back(InboxItem::uncredited(packet));
            }
        });
        let events = {
            let (mut next_entity, border) = (2, crate::worldborder::WorldBorder::default());
            hub.drain_packets(&mut make_ctx(&mut world, &mut next_entity, &border))
        };
        let mut starts = Vec::new();
        for event in events {
            match event {
                HostEvent::Packet(_, p) => {
                    if let S::PlayerAction(a) = *p
                        && a.action == 0
                    {
                        starts.push(a.pos[0]);
                    }
                }
                HostEvent::TickEnd(conn, known) => hub.client_tick_end(conn, known),
                _ => {}
            }
        }
        assert_eq!(starts, [tick], "the STARTs handled in tick {tick}");
        assert!(
            matches!(
                hub.guests[0].inbox.iter().collect::<Vec<_>>()[..],
                [
                    InboxItem::Packet(S::MovePlayerPos(_), _),
                    InboxItem::Packet(S::ClientTickEnd(_), _)
                ]
            ),
            "tick {tick} left behind more than its move"
        );
    }
}

/// The click let go before the client tick: `Minecraft.handleKeybinds` runs the queued click
/// (ABORT of the left dig, START of the next one-hit block) and then `continueAttack` with the
/// button up, whose `stopDestroyBlock` sends the ABORT of the left dig once more. The game
/// breaks the one-hit block in the player tick from its one dig slot, so that second ABORT must
/// not reach it in the same tick as the START: it waits for the next tick with the move.
#[test]
fn a_stale_abort_after_an_instant_start_waits_for_the_next_tick() {
    let (mut hub, _rx) = hub_with_a_guest();
    hub.guests.update(0, |g| g.load_timeout = 0);
    let mut world = floor_at(1);
    let [x, y, z] = hub.guests[0].position;
    let left = 0;
    let sent = [
        action(2, left, 0),
        action(0, 1, 1),
        S::Punch(horizon_protocol::packets::Empty),
        action(2, left, 0),
        S::MovePlayerPos(play::MovePlayerPos {
            x: x + 0.2,
            y,
            z,
            flags: 1,
        }),
        S::ClientTickEnd(horizon_protocol::packets::Empty),
    ];
    hub.guests.update(0, |g| {
        for packet in sent {
            g.inbox.push_back(InboxItem::uncredited(packet));
        }
    });
    let events = {
        let (mut next_entity, border) = (2, crate::worldborder::WorldBorder::default());
        hub.drain_packets(&mut make_ctx(&mut world, &mut next_entity, &border))
    };
    let digs: Vec<(i32, i32)> = events
        .into_iter()
        .filter_map(|event| match event {
            HostEvent::Packet(_, p) => match *p {
                S::PlayerAction(a) => Some((a.action, a.pos[0])),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(
        digs,
        [(2, left), (0, 1)],
        "the dig actions handed to the game this tick"
    );
    assert!(
        matches!(
            hub.guests[0].inbox.iter().collect::<Vec<_>>()[..],
            [
                InboxItem::Packet(S::PlayerAction(play::PlayerAction { action: 2, .. }), _),
                InboxItem::Packet(S::MovePlayerPos(_), _),
                InboxItem::Packet(S::ClientTickEnd(_), _)
            ]
        ),
        "the stale ABORT waits with the move"
    );
}
