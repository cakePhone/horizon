//! Per-slot attribute modifier reads of an item type and of a stack.
use super::ItemStack;
use crate::game::native_entity_refs::tests::with_game;
use mod_api::{
    AttributeOperation, EquipmentSlot, EquipmentSlotGroup, Identifier, ItemAttributeModifier,
};

fn id(text: &str) -> Identifier {
    Identifier::parse(text).unwrap()
}

fn modifier<'a>(entries: &'a [ItemAttributeModifier], name: &str) -> &'a ItemAttributeModifier {
    entries
        .iter()
        .find(|entry| entry.modifier.id == id(name))
        .unwrap_or_else(|| panic!("missing modifier {name}"))
}

#[test]
#[ignore = "daily"]
fn attribute_modifier_reads_split_item_defaults_from_effective_per_slot() {
    with_game(|game| {
        let sword = game.item_key(&id("minecraft:diamond_sword")).unwrap();
        let default = game
            .item_default_attribute_modifiers(sword, EquipmentSlot::MainHand)
            .unwrap();
        assert_eq!(
            default.len(),
            2,
            "diamond sword: attack damage and attack speed"
        );
        let damage = modifier(&default, "minecraft:base_attack_damage");
        assert_eq!(damage.attribute, id("minecraft:attack_damage"));
        assert!((damage.modifier.amount - 6.0).abs() < 1e-9);
        assert_eq!(damage.modifier.operation, AttributeOperation::AddValue);
        assert_eq!(damage.slot, EquipmentSlotGroup::MainHand);
        let speed = modifier(&default, "minecraft:base_attack_speed");
        assert_eq!(speed.attribute, id("minecraft:attack_speed"));
        assert!((speed.modifier.amount + 2.4).abs() < 1e-5);
        assert!(
            game.item_default_attribute_modifiers(sword, EquipmentSlot::OffHand)
                .unwrap()
                .is_empty()
        );
        let stick = game.item_key(&id("minecraft:stick")).unwrap();
        assert!(
            game.item_default_attribute_modifiers(stick, EquipmentSlot::MainHand)
                .unwrap()
                .is_empty()
        );

        // The stack's own component replaces the item default list; the item
        // default read keeps the prototype list.
        let mut stack = ItemStack::new("minecraft:diamond_sword", 1);
        let effective = game
            .item_stack_attribute_modifiers(&stack, EquipmentSlot::MainHand)
            .unwrap();
        assert_eq!(effective.len(), 2);
        assert_eq!(
            modifier(&effective, "minecraft:base_attack_damage")
                .modifier
                .amount,
            6.0
        );
        stack.data_mut().set_other(
            "minecraft:attribute_modifiers",
            Some(horizon_client::scoreboard::json_to_tag(
                &serde_json::json!([{
                    "type": "minecraft:luck",
                    "amount": 1.5,
                    "id": "test:lucky",
                    "operation": "add_value",
                    "slot": "mainhand"
                }]),
            )),
        );
        let overridden = game
            .item_stack_attribute_modifiers(&stack, EquipmentSlot::MainHand)
            .unwrap();
        assert_eq!(overridden.len(), 1);
        let lucky = modifier(&overridden, "test:lucky");
        assert_eq!(lucky.attribute, id("minecraft:luck"));
        assert_eq!(lucky.modifier.amount, 1.5);
        assert_eq!(lucky.slot, EquipmentSlotGroup::MainHand);
        assert!(
            game.item_stack_attribute_modifiers(&stack, EquipmentSlot::OffHand)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            game.item_default_attribute_modifiers(sword, EquipmentSlot::MainHand)
                .unwrap()
                .len(),
            2,
            "the item default is unchanged by a stack override"
        );

        // Effective per-slot reads include the enchantment's attribute effect
        // with vanilla's `/<slot>` id suffix, while the item default does not.
        let mut helmet = ItemStack::new("minecraft:diamond_helmet", 1);
        assert_eq!(
            game.item_stack_attribute_modifiers(&helmet, EquipmentSlot::Head)
                .unwrap()
                .len(),
            2
        );
        helmet.enchant("minecraft:respiration", 3);
        let enchanted = game
            .item_stack_attribute_modifiers(&helmet, EquipmentSlot::Head)
            .unwrap();
        assert_eq!(enchanted.len(), 3);
        let respiration = modifier(&enchanted, "minecraft:enchantment.respiration/head");
        assert_eq!(respiration.attribute, id("minecraft:oxygen_bonus"));
        assert_eq!(respiration.modifier.amount, 3.0);
        assert_eq!(respiration.modifier.operation, AttributeOperation::AddValue);
        assert_eq!(respiration.slot, EquipmentSlotGroup::Head);
        assert!(
            game.item_stack_attribute_modifiers(&helmet, EquipmentSlot::Chest)
                .unwrap()
                .is_empty()
        );
        let helmet_item = game.item_key(&id("minecraft:diamond_helmet")).unwrap();
        assert_eq!(
            game.item_default_attribute_modifiers(helmet_item, EquipmentSlot::Head)
                .unwrap()
                .len(),
            2
        );

        // An item the registry does not hold; an `ItemKey` always names one it does.
        let ghost = ItemStack::new("minecraft:no_such_item", 1);
        assert!(
            game.item_stack_attribute_modifiers(&ghost, EquipmentSlot::MainHand)
                .is_none()
        );
    });
}
