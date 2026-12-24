"""Run the actual slot highlight method with a fake mod, without opening an OS window."""
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

from rust_items import rust_fn


class SlotHighlightHookTests(unittest.TestCase):
    @unittest.skipUnless(shutil.which("rustc"), "requires Rust")
    def test_cancel_replaces_vanilla_and_no_slot_is_not_asked(self):
        actual = rust_fn("draw_slot_highlight", owner="Game")
        fixture = r"""
mod horizon_client { pub mod ui {
    pub fn blit_sprite(batch: &mut crate::HudBatch, _: &(), sprite: &str,
                       x: f32, y: f32, w: f32, h: f32, _: u32) {
        assert_eq!((x, y, w, h), (6.0, 16.0, 24.0, 24.0));
        batch.0.push(sprite.to_owned());
    }
}}
struct HudBatch(Vec<String>);
struct Gui { atlas: () }
struct Game { gui: Gui, cancel: bool }
impl Game {
    fn native_slot_highlight_draw(&self, menu: &str, slot: i32, bounds: [i32; 4],
                                  front: bool, draw: &mut HudBatch, canceled: &mut bool) {
        assert_eq!((menu, slot, bounds), ("inventory", 36, [10, 20, 26, 36]));
        draw.0.push(format!("mod {front}"));
        *canceled = self.cancel;
    }
    METHOD
}
#[test]
fn drawn_cancelled_and_not_asked() {
    for front in [false, true] {
        let sprite = format!("gui/sprites/container/slot_highlight_{}",
                             if front { "front" } else { "back" });
        for (cancel, id, expected) in [
            (false, Some(("inventory", 36)), vec![format!("mod {front}"), sprite.clone()]),
            (true, Some(("inventory", 36)), vec![format!("mod {front}")]),
            (true, None, vec![sprite.clone()]),
        ] {
            let game = Game { gui: Gui { atlas: () }, cancel };
            let mut batch = HudBatch(Vec::new());
            game.draw_slot_highlight(&mut batch, front, 10.0, 20.0, id);
            assert_eq!(batch.0, expected);
        }
    }
}
""".replace("METHOD", actual)
        with tempfile.TemporaryDirectory() as folder:
            src, exe = Path(folder) / "highlight.rs", Path(folder) / "highlight.exe"
            src.write_text(fixture, encoding="utf-8")
            subprocess.run(["rustc", "--edition=2024", "--test", str(src), "-o", str(exe)], check=True)
            subprocess.run([str(exe)], check=True)
