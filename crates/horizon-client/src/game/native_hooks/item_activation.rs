use super::*;

impl Game<'_> {
    /// Before `GameRenderer.displayItemActivation` starts the item activation animation: the
    /// mods may change `stack` or set `canceled` to skip it. Client-side.
    pub(in crate::game) fn native_item_activation(
        &self,
        call: mod_api::__private::ItemActivationCall<'_>,
    ) {
        self.fire_item_activation(call);
    }

    /// The item the activation animation shows for `stack` once the `item_activation`
    /// listeners answered, or `None` when one skipped it.
    pub(in crate::game) fn ask_item_activation(&self, stack: ItemStack) -> Option<ItemStack> {
        if !mod_api::__private::listened(mod_api::HookId::ItemActivation) {
            return Some(stack);
        }
        use crate::game::api_values::{ItemBoundary, TryIntoApi, TryIntoEngine};
        let Ok(mut asked) = stack.try_into_api() else {
            return Some(stack);
        };
        let original = asked.clone();
        let mut canceled = false;
        self.native_item_activation(mod_api::__private::ItemActivationCall {
            stack: &mut asked,
            canceled: &mut canceled,
        });
        if canceled {
            return None;
        }
        // `ItemStack`'s equality leaves the bundle selection out: a selection-only change counts.
        if asked == original && asked.bundle_selected() == original.bundle_selected() {
            return Some(stack);
        }
        let changed = self
            .boundary_items()
            .ok_or(mod_api::StackWriteError::Unavailable)
            .and_then(|items| asked.try_into_engine(items));
        match changed {
            Ok(changed) if empty(&changed) => None,
            Ok(changed) => Some(changed),
            Err(error) => {
                log::warn!("mod item_activation write refused: {error:?}");
                Some(stack)
            }
        }
    }

    /// For a client mod: `GameRenderer.displayItemActivation` with `stack`, unasked.
    pub(in crate::game) fn show_item_activation(&mut self, stack: &ItemStack) -> bool {
        if self.player.is_none() || empty(stack) {
            return false;
        }
        self.item_activation
            .activate(stack.clone(), self.particles.random());
        true
    }
}

/// `ItemStack.isEmpty`: air, or nothing left.
fn empty(stack: &ItemStack) -> bool {
    &*stack.item == "minecraft:air" || stack.count == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::native_entity_refs::tests::with_client_game;
    use horizon_client::motion::PlayerMotion;
    use horizon_core::geometry::Vec3;
    use mod_api::{ClientHost, Flow, Hooks, ItemActivationEvent, ModEntry};
    use mod_platform::testing::with_mods;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Copy)]
    enum Answer {
        Keep,
        Swap,
        Select,
        Skip,
    }

    struct Activation(Arc<Mutex<(Answer, u32)>>);

    #[mod_api::__subscriptions]
    impl Hooks for Activation {
        fn item_activation(
            &self,
            host: &dyn ClientHost,
            event: &mut ItemActivationEvent<'_>,
        ) -> Flow {
            let mut heard = self.0.lock().unwrap();
            heard.1 += 1;
            match heard.0 {
                Answer::Keep => Flow::Continue,
                Answer::Swap => {
                    *event.stack = diamond(host);
                    Flow::Continue
                }
                Answer::Select => {
                    event.stack.set_bundle_selected(0);
                    Flow::Continue
                }
                Answer::Skip => Flow::Cancel,
            }
        }
    }

    fn diamond(host: &dyn ClientHost) -> mod_api::ItemStack {
        let id = mod_api::Identifier::parse("minecraft:diamond").unwrap();
        mod_api::ItemStack::new(host.item_key(&id).unwrap(), 1).unwrap()
    }

    /// A totem saving the player asks the mods once: the animation shows the totem, the stack a
    /// mod changed it to, or nothing when one skipped it. A mod's own call is not asked.
    #[test]
    #[ignore = "daily"]
    fn a_mod_changes_or_skips_the_item_activation() {
        let heard: Arc<Mutex<(Answer, u32)>> = Arc::new(Mutex::new((Answer::Keep, 0)));
        let mods: mod_api::Mods = vec![ModEntry::new(
            "activation",
            Box::new(Activation(heard.clone())),
        )]
        .into();
        with_mods(mods, || {
            with_client_game(|game| {
                game.player = Some(PlayerMotion::new(game.motion, Vec3::ZERO).unwrap());
                let totem = ItemStack::new("minecraft:totem_of_undying", 1);
                let shown = |game: &mut Game<'_>, answer| {
                    heard.lock().unwrap().0 = answer;
                    game.item_activation.reset();
                    if let Some(stack) = game.ask_item_activation(totem.clone()) {
                        game.item_activation
                            .activate(stack, game.particles.random());
                    }
                    game.item_activation
                        .active()
                        .map(|s| (s.item.to_string(), s.count))
                };
                assert_eq!(
                    shown(game, Answer::Keep),
                    Some(("minecraft:totem_of_undying".into(), 1))
                );
                assert_eq!(
                    shown(game, Answer::Swap),
                    Some(("minecraft:diamond".into(), 1))
                );
                // A selection-only change is kept, though `ItemStack`'s equality ignores it.
                heard.lock().unwrap().0 = Answer::Select;
                let selected = game.ask_item_activation(totem.clone()).unwrap();
                assert_eq!(selected.data().map(|d| d.bundle_selected.0), Some(0));
                assert_eq!(shown(game, Answer::Skip), None);
                assert_eq!(heard.lock().unwrap().1, 4);

                game.item_activation.reset();
                let diamond = crate::game::api_values::stack_value(&diamond(&*game)).unwrap();
                assert!(game.show_item_activation(&diamond));
                assert_eq!(
                    game.item_activation.active().map(|s| s.item.to_string()),
                    Some("minecraft:diamond".into())
                );
                assert_eq!(heard.lock().unwrap().1, 4, "a mod's own call is not asked");
                game.player = None;
                assert!(!game.show_item_activation(&diamond));
            });
        });
    }
}
