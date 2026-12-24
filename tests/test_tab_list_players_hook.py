"""Run the actual Tab list method with a fake mod, without opening an OS window."""
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

from rust_items import rust_fn


class TabListPlayersHookTests(unittest.TestCase):
    @unittest.skipUnless(shutil.which("rustc"), "requires Rust")
    def test_reorder_remove_and_ignore_added_or_repeated(self):
        actual = rust_fn("modded_tab_players", owner="Game")
        fixture = r"""
mod horizon_client {
    pub mod tab_list {
        #[derive(Debug)]
        pub struct TabPlayer { pub uuid: u128, pub name: String, pub list_order: i32 }
        pub fn ordered_players<'a>(players: &'a [TabPlayer], _: &crate::Board) -> Vec<&'a TabPlayer> {
            let mut out: Vec<_> = players.iter().collect();
            out.sort_by_key(|p| p.uuid);
            out
        }
    }
}
mod mod_api {
    pub enum HookId { TabListPlayers }
    pub mod __private {
        pub fn listened(_: super::HookId) -> bool { unsafe { crate::LISTENED } }
    }
    #[derive(Clone)]
    pub struct Entry { pub uuid: u128 }
    #[derive(Clone)]
    pub struct TabListPlayer { pub player: Entry, pub team: Option<String> }
    impl TabListPlayer {
        pub fn new(player: Entry, team: Option<String>) -> Self { Self { player, team } }
    }
}
static mut LISTENED: bool = false;
struct Team { name: String }
struct Board { red: Team }
impl Board {
    fn players_team(&self, name: &str) -> Option<&Team> { (name == "p2").then_some(&self.red) }
}
struct Score { board: Board }
struct Game { score: Score, answer: Vec<u128> }
fn tab_list_entry(p: &horizon_client::tab_list::TabPlayer, _: &Board) -> mod_api::Entry {
    mod_api::Entry { uuid: p.uuid }
}
impl Game {
    fn native_tab_list_players(&self, entries: &mut Vec<mod_api::TabListPlayer>) {
        let asked: Vec<_> = entries.iter().map(|e| (e.player.uuid, e.team.clone())).collect();
        assert_eq!(asked, [(1, None), (2, Some("red".to_owned())), (3, None)]);
        let was = entries.clone();
        *entries = self.answer.iter().map(|id| {
            was.iter().find(|e| e.player.uuid == *id).cloned()
                .unwrap_or_else(|| mod_api::TabListPlayer::new(mod_api::Entry { uuid: *id }, None))
        }).collect();
    }
    METHOD
}
fn players() -> Vec<horizon_client::tab_list::TabPlayer> {
    [3, 1, 2].into_iter().map(|uuid| horizon_client::tab_list::TabPlayer {
        uuid, name: format!("p{uuid}"), list_order: 0 }).collect()
}
#[test]
fn listener_decides_who_and_order() {
    let mut game = Game { score: Score { board: Board { red: Team { name: "red".into() } } },
                          answer: vec![] };
    let mut list = players();
    game.modded_tab_players(&mut list);
    assert_eq!(list.iter().map(|p| (p.uuid, p.list_order)).collect::<Vec<_>>(),
               [(3, 0), (1, 0), (2, 0)], "no listener changes nothing");
    unsafe { LISTENED = true; }
    for (answer, expected) in [
        (vec![3, 1, 2], vec![(3, 3), (1, 2), (2, 1)]),
        (vec![2, 2, 9, 1], vec![(2, 2), (1, 1)]),
        (vec![], vec![]),
    ] {
        game.answer = answer;
        let mut list = players();
        game.modded_tab_players(&mut list);
        assert_eq!(list.iter().map(|p| (p.uuid, p.list_order)).collect::<Vec<_>>(), expected);
    }
}
""".replace("METHOD", actual)
        with tempfile.TemporaryDirectory() as folder:
            src, exe = Path(folder) / "tab.rs", Path(folder) / "tab.exe"
            src.write_text(fixture, encoding="utf-8")
            subprocess.run(["rustc", "--edition=2024", "--test", str(src), "-o", str(exe)], check=True)
            subprocess.run([str(exe)], check=True)
