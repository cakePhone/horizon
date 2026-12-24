//! The attribute modifiers an item stack grants (`ItemStack.getAttributeModifiers`):
//! the stack's own `minecraft:attribute_modifiers` or its item's
//! (`ItemStack::default_attribute_modifiers`), then the mods' answer to
//! `item_attribute_modifier` (`ItemAttributeModifierEvent`). Every reader of a
//! stack's modifiers goes through here.
use horizon_core::equipment_slot::EquipmentSlot;
use horizon_items::item_data::ModifierRow;
use horizon_items::items::{ItemStack, Items};
use mod_api::{
    AttributeModifier, AttributeOperation, EquipmentSlotGroup, Identifier, ItemAttributeModifier,
    NamedSlotGroup,
};
use std::borrow::Cow;

/// The modifiers `stack` grants, with its item's from `items`.
pub fn attribute_modifiers<'a>(stack: &ItemStack, items: &'a Items) -> Cow<'a, [ModifierRow]> {
    modified(stack, stack.default_attribute_modifiers(items))
}

/// `attribute_modifiers` with the item's list given: `default`.
pub fn attribute_modifiers_or<'a>(
    stack: &ItemStack,
    default: &'a [ModifierRow],
) -> Cow<'a, [ModifierRow]> {
    modified(stack, stack.default_attribute_modifiers_or(default))
}

/// `rows` as the mods leave them. With no mod listening, or none changing
/// them, `rows` comes back as it was: borrowed, with nothing allocated for
/// a stack that has no list of its own.
fn modified<'a>(stack: &ItemStack, rows: Cow<'a, [ModifierRow]>) -> Cow<'a, [ModifierRow]> {
    if !mod_api::__private::listened(mod_api::HookId::ItemAttributeModifier) {
        return rows;
    }
    // A row the API can't name (an unknown operation, a malformed slot group
    // or a bad id) is kept as it is, ahead of the rest.
    let mut kept = Vec::new();
    let mut entries = Vec::with_capacity(rows.len());
    for row in rows.iter() {
        match entry(row) {
            Some(entry) => entries.push(entry),
            None => kept.push(row.clone()),
        }
    }
    let mut modifiers = mod_api::__private::game::item_attribute_modifiers(entries);
    crate::native_stack_hooks::attributes(stack, &mut modifiers);
    match mod_api::__private::game::changed_item_attribute_modifiers(modifiers) {
        Some(entries) => {
            kept.extend(entries.iter().map(row));
            Cow::Owned(kept)
        }
        None => rows,
    }
}

/// `EquipmentSlot`'s row name: `MainHand` is `mainhand`.
pub fn slot_name(slot: EquipmentSlot) -> &'static str {
    horizon_items::equipment::SLOT_NAMES[slot as usize]
}

/// `ItemAttributeModifiers.forEach(EquipmentSlot, ...)`: the rows of `rows` whose slot
/// group applies in `slot`, as API entries. Rows the API cannot name (an unknown
/// operation, a malformed id or slot group) are left out.
pub fn modifiers_for_slot(rows: &[ModifierRow], slot: EquipmentSlot) -> Vec<ItemAttributeModifier> {
    let name = slot_name(slot);
    rows.iter()
        .filter(|row| {
            crate::living_attributes::modifier_applies_covered(
                &row.slot,
                row.coverage.as_ref(),
                name,
            )
        })
        .filter_map(entry)
        .collect()
}

/// `EnchantmentHelper.forEachModifier(ItemStack, EquipmentSlot, ...)`: `stack`'s
/// enchantment attribute effects that apply in `slot`, as API entries. Vanilla
/// suffixes each effect's modifier id with `/<slot>` (`EnchantmentAttributeEffect
/// .getModifier(level, slot)`), which is kept here.
pub fn enchantment_modifiers_for_slot(
    enchantments: &horizon_items::enchant::Enchantments,
    stack: &ItemStack,
    slot: EquipmentSlot,
) -> Vec<ItemAttributeModifier> {
    let name = slot_name(slot);
    enchantments
        .modifier_rows_in_slot(stack, |group| {
            crate::living_attributes::modifier_applies_covered(group, None, name)
        })
        .into_iter()
        .filter_map(|mut row| {
            row.id = format!("{}/{name}", row.id);
            entry(&row)
        })
        .collect()
}

const SLOT_GROUPS: [(&str, EquipmentSlotGroup); 11] = [
    ("any", EquipmentSlotGroup::Any),
    ("mainhand", EquipmentSlotGroup::MainHand),
    ("offhand", EquipmentSlotGroup::OffHand),
    ("hand", EquipmentSlotGroup::Hand),
    ("feet", EquipmentSlotGroup::Feet),
    ("legs", EquipmentSlotGroup::Legs),
    ("chest", EquipmentSlotGroup::Chest),
    ("head", EquipmentSlotGroup::Head),
    ("armor", EquipmentSlotGroup::Armor),
    ("body", EquipmentSlotGroup::Body),
    ("saddle", EquipmentSlotGroup::Saddle),
];

fn entry(row: &ModifierRow) -> Option<ItemAttributeModifier> {
    let operation = match row.operation.as_str() {
        "add_value" => AttributeOperation::AddValue,
        "add_multiplied_base" => AttributeOperation::AddMultipliedBase,
        "add_multiplied_total" => AttributeOperation::AddMultipliedTotal,
        _ => return None,
    };
    let modifier = AttributeModifier::new(Identifier::parse(&row.id).ok()?, row.amount, operation);
    let attribute = Identifier::parse(&row.attribute).ok()?;
    if let Some((_, group)) = SLOT_GROUPS.iter().find(|(name, _)| *name == row.slot) {
        return Some(ItemAttributeModifier::new(attribute, modifier, *group));
    }
    // A name the vanilla groups do not use is a mod's slot group. Keep its text
    // exactly so it survives the round-trip; equipment evaluators do not apply
    // named groups yet (they only match vanilla names), so this stores the
    // modifier rather than making it take effect.
    NamedSlotGroup::new(row.slot.clone(), row.coverage.clone())
        .ok()
        .map(|group| ItemAttributeModifier::named(attribute, modifier, group))
}

fn row(entry: &ItemAttributeModifier) -> ModifierRow {
    let operation = match entry.modifier.operation {
        AttributeOperation::AddValue => "add_value",
        AttributeOperation::AddMultipliedBase => "add_multiplied_base",
        AttributeOperation::AddMultipliedTotal => "add_multiplied_total",
        _ => unreachable!("AttributeOperation: unhandled variant"),
    };
    let slot = if let Some(group) = &entry.named_slot {
        group.as_str()
    } else {
        match SLOT_GROUPS.iter().find(|(_, group)| *group == entry.slot) {
            Some((name, _)) => name,
            None => unreachable!("EquipmentSlotGroup: unhandled variant"),
        }
    };
    ModifierRow::new(
        &entry.attribute.to_string(),
        &entry.modifier.id.to_string(),
        entry.modifier.amount,
        operation,
        slot,
    )
    .with_coverage(
        entry
            .named_slot
            .as_ref()
            .and_then(|group| group.slots.clone()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every slot group and operation the API names reads back as the row it
    /// came from, and a mod's own group keeps its exact name.
    #[test]
    fn rows_and_entries_name_the_same_modifier() {
        for (slot, _) in SLOT_GROUPS {
            for operation in ["add_value", "add_multiplied_base", "add_multiplied_total"] {
                let source = ModifierRow::new("minecraft:luck", "test:charm", 0.5, operation, slot);
                let decoded = entry(&source).unwrap();
                assert!(decoded.named_slot.is_none());
                assert_eq!(row(&decoded), source);
            }
        }
        for slot in ["pocket", "curios:ring", "mod:accessory/slot"] {
            let source = ModifierRow::new("minecraft:luck", "test:charm", 0.5, "add_value", slot);
            let decoded = entry(&source).unwrap();
            assert_eq!(decoded.slot, EquipmentSlotGroup::Any);
            assert_eq!(decoded.named_slot.as_ref().unwrap().as_str(), slot);
            assert_eq!(row(&decoded), source);
        }
        // Named-group coverage survives entry to row and back, so
        // evaluators see the covered slots, not an unrestricted group.
        let covered = ModifierRow::new(
            "minecraft:attack_damage",
            "test:ring",
            5.0,
            "add_value",
            "curios:ring",
        )
        .with_coverage(Some(
            [horizon_core::equipment_slot::EquipmentSlot::OffHand]
                .into_iter()
                .collect(),
        ));
        let decoded = entry(&covered).unwrap();
        assert_eq!(decoded.named_slot.as_ref().unwrap().slots, covered.coverage);
        assert_eq!(row(&decoded), covered);
        // A malformed name is not a slot group the API can carry.
        let bad = ModifierRow::new(
            "minecraft:luck",
            "test:charm",
            0.5,
            "add_value",
            "Bad Name!",
        );
        assert!(entry(&bad).is_none());
    }

    /// Per-slot reads keep only the rows whose slot group covers the slot,
    /// including a mod group's declared coverage, and skip rows the API cannot
    /// name instead of losing the whole list.
    #[test]
    fn modifiers_for_slot_filters_groups_and_named_coverage() {
        let id = |text: &str| Identifier::parse(text).unwrap();
        let rows = vec![
            ModifierRow::new(
                "minecraft:attack_damage",
                "test:main",
                3.0,
                "add_value",
                "mainhand",
            ),
            ModifierRow::new("minecraft:armor", "test:any", 1.0, "add_value", "any"),
            ModifierRow::new("minecraft:luck", "test:hand", 0.5, "add_value", "hand"),
            ModifierRow::new("minecraft:armor", "test:armor", 2.0, "add_value", "armor"),
            ModifierRow::new(
                "minecraft:luck",
                "test:ring",
                1.5,
                "add_value",
                "curios:ring",
            )
            .with_coverage(Some([EquipmentSlot::OffHand].into_iter().collect())),
            ModifierRow::new("minecraft:luck", "test:bad", 1.0, "bad_op", "any"),
            ModifierRow::new("minecraft:luck", "Bad Id!", 1.0, "add_value", "any"),
        ];
        let ids = |slot| -> Vec<String> {
            modifiers_for_slot(&rows, slot)
                .into_iter()
                .map(|entry| entry.modifier.id.to_string())
                .collect()
        };
        assert_eq!(
            ids(EquipmentSlot::MainHand),
            ["test:main", "test:any", "test:hand"]
        );
        assert_eq!(
            ids(EquipmentSlot::OffHand),
            ["test:any", "test:hand", "test:ring"]
        );
        assert_eq!(ids(EquipmentSlot::Head), ["test:any", "test:armor"]);
        assert_eq!(ids(EquipmentSlot::Body), ["test:any"]);
        let main = modifiers_for_slot(&rows, EquipmentSlot::MainHand);
        assert_eq!(main[0].attribute, id("minecraft:attack_damage"));
        assert_eq!(main[0].slot, EquipmentSlotGroup::MainHand);
        assert_eq!(main[0].modifier.amount, 3.0);
        let ring = modifiers_for_slot(&rows, EquipmentSlot::OffHand)
            .into_iter()
            .find(|entry| entry.modifier.id == id("test:ring"))
            .expect("named modifier covers the off hand");
        assert_eq!(
            ring.named_slot.as_ref().unwrap().slots,
            Some([EquipmentSlot::OffHand].into_iter().collect())
        );
    }

    /// Enchantment attribute effects of a slot take vanilla's `/<slot>`
    /// modifier id and keep the enchantment's slot group.
    #[test]
    fn enchantment_modifiers_for_slot_suffixes_slot_and_filters() {
        let definition = serde_json::json!({
            "description": "Respiration",
            "max_level": 3,
            "supported_items": "minecraft:diamond_helmet",
            "weight": 2,
            "min_cost": {"base": 1, "per_level_above_first": 0},
            "max_cost": {"base": 1, "per_level_above_first": 0},
            "anvil_cost": 4,
            "slots": ["head"],
            "effects": {"minecraft:attributes": [{
                "attribute": "minecraft:oxygen_bonus",
                "id": "minecraft:enchantment.respiration",
                "amount": {"type": "minecraft:linear", "base": 1.0, "per_level_above_first": 1.0},
                "operation": "add_value"
            }]}
        });
        let enchantments = horizon_items::enchant::Enchantments::default()
            .with_entries([("minecraft:respiration", &definition)])
            .unwrap()
            .unwrap();
        let mut helmet = ItemStack::new("minecraft:diamond_helmet", 1);
        helmet.enchant("minecraft:respiration", 3);
        let head = enchantment_modifiers_for_slot(&enchantments, &helmet, EquipmentSlot::Head);
        assert_eq!(head.len(), 1);
        assert_eq!(
            head[0].attribute,
            Identifier::parse("minecraft:oxygen_bonus").unwrap()
        );
        assert_eq!(
            head[0].modifier.id,
            Identifier::parse("minecraft:enchantment.respiration/head").unwrap()
        );
        assert_eq!(head[0].modifier.amount, 3.0);
        assert_eq!(head[0].modifier.operation, AttributeOperation::AddValue);
        assert_eq!(head[0].slot, EquipmentSlotGroup::Head);
        assert!(
            enchantment_modifiers_for_slot(&enchantments, &helmet, EquipmentSlot::Chest).is_empty()
        );
    }

    /// An enchantment whose slot groups overlap grants each of its effects once in a slot,
    /// two effects that look alike included.
    #[test]
    fn overlapping_slot_groups_grant_an_effect_once() {
        let effect = serde_json::json!({
            "attribute": "minecraft:armor",
            "id": "test:guard",
            "amount": 2.0,
            "operation": "add_value"
        });
        let definition = serde_json::json!({
            "description": "Guard",
            "max_level": 1,
            "supported_items": "minecraft:diamond_sword",
            "weight": 1,
            "min_cost": {"base": 1, "per_level_above_first": 0},
            "max_cost": {"base": 1, "per_level_above_first": 0},
            "anvil_cost": 1,
            "slots": ["any", "mainhand", "hand"],
            "effects": {"minecraft:attributes": [effect.clone(), effect]}
        });
        let enchantments = horizon_items::enchant::Enchantments::default()
            .with_entries([("test:guard", &definition)])
            .unwrap()
            .unwrap();
        let mut sword = ItemStack::new("minecraft:diamond_sword", 1);
        sword.enchant("test:guard", 1);
        let main = enchantment_modifiers_for_slot(&enchantments, &sword, EquipmentSlot::MainHand);
        assert_eq!(main.len(), 2, "one entry per effect, not per slot group");
        assert_eq!(main[0].slot, EquipmentSlotGroup::Any);
        assert_eq!(
            enchantment_modifiers_for_slot(&enchantments, &sword, EquipmentSlot::Head).len(),
            2
        );
    }
}
