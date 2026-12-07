// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Which pieces of the MekaSuit's model one armour piece draws (`MekaSuitArmor.createQuads`).
//!
//! # The problem Mekanism solves here
//!
//! There is one model for the whole suit. Each of the four armour pieces draws the pieces whose name
//! carries its slot (`helmet_…`, `chest_…`, `leggings_…`, `boots_…`), minus the pieces a module
//! replaces (`override_jetpack_chest_body_back_exo_brace_pack` replaces
//! `chest_body_back_exo_brace_pack`), plus the pieces of whichever modules are installed *and*
//! enabled *and* currently active. Two more rules keep a piece from being drawn twice when two armour
//! pieces are worn: a `shared_` piece belongs to the lower slot unless the neighbour that shares it
//! is missing, and an `excl_` piece is drawn only when its neighbour is missing.
//!
//! # The key
//!
//! The result depends on four things: which modules are installed and active, which suit pieces are
//! worn, and whether a Meka-Tool is in either hand. Mekanism hashes those into a `QuickHash` and
//! caches the resulting part lists. [`SuitKey`] is the same key as one word, so computing it costs no
//! allocation and the cache is a lookup on [`SuitKey`].
//!
//! # What draws what
//!
//! A plan is [`SuitPlan::parts`] per [`ModelPos`] and per pass: opaque, emissive (`_led`) and
//! translucent (`glass`), which Mekanism draws with three render types. Sunrise's mod API draws a
//! resolved model whole, so this package computes the *subset* — and drawing a named subset of a
//! resolved model is the one thing the API does not do yet (`docs/gaps/port-e11.md`): the suit's
//! texture is not an atlas sprite either, so it needs a mod-made dynamic texture as well.
//!
//! What *is* drawn here are the pieces that are items: the jetpack and the scuba tank on the chest,
//! the free-runner boots on a leg. [`draw_chest_item`] and [`draw_free_runner`] pose an item stack
//! exactly as `ChestArmor` and `FreeRunnerArmor` do.

pub mod layers;
pub mod parts;
pub mod pose;

use crate::armor::pose::{ChestItemPose, FreeRunnerLeg, FreeRunnerPose, ModelPos};
use mod_api::{
    BlockEntityDrawContext, FrameModel, Identifier, ItemDisplayContext, ItemStack, PartPose,
};

// The `ArmourSlot` here is Mekanism's `EquipmentSlot` limited to the four armour slots, in the
// order `EquipmentSlot` declares them, because `MekaSuitArmor.HELMET`/`BODYARMOR`/`PANTS`/`BOOTS`
// name an adjacent slot and compare their ordinals.
/// One of the four armour slots (`EquipmentSlot`, in its own order: head, chest, legs, feet).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum ArmourSlot {
    Head = 0,
    Chest = 1,
    Legs = 2,
    Feet = 3,
}

impl ArmourSlot {
    pub const ALL: [Self; 4] = [Self::Head, Self::Chest, Self::Legs, Self::Feet];

    /// `EquipmentSlot.ordinal()`, which the `shared_` rule compares.
    pub const fn ordinal(self) -> u8 {
        self as u8
    }

    /// Its index in [`Self::ALL`].
    pub const fn index(self) -> usize {
        self as usize
    }

    /// The keyword the suit model puts in a piece's name (`MekaSuitArmor.checkEquipment`).
    pub const fn keyword(self) -> &'static str {
        match self {
            Self::Head => "helmet",
            Self::Chest => "chest",
            Self::Legs => "leggings",
            Self::Feet => "boots",
        }
    }

    /// `MekaSuitArmor.checkEquipment`.
    pub fn draws(self, name: &str) -> bool {
        name.contains(self.keyword())
    }

    /// The slot sharing pieces with this one: `MekaSuitArmor.HELMET`'s `CHEST`, `PANTS`'s `FEET`, and
    /// the other way round.
    pub const fn adjacent(self) -> Self {
        match self {
            Self::Head => Self::Chest,
            Self::Chest => Self::Head,
            Self::Legs => Self::Feet,
            Self::Feet => Self::Legs,
        }
    }
}

/// One registered module's model spec (`MekaSuitArmor.ModuleModelSpec`): the prefix that names its
/// pieces, the module it belongs to and the armour piece whose plan its pieces join.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleSpec {
    /// The module's registry id.
    pub module: Identifier,
    /// The piece whose plan the module's model belongs to (`slotType`).
    pub slot: ArmourSlot,
    /// The prefix: `jetpack`, `modulator`, `elytra` (`name`).
    pub name: String,
}

impl ModuleSpec {
    /// `ModuleModelSpec.score`: where this spec's prefix starts in `name`, or -1 when the name is not
    /// this spec's. The best spec for a name is the one with the smallest score, so a module whose
    /// name contains another's wins.
    pub fn score(&self, name: &str) -> i32 {
        match name.find(&self.prefix()) {
            Some(index) => index as i32,
            None => -1,
        }
    }

    fn prefix(&self) -> String {
        format!("{}_", self.name)
    }

    /// `processOverrideName(part, name)`: the piece an override replaces.
    ///
    /// Java's `replaceFirst` here removes the `override_` tag and then the spec's own prefix, so
    /// `override_jetpack_chest_body_back_exo_brace_pack` replaces `chest_body_back_exo_brace_pack`.
    pub fn process_override_name(&self, part: &str) -> String {
        process_override_name(part, &self.name)
    }
}

/// `MekaSuitArmor.processOverrideName(part, name)`.
pub fn process_override_name(part: &str, name: &str) -> String {
    let without_tag = part.replacen(OVERRIDDEN_TAG, "", 1);
    without_tag.replacen(&format!("{name}_"), "", 1)
}

/// The tag an override's part name carries (`MekaSuitArmor.OVERRIDDEN_TAG`).
pub const OVERRIDDEN_TAG: &str = "override_";
/// The tag a piece shared between two armour slots carries (`SHARED_TAG`).
pub const SHARED_TAG: &str = "shared_";
/// The tag a piece drawn only when its neighbour slot is missing carries (`EXCLUSIVE_TAG`).
pub const EXCLUSIVE_TAG: &str = "excl_";
/// The tag a translucent piece carries (`GLASS_TAG`).
pub const GLASS_TAG: &str = "glass";
/// The tag an emissive piece carries (`EMISSIVE_TAG`).
pub const EMISSIVE_TAG: &str = "_led";

/// How many module specs one [`SuitKey`] can record. Mekanism has three built-in suit module models
/// (jetpack, colour modulator, elytra) and an add-on module adds its own; two bits a spec, four for
/// the worn suit and two for the Meka-Tools have to fit one `u64`.
pub const MAX_SPECS: usize = 28;

/// The four facts a suit plan depends on, packed into one word
/// (`MekaSuitArmor.key`'s `QuickHash`).
///
/// Two bits per spec: not enabled, enabled but inactive, enabled and active. Then one bit per worn
/// suit piece and one per hand holding a Meka-Tool. Building one never allocates, so a renderer can
/// build it every frame and look its plan up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SuitKey(u64);

impl SuitKey {
    /// The key of a wearer with no modules and no suit pieces.
    pub const EMPTY: Self = Self(0);

    /// Records the state of spec `index`: `None` for a module that is not installed or not enabled,
    /// `Some(active)` for one that is (`spec.isActive(state)`).
    pub fn set_spec(&mut self, index: usize, active: Option<bool>) {
        debug_assert!(
            index < MAX_SPECS,
            "a suit key holds at most {MAX_SPECS} specs"
        );
        let shift = 2 + 2 * index as u32;
        let bits = match active {
            None => 0,
            Some(false) => 1,
            Some(true) => 2,
        };
        self.0 = (self.0 & !(0b11 << shift)) | (bits << shift);
    }

    /// The spec's state as [`Self::set_spec`] recorded it.
    pub fn spec(&self, index: usize) -> Option<bool> {
        let shift = 2 + 2 * index as u32;
        match (self.0 >> shift) & 0b11u64 {
            0 => None,
            1 => Some(false),
            _ => Some(true),
        }
    }

    /// Records which suit pieces are worn (`wornParts`).
    pub fn set_worn(&mut self, slots: [bool; 4]) {
        let mut bits = self.0 & !(0b1111u64 << SUIT_SHIFT);
        for (index, worn) in slots.into_iter().enumerate() {
            if worn {
                bits |= 1u64 << (SUIT_SHIFT + index as u32);
            }
        }
        self.0 = bits;
    }

    /// Whether an armour piece is worn.
    pub fn is_worn(&self, slot: ArmourSlot) -> bool {
        self.0 & (1u64 << (SUIT_SHIFT + slot.index() as u32)) != 0
    }

    /// Records whether a Meka-Tool is in each hand (`hasMekaToolLeft`, `hasMekaToolRight`).
    pub fn set_meka_tools(&mut self, left: bool, right: bool) {
        let mut bits = self.0 & !(0b11u64 << TOOL_SHIFT);
        if left {
            bits |= 1u64 << TOOL_SHIFT;
        }
        if right {
            bits |= 1u64 << (TOOL_SHIFT + 1);
        }
        self.0 = bits;
    }

    /// Whether the left hand holds a Meka-Tool.
    pub fn meka_tool_left(&self) -> bool {
        self.0 & (1u64 << TOOL_SHIFT) != 0
    }

    /// Whether the right hand holds a Meka-Tool.
    pub fn meka_tool_right(&self) -> bool {
        self.0 & (1u64 << (TOOL_SHIFT + 1)) != 0
    }

    /// The raw word, for a diagnostic.
    pub const fn bits(&self) -> u64 {
        self.0
    }
}

/// Where the worn-suit bits start in [`SuitKey`].
const SUIT_SHIFT: u32 = 2 + 2 * MAX_SPECS as u32;
/// Where the Meka-Tool bits start in [`SuitKey`].
const TOOL_SHIFT: u32 = SUIT_SHIFT + 4;

// The key is one `u64`: two bits a spec, four for the worn suit and two for the Meka-Tools.
const _: () = assert!(
    TOOL_SHIFT + 2 <= 64,
    "MAX_SPECS does not fit a u64 suit key"
);

/// The pieces of one pass of one position: what draws opaque, emissive and translucent
/// (`MekaSuitArmor.PartData`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PassParts {
    /// Pieces drawn with the suit's cut-out, lit material (`opaque`).
    pub opaque: Vec<&'static str>,
    /// Pieces drawn with the eyes material, so they glow (`emissive`).
    pub emissive: Vec<&'static str>,
    /// Pieces drawn with the translucent material (`translucent`).
    pub translucent: Vec<&'static str>,
}

impl PassParts {
    /// Whether this position draws anything at all.
    pub fn is_empty(&self) -> bool {
        self.opaque.is_empty() && self.emissive.is_empty() && self.translucent.is_empty()
    }

    /// Every piece of the position, in the order it was added.
    pub fn all(&self) -> impl Iterator<Item = &'static str> {
        self.opaque
            .iter()
            .chain(&self.emissive)
            .chain(&self.translucent)
            .copied()
    }
}

/// One armour piece's whole plan: the pieces each position draws (`Map<ModelPos, PartData>`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SuitPlan {
    positions: [PassParts; 8],
}

impl SuitPlan {
    /// The pieces `pos` draws.
    pub fn parts(&self, pos: crate::armor::pose::ModelPos) -> &PassParts {
        &self.positions[pos.index()]
    }

    /// The positions that draw anything, in Mekanism's order.
    pub fn drawn(&self) -> impl Iterator<Item = (crate::armor::pose::ModelPos, &PassParts)> {
        crate::armor::pose::ModelPos::ALL
            .into_iter()
            .map(|pos| (pos, self.parts(pos)))
            .filter(|(_, parts)| !parts.is_empty())
    }

    /// Whether the plan draws nothing (`armorQuads.isEmpty()`).
    pub fn is_empty(&self) -> bool {
        self.positions.iter().all(PassParts::is_empty)
    }
}

/// The models a plan is built from: the suit's own pieces and each module model's, with the specs
/// that name their pieces (`MekanismModelCache.MEKASUIT`, `MEKASUIT_MODULES`).
#[derive(Clone, Debug, Default)]
pub struct SuitModels {
    /// The suit model's piece names (`entity/mekasuit.obj`).
    pub suit: &'static [&'static str],
    /// Each module model's piece names, in registration order (`entity/mekasuit_modules.obj` and any
    /// add-on's).
    pub modules: Vec<&'static [&'static str]>,
    /// Every registered module model spec, indexed as [`SuitKey::set_spec`] numbers them.
    pub specs: Vec<ModuleSpec>,
    /// The Meka-Tools' piece names, whose `override_` pieces the suit does not draw itself
    /// (`MekanismModelCache.getOverrideMekaToolParts`).
    pub meka_tools: [&'static [&'static str]; 2],
}

impl SuitModels {
    /// Mekanism's own models: the suit, its module model and the two Meka-Tools.
    pub fn mekanism(specs: Vec<ModuleSpec>) -> Self {
        Self {
            suit: &parts::MEKASUIT,
            modules: vec![&parts::MEKASUIT_MODULES],
            specs,
            meka_tools: [&parts::MEKATOOL_LEFT, &parts::MEKATOOL_RIGHT],
        }
    }

    /// The pieces a Meka-Tool's model overrides, which the suit leaves to the tool
    /// (`calculateOverrideMekaToolParts`): every `override_` piece with the tag and the tool's prefix
    /// removed.
    pub fn meka_tool_overrides(&self, left: bool) -> Vec<String> {
        override_parts(self.meka_tools[usize::from(!left)], "mekatool")
    }
}

/// `calculateOverrideMekaToolParts`: the pieces `names` overrides, under the suit's own name.
fn override_parts(names: &[&str], prefix: &str) -> Vec<String> {
    names
        .iter()
        .filter(|name| name.contains(OVERRIDDEN_TAG))
        .map(|name| process_override_name(name, prefix))
        .collect()
}

/// The three module model specs Mekanism registers (`ClientRegistration`): the jetpack and the
/// gravitational modulating unit on the chest, the elytra on the chest and only when its wearer is
/// fall-flying (the caller decides that from the frame and passes it as the spec's active flag).
pub fn builtin_specs() -> Vec<ModuleSpec> {
    [
        ("jetpack", "mekanism:jetpack_unit"),
        ("modulator", "mekanism:gravitational_modulating_unit"),
        ("elytra", "mekanism:elytra_unit"),
    ]
    .into_iter()
    .map(|(name, module)| ModuleSpec {
        module: Identifier::parse(module).expect("Mekanism's own module ids are valid"),
        slot: ArmourSlot::Chest,
        name: name.to_string(),
    })
    .collect()
}

/// The spec naming a piece: the one whose prefix starts earliest in its name
/// (`ModuleOBJModelData.reload`'s best-score loop), or `None` when no spec names it.
fn spec_for(specs: &[ModuleSpec], name: &str) -> Option<usize> {
    let mut best: Option<(i32, usize)> = None;
    for (index, spec) in specs.iter().enumerate() {
        let score = spec.score(name);
        if score != -1 && best.is_none_or(|(best_score, _)| score < best_score) {
            best = Some((score, index));
        }
    }
    best.map(|(_, index)| index)
}

/// Whether a module model's piece is drawn when its module is inactive: the name carries
/// `inactive_<prefix>` (`"inactive_" + matchingSpec.name + "_"`).
pub fn is_inactive_piece(spec: &ModuleSpec, name: &str) -> bool {
    name.contains(&format!("inactive_{}_", spec.name))
}

/// Builds `slot`'s plan for `key` (`MekaSuitArmor.createQuads`).
///
/// This is Mekanism's own walk, in its own order: the modules first (so an override replaces the
/// suit's piece), then the suit's pieces in file order, each piece classified as opaque, emissive
/// (`_led`) or translucent (`glass`). Within a pass, pieces are listed in the order the models hold
/// them; Mekanism keeps them in a `HashSet`, so its order is not defined, and one fixed order is a
/// refinement of its look rather than a difference in it.
pub fn plan(specs: &[ModuleSpec], key: SuitKey, slot: ArmourSlot) -> SuitPlan {
    plan_models(&SuitModels::mekanism(specs.to_vec()), key, slot)
}

/// [`plan`] against the models a caller supplies (an add-on registers module models of its own).
pub fn plan_models(models: &SuitModels, key: SuitKey, slot: ArmourSlot) -> SuitPlan {
    let specs = &models.specs;
    // The pieces each module model draws for this plan (`specialQuadsToRender`).
    let mut module_pieces: Vec<Vec<&'static str>> = vec![Vec::new(); models.modules.len()];
    // The suit piece an override replaces, with the model and the name replacing it (`overrides`).
    let mut overrides: Vec<(String, usize, &'static str)> = Vec::new();

    // The pieces a Meka-Tool's model draws are not the suit's (`ignored`).
    let mut ignored: Vec<String> = Vec::new();
    if slot == ArmourSlot::Chest {
        if key.meka_tool_left() {
            ignored.extend(models.meka_tool_overrides(true));
        }
        if key.meka_tool_right() {
            ignored.extend(models.meka_tool_overrides(false));
        }
    }

    // The modules' pieces, matched to their specs by name, and their overrides.
    for (index, spec) in specs.iter().enumerate() {
        let Some(active) = key.spec(index) else {
            continue;
        };
        for (model_index, model) in models.modules.iter().enumerate() {
            for &name in model.iter() {
                if spec_for(specs, name) != Some(index) {
                    continue;
                }
                // An active module draws its active pieces, an inactive one its inactive pieces.
                if is_inactive_piece(spec, name) == active {
                    continue;
                }
                if name.contains(OVERRIDDEN_TAG) {
                    overrides.push((spec.process_override_name(name), model_index, name));
                }
                if slot == spec.slot {
                    module_pieces[model_index].push(name);
                }
            }
        }
    }

    // The suit's own pieces, in file order, minus the ones its neighbours take and the Meka-Tool's.
    let mut overridden: Vec<(&'static str, usize)> = Vec::new();
    let mut kept: Vec<&'static str> = Vec::new();
    for &name in models.suit.iter() {
        if !slot.draws(name) {
            continue;
        }
        if name.starts_with(EXCLUSIVE_TAG) && key.is_worn(slot.adjacent()) {
            continue;
        }
        if name.starts_with(SHARED_TAG)
            && key.is_worn(slot.adjacent())
            && slot.adjacent().ordinal() > slot.ordinal()
        {
            continue;
        }
        if ignored.iter().any(|ignored| ignored == name) {
            continue;
        }
        match overrides.iter().find(|(replaced, _, _)| replaced == name) {
            // An override draws the module's piece, in the module's own pass.
            Some((_, model_index, replacement)) => overridden.push((*replacement, *model_index)),
            None => kept.push(name),
        }
    }

    let mut plan = SuitPlan::default();
    for pos in ModelPos::ALL {
        for (model_index, pieces) in module_pieces.iter().enumerate() {
            add_pieces(&mut plan, pos, pieces.iter().copied());
            add_pieces(
                &mut plan,
                pos,
                overridden
                    .iter()
                    .filter(|(_, index)| *index == model_index)
                    .map(|(name, _)| *name),
            );
        }
        add_pieces(&mut plan, pos, kept.iter().copied());
    }
    plan
}

/// Adds `pieces` to `pos`'s pass lists, by the tag each name carries (`parseTransparency`).
///
/// A name already present is not added twice: Mekanism keeps each model's pieces in a `Set`, and an
/// override's name arrives both as the module's own piece and as the piece it replaces.
fn add_pieces(plan: &mut SuitPlan, pos: ModelPos, pieces: impl IntoIterator<Item = &'static str>) {
    let parts = &mut plan.positions[pos.index()];
    for name in pieces {
        if ModelPos::get(name) != Some(pos) {
            continue;
        }
        let list = if name.contains(GLASS_TAG) {
            &mut parts.translucent
        } else if name.contains(EMISSIVE_TAG) {
            &mut parts.emissive
        } else {
            &mut parts.opaque
        };
        if !list.contains(&name) {
            list.push(name);
        }
    }
}

/// Applies a posed body part to `draw`: vanilla's `ModelPart.translateAndRotate`, which moves by the
/// part's position in texels (sixteen to a block), turns about z, then y, then x, and scales last.
pub fn apply_part_pose(draw: &mut dyn BlockEntityDrawContext, pose: PartPose) {
    draw.translate([pose.x / 16.0, pose.y / 16.0, pose.z / 16.0]);
    let to_degrees = 180.0 / std::f32::consts::PI;
    draw.rotate_about([0.0, 0.0, 1.0], pose.z_rot * to_degrees, [0.0; 3]);
    draw.rotate_about([0.0, 1.0, 0.0], pose.y_rot * to_degrees, [0.0; 3]);
    draw.rotate_about([1.0, 0.0, 0.0], pose.x_rot * to_degrees, [0.0; 3]);
    draw.scale([pose.x_scale, pose.y_scale, pose.z_scale]);
}

/// Draws `stack` as `ChestArmor` draws a jetpack or a scuba tank: under the body's pose, at the
/// chest item's offset and flipped over (`ChestArmor.render`).
///
/// Returns false when the body has no `body` part (an unusual model) or the stack has no model; the
/// caller then draws nothing, as `ChestArmor` does when the frame carried no chest render state.
pub fn draw_chest_item(
    draw: &mut dyn BlockEntityDrawContext,
    body: Option<&dyn FrameModel>,
    jetpack: bool,
    is_baby: bool,
    age_scale: f32,
    stack: &ItemStack,
) -> bool {
    let Some(pose) = body
        .and_then(|body| body.part("body"))
        .filter(|part| part.visible)
        .map(|part| part.pose())
    else {
        return false;
    };
    draw.push();
    apply_part_pose(draw, pose);
    let ChestItemPose { translation, scale } = pose::chest_item_pose(jetpack, is_baby, age_scale);
    draw.translate(translation);
    draw.scale(scale);
    let drawn = draw.item(stack, ItemDisplayContext::Fixed, None, 0);
    draw.pop();
    drawn
}

/// Draws a free-runner boot on `leg` as `FreeRunnerArmor.render` does, under the leg's own pose.
///
/// Returns false when the body has no such leg or the stack has no model.
pub fn draw_free_runner(
    draw: &mut dyn BlockEntityDrawContext,
    body: Option<&dyn FrameModel>,
    leg: FreeRunnerLeg,
    is_baby: bool,
    age_scale: f32,
    stack: &ItemStack,
) -> bool {
    let part_name = match leg {
        FreeRunnerLeg::Left => "left_leg",
        FreeRunnerLeg::Right => "right_leg",
    };
    let Some(pose) = body
        .and_then(|body| body.part(part_name))
        .filter(|part| part.visible)
        .map(|part| part.pose())
    else {
        return false;
    };
    draw.push();
    apply_part_pose(draw, pose);
    let FreeRunnerPose { translation, scale } = pose::free_runner_pose(leg, is_baby, age_scale);
    draw.translate(translation);
    draw.scale(scale);
    let drawn = draw.item(stack, ItemDisplayContext::Fixed, None, 0);
    draw.pop();
    drawn
}

/// Draws a worn scuba mask on the `head` bone (`ItemScubaMask.java:17`,
/// `models/item/scuba_mask.json` `"head"` display transform).
///
/// Returns false when the body has no visible `head` part or the stack has no model.
pub fn draw_scuba_mask(
    draw: &mut dyn BlockEntityDrawContext,
    body: Option<&dyn FrameModel>,
    is_baby: bool,
    age_scale: f32,
    stack: &ItemStack,
) -> bool {
    let Some(pose) = body
        .and_then(|body| body.part("head"))
        .filter(|part| part.visible)
        .map(|part| part.pose())
    else {
        return false;
    };
    draw.push();
    apply_part_pose(draw, pose);
    if is_baby {
        draw.scale([age_scale, age_scale, age_scale]);
    }
    let drawn = draw.item(stack, ItemDisplayContext::Head, None, 0);
    draw.pop();
    drawn
}

/// The order `MekanismArmorLayer.submit` draws the four armour pieces in: chest, legs, feet, head.
///
/// A suit piece worn on the chest can carry a piece the leggings would otherwise draw (a `shared_`
/// piece), so the order decides who draws what; the port keeps Mekanism's.
pub const ARMOUR_LAYER_ORDER: [ArmourSlot; 4] = [
    ArmourSlot::Chest,
    ArmourSlot::Legs,
    ArmourSlot::Feet,
    ArmourSlot::Head,
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::armor::pose::ModelPos;

    /// Mekanism's own three module specs (`ClientRegistration`).
    fn specs() -> Vec<ModuleSpec> {
        builtin_specs()
    }

    /// The key of a wearer with the named modules installed and active, in `specs()`' order.
    fn key_with(modules: &[Option<bool>]) -> SuitKey {
        let mut key = SuitKey::EMPTY;
        for (index, active) in modules.iter().enumerate() {
            key.set_spec(index, *active);
        }
        key
    }

    #[test]
    fn a_chest_piece_with_no_modules_draws_the_chest_and_both_arms() {
        let specs = specs();
        let chest_plan = plan(&specs, SuitKey::EMPTY, ArmourSlot::Chest);
        let body = chest_plan.parts(ModelPos::Body);
        assert!(body.opaque.contains(&"chest_body"));
        assert!(body.opaque.contains(&"chest_body_plate1"));
        // An arm piece belongs to the chest, because its name carries `chest`.
        assert!(
            chest_plan
                .parts(ModelPos::LeftArm)
                .opaque
                .contains(&"chest_left_arm_brace1")
        );
        // No helmet piece is drawn by the chest.
        assert!(chest_plan.parts(ModelPos::Head).is_empty());
        // And a helmet's plan has no chest pieces.
        let helmet = plan(&specs, SuitKey::EMPTY, ArmourSlot::Head);
        assert!(helmet.parts(ModelPos::Body).is_empty());
        assert!(
            helmet
                .parts(ModelPos::Head)
                .opaque
                .contains(&"helmet_head_main")
        );
    }

    #[test]
    fn the_led_pieces_are_emissive_and_nothing_of_the_suit_is_translucent() {
        let specs = specs();
        let helmet = plan(&specs, SuitKey::EMPTY, ArmourSlot::Head);
        let head = helmet.parts(ModelPos::Head);
        assert!(head.emissive.contains(&"helmet_head_led1"));
        assert!(!head.opaque.contains(&"helmet_head_led1"));
        let chest = plan(&specs, SuitKey::EMPTY, ArmourSlot::Chest);
        assert!(
            chest
                .parts(ModelPos::Body)
                .emissive
                .contains(&"chest_body_led1")
        );
        // Every `glass` piece in Mekanism's models is a module's (the modulator's tank), so the
        // suit's own pieces draw none.
        for slot in ArmourSlot::ALL {
            let slot_plan = plan(&specs, SuitKey::EMPTY, slot);
            for pos in ModelPos::ALL {
                assert!(
                    slot_plan.parts(pos).translucent.is_empty(),
                    "{slot:?} drew a translucent suit piece"
                );
            }
        }
    }

    #[test]
    fn a_shared_piece_belongs_to_the_piece_whose_neighbour_shares_it() {
        let specs = specs();
        let shared = "shared_chest_leggings_body_brace1";
        // The chest's neighbour is the helmet, the leggings' is the feet: with all three worn the
        // chest draws the brace and the leggings leave it alone.
        let mut all = SuitKey::EMPTY;
        all.set_worn([false, true, true, true]);
        assert!(
            plan(&specs, all, ArmourSlot::Chest)
                .parts(ModelPos::Body)
                .opaque
                .contains(&shared)
        );
        assert!(
            !plan(&specs, all, ArmourSlot::Legs)
                .parts(ModelPos::Body)
                .opaque
                .contains(&shared)
        );
        // With only the chest and the leggings worn the leggings draw it too: their neighbour is
        // the feet, and nothing is worn there. That is Mekanism's own pairing (`PANTS` shares with
        // `FEET`), not a mistake in the port.
        let mut chest_and_legs = SuitKey::EMPTY;
        chest_and_legs.set_worn([false, true, true, false]);
        assert!(
            plan(&specs, chest_and_legs, ArmourSlot::Legs)
                .parts(ModelPos::Body)
                .opaque
                .contains(&shared)
        );
        // Only the leggings worn: the leggings must draw it, or the brace would be missing.
        let mut legs_only = SuitKey::EMPTY;
        legs_only.set_worn([false, false, true, false]);
        assert!(
            plan(&specs, legs_only, ArmourSlot::Legs)
                .parts(ModelPos::Body)
                .opaque
                .contains(&shared)
        );
    }

    #[test]
    fn a_shared_boot_piece_goes_to_the_boots_when_the_leggings_are_worn() {
        let specs = specs();
        let shared = "shared_boots_leggings_right_leg_exo_frame";
        let mut both = SuitKey::EMPTY;
        both.set_worn([false, false, true, true]);
        let boots = plan(&specs, both, ArmourSlot::Feet);
        let legs = plan(&specs, both, ArmourSlot::Legs);
        assert!(boots.parts(ModelPos::RightLeg).opaque.contains(&shared));
        assert!(!legs.parts(ModelPos::RightLeg).opaque.contains(&shared));
        // The boots alone draw it.
        let mut boots_only = SuitKey::EMPTY;
        boots_only.set_worn([false, false, false, true]);
        assert!(
            plan(&specs, boots_only, ArmourSlot::Feet)
                .parts(ModelPos::RightLeg)
                .opaque
                .contains(&shared)
        );
    }

    #[test]
    fn an_exclusive_piece_is_drawn_only_when_the_neighbour_slot_is_missing() {
        let specs = specs();
        // `excl_boots_right_leg_shin_plate` belongs to the boots; their neighbour is the leggings.
        let alone = plan(&specs, SuitKey::EMPTY, ArmourSlot::Feet);
        assert!(
            alone
                .parts(ModelPos::RightLeg)
                .opaque
                .contains(&"excl_boots_right_leg_shin_plate")
        );
        let mut with_leggings = SuitKey::EMPTY;
        with_leggings.set_worn([false, false, true, true]);
        let with = plan(&specs, with_leggings, ArmourSlot::Feet);
        assert!(
            !with
                .parts(ModelPos::RightLeg)
                .opaque
                .contains(&"excl_boots_right_leg_shin_plate")
        );
        // The legs' exclusive piece is drawn while the boots are missing, and dropped when they are
        // worn (the leggings' neighbour is the feet, as above).
        let legs_alone = plan(&specs, SuitKey::EMPTY, ArmourSlot::Legs);
        assert!(
            !legs_alone
                .parts(ModelPos::RightLeg)
                .opaque
                .iter()
                .any(|name| name.starts_with(EXCLUSIVE_TAG)),
            "the exclusive pieces are the boots' and the chest's, not the leggings'"
        );
    }

    #[test]
    fn a_module_piece_is_drawn_only_while_its_module_is_enabled_and_active() {
        let specs = specs();
        // The jetpack is spec 0. Not installed: its wings are not drawn.
        let without = plan(&specs, SuitKey::EMPTY, ArmourSlot::Chest);
        assert!(
            !without
                .parts(ModelPos::Body)
                .opaque
                .contains(&"jetpack_body_left_wing")
        );
        // Enabled but inactive: the inactive pieces draw instead (their names carry `left_arm` and
        // `right_arm` before `left_wing` and `right_wing`, so they belong to the arms). The elytra
        // is spec 2, and it is the only module with pieces for both states.
        let inactive = key_with(&[None, None, Some(false)]);
        let inactive_plan = plan(&specs, inactive, ArmourSlot::Chest);
        assert!(
            inactive_plan
                .parts(ModelPos::RightArm)
                .opaque
                .contains(&"inactive_elytra_right_arm_right_wing_base")
        );
        assert!(
            !inactive_plan
                .parts(ModelPos::RightWing)
                .opaque
                .iter()
                .any(|name| name.starts_with("inactive_"))
        );
        // Active: the wing draws.
        let active = key_with(&[None, None, Some(true)]);
        let active_plan = plan(&specs, active, ArmourSlot::Chest);
        assert!(
            active_plan
                .parts(ModelPos::LeftWing)
                .opaque
                .contains(&"elytra_left_wing_base")
        );
    }

    #[test]
    fn a_module_override_replaces_the_suit_piece_it_names() {
        let specs = specs();
        let active = key_with(&[Some(true)]);
        let with_jetpack = plan(&specs, active, ArmourSlot::Chest);
        let body = with_jetpack.parts(ModelPos::Body);
        // The pack's brace is replaced by the jetpack's own pack piece...
        assert!(!body.opaque.contains(&"chest_body_back_exo_brace_pack"));
        assert!(
            body.opaque
                .contains(&"override_jetpack_chest_body_back_exo_brace_pack")
        );
        // ...and it is drawn once, not once as the module's piece and once as the override.
        let count = body
            .all()
            .filter(|name| *name == "override_jetpack_chest_body_back_exo_brace_pack")
            .count();
        assert_eq!(count, 1);
        // A chest with no module still draws the suit's.
        let plain = plan(&specs, SuitKey::EMPTY, ArmourSlot::Chest);
        assert!(
            plain
                .parts(ModelPos::Body)
                .opaque
                .contains(&"chest_body_back_exo_brace_pack")
        );
    }

    #[test]
    fn a_meka_tool_in_a_hand_takes_its_finger_pieces_from_the_suit() {
        let specs = specs();
        // The chest normally draws the left arm's fingers.
        let plain = plan(&specs, SuitKey::EMPTY, ArmourSlot::Chest);
        assert!(
            plain
                .parts(ModelPos::LeftArm)
                .opaque
                .contains(&"chest_left_arm_finger1")
        );
        // With a Meka-Tool in the left hand, they are the tool's to draw.
        let mut held = SuitKey::EMPTY;
        held.set_meka_tools(true, false);
        let with_tool = plan(&specs, held, ArmourSlot::Chest);
        assert!(
            !with_tool
                .parts(ModelPos::LeftArm)
                .opaque
                .contains(&"chest_left_arm_finger1")
        );
        // The right arm keeps its fingers.
        assert!(
            with_tool
                .parts(ModelPos::RightArm)
                .opaque
                .contains(&"chest_right_arm_finger1")
        );
        // A helmet's plan never consults the hands.
        let mut held_helmet = SuitKey::EMPTY;
        held_helmet.set_meka_tools(true, true);
        assert_eq!(
            plan(&specs, held_helmet, ArmourSlot::Head),
            plan(&specs, SuitKey::EMPTY, ArmourSlot::Head)
        );
    }

    #[test]
    fn an_override_name_drops_the_tag_and_the_module_prefix() {
        assert_eq!(
            process_override_name("override_jetpack_chest_body_back_exo_brace_pack", "jetpack"),
            "chest_body_back_exo_brace_pack"
        );
        // A Meka-Tool's own pieces are ignored by the suit, so its overrides name the suit's piece.
        assert_eq!(
            process_override_name("override_mekatool_chest_left_arm_finger4", "mekatool"),
            "chest_left_arm_finger4"
        );
    }

    #[test]
    fn a_spec_scores_the_position_of_its_prefix() {
        let spec = &specs()[0];
        assert_eq!(spec.name, "jetpack");
        assert_eq!(spec.score("jetpack_body_left_wing"), 0);
        assert_eq!(spec.score("override_jetpack_chest_body"), 9);
        assert_eq!(spec.score("modulator_body_top"), -1);
        // The modulator's prefix is inside `gravitational_modulating_unit`'s pieces only, so a
        // jetpack piece is never the modulator's.
        assert_eq!(spec_for(&specs(), "jetpack_body_left_wing"), Some(0));
        assert_eq!(spec_for(&specs(), "modulator_body_top"), Some(1));
        assert_eq!(spec_for(&specs(), "elytra_left_wing_base"), Some(2));
        assert_eq!(spec_for(&specs(), "chest_body_plate1"), None);
    }

    #[test]
    fn a_key_round_trips_every_field() {
        let mut key = SuitKey::EMPTY;
        assert_eq!(key, SuitKey::EMPTY);
        key.set_spec(0, Some(true));
        key.set_spec(3, Some(false));
        key.set_worn([true, false, true, false]);
        key.set_meka_tools(false, true);
        assert_eq!(key.spec(0), Some(true));
        assert_eq!(key.spec(1), None);
        assert_eq!(key.spec(3), Some(false));
        assert!(key.is_worn(ArmourSlot::Head));
        assert!(!key.is_worn(ArmourSlot::Chest));
        assert!(key.is_worn(ArmourSlot::Legs));
        assert!(!key.meka_tool_left());
        assert!(key.meka_tool_right());
        // Two keys built the same way are equal, so a cache finds the earlier plan.
        let mut same = SuitKey::EMPTY;
        same.set_spec(0, Some(true));
        same.set_spec(3, Some(false));
        same.set_worn([true, false, true, false]);
        same.set_meka_tools(false, true);
        assert_eq!(key, same);
        assert_eq!(key.bits(), same.bits());
        // Setting a field again replaces it rather than adding to it: clear every field and the key
        // is empty again.
        same.set_spec(0, None);
        same.set_spec(3, None);
        same.set_worn([false; 4]);
        same.set_meka_tools(false, false);
        assert_eq!(same, SuitKey::EMPTY);
    }

    #[test]
    fn a_plan_lists_only_the_positions_it_draws() {
        let specs = specs();
        let boots = plan(&specs, SuitKey::EMPTY, ArmourSlot::Feet);
        let positions: Vec<ModelPos> = boots.drawn().map(|(pos, _)| pos).collect();
        assert_eq!(positions, vec![ModelPos::LeftLeg, ModelPos::RightLeg]);
        // Both legs' pieces are in their own position.
        assert!(
            boots
                .parts(ModelPos::LeftLeg)
                .opaque
                .contains(&"boots_left_leg_base1")
        );
        let count: usize = boots.drawn().map(|(_, parts)| parts.all().count()).sum();
        assert_eq!(
            count,
            parts::MEKASUIT
                .iter()
                .filter(|name| ArmourSlot::Feet.draws(name))
                .count(),
            "every boot piece draws exactly once"
        );
    }
}
