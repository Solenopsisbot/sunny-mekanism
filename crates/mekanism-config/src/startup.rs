// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Startup configuration (`mekanism.common.config.MekanismStartupConfig`, `Mekanism/startup.toml`).

use crate::gear::{FREE_RUNNER_CATEGORY, JETPACK_CATEGORY, MEKASUIT_CATEGORY};
use crate::spec::{BuiltConfigSpec, ConfigSpecBuilder, MekanismConfigFile, MekanismConfigType};
use crate::translation::MekanismConfigTranslations as T;
use crate::value::{CachedFloatValue, CachedIntValue};

const ARMORED_SUBCATEGORY: &str = "armored";

/// Vanilla `ArmorMaterials.NETHERITE` base values used as MekaSuit defaults.
pub const NETHERITE_HELMET_DEFENSE: i32 = 3;
pub const NETHERITE_CHESTPLATE_DEFENSE: i32 = 8;
pub const NETHERITE_LEGGINGS_DEFENSE: i32 = 6;
pub const NETHERITE_BOOTS_DEFENSE: i32 = 3;
pub const NETHERITE_TOUGHNESS: f64 = 3.0;
pub const NETHERITE_KNOCKBACK_RESISTANCE: f64 = 0.1;

/// Pre-registration startup gear armor configuration (`Mekanism/startup.toml`).
///
/// Maps to `ConfigKind::Common` on Sunrise until a dedicated pre-registration `Startup`
/// config kind exists (see `docs/gaps/port-a4.md`).
pub struct MekanismStartupConfig {
    spec: BuiltConfigSpec,

    // Armored Free Runner
    pub armored_free_runner_armor: CachedIntValue,
    pub armored_free_runner_toughness: CachedFloatValue,
    pub armored_free_runner_knockback_resistance: CachedFloatValue,

    // Armored Jetpack
    pub armored_jetpack_armor: CachedIntValue,
    pub armored_jetpack_toughness: CachedFloatValue,
    pub armored_jetpack_knockback_resistance: CachedFloatValue,

    // MekaSuit
    pub meka_suit_helmet_armor: CachedIntValue,
    pub meka_suit_body_armor_armor: CachedIntValue,
    pub meka_suit_pants_armor: CachedIntValue,
    pub meka_suit_boots_armor: CachedIntValue,
    pub meka_suit_toughness: CachedFloatValue,
    pub meka_suit_knockback_resistance: CachedFloatValue,
}

impl Default for MekanismStartupConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl MekanismStartupConfig {
    /// Builds a fresh `MekanismStartupConfig` with all Mekanism defaults.
    pub fn new() -> Self {
        let mut builder = ConfigSpecBuilder::new();
        let float_max = f64::from(f32::MAX);

        builder.push(&T::StartupGear, "gear");

        builder.push(
            &T::StartupFreeRunnersArmored,
            format!("{ARMORED_SUBCATEGORY}_{FREE_RUNNER_CATEGORY}"),
        );
        let armored_free_runner_armor = builder.game_restart().define_int_in_range(
            &T::StartupFreeRunnersArmor,
            "armor",
            3,
            0,
            i32::MAX,
        );
        let armored_free_runner_toughness = builder.game_restart().define_float_in_range(
            &T::StartupFreeRunnersToughness,
            "toughness",
            2.0,
            0.0,
            float_max,
        );
        let armored_free_runner_knockback_resistance =
            builder.game_restart().define_float_in_range(
                &T::StartupFreeRunnersKnockbackResistance,
                "knockbackResistance",
                0.0,
                0.0,
                float_max,
            );
        builder.pop();

        builder.push(
            &T::StartupJetpackArmored,
            format!("{ARMORED_SUBCATEGORY}_{JETPACK_CATEGORY}"),
        );
        let armored_jetpack_armor = builder.game_restart().define_int_in_range(
            &T::StartupJetpackArmor,
            "armor",
            8,
            0,
            i32::MAX,
        );
        let armored_jetpack_toughness = builder.game_restart().define_float_in_range(
            &T::StartupJetpackToughness,
            "toughness",
            2.0,
            0.0,
            float_max,
        );
        let armored_jetpack_knockback_resistance = builder.game_restart().define_float_in_range(
            &T::StartupJetpackKnockbackResistance,
            "knockbackResistance",
            0.0,
            0.0,
            float_max,
        );
        builder.pop();

        builder.push(&T::GearMekaSuit, MEKASUIT_CATEGORY);
        let meka_suit_helmet_armor = builder.game_restart().define_int_in_range(
            &T::StartupMekaSuitArmorHelmet,
            "helmetArmor",
            NETHERITE_HELMET_DEFENSE,
            0,
            i32::MAX,
        );
        let meka_suit_body_armor_armor = builder.game_restart().define_int_in_range(
            &T::StartupMekaSuitArmorChestplate,
            "bodyArmorArmor",
            NETHERITE_CHESTPLATE_DEFENSE,
            0,
            i32::MAX,
        );
        let meka_suit_pants_armor = builder.game_restart().define_int_in_range(
            &T::StartupMekaSuitArmorLeggings,
            "pantsArmor",
            NETHERITE_LEGGINGS_DEFENSE,
            0,
            i32::MAX,
        );
        let meka_suit_boots_armor = builder.game_restart().define_int_in_range(
            &T::StartupMekaSuitArmorBoots,
            "bootsArmor",
            NETHERITE_BOOTS_DEFENSE,
            0,
            i32::MAX,
        );
        let meka_suit_toughness = builder.game_restart().define_float_in_range(
            &T::StartupMekaSuitToughness,
            "toughness",
            NETHERITE_TOUGHNESS,
            0.0,
            float_max,
        );
        let meka_suit_knockback_resistance = builder.game_restart().define_float_in_range(
            &T::StartupMekaSuitKnockbackResistance,
            "knockbackResistance",
            NETHERITE_KNOCKBACK_RESISTANCE,
            0.0,
            float_max,
        );
        builder.pop(); // end mekasuit

        builder.pop(); // end gear

        Self {
            spec: builder.build(),
            armored_free_runner_armor,
            armored_free_runner_toughness,
            armored_free_runner_knockback_resistance,
            armored_jetpack_armor,
            armored_jetpack_toughness,
            armored_jetpack_knockback_resistance,
            meka_suit_helmet_armor,
            meka_suit_body_armor_armor,
            meka_suit_pants_armor,
            meka_suit_boots_armor,
            meka_suit_toughness,
            meka_suit_knockback_resistance,
        }
    }
}

impl MekanismConfigFile for MekanismStartupConfig {
    fn file_name(&self) -> &'static str {
        "startup"
    }

    fn translation(&self) -> &'static str {
        "Startup Config"
    }

    fn config_type(&self) -> MekanismConfigType {
        MekanismConfigType::Startup
    }

    fn spec(&self) -> &BuiltConfigSpec {
        &self.spec
    }
}
