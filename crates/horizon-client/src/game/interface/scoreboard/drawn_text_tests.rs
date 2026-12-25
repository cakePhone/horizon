use super::Game;
use crate::game::native_entity_refs::tests::with_client_game;
use horizon_client::{held::Source, hud::HudBatch};
use horizon_core::nbt::Tag;
use horizon_protocol::{
    connection::Pipe,
    packets::play::{self, Clientbound as C},
};
use mod_api::{ClientHost, DrawnTextEvent, DrawnTextKind as Kind, Hooks, ModEntry, text::TextContent};
use std::sync::{Arc, Mutex};
use winit::keyboard::KeyCode;

type Heard = Arc<Mutex<Vec<(Kind, String)>>>;

struct Hide(Heard);

fn rename(text: &mut mod_api::Text) {
    if let TextContent::Literal(s) = &mut text.content {
        *s = s.replace("Zed", "A far longer stand-in");
    }
    text.children.iter_mut().for_each(rename);
}

fn plain(text: &mod_api::Text) -> String {
    let own = match &text.content {
        TextContent::Literal(s) => s.clone(),
        _ => String::new(),
    };
    own + &text.children.iter().map(plain).collect::<String>()
}

#[mod_api::__subscriptions]
impl Hooks for Hide {
    fn drawn_text(&self, _: &dyn ClientHost, event: &mut DrawnTextEvent<'_>) {
        self.0
            .lock()
            .unwrap()
            .push((event.kind, plain(event.text)));
        rename(event.text);
    }
}

fn draw(game: &mut Game<'_>) -> [HudBatch; 2] {
    let mut tab = HudBatch::scratch([1920, 1080]);
    game.gui_layer("minecraft:tab_list", &mut tab, |game, batch| {
        game.draw_tab_list(batch);
    })
    .unwrap();
    let mut sidebar = HudBatch::scratch([1920, 1080]);
    game.draw_scoreboard(&mut sidebar);
    [tab, sidebar]
}

fn bytes(batch: &HudBatch) -> &[u8] {
    bytemuck::cast_slice(&batch.vertices)
}

fn width(batch: &HudBatch) -> f32 {
    let x = batch.vertices.iter().map(|v| v.pos[0]);
    x.clone().fold(f32::MIN, f32::max) - x.fold(f32::MAX, f32::min)
}

#[test]
#[ignore = "daily"]
fn a_mod_replaces_tab_list_and_sidebar_text_only_as_drawn() {
    with_client_game(|game| {
        let (client, _server) = Pipe::pair();
        game.connect_local(client, "DrawnText").unwrap();
        game.screen = crate::game::Screen::Playing;
        game.keys.press(KeyCode::Tab, Source::Keyboard);
        game.handle_packet(C::PlayerInfoUpdate(play::PlayerInfoUpdate {
            actions: 1 | 8,
            entries: vec![play::PlayerInfo {
                uuid: 1,
                name: Some("Zed".into()),
                listed: Some(true),
                ..Default::default()
            }],
        }))
        .unwrap();
        game.handle_packet(C::SetObjective(play::SetObjective {
            name: "wins".into(),
            method: 0,
            display: Some((Tag::String("Zed's wins".into()), 0, None)),
        }))
        .unwrap();
        game.handle_packet(C::SetDisplayObjective(play::SetDisplayObjective {
            slot: 1,
            objective: "wins".into(),
        }))
        .unwrap();
        game.handle_packet(C::SetScore(play::SetScore {
            owner: "Zed".into(),
            objective: "wins".into(),
            score: 7,
            display: None,
            number_format: None,
        }))
        .unwrap();

        let stock = draw(game);
        let heard = Heard::default();
        let replaced = mod_platform::testing::with_mods(
            vec![ModEntry::new("hide", Box::new(Hide(Arc::clone(&heard))))].into(),
            || draw(game),
        );
        // What the client stores, and reads from, is still the server's.
        assert_eq!(game.sidebar_status()["title"], "Zed's wins");
        assert_eq!(game.sidebar_status()["scores"]["Zed"], 7);
        for (before, after) in stock.iter().zip(&replaced) {
            assert!(width(after) > width(before), "measured from the new text");
        }
        for (before, after) in stock.iter().zip(&draw(game)) {
            assert_eq!(bytes(before), bytes(after));
        }
        assert_eq!(
            *heard.lock().unwrap(),
            [
                (Kind::TabListName, "Zed".into()),
                (Kind::SidebarTitle, "Zed's wins".into()),
                (Kind::SidebarLine, "Zed".into()),
                (Kind::SidebarScore, "7".into()),
            ]
        );
    });
}
