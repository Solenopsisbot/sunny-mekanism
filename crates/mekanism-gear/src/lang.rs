// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The translation keys the module system shows, verbatim from `mekanism.common.MekanismLang`.
//!
//! Package A7's `mekanism` crate carries every key as an enum; a feature crate only needs the
//! handful it names, and keeping them as strings here lets a mode change or a toggle be written
//! without depending on the core mod crate. Each constant names the enum variant it comes from,
//! and the key is `Mekanism.rl(path).toLanguageKey(type)` = `<type>.mekanism.<path>`.

/// `MekanismLang.MODULE_MODE_CHANGE`: `<module> mode: <mode>`.
pub const MODULE_MODE_CHANGE: &str = "module.mekanism.mode_change";

/// `MekanismLang.GENERIC_STORED`: `<arg1> stored: <arg2>`.
pub const GENERIC_STORED: &str = "generic.mekanism.stored";

/// `MekanismLang.GENERIC_WITH_PARENTHESIS`: `<arg1> (<arg2>)`.
pub const GENERIC_WITH_PARENTHESIS: &str = "generic.mekanism.with_parenthesis";

/// `MekanismLang.MODULE_ENABLED_LOWER`: `enabled`.
pub const MODULE_ENABLED_LOWER: &str = "module.mekanism.enabled_lower";

/// `MekanismLang.MODULE_DISABLED_LOWER`: `disabled`.
pub const MODULE_DISABLED_LOWER: &str = "module.mekanism.disabled_lower";

/// `MekanismLang.MODULE_VISION_ENHANCEMENT`.
pub const MODULE_VISION_ENHANCEMENT: &str = "module.mekanism.vision_enhancement";

/// `MekanismLang.MODULE_JETPACK_MODE`.
pub const MODULE_JETPACK_MODE: &str = "module.mekanism.jetpack_mode";

/// `MekanismLang.MODULE_SPRINT_BOOST`.
pub const MODULE_SPRINT_BOOST: &str = "module.mekanism.sprint_boost";

/// `MekanismLang.MODULE_GRAVITATIONAL_MODULATION`.
pub const MODULE_GRAVITATIONAL_MODULATION: &str = "module.mekanism.gravitational_modulation";

/// `MekanismLang.MODULE_MAGNETIC_ATTRACTION`.
pub const MODULE_MAGNETIC_ATTRACTION: &str = "module.mekanism.magnetic_attraction";

/// `MekanismLang.MODULE_DAMAGE`: a module's damage absorption line.
pub const MODULE_DAMAGE: &str = "module.mekanism.damage";

/// `MekanismLang.MODULE_NUTRITIONAL_INJECTION`'s module name (`module.mekanism.nutritional_injection_unit`).
pub const MODULE_NUTRITIONAL_INJECTION: &str = "module.mekanism.nutritional_injection_unit";

/// The elytra unit's module name (`module.mekanism.elytra_unit`).
pub const MODULE_ELYTRA_UNIT: &str = "module.mekanism.elytra_unit";
