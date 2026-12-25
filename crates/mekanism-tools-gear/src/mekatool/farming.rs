// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ModuleFarmingUnit`: the Meka-Tool as an axe, a shovel and a hoe at once.
//!
//! A right click on a block tries the three in that order — axe (strip and de-bark), shovel
//! (flatten a path) and hoe (till) — and the first one the clicked block supports is applied to a
//! square of blocks around it. The square is flat for a shovel and a hoe and a cube against the
//! clicked face for an axe, and each application costs the transform's own energy times its
//! `item_damage_per_use`. The server previews and applies the level's named transformer per position.

use crate::mekatool::{config_id, enum_config};
use mekanism_api::gear::config::ModuleConfigError;
use mekanism_api::gear::config::ModuleEnumValue;
use mekanism_api::gear::{AnyModule, CustomModule, ModuleUseContext};
use mekanism_api::text::HasTextComponent;
use mekanism_config::MekanismConfig;
use mod_api::{
    BlockHit, BlockPos, Direction, EnergyHandler, Hand, HostTransaction, InteractionResult,
    ServerHost, Text, TransactionError,
};

/// `ModuleFarmingUnit.FARMING_RADIUS`: the config.
pub const FARMING_RADIUS: &str = "mekanism:farming_radius";

/// The farming radius (`FarmingRadius`), in ordinal order. `diameter` is the side of the square.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FarmingRadius {
    /// `OFF`: no area action.
    Off = 0,
    /// `LOW`: diameter 1.
    Low = 1,
    /// `MED`: diameter 3.
    Med = 2,
    /// `HIGH`: diameter 5.
    High = 3,
    /// `ULTRA`: diameter 7.
    Ultra = 4,
}

impl FarmingRadius {
    /// All five radii in ordinal order.
    pub const ALL: [Self; 5] = [Self::Off, Self::Low, Self::Med, Self::High, Self::Ultra];

    /// The diameter (`getRadius`): the side of the square, and 0 for off.
    pub const fn diameter(self) -> i32 {
        match self {
            Self::Off => 0,
            Self::Low => 1,
            Self::Med => 3,
            Self::High => 5,
            Self::Ultra => 7,
        }
    }

    /// The radius each side of the clicked block (`(diameter - 1) / 2`).
    pub const fn radius(self) -> i32 {
        (self.diameter() - 1) / 2
    }
}

impl HasTextComponent for FarmingRadius {
    /// `getTextComponent`: the diameter as a number.
    fn text_component(&self) -> Text {
        Text::literal(self.diameter().to_string())
    }
}

impl ModuleEnumValue for FarmingRadius {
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
            Self::Ultra => "ultra",
        }
    }

    fn from_serialized_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|radius| radius.serialized_name() == name)
    }
}

/// Which tool the block was used as (`TOOL_FUNCTIONS`), in Mekanism's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FarmingTool {
    /// Axe: strip logs and de-bark wood.
    Axe = 0,
    /// Shovel: make a path.
    Shovel = 1,
    /// Hoe: till soil.
    Hoe = 2,
}

impl FarmingTool {
    /// The three tools in the order the use tries them.
    pub const ALL: [Self; 3] = [Self::Axe, Self::Shovel, Self::Hoe];

    fn transformer(self) -> &'static str {
        match self {
            Self::Axe => "minecraft:axe",
            Self::Shovel => "minecraft:shovel",
            Self::Hoe => "minecraft:hoe",
        }
    }

    /// The energy one block costs with this tool (`mekaToolEnergyUsageAxe` and siblings).
    pub fn energy_usage(self) -> i32 {
        let gear = MekanismConfig::gear();
        match self {
            Self::Axe => gear.meka_tool_energy_usage_axe.get(),
            Self::Shovel => gear.meka_tool_energy_usage_shovel.get(),
            Self::Hoe => gear.meka_tool_energy_usage_hoe.get(),
        }
    }
}

/// `ModuleFarmingUnit`: the area farming module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FarmingUnit {
    /// The configured diameter (`farmingRadius`).
    pub radius: FarmingRadius,
}

impl FarmingUnit {
    /// Builds the module from its config (`ModuleFarmingUnit(IModule)`).
    pub fn new(module: &dyn AnyModule) -> Result<Self, ModuleConfigError> {
        Ok(Self {
            radius: enum_config(module, &config_id(FARMING_RADIUS))?,
        })
    }

    /// The radius the module works at, `0` when off.
    pub const fn diameter(self) -> i32 {
        self.radius.diameter()
    }

    /// The energy scaling for one transform (`energyUsage * transformData.itemDamagePerUse()`).
    pub fn scaled_energy(energy_usage: i32, item_damage_per_use: i32) -> i32 {
        energy_usage.wrapping_mul(item_damage_per_use)
    }

    /// The positions a flat transform (shovel, hoe) covers: `betweenClosed(pos - r, pos + r)` at
    /// the clicked block's own `y`.
    pub fn flat_positions(pos: BlockPos, radius: i32) -> Vec<BlockPos> {
        let mut out = Vec::new();
        for dz in -radius..=radius {
            for dx in -radius..=radius {
                out.push(BlockPos::new(pos.x + dx, pos.y, pos.z + dz));
            }
        }
        out
    }

    /// The positions an axe transform covers: a cube around the clicked block, flattened along the
    /// clicked face's axis (`AxeToolAOEData.getTargetPositions`).
    pub fn axe_positions(pos: BlockPos, face: Direction, radius: i32) -> Vec<BlockPos> {
        let (dx, dy, dz) = match face {
            Direction::East | Direction::West => (0, radius, radius),
            Direction::Up | Direction::Down => (radius, 0, radius),
            Direction::South | Direction::North => (radius, radius, 0),
        };
        let mut out = Vec::new();
        for z in -dz..=dz {
            for y in -dy..=dy {
                for x in -dx..=dx {
                    out.push(BlockPos::new(pos.x + x, pos.y + y, pos.z + z));
                }
            }
        }
        out
    }

    /// Server-side farming use. Pass the clicked block from the interaction event alongside
    /// its hit point: a point on a shared block face does not identify the clicked block.
    pub fn use_on_block(
        self,
        host: &mut dyn ServerHost,
        module: &dyn AnyModule,
        ctx: &ModuleUseContext<'_>,
        origin: BlockPos,
    ) -> InteractionResult {
        let Some(player) = ctx.player else {
            return InteractionResult::Pass;
        };
        let Some(living) = player
            .body(host)
            .and_then(|body| host.living(body.entity()))
        else {
            return InteractionResult::Pass;
        };
        let Some(face) = Direction::ALL
            .into_iter()
            .find(|face| face.normal() == ctx.hit.face)
        else {
            return InteractionResult::Pass;
        };
        if self.radius == FarmingRadius::Off
            || (ctx.hand == Hand::Main
                && player.is_secondary_use_active(host) == Some(false)
                && living.with_hand_item(host, Hand::Off, |stack| {
                    stack
                        .get(&crate::declar::HasComponent::new(
                            "minecraft:blocks_attacks",
                        ))
                        .is_some()
                }) == Some(true))
        {
            return InteractionResult::Pass;
        }
        let Some(energy) = module.energy_handler(host, ctx.item_place, true) else {
            return InteractionResult::Fail;
        };
        let Some(stack) = ctx.item_place.with_stack(host, |s| s.project()).flatten() else {
            return InteractionResult::Pass;
        };
        let playing = mekanism_util::mekanism::is_playing_mode(host, player);
        let center = [origin.x, origin.y, origin.z];
        for tool in FarmingTool::ALL {
            let name = tool.transformer();
            let Ok(Some(chosen)) = ctx
                .level
                .block_transform_preview_with(host, player, ctx.hand, &stack, center, ctx.hit, name)
                .inspect_err(|e| log::error!("previewing {name} at {center:?}: {e:?}"))
            else {
                continue;
            };
            let cost = if playing {
                Self::scaled_energy(tool.energy_usage(), chosen.durability as i32).max(0) as u32
            } else {
                0
            };
            let apply = |host: &mut dyn ServerHost, pos, hit| {
                host.transaction(|host, tx| {
                    if cost > 0
                        && energy.extract(host, tx, cost).map_err(|e| {
                            log::error!("paying for {name} at {pos:?}: {e:?}");
                            true
                        })? != cost
                    {
                        return Err(true);
                    }
                    // Extraction replaces the hand stack's energy component. Sunrise
                    // validates the complete live stack before admitting the block write.
                    let stack = ctx
                        .item_place
                        .with_stack(host, |s| s.project())
                        .flatten()
                        .ok_or(false)?;
                    match ctx
                        .level
                        .block_transform_with(host, player, ctx.hand, &stack, pos, hit, name)
                    {
                        Ok(Some(_)) => Ok(stack),
                        Ok(None) => Err(false),
                        Err(e) => {
                            log::error!("applying {name} at {pos:?}: {e:?}");
                            Err(false)
                        }
                    }
                })
            };
            let Ok(mut stack) = apply(host, center, ctx.hit) else {
                continue;
            };
            let positions = match tool {
                FarmingTool::Axe => Self::axe_positions(origin, face, self.radius.radius()),
                _ => Self::flat_positions(origin, self.radius.radius()),
            };
            for pos in positions.into_iter().filter(|pos| *pos != origin) {
                let target = [pos.x, pos.y, pos.z];
                let point =
                    std::array::from_fn(|i| ctx.hit.point[i] + f64::from(target[i] - center[i]));
                let hit = BlockHit::new(point, ctx.hit.face, ctx.hit.inside);
                if ctx
                    .level
                    .block_transform_preview_with(host, player, ctx.hand, &stack, target, hit, name)
                    .inspect_err(|e| log::error!("previewing {name} at {target:?}: {e:?}"))
                    .ok()
                    .flatten()
                    .as_ref()
                    != Some(&chosen)
                {
                    continue;
                }
                match apply(host, target, hit) {
                    Ok(paid) => stack = paid,
                    Err(TransactionError::Aborted(true)) => break,
                    Err(_) => continue,
                }
            }
            return InteractionResult::Success;
        }
        InteractionResult::Pass
    }
}

impl CustomModule for FarmingUnit {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    /// `canPerformAction`: the farming unit answers the shovel's douse action so a water bucket's
    /// behaviour is not shadowed.
    fn can_perform_action(
        &self,
        _module: &dyn AnyModule,
        _container: &dyn mekanism_api::gear::ModuleContainer,
        _stack: &mod_api::ItemStack,
        ability: &str,
    ) -> bool {
        ability == "shovel_douse"
    }
}

/// The config type a declaration uses for `installed` units
/// (`createBounded(FARMING_RADIUS, LOW, installed + 1)`).
pub fn radius_config(
    installed: usize,
) -> Result<
    mekanism_api::gear::config::ModuleEnumConfig<FarmingRadius>,
    mekanism_api::gear::config::ModuleConfigError,
> {
    mekanism_api::gear::config::ModuleEnumConfig::create_bounded(
        config_id(FARMING_RADIUS),
        FarmingRadius::Low,
        installed + 1,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diameters_are_mekanisms_and_odd() {
        assert_eq!(FarmingRadius::Off.diameter(), 0);
        assert_eq!(FarmingRadius::Low.diameter(), 1);
        assert_eq!(FarmingRadius::Med.diameter(), 3);
        assert_eq!(FarmingRadius::High.diameter(), 5);
        assert_eq!(FarmingRadius::Ultra.diameter(), 7);
        assert_eq!(FarmingRadius::High.radius(), 2);
    }

    #[test]
    fn a_flat_area_is_a_square_at_the_clicked_height() {
        let pos = BlockPos::new(10, 64, 10);
        let positions = FarmingUnit::flat_positions(pos, 1);
        assert_eq!(positions.len(), 9);
        // ModuleFarmingUnit.java:314 uses BlockPos.betweenClosed (x advances first).
        assert_eq!(
            &positions[..2],
            &[BlockPos::new(9, 64, 9), BlockPos::new(10, 64, 9)]
        );
        assert!(positions.iter().all(|p| p.y == 64));
    }

    #[test]
    fn an_axe_area_is_flat_along_the_clicked_face() {
        let pos = BlockPos::new(0, 64, 0);
        // Clicking the top flattens the cube in y: 3x1x3.
        assert_eq!(FarmingUnit::axe_positions(pos, Direction::Up, 1).len(), 9);
        // Clicking the north face flattens it in z: 3x3x1.
        let north = FarmingUnit::axe_positions(pos, Direction::North, 1);
        assert_eq!(north.len(), 9);
        assert!(north.iter().all(|p| p.z == 0));
    }

    #[test]
    fn energy_scales_with_the_transform() {
        // `mekaToolEnergyUsageShovel` is 1; a transform doing 2 damage per use costs 2.
        assert_eq!(FarmingUnit::scaled_energy(1, 2), 2);
        assert_eq!(FarmingTool::Shovel.energy_usage(), 1);
        assert_eq!(FarmingTool::Axe.energy_usage(), 1);
        assert_eq!(FarmingTool::Hoe.energy_usage(), 1);
    }

    #[test]
    fn one_unit_reaches_off_and_low() {
        assert_eq!(radius_config(1).unwrap().selectable_count(), 2);
    }
}
