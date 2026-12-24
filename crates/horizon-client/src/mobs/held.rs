//! `ItemInHandLayer`: what a mob's hands show, for the game's held item layer
//! and for the mobs whose hands the frame pool draws with their bodies
//! ([`super::skin_batch`]).

use super::render::{self, HeldTransforms};
use super::skin::Skin;
use super::{Mob, MobData, Species, gear};
use crate::dynamic_light::Luminance;
use crate::hud::Rect;
use crate::item_render::ItemRenderer;
use crate::items::ItemStack;
use horizon_assets::item_model::DisplayContext;
use horizon_items::equipment::{MAINHAND, OFFHAND};

/// What the gear and the mob's own state add to a held stack before its model is
/// resolved. `others_gear`: the mob is no local player, whose stacks are whole.
pub fn dress(mob: &Mob, slot: usize, others_gear: bool, stack: &mut ItemStack) {
    if others_gear && gear::enchanted(mob, slot) {
        // The gear's enchantments are not tracked, only that it has some.
        stack.enchant("minecraft:unbreaking", 1);
    }
    if &*stack.item == "minecraft:crossbow" && mob.extra.flag2 {
        stack.data_mut().charged = vec![ItemStack::new("minecraft:arrow", 1)];
    }
}

/// The display context of a hand, and the ordinal the item model is seeded with.
/// PandaHoldsItemLayer, FoxHeldItemLayer and DolphinCarryingItemLayer show the
/// item as it lies on the ground.
pub fn context(species: Species, left: bool) -> (DisplayContext, i32) {
    match (species, left) {
        (Species::Panda | Species::Fox | Species::Witch | Species::Dolphin, _) => {
            (DisplayContext::Ground, 7)
        }
        (_, true) => (DisplayContext::ThirdPersonLeftHand, 1),
        (_, false) => (DisplayContext::ThirdPersonRightHand, 2),
    }
}

/// The block light an item glowing in HDR output is drawn in.
pub fn item_hdr_light_level(hdr_light: u8, light: u32) -> u32 {
    let block = ((light >> 8) & 0xff).max(u32::from(hdr_light) * 16);
    (light & !0xff00) | block << 8
}

/// `ItemRenderState::submit_skinned_poses`' sink of an item drawn in the level.
pub fn sink(
    (hdr_tier, hdr_light): (u8, u8),
    light: u32,
    lights: (glam::Vec3, glam::Vec3),
) -> (u32, Option<(glam::Vec3, glam::Vec3)>, u8) {
    (
        item_hdr_light_level(hdr_light, light),
        (hdr_light == 0).then_some(lights),
        hdr_tier,
    )
}

/// Whether the hands are all a mob holds and carries: no worn or carried block,
/// head item or potion that the game's other layers draw.
pub fn only_hands(mob: &Mob) -> bool {
    mob.extra.head_id().is_none()
        && (mob.extra.main_hand_id().is_some() || mob.extra.off_hand_id().is_some())
        && !matches!(
            mob.species(),
            Species::SnowGolem
                | Species::Mooshroom
                | Species::IronGolem
                | Species::CopperGolem
                | Species::Enderman
                | Species::SulfurCube
                | Species::Witch
        )
}

/// What drawing hands away from the game reads.
pub struct HandItems<'a> {
    pub renderer: &'a ItemRenderer,
    pub sprites: &'a std::collections::HashMap<String, Rect>,
    pub luminance: &'a Luminance,
    pub hdr_on: bool,
    /// The level's two diffuse lights.
    pub lights: (glam::Vec3, glam::Vec3),
}

/// Both hands of an [`only_hands`] mob into `skin`, when each stack's model is a
/// static one that draws posed. False leaves the hands to the game, and `skin`
/// with part of them to take back.
#[expect(
    clippy::too_many_arguments,
    reason = "what a layer is drawn from: the mob, its light and hands, and the frame's items"
)]
pub(super) fn draw(
    mob: &Mob,
    alpha: f32,
    camera: glam::DVec3,
    light: u32,
    data: &MobData,
    hands: &HeldTransforms,
    items: &HandItems<'_>,
    skin: &mut Skin<'_>,
) -> bool {
    for (slot, hand_slot, off_hand) in [(MAINHAND, gear::MAIN, false), (OFFHAND, gear::OFF, true)] {
        if mob.extra.slot_stack(slot).is_none() {
            continue;
        }
        let left = off_hand != mob.main_arm_left();
        let Some(mut stack) = render::held_item_stack(&mob.extra, off_hand) else {
            continue;
        };
        let Some(t) = hands
            .get(left)
            .or_else(|| render::held_item_transform(mob, alpha, camera, data, left))
        else {
            continue;
        };
        dress(mob, hand_slot, true, &mut stack);
        let (display, _) = context(mob.species(), left);
        let Some(cached) = items.renderer.resolve_static_stack(&stack, display) else {
            return false;
        };
        let hdr = items.luminance.item_hdr(&stack.item, items.hdr_on);
        if !cached.state.submit_skinned_poses(
            items.renderer,
            items.sprites,
            &[t],
            sink(hdr, light, items.lights),
            skin,
        ) {
            return false;
        }
    }
    true
}
