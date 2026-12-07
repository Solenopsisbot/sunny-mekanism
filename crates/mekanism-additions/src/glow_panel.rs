// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The glow panel (`mekanism.additions.common.block.BlockGlowPanel`,
//! `registries.AdditionsBlockTypes.GLOW_PANEL`).
//!
//! A glow panel is a light that hangs from one face of a block: a 8×2×8 plate with a 6×0.5×6 bulb
//! on it, a full-bright `facing` state, and a survival rule — it may only hang where the block
//! behind it is at least as large as its footprint. [`glow_panel_declaration`] writes the block,
//! [`GlowPanelPart`] checks the support during placement and neighbour updates, and [`shapes`] holds the two shape tables.

use mekanism_api::text::EnumColor;
use mekanism_blocks::shapes;
use mekanism_util::voxel_shape::{self, DirectionalShapes};
use mod_api::{
    Block, BlockPart, BlockShapes, BlockState, BlockStateProperty, CanSurviveEvent, Direction,
    LevelHost, LevelSide, LevelTicksHost, StateForPlacementEvent, TagKey, UpdateShapeEvent,
    VoxelShape,
};

/// The glow panel id suffix: `AdditionsBlocks.GLOW_PANELS` registers `<color>_glow_panel`.
pub const GLOW_PANEL_SUFFIX: &str = "_glow_panel";

/// `BlockGlowPanel`'s `strength(1, 6)`: one second to break, resistance six.
pub const HARDNESS: f32 = 1.0;

/// `BlockGlowPanel`'s blast resistance.
pub const RESISTANCE: f32 = 6.0;

/// `BlockGlowPanel.getShadeBrightness`: 0.8.
pub const SHADE_BRIGHTNESS: f32 = 0.8;

/// The `facing` property (`AttributeStateFacing(BlockStateProperties.FACING,
/// FacePlacementType.SELECTED_FACE)`): vanilla's six-way `facing`, defaulting to `down` as
/// Mekanism's attribute defaults to the property's first value.
pub const FACING_VALUES: &[&str] = &["down", "up", "north", "south", "west", "east"];

/// The declaration's default `facing`.
pub const FACING_DEFAULT: &str = "down";

/// The shapes and their foot, rotated from their initial `down` alignment (`VoxelShapeUtils`).
pub mod shape_tables {
    use super::*;

    /// `BlockShapes.GLOW_PANEL`: the panel's outline per facing.
    pub fn glow_panel_shapes() -> &'static DirectionalShapes {
        static SHAPES: std::sync::LazyLock<DirectionalShapes> = std::sync::LazyLock::new(|| {
            let plate = shapes::shape_16(&[
                [4.0, 14.0, 4.0, 12.0, 16.0, 12.0],
                [5.0, 13.5, 5.0, 11.0, 14.0, 11.0],
            ]);
            voxel_shape::rotate_all_initial_down(&plate).expect("the panel shape rotates")
        });
        &SHAPES
    }

    /// `BlockGlowPanel.MIN_SHAPES`: the smallest support a panel may hang from, per facing.
    pub fn glow_panel_min_shapes() -> &'static DirectionalShapes {
        static SHAPES: std::sync::LazyLock<DirectionalShapes> = std::sync::LazyLock::new(|| {
            let foot = shapes::shape_16(&[[4.0, 13.0, 4.0, 12.0, 16.0, 12.0]]);
            voxel_shape::rotate_all_initial_down(&foot).expect("the panel foot rotates")
        });
        &SHAPES
    }
}

/// `BlockGlowPanel.canSurvive`: the block behind the panel must cover its footprint.
///
/// `facing` is the panel's own facing (the face it hangs on); `support` is the outline of the
/// block it hangs from and `unstable` whether that block is in
/// `BlockTags.UNSTABLE_BOTTOM_CENTER`.
pub fn survives(facing: Direction, support: &VoxelShape, unstable: bool) -> bool {
    if facing == Direction::Down && unstable {
        // Mirror vanilla's canSupportCenter check for blocks with an unstable bottom.
        return false;
    }
    let Some(projected) = crate::plastic::face_shape(support, facing) else {
        return false;
    };
    let foot = shape_tables::glow_panel_min_shapes().get(facing);
    shapes::shape_covers(&projected, foot)
}

/// The block declaration a content file mirrors for one colour's glow panel.
pub fn glow_panel_declaration(color: EnumColor) -> Block {
    let mut declaration = Block::default();
    declaration.id = crate::plastic::block_id(color, crate::plastic::PlasticBlockKind::GlowPanel);
    declaration.template = String::from("minecraft:glowstone");
    declaration.properties.hardness = Some(HARDNESS);
    declaration.properties.explosion_resistance = Some(RESISTANCE);
    declaration.properties.light = Some(crate::plastic::GLOW_PANEL_LIGHT);
    declaration.properties.map_color = Some(color.map_color_id());
    // `noOcclusion` is not set: the plate occludes, as a full block's face does.
    declaration.state_properties.insert(
        String::from("facing"),
        BlockStateProperty::Enum {
            values: FACING_VALUES
                .iter()
                .map(|value| (*value).to_owned())
                .collect(),
        },
    );
    declaration
        .default_state
        .insert(String::from("facing"), String::from(FACING_DEFAULT));
    let mut values = std::collections::BTreeMap::new();
    for direction in FACING_ORDER {
        let boxes: Vec<[f64; 6]> = shape_tables::glow_panel_shapes()
            .get(direction)
            .boxes()
            .collect();
        values.insert(direction_name(direction).to_owned(), boxes);
    }
    declaration.shapes = Some(BlockShapes {
        properties: vec![String::from("facing")],
        values,
        default: None,
    });
    declaration
}

/// The order the shape table's values are written in: vanilla's `facing` order.
const FACING_ORDER: [Direction; 6] = [
    Direction::Down,
    Direction::Up,
    Direction::North,
    Direction::South,
    Direction::West,
    Direction::East,
];

/// The serialized name of `direction` (`Direction.getSerializedName`).
pub const fn direction_name(direction: Direction) -> &'static str {
    match direction {
        Direction::Down => "down",
        Direction::Up => "up",
        Direction::North => "north",
        Direction::South => "south",
        Direction::West => "west",
        Direction::East => "east",
    }
}

/// The direction a serialized name is (`Direction.byName`).
pub fn direction_from_name(name: &str) -> Option<Direction> {
    Some(match name {
        "down" => Direction::Down,
        "up" => Direction::Up,
        "north" => Direction::North,
        "south" => Direction::South,
        "west" => Direction::West,
        "east" => Direction::East,
        _ => return None,
    })
}

/// The glow panel's part: its survival rule and the facing a placement picks.
pub struct GlowPanelPart {
    /// `BlockTags.UNSTABLE_BOTTOM_CENTER`, resolved at registration; `None` skips the check.
    pub unstable_bottom_center: Option<TagKey<mod_api::BlockKey>>,
}

impl GlowPanelPart {
    /// The part, with the unstable-bottom-centre tag resolved by the caller.
    pub const fn new(unstable_bottom_center: Option<TagKey<mod_api::BlockKey>>) -> Self {
        Self {
            unstable_bottom_center,
        }
    }
    fn facing(level: &dyn LevelHost, state: BlockState) -> Option<Direction> {
        match state.property(&level.block_states(), "facing") {
            Ok(Some(name)) => direction_from_name(name),
            Ok(None) => None,
            Err(error) => {
                log::error!("Reading glow panel facing: {error:?}");
                None
            }
        }
    }

    fn loses_support(
        facing: Direction,
        changed: Direction,
        supported: impl FnOnce() -> Option<bool>,
    ) -> bool {
        changed.opposite() == facing && supported() == Some(false)
    }

    fn supported(
        &self,
        level: &dyn LevelHost,
        facing: Direction,
        support: BlockState,
    ) -> Option<bool> {
        let states = level.block_states();
        if states.is_air(support) == Some(true) {
            return Some(false);
        }
        let unstable = self.unstable_bottom_center.is_some_and(|tag| {
            facing == Direction::Down && support.is_in_tag(level.tags(), tag) == Some(true)
        });
        // GAP(B4): BlockGlowPanel.java:41–69 checks `offsetState.getBlockSupportShape(level,
        // offsetPos).getFaceShape(side)`. Sunrise exposes outline/collision/visual shapes on
        // `BlockStates` (`sunrise-mod-vocab/src/block/types.rs:118–126`) but does not expose
        // `getBlockSupportShape`, so blocks whose support shape differs from their outline
        // (such as fences, walls or scaffolding) are tested against their outline here.
        let shape = match VoxelShape::try_from_boxes(support.outline(&states)?) {
            Ok(shape) => shape,
            Err(error) => {
                log::warn!(
                    "glow panel support {support:?} on face {facing:?} has an invalid outline: {error:?}"
                );
                return None;
            }
        };
        Some(survives(facing, &shape, unstable))
    }

    fn check_survive(
        &self,
        level: &dyn LevelHost,
        pos: mod_api::BlockPos,
        state: BlockState,
    ) -> Option<bool> {
        // BlockGlowPanel.java:51–55: an invalid state without a facing cannot survive.
        let Some(facing) = Self::facing(level, state) else {
            return Some(false);
        };
        let [dx, dy, dz] = facing.opposite().normal();
        let support_pos = pos.offset(dx, dy, dz);
        // GAP(B4): Placement shares the survival test of BlockGlowPanel.java:50–70. Until
        // `getBlockSupportShape` is exposed on `LevelHost`, it evaluates the support block's outline.
        self.supported(
            level,
            facing,
            level.block_state([support_pos.x, support_pos.y, support_pos.z])?,
        )
    }

    fn apply_update_shape(
        &self,
        level: &dyn LevelHost,
        state: BlockState,
        direction: Direction,
        neighbour: BlockState,
    ) -> Option<BlockState> {
        let facing = Self::facing(level, state)?;
        if Self::loses_support(facing, direction, || {
            self.supported(level, facing, neighbour)
        }) {
            level.block_state_id("minecraft:air")
        } else {
            None
        }
    }

    fn apply_state_for_placement(
        &self,
        level: &dyn LevelHost,
        state: BlockState,
        face: Direction,
    ) -> Option<Option<BlockState>> {
        // `AttributeStateFacing.placement_value` for `SELECTED_FACE`: the clicked face.
        let name = direction_name(face);
        Some(level.state_with_property(state, "facing", name))
    }
}

#[mod_api::sunrise_part]
impl BlockPart for GlowPanelPart {
    /// `BlockGlowPanel.canSurvive`: the face the panel hangs from must cover its footprint.
    fn can_survive(&self, level: LevelSide<'_>, event: &mut CanSurviveEvent) -> Option<bool> {
        let level: &dyn LevelHost = match level {
            LevelSide::Client(level) | LevelSide::Server(level) => level,
        };
        self.check_survive(level, event.pos, event.state)
    }

    fn update_shape(
        &self,
        level: &mut dyn LevelTicksHost,
        event: &mut UpdateShapeEvent,
    ) -> Option<BlockState> {
        self.apply_update_shape(level, event.state, event.direction, event.neighbour)
    }

    /// `AttributeStateFacing`'s `SELECTED_FACE` placement: the panel faces the face that was
    /// clicked.
    fn state_for_placement(
        &self,
        level: LevelSide<'_>,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let level: &dyn LevelHost = match level {
            LevelSide::Client(level) | LevelSide::Server(level) => level,
        };
        self.apply_state_for_placement(level, event.state, event.context.face)
    }

    /// `BlockBase.isPathfindable`: a custom-shaped glow panel is not pathfindable.
    fn is_pathfindable(&self, _host: &dyn mod_api::Host, event: &mut mod_api::IsPathfindableEvent) {
        event.pathfindable = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full_block() -> VoxelShape {
        VoxelShape::try_from_boxes(&[[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]]).unwrap()
    }

    #[test]
    fn losing_the_attached_face_breaks_the_panel() {
        // BlockGlowPanel.java:41–47 only replaces a panel on an update from behind it.
        let empty = VoxelShape::try_from_boxes(&[]).unwrap();
        for changed in FACING_ORDER {
            assert_eq!(
                GlowPanelPart::loses_support(Direction::South, changed, || Some(survives(
                    Direction::South,
                    &empty,
                    false
                ))),
                changed == Direction::North
            );
        }
        assert!(!GlowPanelPart::loses_support(
            Direction::South,
            Direction::North,
            || Some(survives(Direction::South, &full_block(), false))
        ));
    }

    #[test]
    fn a_panel_hangs_from_a_full_face() {
        // A full block behind the panel covers the foot on every face.
        for facing in FACING_ORDER {
            assert!(
                survives(facing, &full_block(), false),
                "{facing:?} should hold"
            );
        }
    }

    #[test]
    fn a_panel_refuses_a_face_smaller_than_its_foot() {
        // A fence post in the block's middle (6 to 10 pixels wide, full height) is too small.
        let post = VoxelShape::try_from_boxes(&[[0.375, 0.0, 0.375, 0.625, 1.0, 0.625]]).unwrap();
        assert!(!survives(Direction::Down, &post, false));
        assert!(!survives(Direction::North, &post, false));
        // A fence post's top is a 4x4 footprint, smaller than the panel's foot.
        assert!(!survives(Direction::Up, &post, false));
        // A 12x12 plate (a soul lantern's footprint is 7x9) still covers nothing of this foot.
        let lantern = VoxelShape::try_from_boxes(&[[0.28, 0.0, 0.34, 0.72, 0.5, 0.66]]).unwrap();
        assert!(!survives(Direction::Up, &lantern, false));
    }

    #[test]
    fn an_unstable_bottom_refuses_a_down_facing_panel_only() {
        assert!(!survives(Direction::Down, &full_block(), true));
        assert!(survives(Direction::Up, &full_block(), true));
        assert!(survives(Direction::North, &full_block(), true));
    }

    #[test]
    fn the_declaration_is_a_full_bright_hanging_light() {
        let declaration = glow_panel_declaration(EnumColor::Yellow);
        assert_eq!(declaration.id, "mekanismadditions:yellow_glow_panel");
        assert_eq!(declaration.properties.light, Some(15));
        assert_eq!(declaration.properties.hardness, Some(1.0));
        assert_eq!(declaration.properties.explosion_resistance, Some(6.0));
        assert_eq!(
            declaration.properties.map_color,
            Some(EnumColor::Yellow.map_color_id())
        );
        assert_eq!(
            declaration.default_state.get("facing").map(String::as_str),
            Some("down")
        );
        let shapes = declaration.shapes.expect("the panel declares its shapes");
        assert_eq!(shapes.properties, ["facing"]);
        assert_eq!(shapes.values.len(), 6, "one shape per facing");
        // The plate is 8x2x8 pixels at the top of the block and the bulb hangs 0.5 below it, so
        // the panel's bounding box runs x/z 4..12 pixels and y 13.5..16.
        let down = shapes.values.get("down").expect("a down-facing shape");
        let shape = VoxelShape::try_from_boxes(down).expect("a valid box list");
        let bounds = shapes::bounds(&shape).expect("a non-empty shape");
        assert_eq!(bounds[0], 4.0 / 16.0);
        assert_eq!(bounds[1], 13.5 / 16.0);
        assert_eq!(bounds[2], 4.0 / 16.0);
        assert_eq!(bounds[3], 12.0 / 16.0);
        assert_eq!(bounds[4], 1.0);
        assert_eq!(bounds[5], 12.0 / 16.0);
    }

    #[test]
    fn direction_names_round_trip() {
        for facing in FACING_ORDER {
            assert_eq!(direction_from_name(direction_name(facing)), Some(facing));
        }
        assert_eq!(direction_from_name("sideways"), None);
    }

    #[test]
    fn all_eighteen_colours_declare_glow_panels_including_dark_red_and_aqua() {
        for color in EnumColor::ALL {
            let decl = glow_panel_declaration(color);
            assert_eq!(
                decl.id,
                format!("mekanismadditions:{}_glow_panel", color.registry_prefix())
            );
            assert_eq!(decl.properties.light, Some(15));
            assert_eq!(decl.properties.hardness, Some(1.0));
            assert_eq!(decl.properties.explosion_resistance, Some(6.0));
            assert_eq!(decl.properties.map_color, Some(color.map_color_id()));
            assert_eq!(decl.shapes.as_ref().map(|s| s.values.len()), Some(6));
        }
        assert_eq!(
            glow_panel_declaration(EnumColor::DarkRed).id,
            "mekanismadditions:dark_red_glow_panel"
        );
        assert_eq!(
            glow_panel_declaration(EnumColor::Aqua).id,
            "mekanismadditions:aqua_glow_panel"
        );
    }

    #[test]
    fn glow_panel_part_survives_full_support_and_pops_on_lost_or_narrow_support() {
        use std::collections::{HashMap, HashSet};

        const FULL_BOX: [[f64; 6]; 1] = [[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];
        const POST_BOX: [[f64; 6]; 1] = [[0.375, 0.0, 0.375, 0.625, 1.0, 0.625]];

        fn test_state(slot: u32) -> BlockState {
            mod_api::__private::block_state_from_ordinal(
                mod_api::__private::parts_installation::block_key(slot),
                0,
            )
        }

        struct PanelLevel {
            air: BlockState,
            world: HashMap<[i32; 3], BlockState>,
            facings: HashMap<BlockState, &'static str>,
            outlines: HashMap<BlockState, &'static [[f64; 6]]>,
            unstable_blocks: HashSet<mod_api::BlockKey>,
            unstable_tag: TagKey<mod_api::BlockKey>,
            transitions: HashMap<(BlockState, &'static str), BlockState>,
        }

        impl mod_api::prelude::BlockStatesBackend for PanelLevel {
            fn block_metadata_property(
                &self,
                state: BlockState,
                property: &str,
            ) -> Result<Option<&str>, mod_api::BlockStateError> {
                if property == "facing" {
                    Ok(self.facings.get(&state).copied())
                } else {
                    Ok(None)
                }
            }
            fn block_state_is_air(&self, state: BlockState) -> Option<bool> {
                Some(state == self.air)
            }
            fn block_state_outline(
                &self,
                state: BlockState,
            ) -> Result<Option<&[[f64; 6]]>, mod_api::LevelReadError> {
                Ok(self.outlines.get(&state).copied())
            }
        }

        impl mod_api::Tags for PanelLevel {
            fn block_in_tag(
                &self,
                block: mod_api::BlockKey,
                tag: TagKey<mod_api::BlockKey>,
            ) -> Option<bool> {
                if tag == self.unstable_tag {
                    Some(self.unstable_blocks.contains(&block))
                } else {
                    Some(false)
                }
            }
        }

        impl LevelHost for PanelLevel {
            fn block_states(&self) -> mod_api::BlockStates<'_> {
                mod_api::BlockStates::of(self)
            }
            fn tags(&self) -> &dyn mod_api::Tags {
                self
            }
            fn block_entity_data(&self, _: mod_api::BlockEntityRef) -> Option<mod_api::Compound> {
                None
            }
            fn block_state(&self, pos: [i32; 3]) -> Option<BlockState> {
                Some(self.world.get(&pos).copied().unwrap_or(self.air))
            }
            fn block_state_id(&self, id: &str) -> Option<BlockState> {
                (id == "minecraft:air").then_some(self.air)
            }
            fn state_with_property(
                &self,
                state: BlockState,
                key: &str,
                value: &str,
            ) -> Option<BlockState> {
                if key != "facing" {
                    return None;
                }
                self.transitions
                    .iter()
                    .find(|((s, v), _)| *s == state && *v == value)
                    .map(|(_, next)| *next)
            }
        }

        impl LevelTicksHost for PanelLevel {}

        let unstable_tag = mod_api::__private::tag_key(
            &mod_api::Identifier::parse("minecraft:unstable_bottom_center").unwrap(),
        )
        .unwrap()
        .typed::<mod_api::BlockKey>();

        let air = test_state(100);
        let stone = test_state(101);
        let fence_post = test_state(102);
        let unstable_full = test_state(103);
        let panel_down = test_state(10);
        let panel_south = test_state(11);
        let panel_invalid = test_state(12);

        let level = PanelLevel {
            air,
            world: HashMap::from([
                ([0, 65, 0], stone),
                ([0, 64, -1], stone),
                ([1, 65, 0], fence_post),
                ([2, 65, 0], unstable_full),
            ]),
            facings: HashMap::from([(panel_down, "down"), (panel_south, "south")]),
            outlines: HashMap::from([
                (stone, &FULL_BOX[..]),
                (fence_post, &POST_BOX[..]),
                (unstable_full, &FULL_BOX[..]),
            ]),
            unstable_blocks: HashSet::from([unstable_full.block()]),
            unstable_tag,
            transitions: HashMap::from([
                ((panel_down, "down"), panel_down),
                ((panel_down, "south"), panel_south),
            ]),
        };

        let part = GlowPanelPart::new(Some(unstable_tag));

        // 1. Panel facing down under a full stone block survives.
        assert_eq!(
            part.check_survive(&level, mod_api::BlockPos::new(0, 64, 0), panel_down),
            Some(true)
        );

        // 2. Panel facing down under a narrow fence post cannot survive.
        assert_eq!(
            part.check_survive(&level, mod_api::BlockPos::new(1, 64, 0), panel_down),
            Some(false)
        );

        // 3. Panel facing down under a full block tagged UNSTABLE_BOTTOM_CENTER cannot survive.
        assert_eq!(
            part.check_survive(&level, mod_api::BlockPos::new(2, 64, 0), panel_down),
            Some(false)
        );

        // 4. Invalid panel state with missing facing explicitly returns Some(false) (BlockGlowPanel.java:52-55).
        assert_eq!(
            part.check_survive(&level, mod_api::BlockPos::new(0, 64, 0), panel_invalid),
            Some(false)
        );

        // 5. Neighbour update: losing support behind a South-facing panel (North neighbour -> air)
        // pops the panel cleanly to minecraft:air; an unrelated East neighbour becoming air keeps it.
        assert_eq!(
            part.apply_update_shape(&level, panel_south, Direction::North, air),
            Some(air)
        );
        assert_eq!(
            part.apply_update_shape(&level, panel_south, Direction::East, air),
            None
        );

        // 6. Placement selects the clicked face.
        assert_eq!(
            part.apply_state_for_placement(&level, panel_down, Direction::South),
            Some(Some(panel_south))
        );
    }
}
