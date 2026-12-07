// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The translation keys these items and modules show, verbatim from
//! `mekanism.common.MekanismLang`.
//!
//! Package A7's [`mekanism`](https://github.com/mekanism/Mekanism) crate carries the whole enum; a
//! content package only needs the handful it names, and keeping them as strings here lets a part
//! build a line without depending on the core mod crate. Each constant names the enum variant it
//! comes from.

/// `MekanismLang.MODE`: the line naming an item's current mode.
pub const MODE: &str = "tooltip.mekanism.mode";

/// `MekanismLang.FIRE_MODE`: the electric bow's flame toggle.
pub const FIRE_MODE: &str = "tooltip.mekanism.fire_mode";

/// `MekanismLang.FLOWING`: the scuba tank's on/off state.
pub const FLOWING: &str = "tooltip.mekanism.flowing";

/// `MekanismLang.GENERIC_STORED`: a container's stored amount.
pub const GENERIC_STORED: &str = "generic.mekanism.stored";

/// `MekanismLang.GENERIC_WITH_PARENTHESIS`: `<arg1> (<arg2>)`.
pub const GENERIC_WITH_PARENTHESIS: &str = "generic.mekanism.with_parenthesis";

/// `MekanismLang.NO_CHEMICAL`: an empty chemical tank.
pub const NO_CHEMICAL: &str = "tooltip.mekanism.no_chemical";

/// `MekanismLang.JETPACK_MODE`: the jetpack's mode line.
pub const JETPACK_MODE: &str = "tooltip.mekanism.mode.jetpack";

/// `MekanismLang.JETPACK_STORED`: the jetpack's fuel line.
pub const JETPACK_STORED: &str = "tooltip.mekanism.stored.jetpack";

/// `MekanismLang.SCUBA_TANK_MODE`: the scuba tank's mode line.
pub const SCUBA_TANK_MODE: &str = "tooltip.mekanism.mode.scuba_tank";

/// `MekanismLang.FREE_RUNNERS_MODE`: the free runners' mode line.
pub const FREE_RUNNERS_MODE: &str = "tooltip.mekanism.mode.free_runners";

/// `MekanismLang.FREE_RUNNERS_STORED`: the free runners' charge line.
pub const FREE_RUNNERS_STORED: &str = "tooltip.mekanism.stored.free_runners";

/// `MekanismLang.FLAMETHROWER_STORED`: the flamethrower's fuel line.
pub const FLAMETHROWER_STORED: &str = "tooltip.mekanism.stored.flamethrower";

/// `MekanismLang.JETPACK_MODE_CHANGE`: the overlay a jetpack mode change shows.
pub const JETPACK_MODE_CHANGE: &str = "jetpack.mekanism.mode_change";

/// `MekanismLang.FREE_RUNNER_MODE_CHANGE`.
pub const FREE_RUNNER_MODE_CHANGE: &str = "free_runner.mekanism.mode_change";

/// `MekanismLang.DISASSEMBLER_MODE_CHANGE`.
pub const DISASSEMBLER_MODE_CHANGE: &str = "disassembler.mekanism.mode_change";

/// `MekanismLang.DISASSEMBLER_EFFICIENCY`: an efficiency figure.
pub const DISASSEMBLER_EFFICIENCY: &str = "disassembler.mekanism.efficiency";

/// `MekanismLang.FLAMETHROWER_MODE_CHANGE`.
pub const FLAMETHROWER_MODE_CHANGE: &str = "flamethrower.mekanism.mode_change";

/// `MekanismLang.FLAMETHROWER_COMBAT`.
pub const FLAMETHROWER_COMBAT: &str = "flamethrower.mekanism.combat";

/// `MekanismLang.FLAMETHROWER_HEAT`.
pub const FLAMETHROWER_HEAT: &str = "flamethrower.mekanism.heat";

/// `MekanismLang.FLAMETHROWER_INFERNO`.
pub const FLAMETHROWER_INFERNO: &str = "flamethrower.mekanism.inferno";

/// `MekanismLang.MODULE_MODE_CHANGE`: the overlay a module's mode change shows.
pub const MODULE_MODE_CHANGE: &str = "module.mekanism.mode_change";

/// `MekanismLang.MODULE_EFFICIENCY`: the excavation unit's HUD line.
pub const MODULE_EFFICIENCY: &str = "module.mekanism.efficiency";

/// `MekanismLang.MODULE_DAMAGE`: the attack amplification unit's HUD line.
pub const MODULE_DAMAGE: &str = "module.mekanism.damage";

/// `MekanismLang.MODULE_BLASTING_ENABLED`: the blasting unit's HUD line.
pub const MODULE_BLASTING_ENABLED: &str = "module.mekanism.blasting_enabled";

/// `MekanismLang.MODULE_BLAST_AREA`: the blasting unit's mode label, `(2 * radius + 1)²`.
pub const MODULE_BLAST_AREA: &str = "module.mekanism.blast_area";

/// `MekanismLang.MODULE_EXTENDED_MODE`: the vein mining unit's extended-mode label.
pub const MODULE_EXTENDED_MODE: &str = "module.mekanism.extended_mode";

/// `MekanismLang.MODULE_EXTENDED_ENABLED`: whether extended vein mining is on.
pub const MODULE_EXTENDED_ENABLED: &str = "module.mekanism.extended_enabled";

/// `MekanismLang.MODULE_ENABLED_LOWER`: `enabled`, lower case.
pub const MODULE_ENABLED_LOWER: &str = "module.mekanism.enabled_lower";

/// `MekanismLang.MODULE_DISABLED_LOWER`: `disabled`, lower case.
pub const MODULE_DISABLED_LOWER: &str = "module.mekanism.disabled_lower";

/// `MekanismLang.RADIAL_EXCAVATION_SPEED`: the excavation radial menu's label.
pub const RADIAL_EXCAVATION_SPEED: &str = "radial.mekanism.excavation_speed";

/// `MekanismLang.RADIAL_EXCAVATION_SPEED_OFF`.
pub const RADIAL_EXCAVATION_SPEED_OFF: &str = "radial.mekanism.excavation_speed.off";

/// `MekanismLang.RADIAL_EXCAVATION_SPEED_SLOW`.
pub const RADIAL_EXCAVATION_SPEED_SLOW: &str = "radial.mekanism.excavation_speed.slow";

/// `MekanismLang.RADIAL_EXCAVATION_SPEED_NORMAL`.
pub const RADIAL_EXCAVATION_SPEED_NORMAL: &str = "radial.mekanism.excavation_speed.normal";

/// `MekanismLang.RADIAL_EXCAVATION_SPEED_FAST`.
pub const RADIAL_EXCAVATION_SPEED_FAST: &str = "radial.mekanism.excavation_speed.fast";

/// `MekanismLang.RADIAL_EXCAVATION_SPEED_SUPER`.
pub const RADIAL_EXCAVATION_SPEED_SUPER: &str = "radial.mekanism.excavation_speed.super_fast";

/// `MekanismLang.RADIAL_EXCAVATION_SPEED_EXTREME`.
pub const RADIAL_EXCAVATION_SPEED_EXTREME: &str = "radial.mekanism.excavation_speed.extreme";

/// `MekanismLang.RADIAL_BLASTING_POWER`: the blasting radial menu's label.
pub const RADIAL_BLASTING_POWER: &str = "radial.mekanism.blasting_power";

/// `MekanismLang.RADIAL_BLASTING_POWER_OFF`.
pub const RADIAL_BLASTING_POWER_OFF: &str = "radial.mekanism.blasting_power.off";

/// `MekanismLang.RADIAL_BLASTING_POWER_LOW`.
pub const RADIAL_BLASTING_POWER_LOW: &str = "radial.mekanism.blasting_power.low";

/// `MekanismLang.RADIAL_BLASTING_POWER_MED`.
pub const RADIAL_BLASTING_POWER_MED: &str = "radial.mekanism.blasting_power.med";

/// `MekanismLang.RADIAL_BLASTING_POWER_HIGH`.
pub const RADIAL_BLASTING_POWER_HIGH: &str = "radial.mekanism.blasting_power.high";

/// `MekanismLang.RADIAL_BLASTING_POWER_EXTREME`.
pub const RADIAL_BLASTING_POWER_EXTREME: &str = "radial.mekanism.blasting_power.extreme";

/// `MekanismLang.RADIAL_VEIN`: the vein mining radial menu's label.
pub const RADIAL_VEIN: &str = "radial.mekanism.vein";

/// `MekanismLang.RADIAL_VEIN_NORMAL`.
pub const RADIAL_VEIN_NORMAL: &str = "radial.mekanism.vein.normal";

/// `MekanismLang.RADIAL_VEIN_EXTENDED`.
pub const RADIAL_VEIN_EXTENDED: &str = "radial.mekanism.vein.extended";
