// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The prefab blocks (`mekanism.common.block.prefab`) and the block base class
//! (`mekanism.common.block.BlockMekanism`).
//!
//! Mekanism's block classes differ only in which behaviour they add on top of `BlockMekanism`:
//! `BlockBase` adds the block type's properties and shapes, `BlockTile` adds the block entity,
//! `BlockTileGlass` translucent glass, `BlockBasicMultiblock` the controller's activation and
//! `BlockFactoryMachine` a factory's map colour. Sunrise keeps one part with a [`PrefabKind`]
//! carrying that difference, and the declarations are data:
//!
//! - [`apply_declaration`] writes a block type's attributes into a `mod_api::Block` draft; and
//! - the constructors here build the part a block of each kind attaches.

mod part;

pub use part::MekanismBlockPart;

use crate::attribute::AttributeSet;
use crate::attribute::features::{AttributeMobSpawn, MobSpawnRule};
use crate::attribute::types::{AttributeCustomShape, AttributeLight, AttributeStateActive};
use crate::states::{self, FluidLog};
use mod_api::{Block, BlockShapes, SpawnRule, StateLight};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Which prefab block class a part stands for (`BlockBase`, `BlockTile`, `BlockTileGlass`,
/// `BlockBasicMultiblock`, `BlockFactoryMachine`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrefabKind {
    /// `BlockBase`: no block entity, decorative.
    Base,
    /// `BlockBase.BlockBaseModel`: a decorative block that can be fluid-logged.
    BaseModel,
    /// `BlockTile`: a machine or other block entity block.
    Tile,
    /// `BlockTile.BlockTileModel`: a machine that can be fluid-logged.
    TileModel,
    /// `BlockTileGlass`: a translucent machine block.
    Glass,
    /// `BlockBasicMultiblock`: a multiblock controller or frame.
    BasicMultiblock,
    /// `BlockFactoryMachine`: a factory.
    FactoryMachine,
}

impl PrefabKind {
    /// Whether the block has a block entity, which makes it piston-immovable
    /// (`BlockMekanism.getPistonPushReaction`).
    pub const fn has_block_entity(self) -> bool {
        !matches!(self, Self::Base | Self::BaseModel)
    }

    /// Whether the block is fluid-loggable (`IStateFluidLoggable`).
    pub const fn is_fluid_loggable(self) -> bool {
        matches!(self, Self::BaseModel | Self::TileModel)
    }

    /// Whether interactions go through the machine's tile (`BlockTile` and below).
    pub const fn is_tile(self) -> bool {
        matches!(
            self,
            Self::Tile
                | Self::TileModel
                | Self::Glass
                | Self::BasicMultiblock
                | Self::FactoryMachine
        )
    }
}

/// The block declaration a tile block starts from (`BlockTile.defaultProperties`):
/// hardness 3.5, explosion resistance 16, and the right tool required for drops.
pub fn tile_properties(declaration: &mut Block) {
    declaration.properties.hardness = Some(3.5);
    declaration.properties.explosion_resistance = Some(16.0);
    declaration.properties.requires_tool = Some(true);
}

/// The declaration a multiblock block starts from (`BlockBasicMultiblock.defaultProperties`):
/// hardness 5, explosion resistance 9, tool required.
pub fn multiblock_properties(declaration: &mut Block) {
    declaration.properties.hardness = Some(5.0);
    declaration.properties.explosion_resistance = Some(9.0);
    declaration.properties.requires_tool = Some(true);
}

/// The declaration a glass machine block uses (`BlockTileGlass`): glass sounds, hardness 3.5,
/// explosion resistance 9.6, no occlusion, no suffocation, note-block hat, tool required.
pub fn glass_properties(declaration: &mut Block) {
    declaration.properties.hardness = Some(3.5);
    declaration.properties.explosion_resistance = Some(9.6);
    declaration.properties.requires_tool = Some(true);
    declaration.properties.occludes = Some(false);
    declaration.properties.sounds = Some("minecraft:glass".to_owned());
    declaration.properties.instrument = Some(mod_api::NoteInstrument::Hat);
}

/// The declaration a machine gets from its block type (`BlockMekanism` + `BlockBase`
/// `adjustProperties` + `BlockStateHelper`).
///
/// `has_block_entity` marks the block piston-immovable, as `BlockMekanism` does for every block
/// with a block entity. `fluid` is the block's fluid logging, `storage` its cardboard-box
/// `storage` property, and `simple_waterlogged` vanilla's waterlogged case for a block that is
/// not fluid-loggable.
pub fn apply_declaration(
    attributes: &AttributeSet,
    declaration: &mut Block,
    fluid: Option<&FluidLog>,
    storage: bool,
    simple_waterlogged: bool,
) {
    declaration.state_properties =
        states::state_properties(attributes, storage, fluid, simple_waterlogged)
            .into_iter()
            .map(|decl| {
                // A two-valued `false`/`true` property is vanilla's boolean property.
                let property = if decl.values == crate::attribute::state::BOOLEAN_VALUES {
                    mod_api::BlockStateProperty::Boolean
                } else {
                    mod_api::BlockStateProperty::Enum {
                        values: decl
                            .values
                            .iter()
                            .map(|value| (*value).to_owned())
                            .collect(),
                    }
                };
                (decl.name.to_owned(), property)
            })
            .collect();
    declaration.default_state =
        states::default_values(attributes, storage, fluid, simple_waterlogged)
            .iter()
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect();

    let mut light = declaration.properties.light.unwrap_or(0);
    for attribute in attributes.all() {
        if let Some(attribute_light) = attribute.downcast_ref::<AttributeLight>() {
            light = light.max(attribute_light.light);
        }
        if let Some(active) = attribute.downcast_ref::<AttributeStateActive>()
            && active.ambient_light > 0
        {
            declaration.state_light = Some(active_state_light(active.ambient_light));
        }
        if let Some(shape) = attribute.downcast_ref::<AttributeCustomShape>() {
            declaration.shapes = Some(shape_declaration(shape));
        }
        if let Some(spawn) = attribute.downcast_ref::<AttributeMobSpawn>() {
            match spawn.rule {
                MobSpawnRule::Never => declaration.properties.spawn_rule = Some(SpawnRule::Never),
                MobSpawnRule::Default => {
                    declaration.properties.spawn_rule = Some(SpawnRule::Default)
                }
                // A formed-multiblock check needs the live multiblock, which no declaration can
                // express (see docs/gaps/port-c1.md).
                MobSpawnRule::WhenNotFormed => {}
            }
        }
        attribute.adjust_declaration(declaration);
    }
    declaration.properties.light = (light > 0).then_some(light);
    if declaration.properties.push_reaction.is_none() {
        // Every block with a block entity is immovable (`BlockMekanism.getPistonPushReaction`);
        // C2 knows which blocks those are and sets this itself when it declares one.
    }
}

/// The per-state light an active attribute declares: 0 while inactive, `ambient` while active.
fn active_state_light(ambient: u8) -> StateLight {
    let mut values = BTreeMap::new();
    values.insert("true".to_owned(), ambient);
    values.insert("false".to_owned(), 0);
    StateLight {
        properties: vec!["active".to_owned()],
        values,
        default: Some(0),
    }
}

/// The declaration for a custom shape: one shape, or one per `facing` value.
fn shape_declaration(shape: &AttributeCustomShape) -> BlockShapes {
    let boxes = |shape: &mod_api::VoxelShape| -> Vec<[f64; 6]> { shape.boxes().collect() };
    match shape {
        AttributeCustomShape::Single(shape) => BlockShapes {
            properties: Vec::new(),
            values: BTreeMap::new(),
            default: Some(boxes(shape)),
        },
        AttributeCustomShape::LazyFacing(table) => {
            shape_declaration(&AttributeCustomShape::Facing(table().to_vec()))
        }
        AttributeCustomShape::Facing(shapes) => {
            let values = shapes
                .iter()
                .map(|(direction, shape)| {
                    (
                        crate::attribute::state::direction_name(*direction).to_owned(),
                        boxes(shape),
                    )
                })
                .collect();
            BlockShapes {
                properties: vec!["facing".to_owned()],
                values,
                default: None,
            }
        }
    }
}

/// A part with the block type's attributes and no tile of its own.
pub fn base_part(attributes: Arc<AttributeSet>) -> MekanismBlockPart {
    MekanismBlockPart::new(attributes, PrefabKind::Base)
}

/// A part for a block whose behaviour lives in its tile.
pub fn tile_part(
    attributes: Arc<AttributeSet>,
    tile: Arc<dyn crate::tile::TileBehaviour>,
) -> MekanismBlockPart {
    MekanismBlockPart::new(attributes, PrefabKind::Tile).with_tile(tile)
}
