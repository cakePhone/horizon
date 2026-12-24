use super::*;

impl Game<'_> {
    /// Just before `GuiGraphicsExtractor.itemCount` draws an item's count: the mods may replace
    /// `text`, empty it to hide the count, or change its ARGB `color`. Client-side.
    pub(in crate::game) fn native_item_count_text(
        &self,
        call: mod_api::__private::ItemCountTextCall<'_>,
    ) {
        self.fire_item_count_text(call);
    }

    /// `GuiGraphicsExtractor.itemCount`'s text for `stack` (`count_text`, else the count when it
    /// isn't 1), after the `item_count_text` listeners: the text to pass on, and the colour when
    /// a mod changed vanilla's white. Without a listener `count_text` passes through untouched.
    pub(in crate::game) fn item_count_text(
        &self,
        stack: &ItemStack,
        count_text: Option<String>,
    ) -> (Option<String>, Option<u32>) {
        // A mod may listen for its own items only (`scope = "item"`), which `listened` misses.
        let hook = mod_api::HookId::ItemCountText;
        if !(mod_api::__private::listened(hook) || mod_api::__private::has_part_hook(hook)) {
            return (count_text, None);
        }
        let mut text = match count_text {
            Some(text) if text.is_empty() => return (Some(text), None),
            Some(text) => text,
            None if stack.count != 1 => stack.count.to_string(),
            None => return (None, None),
        };
        let Ok(api_stack) = stack.try_into_api() else {
            return (Some(text), None);
        };
        const WHITE: u32 = 0xFFFF_FFFF;
        let mut color = WHITE;
        self.native_item_count_text(mod_api::__private::ItemCountTextCall {
            stack: &api_stack,
            text: &mut text,
            color: &mut color,
        });
        (Some(text), (color != WHITE).then_some(color))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::native_entity_refs::tests::with_client_game;
    use horizon_client::items::ItemStack;
    use mod_api::{
        ClientHost, Hooks, ItemCountTextEvent, ItemPart, ModEntry, Registrar, RegistrationContext,
    };
    use mod_platform::testing::with_mods;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Copy)]
    enum Answer {
        Keep,
        Short,
        Hide,
        Red,
    }

    type Heard = Arc<Mutex<(Answer, Vec<(u32, String, u32)>)>>;

    /// The apple's own part: `item_count_text` is scoped to the item (`scope = "item"`).
    #[derive(Clone)]
    struct Counts(Heard);

    #[mod_api::horizon_part]
    impl ItemPart for Counts {
        fn item_count_text(&self, _: &dyn ClientHost, event: &mut ItemCountTextEvent<'_>) {
            let mut heard = self.0.lock().unwrap();
            heard
                .1
                .push((event.stack.count(), event.text.clone(), event.color));
            match heard.0 {
                Answer::Keep => {}
                Answer::Short => *event.text = format!("{}k", event.stack.count() / 10),
                Answer::Hide => event.text.clear(),
                Answer::Red => event.color = 0xFFFF_5555,
            }
        }
    }

    struct Apples(Heard);

    #[mod_api::__subscriptions]
    impl Hooks for Apples {
        fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
            let key = r.item_key("minecraft:apple");
            r.item_part(key, Counts(self.0.clone()));
        }
    }

    /// A mod hears the count about to be drawn for its own item and may shorten it, hide it or
    /// recolour it; a stack of one, which shows no count, and other items are not asked about.
    #[test]
    #[ignore = "daily"]
    fn a_mod_changes_hides_and_recolours_its_item_s_count() {
        crate::game::in_own_process(
            "game::native_hooks::item_count_text::tests::a_mod_changes_hides_and_recolours_its_item_s_count",
            counts_change,
        );
    }

    fn counts_change() {
        let heard: Heard = Arc::new(Mutex::new((Answer::Keep, Vec::new())));
        let mods: mod_api::Mods =
            vec![ModEntry::new("counts", Box::new(Apples(heard.clone())))].into();
        with_mods(mods.clone(), || {
            crate::game::api_values::install_parts(&mods).unwrap();
            with_client_game(|game| {
                let apples = ItemStack::new("minecraft:apple", 40);
                let ask = |answer, stack: &ItemStack, text: Option<String>| {
                    heard.lock().unwrap().0 = answer;
                    game.item_count_text(stack, text)
                };
                assert_eq!(ask(Answer::Keep, &apples, None), (Some("40".into()), None));
                assert_eq!(heard.lock().unwrap().1, [(40, "40".into(), 0xFFFF_FFFF)]);
                assert_eq!(ask(Answer::Short, &apples, None), (Some("4k".into()), None));
                assert_eq!(
                    ask(Answer::Hide, &apples, None),
                    (Some(String::new()), None)
                );
                assert_eq!(
                    ask(Answer::Red, &apples, None),
                    (Some("40".into()), Some(0xFFFF_5555))
                );
                // A screen's own text arrives as it is.
                assert_eq!(
                    ask(Answer::Keep, &apples, Some("\u{a7}e40".into())),
                    (Some("\u{a7}e40".into()), None)
                );
                heard.lock().unwrap().1.clear();
                let one = ItemStack::new("minecraft:apple", 1);
                assert_eq!(ask(Answer::Short, &one, None), (None, None));
                let stone = ItemStack::new("minecraft:stone", 40);
                assert_eq!(ask(Answer::Short, &stone, None), (Some("40".into()), None));
                assert_eq!(
                    ask(Answer::Short, &apples, Some(String::new())),
                    (Some(String::new()), None)
                );
                assert!(
                    heard.lock().unwrap().1.is_empty(),
                    "nothing shows, nothing is asked"
                );
            });
        });
    }
}
