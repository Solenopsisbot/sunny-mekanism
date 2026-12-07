// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The transmitter block's own declaration (`BlockTransmitter`, `BlockSmallTransmitter`,
//! `BlockLargeTransmitter`): its numbers, its shape source, and which tier it belongs to.
//!
//! Mekanism builds each transmitter block from a `BlockTypeTile` carrying `AttributeTier` and a
//! description; `BlockTransmitter` then sets `strength(1, 6)`, `pushReaction(IMMOVEABLE)` and, when
//! the tier has one, the tier's map colour. The shape is not declared: `getRealShape` builds it from
//! the block entity's six connection types (`shapes_from_block_entity` here), and the configurator
//! shows one part at a time (`getShape` with the configurator held), which the port leaves to E10.
//!
//! # What a declaration sets
//!
//! | Java | Port |
//! |---|---|
//! | `properties.strength(1, 6)` | `hardness = 1.0`, `explosion_resistance = 6.0` |
//! | `properties.pushReaction(IMMOVEABLE)` | `push_reaction = Immoveable` |
//! | `properties.mapColor(tier.getBaseTier().getMapColor())` | `map_color` |
//! | `isPathfindable` → false | the `block_path_type` part answers `Blocked` |
//! | `getRealShape` | `shapes_from_block_entity` |
//! | `getOcclusionShape` → centre | `occludes = false`: a transmitter lets light past |
//!
//! The template is `minecraft:stone` for the same reason the port's machine blocks use it: the
//! declaration overrides every fact a transmitter differs in, and stone's own rules are the vanilla
//! defaults a `Properties.of()` block starts from.

use mekanism_api::tier::BaseTier;
use mod_api::PushReaction;

use crate::kind::{TransmitterType, block_path, family};

/// The vanilla block a transmitter declaration copies.
pub const TEMPLATE: &str = "minecraft:stone";

/// `MapColor.COLOR_ORANGE` (`DiversionTransporter`'s explicit colour).
pub const DIVERSION_MAP_COLOR: u8 = 15;

/// `MapColor.DEEPSLATE`, the colour of `BlockResourceInfo.STEEL`
/// (`RestrictiveTransporter`'s explicit colour).
pub const STEEL_MAP_COLOR: u8 = 58;

/// `BlockTransmitter`'s declaration: hardness 1, resistance 6, immovable by pistons, a shape the
/// block entity publishes, and the tier's map colour unless `map_color` says otherwise.
pub fn declare(declaration: &mut mod_api::Block, kind: TransmitterType, tier: BaseTier) {
    declaration.properties.hardness = Some(1.0);
    declaration.properties.explosion_resistance = Some(6.0);
    declaration.properties.push_reaction = Some(PushReaction::Immoveable);
    // `Properties.of()` takes the correct tool from nothing: a transmitter is broken by hand.
    declaration.properties.requires_tool = Some(false);
    declaration.properties.map_color = Some(map_color(kind, tier));
    // `getRealShape` is the block entity's: the six connection stubs and the core.
    declaration.shapes_from_block_entity = true;
    // `getOcclusionShape` answers the core alone, so a transmitter never hides a neighbour's face.
    declaration.properties.occludes = Some(false);
}

/// The block's map colour: the two special transporters have their own, every other kind uses its
/// base tier's (`BlockTransmitter`'s constructor).
pub const fn map_color(kind: TransmitterType, tier: BaseTier) -> u8 {
    match kind {
        TransmitterType::DiversionTransporter => DIVERSION_MAP_COLOR,
        TransmitterType::RestrictiveTransporter => STEEL_MAP_COLOR,
        _ => tier.map_color_id(),
    }
}

/// The registry id of `kind` at `tier` (`mekanism:basic_universal_cable`), shared by the block and
/// its block entity type's id.
pub fn id(kind: TransmitterType, tier: BaseTier) -> String {
    format!("mekanism:{}", block_path(kind, tier))
}

/// The translation key a transmitter's description line uses
/// (`MekanismLang.DESCRIPTION_CABLE` and friends).
pub const fn description_key(kind: TransmitterType) -> &'static str {
    match family(kind) {
        mekanism_transmitters::Kind::Energy => "description.mekanism.cable",
        mekanism_transmitters::Kind::Fluid => "description.mekanism.pipe",
        mekanism_transmitters::Kind::Chemical => "description.mekanism.tube",
        mekanism_transmitters::Kind::Heat => "description.mekanism.conductor",
        // `createTransporter`: the three transporters share `DESCRIPTION_TRANSPORTER`.
        mekanism_transmitters::Kind::Item => "description.mekanism.transporter",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_declaration_carries_block_transmitters_numbers() {
        // `BlockTransmitter`'s constructor: `properties.strength(1, 6).pushReaction(IMMOVEABLE)`,
        // and the tier's map colour from `AttributeTier`.
        let mut block = mod_api::Block::new("mekanism:basic_universal_cable", TEMPLATE);
        declare(&mut block, TransmitterType::UniversalCable, BaseTier::Basic);
        assert_eq!(block.properties.hardness, Some(1.0));
        assert_eq!(block.properties.explosion_resistance, Some(6.0));
        assert_eq!(
            block.properties.push_reaction,
            Some(PushReaction::Immoveable)
        );
        assert_eq!(
            block.properties.map_color,
            Some(BaseTier::Basic.map_color_id())
        );
        assert!(
            block.shapes_from_block_entity,
            "the shape comes from the tile"
        );
        assert_eq!(block.properties.occludes, Some(false));
    }

    #[test]
    fn all_transmitters_use_the_vanilla_stone_sound_source() {
        // BlockTransmitter.java:52–62 leaves the default stone sound on the block properties.
        for tile in crate::tile::all_types() {
            let mut block = mod_api::Block::new(id(tile.kind, tile.tier), TEMPLATE);
            declare(&mut block, tile.kind, tile.tier);
            let source = block
                .properties
                .sounds
                .as_deref()
                .unwrap_or(&block.template);
            assert_eq!(source, "minecraft:stone", "{}", block.id);
        }
    }

    #[test]
    fn the_two_special_transporters_have_their_own_colours() {
        // `RESTRICTIVE_TRANSPORTER` uses `BlockResourceInfo.STEEL`'s map colour (deepslate) and
        // `DIVERSION_TRANSPORTER` uses `MapColor.COLOR_ORANGE`.
        assert_eq!(
            map_color(TransmitterType::RestrictiveTransporter, BaseTier::Basic),
            58
        );
        assert_eq!(
            map_color(TransmitterType::DiversionTransporter, BaseTier::Basic),
            15
        );
        assert_eq!(
            map_color(TransmitterType::MechanicalPipe, BaseTier::Ultimate),
            BaseTier::Ultimate.map_color_id()
        );
        assert_eq!(BaseTier::Ultimate.map_color_id(), 16);
    }

    #[test]
    fn a_description_key_follows_the_family() {
        assert_eq!(
            description_key(TransmitterType::UniversalCable),
            "description.mekanism.cable"
        );
        assert_eq!(
            description_key(TransmitterType::DiversionTransporter),
            "description.mekanism.transporter"
        );
        assert_eq!(
            id(TransmitterType::PressurizedTube, BaseTier::Elite),
            "mekanism:elite_pressurized_tube"
        );
    }
}
