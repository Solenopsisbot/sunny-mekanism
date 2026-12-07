// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The module's block declarations (`GeneratorsBlocks`) and the one block class it adds
//! (`BlockReactorGlass`).
//!
//! Java's `GeneratorsBlocks` registers each block as a `BlockTileModel`, `BlockTile`,
//! `BlockBasicMultiblock` or a class of its own; the attributes come from its block type. In the
//! port the declaration is [`BlockDecl`] — the block type, the prefab class
//! ([`PrefabKind`](mekanism_blocks::prefab::PrefabKind)), the map colour and whether the block is
//! fluid-loggable — and [`declare`] turns it into a `mod_api::Block` the core mod submits in
//! `Hooks::blocks` (`LATER(core)`).
//!
//! `BlockReactorGlass` is the one block class here: `BlockStructuralGlass` plus a `skipRendering`
//! rule for the fusion laser focus matrix, so a reactor's glass does not draw the face it shares
//! with that block. Sunrise states skip-rendering as data
//! (`BlockProperties::skip_rendering`), so [`reactor_glass_skip_rendering`] is that rule.

use crate::block_types;
use crate::ids;
use mekanism_blocks::content::blocktype::BlockType;
use mekanism_blocks::prefab::{
    PrefabKind, apply_declaration, glass_properties, multiblock_properties, tile_properties,
};
use mod_api::{Block, FaceRule};

/// One block's declaration (`GeneratorsBlocks`' `BLOCKS.register…` call).
#[derive(Clone, Debug)]
pub struct BlockDecl {
    /// The block's id inside the module's namespace.
    pub name: &'static str,
    /// Its block type.
    pub block_type: BlockType,
    /// Which prefab block class it is.
    pub prefab: PrefabKind,
    /// Its map colour id, for the blocks Java gives an explicit one
    /// (`BlockResourceInfo.STEEL.getMapColor()` ones are the core's, `LATER(core)`).
    pub map_color: Option<u8>,
    /// Whether it is fluid-loggable (`BlockTileModel` / `BlockBaseModel`).
    pub fluid_logged: bool,
}

impl BlockDecl {
    /// The block's full id (`mekanismgenerators:<name>`).
    pub fn id(&self) -> String {
        ids::block_id(self.name)
    }

    /// The `mod_api::Block` the core mod submits in `Hooks::blocks`.
    pub fn declare(&self) -> Block {
        declare(self)
    }
}

/// Vanilla `MapColor` ids the module uses (`MapColor.METAL`, `.COLOR_BLUE`, …).
pub mod map_colors {
    /// `MapColor.METAL`.
    pub const METAL: u8 = 6;
    /// `MapColor.CLAY`.
    pub const CLAY: u8 = 9;
    /// `MapColor.COLOR_ORANGE`.
    pub const COLOR_ORANGE: u8 = 15;
    /// `MapColor.COLOR_GRAY`.
    pub const COLOR_GRAY: u8 = 21;
    /// `MapColor.COLOR_LIGHT_GRAY`.
    pub const COLOR_LIGHT_GRAY: u8 = 22;
    /// `MapColor.COLOR_BLUE`.
    pub const COLOR_BLUE: u8 = 25;
    /// `MapColor.COLOR_BLACK`.
    pub const COLOR_BLACK: u8 = 29;
}

/// The declaration of every block the module registers, in `GeneratorsBlocks`' order, read from the
/// block types so the two tables cannot disagree.
pub fn all() -> Vec<BlockDecl> {
    let mut decls = Vec::with_capacity(ids::BLOCKS.len());
    let push = |decls: &mut Vec<BlockDecl>,
                name: &'static str,
                block_type: BlockType,
                prefab: PrefabKind,
                map_color: Option<u8>,
                fluid_logged: bool| {
        decls.push(BlockDecl {
            name,
            block_type,
            prefab,
            map_color,
            fluid_logged,
        });
    };

    // The six generators: `BlockTileModel`, so fluid-loggable.
    push(
        &mut decls,
        ids::HEAT_GENERATOR_BLOCK,
        block_types::heat_generator(),
        PrefabKind::TileModel,
        Some(map_colors::METAL),
        true,
    );
    push(
        &mut decls,
        ids::SOLAR_GENERATOR_BLOCK,
        block_types::solar_generator(),
        PrefabKind::TileModel,
        Some(map_colors::COLOR_BLUE),
        true,
    );
    push(
        &mut decls,
        ids::GAS_BURNING_GENERATOR_BLOCK,
        block_types::gas_burning_generator(),
        PrefabKind::TileModel,
        // `BlockResourceInfo.STEEL.getMapColor()`: the core's resource table (`LATER(core)`).
        None,
        true,
    );
    push(
        &mut decls,
        ids::BIO_GENERATOR_BLOCK,
        block_types::bio_generator(),
        PrefabKind::TileModel,
        None,
        true,
    );
    push(
        &mut decls,
        ids::ADVANCED_SOLAR_GENERATOR_BLOCK,
        block_types::advanced_solar_generator(),
        PrefabKind::TileModel,
        Some(map_colors::COLOR_BLUE),
        true,
    );
    push(
        &mut decls,
        ids::WIND_GENERATOR_BLOCK,
        block_types::wind_generator(),
        PrefabKind::TileModel,
        Some(map_colors::METAL),
        true,
    );

    // The turbine's seven and fission's and fusion's ten, from their type tables.
    let turbine_prefabs: [(&str, PrefabKind, Option<u8>, bool); 7] = [
        ("turbine_rotor", PrefabKind::Tile, None, false),
        ("rotational_complex", PrefabKind::Tile, None, false),
        (
            "electromagnetic_coil",
            PrefabKind::Tile,
            Some(map_colors::COLOR_BLACK),
            false,
        ),
        (
            "turbine_casing",
            PrefabKind::BasicMultiblock,
            Some(map_colors::CLAY),
            false,
        ),
        (
            "turbine_valve",
            PrefabKind::BasicMultiblock,
            Some(map_colors::CLAY),
            false,
        ),
        (
            "turbine_vent",
            PrefabKind::BasicMultiblock,
            Some(map_colors::COLOR_GRAY),
            false,
        ),
        (
            "saturating_condenser",
            PrefabKind::Tile,
            Some(map_colors::COLOR_GRAY),
            false,
        ),
    ];
    for block_type in block_types::turbine_types() {
        if let Some((_, prefab, map_color, fluid)) = turbine_prefabs
            .iter()
            .find(|(name, ..)| Some(*name) == block_name(&block_type))
        {
            decls.push(BlockDecl {
                name: block_name(&block_type).expect("a named type"),
                block_type,
                prefab: *prefab,
                map_color: *map_color,
                fluid_logged: *fluid,
            });
        }
    }

    // The reactor glass, the only glass block.
    push(
        &mut decls,
        ids::REACTOR_GLASS_BLOCK,
        block_types::reactor_glass(),
        PrefabKind::Glass,
        None,
        false,
    );

    let fission_prefabs: [(&str, PrefabKind, Option<u8>); 5] = [
        (
            "fission_reactor_casing",
            PrefabKind::BasicMultiblock,
            Some(map_colors::COLOR_LIGHT_GRAY),
        ),
        (
            "fission_reactor_port",
            PrefabKind::BasicMultiblock,
            Some(map_colors::COLOR_LIGHT_GRAY),
        ),
        (
            "fission_reactor_logic_adapter",
            PrefabKind::BasicMultiblock,
            Some(map_colors::COLOR_LIGHT_GRAY),
        ),
        ("fission_fuel_assembly", PrefabKind::TileModel, None),
        (
            "control_rod_assembly",
            PrefabKind::TileModel,
            Some(map_colors::METAL),
        ),
    ];
    for block_type in block_types::fission_types() {
        if let Some((_, prefab, map_color)) = fission_prefabs
            .iter()
            .find(|(name, ..)| Some(*name) == block_name(&block_type))
        {
            decls.push(BlockDecl {
                name: block_name(&block_type).expect("a named type"),
                block_type,
                prefab: *prefab,
                map_color: *map_color,
                fluid_logged: matches!(prefab, PrefabKind::TileModel),
            });
        }
    }

    let fusion_prefabs: [(&str, PrefabKind, Option<u8>, bool); 5] = [
        (
            "fusion_reactor_controller",
            PrefabKind::BasicMultiblock,
            Some(map_colors::COLOR_ORANGE),
            false,
        ),
        (
            "fusion_reactor_frame",
            PrefabKind::BasicMultiblock,
            None,
            false,
        ),
        (
            "fusion_reactor_port",
            PrefabKind::BasicMultiblock,
            None,
            false,
        ),
        (
            "fusion_reactor_logic_adapter",
            PrefabKind::BasicMultiblock,
            None,
            false,
        ),
        ("laser_focus_matrix", PrefabKind::Tile, None, false),
    ];
    for block_type in block_types::fusion_types() {
        if let Some((_, prefab, map_color, fluid)) = fusion_prefabs
            .iter()
            .find(|(name, ..)| Some(*name) == block_name(&block_type))
        {
            decls.push(BlockDecl {
                name: block_name(&block_type).expect("a named type"),
                block_type,
                prefab: *prefab,
                map_color: *map_color,
                fluid_logged: *fluid,
            });
        }
    }

    decls
}

/// The path of a declaration's id (`mekanismgenerators:turbine_casing` → `turbine_casing`).
fn block_name(block_type: &BlockType) -> Option<&'static str> {
    let id = block_type.id();
    let path = id.split_once(':')?.1;
    ids::BLOCKS.iter().copied().find(|name| *name == path)
}

/// The vanilla template a machine declaration copies (`minecraft:iron_block` is what package C2's
/// machine declarations use).
pub const MACHINE_TEMPLATE: &str = "minecraft:iron_block";

/// The vanilla template a glass block copies.
pub const GLASS_TEMPLATE: &str = "minecraft:glass";

/// Turns a declaration into a `mod_api::Block` (`BlockTile.defaultProperties` +
/// `apply_declaration`), as `BlockType::declare` does for a type.
pub fn declare(decl: &BlockDecl) -> Block {
    let template = if decl.prefab == PrefabKind::Glass {
        GLASS_TEMPLATE
    } else {
        MACHINE_TEMPLATE
    };
    let mut block = Block::new(decl.id(), template);
    // The declaration's own prefab class decides the properties: a block type's `prefab` is the
    // class it *describes*, and a multiblock piece's type is a plain tile type.
    match decl.prefab {
        PrefabKind::BasicMultiblock => multiblock_properties(&mut block),
        PrefabKind::Glass => glass_properties(&mut block),
        _ => tile_properties(&mut block),
    }
    apply_declaration(decl.block_type.attributes(), &mut block, None, false, false);
    block.properties.map_color = decl.map_color;
    if decl.prefab.has_block_entity() {
        block.properties.push_reaction = Some(mod_api::PushReaction::Immoveable);
    }
    if decl.name == ids::REACTOR_GLASS_BLOCK {
        block.properties.skip_rendering = Some(reactor_glass_skip_rendering());
    }
    block
}

/// `BlockReactorGlass.skipRendering`: the reactor glass does not draw the face it shares with a
/// fusion laser focus matrix, so the two read as one pane.
pub fn reactor_glass_skip_rendering() -> Vec<FaceRule> {
    vec![FaceRule {
        neighbor: mod_api::FaceNeighbor::Block {
            id: ids::block_id("laser_focus_matrix"),
            state: Default::default(),
        },
        ..FaceRule::default()
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_block_has_a_declaration_and_no_block_is_declared_twice() {
        let decls = all();
        assert_eq!(decls.len(), ids::BLOCKS.len());
        for block in ids::BLOCKS {
            assert!(
                decls.iter().any(|decl| decl.name == block),
                "{block} is declared"
            );
        }
        let mut names: Vec<&str> = decls.iter().map(|decl| decl.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), decls.len());
    }

    #[test]
    fn the_six_generators_are_fluid_loggable_machines() {
        let decls = all();
        for block in ids::SIMPLE_GENERATOR_BLOCKS {
            let decl = decls.iter().find(|decl| decl.name == block).unwrap();
            assert_eq!(decl.prefab, PrefabKind::TileModel, "{block}");
            assert!(decl.fluid_logged, "{block}");
            assert!(decl.prefab.has_block_entity(), "{block}");
        }
    }

    #[test]
    fn a_declaration_carries_the_types_properties() {
        let decls = all();
        let heat = decls
            .iter()
            .find(|decl| decl.name == ids::HEAT_GENERATOR_BLOCK)
            .unwrap();
        let block = heat.declare();
        assert_eq!(block.id, "mekanismgenerators:heat_generator");
        // `BlockTile.defaultProperties`: hardness 3.5, resistance 16, tool required.
        assert_eq!(block.properties.hardness, Some(3.5));
        assert_eq!(block.properties.explosion_resistance, Some(16.0));
        assert_eq!(block.properties.requires_tool, Some(true));
        assert_eq!(block.properties.map_color, Some(map_colors::METAL));
        // The active light becomes a per-state light and the shape a facing table.
        assert!(block.state_light.is_some());
        assert!(block.shapes.is_some());
        assert!(block.state_properties.contains_key("facing"));
        assert!(block.state_properties.contains_key("active"));
    }

    #[test]
    fn a_multiblock_piece_is_immovable_and_harder_than_a_generator() {
        let decls = all();
        let casing = decls
            .iter()
            .find(|decl| decl.name == "turbine_casing")
            .unwrap();
        let block = casing.declare();
        assert_eq!(block.properties.hardness, Some(5.0));
        assert_eq!(block.properties.explosion_resistance, Some(9.0));
        assert_eq!(
            block.properties.push_reaction,
            Some(mod_api::PushReaction::Immoveable)
        );
    }

    #[test]
    fn the_reactor_glass_is_translucent_and_hides_the_laser_matrix_face() {
        let decls = all();
        let glass = decls
            .iter()
            .find(|decl| decl.name == ids::REACTOR_GLASS_BLOCK)
            .unwrap();
        let block = glass.declare();
        assert_eq!(block.properties.occludes, Some(false));
        assert_eq!(block.properties.sounds.as_deref(), Some("minecraft:glass"));
        let rules = block.properties.skip_rendering.expect("glass skips a face");
        assert_eq!(rules.len(), 1);
        assert_eq!(
            rules[0].neighbor,
            mod_api::FaceNeighbor::Block {
                id: String::from("mekanismgenerators:laser_focus_matrix"),
                state: Default::default(),
            }
        );
    }
}
