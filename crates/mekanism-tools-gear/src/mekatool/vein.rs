// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ModuleVeinMiningUnit`: the Meka-Tool's vein mining.
//!
//! Two configs: a boolean `mekanism:extended_mode` (mine every neighbouring block, not only ores)
//! and a radius (`mekanism:mining_range`), one more radius per installed unit. The interesting half
//! is [`find_positions`]: a breadth-first walk over blocks of the same kind, in Mekanism's own
//! order, bounded by `gear.disassemblerMiningCount`, with a per-distance budget so extended mode
//! only reaches as far as the radius allows. It is written against a [`VeinWorld`] so the walk can
//! be tested without a level; the lightning a real level sends along the walk is the client's
//! packet (E12).

use crate::mekatool::{boolean_config, config_id, enum_config};
use mekanism_api::gear::config::ModuleConfigError;
use mekanism_api::gear::config::{ModuleEnumConfig, ModuleEnumValue};
use mekanism_api::gear::{AnyModule, CustomModule};
use mekanism_api::text::{EnumColor, HasTextComponent};
use mekanism_config::MekanismConfig;
use mod_api::{BlockPos, Text};
use std::collections::{HashSet, VecDeque};

/// `ModuleVeinMiningUnit.EXTENDED_MODE`: the boolean config.
pub const EXTENDED_MODE: &str = "mekanism:extended_mode";

/// `ModuleVeinMiningUnit.EXCAVATION_RANGE`: the radius config.
pub const EXCAVATION_RANGE: &str = "mekanism:mining_range";

/// The radius a vein mine reaches (`ExcavationRange`), in ordinal order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExcavationRange {
    /// `OFF`: only the ores.
    Off = 0,
    /// `LOW`: 2.
    Low = 1,
    /// `MED`: 4.
    Med = 2,
    /// `HIGH`: 6.
    High = 3,
    /// `EXTREME`: 8.
    Extreme = 4,
}

impl ExcavationRange {
    /// All five radii in ordinal order.
    pub const ALL: [Self; 5] = [Self::Off, Self::Low, Self::Med, Self::High, Self::Extreme];

    /// The radius in blocks (`getRange`).
    pub const fn range(self) -> i32 {
        match self {
            Self::Off => 0,
            Self::Low => 2,
            Self::Med => 4,
            Self::High => 6,
            Self::Extreme => 8,
        }
    }
}

impl HasTextComponent for ExcavationRange {
    /// `getTextComponent`: the radius as a number.
    fn text_component(&self) -> Text {
        Text::literal(self.range().to_string())
    }
}

impl ModuleEnumValue for ExcavationRange {
    fn all_values() -> &'static [Self] {
        &Self::ALL
    }

    fn ordinal(self) -> usize {
        self as usize
    }

    fn serialized_name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Low => "low",
            Self::Med => "med",
            Self::High => "high",
            Self::Extreme => "extreme",
        }
    }

    fn from_serialized_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|range| range.serialized_name() == name)
    }
}

/// `ModuleVeinMiningUnit`: the vein mining module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VeinMiningUnit {
    /// Whether every neighbouring block is mined, not only ores (`extended`).
    pub extended: bool,
    /// The radius (`excavationRange`).
    pub range: ExcavationRange,
}

impl VeinMiningUnit {
    /// Builds the module from its configs (`ModuleVeinMiningUnit(IModule)`).
    pub fn new(module: &dyn AnyModule) -> Result<Self, ModuleConfigError> {
        Ok(Self {
            extended: boolean_config(module, &config_id(EXTENDED_MODE)),
            range: enum_config(module, &config_id(EXCAVATION_RANGE))?,
        })
    }

    /// The radius in blocks (`getExcavationRange`).
    pub const fn excavation_range(self) -> i32 {
        self.range.range()
    }

    /// Whether extended mode is on and allowed (`getBooleanConfigOrFalse(EXTENDED_MODE)`, gated by
    /// `gear.mekaToolExtendedMining`).
    pub fn extended_effective(self) -> bool {
        self.extended && MekanismConfig::gear().meka_tool_extended_mining.get()
    }

    /// The mode scroll line (`getModeScrollComponent`): `vein normal` or `vein extended`.
    pub fn scroll_component(self) -> Text {
        if self.extended_effective() {
            crate::declar::colored(
                Text::translate(crate::lang::RADIAL_VEIN_EXTENDED, Vec::new()),
                EnumColor::Pink,
            )
        } else {
            crate::declar::colored(
                Text::translate(crate::lang::RADIAL_VEIN_NORMAL, Vec::new()),
                EnumColor::Aqua,
            )
        }
    }

    /// Whether a state may be vein mined (`canVeinBlock`): Mekanism's bounding blocks are never
    /// broken this way, because breaking one is handled on its own.
    pub const fn can_vein_block(is_bounding_block: bool) -> bool {
        !is_bounding_block
    }
}

impl CustomModule for VeinMiningUnit {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    /// `addHUDStrings`: whether extended mining is on, only while the config allows it.
    fn add_hud_strings(
        &self,
        module: &dyn AnyModule,
        _container: &dyn mekanism_api::gear::ModuleContainer,
        _stack: &mod_api::ItemStack,
        _player: mod_api::PlayerRef,
        _host: &dyn mod_api::Host,
        out: &mut Vec<Text>,
    ) {
        if module.is_enabled() && MekanismConfig::gear().meka_tool_extended_mining.get() {
            out.push(crate::declar::colored(
                Text::translate(
                    crate::lang::MODULE_EXTENDED_ENABLED,
                    vec![Text::translate(
                        if self.extended_effective() {
                            crate::lang::MODULE_ENABLED_LOWER
                        } else {
                            crate::lang::MODULE_DISABLED_LOWER
                        },
                        Vec::new(),
                    )],
                ),
                EnumColor::DarkGray,
            ));
        }
    }

    /// `changeMode`: an odd scroll step toggles extended mode.
    fn change_mode(
        &self,
        module: &dyn AnyModule,
        _player: mod_api::PlayerRef,
        item_place: &mod_api::ItemPlace,
        shift: i32,
        _display_change_message: bool,
        host: &mut dyn mod_api::ServerHost,
        tx: Option<&mod_api::TransactionContext>,
    ) {
        if shift.abs() % 2 == 0 {
            return;
        }
        let Some(config) = module.config(&config_id(EXTENDED_MODE)) else {
            return;
        };
        let Some(config) = config
            .as_any()
            .downcast_ref::<mekanism_api::gear::config::ModuleBooleanConfig>()
        else {
            return;
        };
        let replacement = config.with(!self.extended);
        if let Err(error) =
            module.replace_module_config(host, item_place, tx, Box::new(replacement))
        {
            log::error!("writing module mode: {error:?}");
        }
    }
}

/// The world a vein walk reads: the block at a position, and whether the border allows it.
pub trait VeinWorld {
    /// The block at `pos` as an opaque kind; two positions vein together when their kinds are
    /// equal (`nextState.get().is(block)`).
    fn block_at(&mut self, pos: BlockPos) -> Option<u32>;

    /// Whether `pos` is inside the level's world border (`world.getWorldBorder().isWithinBounds`).
    fn within_bounds(&self, pos: BlockPos) -> bool;
}

/// `findPositions`: every position in the vein, in traversal order and with the distance the walk
/// reached it at.
///
/// `initial` is the block that was mined (its position and kind, usually one entry) and `tracked`
/// the walk's `Reference2BooleanMap<Block>`: every block kind being followed, with whether it is
/// an ore. An ore always extends the vein; a non-ore only while the radius reaches. `max_count` is
/// `gear.disassemblerMiningCount`, and the walk's limit is `initial + max_count * tracked`, because
/// Java sizes it from the tracker map, which always holds the mined block (`:145`).
pub fn find_positions(
    world: &mut impl VeinWorld,
    initial: &[(BlockPos, u32)],
    extended_range: i32,
    tracked: &[(u32, bool)],
    max_count: i32,
) -> Vec<(BlockPos, i32)> {
    let limit = initial.len() as i32 + max_count * tracked.len() as i32;
    let mut order: Vec<(BlockPos, i32)> = Vec::new();
    let mut seen: HashSet<BlockPos> = HashSet::new();
    let mut frontier: VecDeque<(BlockPos, u32)> = initial.iter().copied().collect();
    let mut distance = TraversalDistance::new(frontier.len());
    while let Some((pos, kind)) = frontier.pop_front() {
        if !seen.insert(pos) {
            continue;
        }
        order.push((pos, distance.distance()));
        if order.len() as i32 >= limit {
            break;
        }
        let is_ore = tracked
            .iter()
            .find(|(tracked_kind, _)| *tracked_kind == kind)
            .is_some_and(|(_, is_ore)| *is_ore);
        // `if (isOre || extendedRange > dist.getDistance())`: an ore always extends the vein, and
        // a plain block only while the radius still reaches.
        if is_ore || extended_range > distance.distance() {
            for next in neighbours(pos) {
                if seen.contains(&next) || frontier.iter().any(|(queued, _)| *queued == next) {
                    continue;
                }
                if !world.within_bounds(next) {
                    continue;
                }
                if world.block_at(next) == Some(kind) {
                    frontier.push_back((next, kind));
                }
            }
        }
        distance.update(order.len(), frontier.len());
    }
    order
}

/// The 26 neighbours of `pos` in `BlockPos.betweenClosed(offset(-1), offset(1))` order: x, then y,
/// then z, excluding the centre.
fn neighbours(pos: BlockPos) -> impl Iterator<Item = BlockPos> {
    let mut out = Vec::with_capacity(26);
    for dx in -1..=1 {
        for dy in -1..=1 {
            for dz in -1..=1 {
                if dx == 0 && dy == 0 && dz == 0 {
                    continue;
                }
                out.push(BlockPos::new(pos.x + dx, pos.y + dy, pos.z + dz));
            }
        }
    }
    out.into_iter()
}

/// `TraversalDistance`: the breadth-first distance the walk is at, from the sizes of the layers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraversalDistance {
    distance: i32,
    next: usize,
}

impl TraversalDistance {
    /// Starts at distance 0 with `next` elements in that layer.
    pub const fn new(next: usize) -> Self {
        Self { distance: 0, next }
    }

    /// The distance the current layer has (`getDistance`).
    pub const fn distance(self) -> i32 {
        self.distance
    }

    /// Moves to the next layer once every element of this one is found (`updateDistance`).
    pub fn update(&mut self, found: usize, frontier_size: usize) {
        if found == self.next {
            self.distance += 1;
            self.next += frontier_size;
        }
    }
}

/// The radius config type a declaration uses for `installed` units
/// (`createBounded(EXCAVATION_RANGE, LOW, installed + 1)`).
pub fn range_config(
    installed: usize,
) -> Result<ModuleEnumConfig<ExcavationRange>, mekanism_api::gear::config::ModuleConfigError> {
    ModuleEnumConfig::create_bounded(
        config_id(EXCAVATION_RANGE),
        ExcavationRange::Low,
        installed + 1,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// A flat vein of one kind with a single different block beside it.
    struct TestWorld {
        blocks: HashMap<BlockPos, u32>,
        border: i32,
    }

    impl VeinWorld for TestWorld {
        fn block_at(&mut self, pos: BlockPos) -> Option<u32> {
            self.blocks.get(&pos).copied()
        }

        fn within_bounds(&self, pos: BlockPos) -> bool {
            pos.x.abs() <= self.border && pos.y.abs() <= self.border && pos.z.abs() <= self.border
        }
    }

    fn vein_world() -> TestWorld {
        let mut blocks = HashMap::new();
        // A 3-long ore vein along x, plus an unrelated block.
        blocks.insert(BlockPos::new(0, 0, 0), 1);
        blocks.insert(BlockPos::new(1, 0, 0), 1);
        blocks.insert(BlockPos::new(2, 0, 0), 1);
        blocks.insert(BlockPos::new(0, 1, 0), 2);
        TestWorld { blocks, border: 16 }
    }

    #[test]
    fn an_ore_vein_is_walked_to_its_end() {
        let mut world = vein_world();
        let found = find_positions(
            &mut world,
            &[(BlockPos::new(0, 0, 0), 1)],
            0,
            &[(1, true)],
            128,
        );
        // The vein is the three blocks of kind 1; the block of kind 2 is not followed.
        assert_eq!(found.len(), 3);
        assert_eq!(found[0], (BlockPos::new(0, 0, 0), 0));
        assert!(
            found
                .iter()
                .all(|(pos, _)| world.blocks.get(pos) == Some(&1))
        );
    }

    #[test]
    fn a_non_ore_stops_at_the_radius() {
        let mut world = vein_world();
        // Kind 1 is tracked as a non-ore, and a radius of 1 only reaches distance 0's neighbours.
        let found = find_positions(
            &mut world,
            &[(BlockPos::new(0, 0, 0), 1)],
            1,
            &[(1, false)],
            128,
        );
        assert_eq!(found.len(), 2);
        assert_eq!(found[0], (BlockPos::new(0, 0, 0), 0));
        assert_eq!(found[1].1, 1);
    }

    #[test]
    fn the_walk_stops_at_the_mining_count() {
        let mut world = vein_world();
        let found = find_positions(
            &mut world,
            &[(BlockPos::new(0, 0, 0), 1)],
            0,
            &[(1, true)],
            2,
        );
        // `maxCount` is `initial.size() + maxVein * oreTracker.size()` = 1 + 2.
        assert_eq!(found.len(), 3);
    }

    #[test]
    fn traversal_distance_counts_layers() {
        let mut distance = TraversalDistance::new(1);
        assert_eq!(distance.distance(), 0);
        distance.update(1, 6);
        assert_eq!(distance.distance(), 1);
        distance.update(2, 6);
        assert_eq!(distance.distance(), 1);
        distance.update(7, 6);
        assert_eq!(distance.distance(), 2);
    }

    #[test]
    fn ranges_are_mekanisms_and_one_unit_reaches_low() {
        assert_eq!(ExcavationRange::Off.range(), 0);
        assert_eq!(ExcavationRange::Low.range(), 2);
        assert_eq!(ExcavationRange::Med.range(), 4);
        assert_eq!(ExcavationRange::High.range(), 6);
        assert_eq!(ExcavationRange::Extreme.range(), 8);
        assert_eq!(range_config(1).unwrap().selectable_count(), 2);
    }

    #[test]
    fn bounding_blocks_are_never_vein_mined() {
        assert!(!VeinMiningUnit::can_vein_block(true));
        assert!(VeinMiningUnit::can_vein_block(false));
    }
}
