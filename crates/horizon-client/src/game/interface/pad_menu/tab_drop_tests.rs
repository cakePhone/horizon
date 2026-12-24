use super::*;
use crate::game::{
    ItemStack,
    native_entity_refs::tests::{run_fresh_cases, with_client_game},
};
use std::sync::Arc;
use winit::keyboard::ModifiersState;

struct TestLoop;

impl EventLoopCtl for TestLoop {
    fn exit(&self) {}
    fn set_control_flow(&self, _: winit::event_loop::ControlFlow) {}
}

fn with_hovered_inventory_slot(test: impl FnOnce(&mut Game<'_>, usize, (f32, f32))) {
    let mut builder = winit::event_loop::EventLoop::builder();
    #[cfg(target_os = "linux")]
    {
        use winit::platform::x11::EventLoopBuilderExtX11;
        builder.with_x11().with_any_thread(true);
    }
    #[cfg(target_os = "windows")]
    {
        use winit::platform::windows::EventLoopBuilderExtWindows;
        builder.with_any_thread(true);
    }
    let event_loop = builder.build().unwrap();
    #[allow(deprecated)]
    let window = Arc::new(
        event_loop
            .create_window(
                winit::window::Window::default_attributes()
                    .with_visible(false)
                    .with_inner_size(winit::dpi::PhysicalSize::new(320, 240)),
            )
            .unwrap(),
    );

    with_client_game(|game| {
        game.options.offscreen = true;
        game.renderer = Some(game.new_renderer(window.clone()).unwrap());
        game.window = Some(window);
        game.title = None;
        game.player = Some(
            horizon_client::motion::PlayerMotion::new(
                game.motion,
                horizon_core::geometry::Vec3::ZERO,
            )
            .unwrap(),
        );
        game.screen = Screen::Inventory;
        game.craft_size = 2;
        game.level.recipe_book.open = [false; 4];
        let slot = 9;
        game.inventory[slot] = Some(ItemStack::new("minecraft:stick", 3));
        let batch = game.gui_batch().unwrap();
        let (x, y) = game.inventory_origin(&batch);
        let (sx, sy) = game.slot_position(slot);
        let hovered = (x + sx + 8.0, y + sy + 8.0);
        game.cursor = hovered.into();
        assert_eq!(game.slot_at(&batch, hovered.0, hovered.1), Some(slot));
        widgets::record("Second focus target", [8.0, 8.0, 30.0, 20.0], true);
        widgets::end_frame(u64::MAX);
        test(game, slot, hovered);
    });
}

#[test]
#[ignore = "daily"]
fn tab_bound_to_drop_keeps_the_hovered_slot_while_focus_moves() {
    let name = "game::pad_menu::tab_drop_tests::tab_bound_to_drop_keeps_the_hovered_slot_while_focus_moves";
    if run_fresh_cases(name, "HORIZON_TAB_DROP_CHILD", &["window"]) {
        return;
    }
    with_hovered_inventory_slot(|game, slot, hovered| {
        game.settings.keys.set("key.drop", "key.keyboard.tab");
        // The real window handler sends these in this order for a Tab press.
        assert!(!game.key_focus_key(&TestLoop, KeyCode::Tab));
        let first_focus = game.pad.menu.focus.unwrap().rect;
        assert_eq!(game.cursor.input(), hovered);
        game.mapped_key_event(KeyCode::Tab, true, false).unwrap();
        let after_tab = game.inventory[slot].as_ref().unwrap().count;
        assert_eq!(after_tab, 2);
        game.mapped_key_event(KeyCode::Tab, false, false).unwrap();

        game.pad_menu_frame(&TestLoop);
        assert_eq!(game.cursor.input(), hovered);

        game.modifiers = ModifiersState::CONTROL;
        assert!(!game.key_focus_key(&TestLoop, KeyCode::Tab));
        let focus_advanced = game.pad.menu.focus.unwrap().rect != first_focus;
        assert!(focus_advanced);
        game.mapped_key_event(KeyCode::Tab, true, false).unwrap();
        let after_control_tab = game.inventory[slot].as_ref().map_or(0, |stack| stack.count);
        assert_eq!(after_control_tab, 0);
        if let Some(path) = std::env::var_os("HORIZON_TAB_DROP_OUTPUT") {
            std::fs::write(
                path,
                format!("true {after_tab}\n{focus_advanced} {after_control_tab}\n"),
            )
            .unwrap();
        }
    });
}

#[test]
#[ignore = "daily"]
fn tab_bound_to_hotbar_swaps_the_hovered_slot_while_focus_moves() {
    let name = "game::pad_menu::tab_drop_tests::tab_bound_to_hotbar_swaps_the_hovered_slot_while_focus_moves";
    if run_fresh_cases(name, "HORIZON_TAB_HOTBAR_CHILD", &["window"]) {
        return;
    }
    with_hovered_inventory_slot(|game, slot, hovered| {
        game.settings.keys.set("key.hotbar.6", "key.keyboard.tab");
        game.inventory[5] = Some(ItemStack::new("minecraft:cobblestone", 7));
        assert!(!game.key_focus_key(&TestLoop, KeyCode::Tab));
        let focus_acquired = game.pad.menu.focus.is_some();
        assert!(focus_acquired);
        assert_eq!(game.cursor.input(), hovered);
        game.mapped_key_event(KeyCode::Tab, true, false).unwrap();
        let hovered_stack = game.inventory[slot].as_ref().unwrap();
        let hotbar_stack = game.inventory[5].as_ref().unwrap();
        assert_eq!(
            (&*hovered_stack.item, hovered_stack.count),
            ("minecraft:cobblestone", 7)
        );
        assert_eq!(
            (&*hotbar_stack.item, hotbar_stack.count),
            ("minecraft:stick", 3)
        );
        game.mapped_key_event(KeyCode::Tab, false, false).unwrap();
        game.pad_menu_frame(&TestLoop);
        assert_eq!(game.cursor.input(), hovered);
        if let Some(path) = std::env::var_os("HORIZON_TAB_HOTBAR_OUTPUT") {
            // Derive the selected slots from the real swap, not from the key binding.
            let find = |item: &str, count| {
                game.inventory
                    .iter()
                    .position(|stack| {
                        stack
                            .as_ref()
                            .is_some_and(|s| &*s.item == item && s.count == count)
                    })
                    .unwrap()
            };
            let destination = find("minecraft:cobblestone", 7);
            let hotbar = find("minecraft:stick", 3);
            std::fs::write(
                path,
                format!("{focus_acquired} click {destination} {hotbar} SWAP\n"),
            )
            .unwrap();
        }
    });
}

#[test]
#[ignore = "daily"]
fn tab_bound_to_hotbar_follows_the_focused_creative_slot_without_mouse_hover() {
    let name = "game::pad_menu::tab_drop_tests::tab_bound_to_hotbar_follows_the_focused_creative_slot_without_mouse_hover";
    if run_fresh_cases(name, "HORIZON_TAB_HOTBAR_FOCUS_CHILD", &["window"]) {
        return;
    }
    with_hovered_inventory_slot(|game, _, _| {
        game.screen = Screen::Creative;
        game.creative_screen.selected = game
            .creative_screen
            .tabs
            .iter()
            .position(|tab| tab.inventory)
            .unwrap();
        game.settings.keys.set("key.hotbar.6", "key.keyboard.tab");
        game.inventory[5] = Some(ItemStack::new("minecraft:cobblestone", 7));
        game.inventory[10] = Some(ItemStack::new("minecraft:dirt", 2));
        game.inventory[11] = Some(ItemStack::new("minecraft:stone", 4));

        let batch = game.gui_batch().unwrap();
        let (x, y) = game.inventory_origin(&batch);
        let (sx, sy) = game.slot_position(9);
        let target = game
            .key_targets()
            .into_iter()
            .find(|t| t.kind == Kind::Slot && t.rect[..2] == [x + sx, y + sy])
            .unwrap();
        // Start after clicking slot 9 and moving the mouse away from the slots.
        let outside = (1.0, 1.0);
        let position = game.pointer_metrics().unwrap().window_position(outside);
        assert_eq!(game.slot_at(&batch, outside.0, outside.1), None);
        game.cursor = outside.into();
        game.pad.menu.real_pointer = Some(position);
        game.pad.menu.origin = Some(target.rect);

        for _ in 0..2 {
            assert!(!game.key_focus_key(&TestLoop, KeyCode::Tab));
            game.mapped_key_event(KeyCode::Tab, true, false).unwrap();
            game.mapped_key_event(KeyCode::Tab, false, false).unwrap();
        }
        assert_eq!(
            game.inventory[10],
            Some(ItemStack::new("minecraft:cobblestone", 7))
        );
        assert_eq!(
            game.inventory[11],
            Some(ItemStack::new("minecraft:dirt", 2))
        );
        assert_eq!(
            game.inventory[5],
            Some(ItemStack::new("minecraft:stone", 4))
        );
    });
}
