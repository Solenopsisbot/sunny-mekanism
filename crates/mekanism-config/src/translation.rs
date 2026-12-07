// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Config translation metadata (`IConfigTranslation`, `TranslationPreset`,
//! `MekanismConfigTranslations`, `TierTranslations`, `OreConfigTranslations`,
//! `OreVeinConfigTranslations`).
//!
//! Every translation key, title, tooltip, and section button string matches upstream
//! `MekanismConfigTranslations.java` and `datagen/generated/mekanism/assets/mekanism/lang/en_us.json`
//! verbatim.

use crate::types::format_and_capitalize;
use mekanism_api::text::HasTranslationKey;
use mekanism_api::tier::BaseTier;

/// Translation metadata for a config section or entry (`IConfigTranslation`).
pub trait IConfigTranslation: HasTranslationKey {
    /// Display title for the config entry or section.
    fn title(&self) -> &str;

    /// Tooltip / TOML comment text.
    fn tooltip(&self) -> &str;

    /// Optional button text for config screen subsections.
    fn button(&self) -> Option<&str> {
        None
    }
}

/// Computes the default section button title (`IConfigTranslation.getSectionTitle`).
pub fn section_button_title(title: &str, is_section: bool) -> Option<String> {
    is_section.then(|| format!("Edit {title}"))
}

/// Owned config translation record (`IConfigTranslation.ConfigTranslation`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigTranslation {
    pub key: String,
    pub title: String,
    pub tooltip: String,
    pub button: Option<String>,
}

impl ConfigTranslation {
    pub fn new(
        key: impl Into<String>,
        title: impl Into<String>,
        tooltip: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            title: title.into(),
            tooltip: tooltip.into(),
            button: None,
        }
    }

    pub fn section(
        key: impl Into<String>,
        title: impl Into<String>,
        tooltip: impl Into<String>,
    ) -> Self {
        let title = title.into();
        let button = section_button_title(&title, true);
        Self {
            key: key.into(),
            title,
            tooltip: tooltip.into(),
            button,
        }
    }

    pub fn with_button(
        key: impl Into<String>,
        title: impl Into<String>,
        tooltip: impl Into<String>,
        button: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            title: title.into(),
            tooltip: tooltip.into(),
            button: Some(button.into()),
        }
    }
}

impl HasTranslationKey for ConfigTranslation {
    fn translation_key(&self) -> &str {
        &self.key
    }
}

impl IConfigTranslation for ConfigTranslation {
    fn title(&self) -> &str {
        &self.title
    }

    fn tooltip(&self) -> &str {
        &self.tooltip
    }

    fn button(&self) -> Option<&str> {
        self.button.as_deref()
    }
}

/// Presets for energy storage and energy usage config translations (`TranslationPreset`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TranslationPreset {
    EnergyStorage,
    EnergyUsage,
}

impl TranslationPreset {
    /// Builds the relative config path (`TranslationPreset#path`).
    pub fn path(self, kind: &str) -> String {
        let slug = kind.to_ascii_lowercase().replace([' ', '-'], "_");
        match self {
            Self::EnergyStorage => format!("capacity.{slug}.energy"),
            Self::EnergyUsage => format!("usage.{slug}.energy"),
        }
    }

    /// Builds the entry title (`TranslationPreset#title`).
    pub fn title(self, kind: &str) -> String {
        match self {
            Self::EnergyStorage => format!("{kind} Energy Capacity"),
            Self::EnergyUsage => format!("{kind} Energy Usage"),
        }
    }

    /// Builds the entry tooltip (`TranslationPreset#tooltip`).
    pub fn tooltip(self, kind: &str) -> String {
        match self {
            Self::EnergyStorage => format!("Base energy capacity of: {kind}"),
            Self::EnergyUsage => format!("Energy per operation of: {kind}"),
        }
    }
}

/// Static config translation entry descriptor backing [`MekanismConfigTranslations`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StaticConfigTranslation {
    pub key: &'static str,
    pub title: &'static str,
    pub tooltip: &'static str,
    pub button: Option<&'static str>,
}

impl HasTranslationKey for StaticConfigTranslation {
    fn translation_key(&self) -> &str {
        self.key
    }
}

impl IConfigTranslation for StaticConfigTranslation {
    fn title(&self) -> &str {
        self.title
    }

    fn tooltip(&self) -> &str {
        self.tooltip
    }

    fn button(&self) -> Option<&str> {
        self.button
    }
}

/// All static config translations in Mekanism (`mekanism.common.config.MekanismConfigTranslations`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MekanismConfigTranslations {
    // Client config
    ClientAccessibility,
    ClientWhiteRadialText,
    ClientEnergyColor,
    ClientScrollModeChange,

    ClientSounds,
    ClientBaseSoundVolume,
    ClientPlayerSoundsEnabled,
    ClientMachineSoundsEnabled,

    ClientRendering,
    ClientOpaqueTransmitters,
    ClientBeRenderRange,

    ClientParticle,
    ClientParticleMultiblockFormation,
    ClientParticleMachineEffects,
    ClientParticleRadiationRadius,
    ClientParticleRadiationCount,
    ClientParticleMagneticAttraction,
    ClientParticleToolAoe,

    ClientHud,
    ClientHudEnabled,
    ClientHudScale,
    ClientHudReverse,
    ClientHudOpacity,
    ClientHudColor,
    ClientHudColorWarning,
    ClientHudColorDanger,
    ClientHudJitter,
    ClientHudCompass,
    ClientHudSubtitleAvoid,
    ClientHudMekaSuitEnergyBar,

    ClientQio,
    ClientQioSortType,
    ClientQioSortDirection,
    ClientQioSlotsX,
    ClientQioSlotsY,
    ClientQioAutoFocus,
    ClientQioRejectsDestination,

    ClientLastWindowPositions,
    ClientLastWindowPositionsX,
    ClientLastWindowPositionsY,
    ClientLastWindowPositionsPinned,

    // Common / Local Config
    CommonCompactDisplayEnergyThreshold,
    CommonUnitTemperature,
    CommonDecayTimers,
    CommonCopyBlockData,
    CommonHolidays,

    // General Config
    GeneralAlphaWarning,
    GeneralPacketLogging,
    GeneralChunkloading,
    GeneralDeactivationDelay,
    GeneralAestheticDamage,
    GeneralAlloyUpgrading,
    GeneralUpgradeMultiplier,
    GeneralRateSna,

    GeneralHeater,
    GeneralFuelwoodHeat,
    GeneralFuelwoodDuration,
    GeneralResistiveEfficiency,

    GeneralFillRate,
    GeneralFillRateFluid,
    GeneralFillRateChemical,

    GeneralCardboard,
    GeneralCardboardStrictUnboxing,
    GeneralCardboardModBlacklist,

    GeneralDynamicTank,
    GeneralDynamicTankCapacity,

    GeneralAutoEject,
    GeneralAutoEjectRateFluid,
    GeneralAutoEjectRateChemical,
    GeneralAutoEjectExcess,

    GeneralPrefilledTanks,
    GeneralPrefilledTanksFluid,
    GeneralPrefilledTanksChemical,

    GeneralEnergyConversion,
    GeneralEnergyConversionSteam,

    GeneralRadiation,
    GeneralRadiationEnabled,
    GeneralRadiationChunkRadius,
    GeneralRadiationDecayRateSource,
    GeneralRadiationDecayRateTarget,
    GeneralRadiationMinSeverity,
    GeneralRadiationBarrelCapacity,
    GeneralRadiationBarrelDecayFrequency,
    GeneralRadiationBarrelDecayAmount,

    GeneralMiner,
    GeneralMinerSilkMultiplier,
    GeneralMinerMaxRadius,
    GeneralMinerTickRate,
    GeneralMinerEasyFilters,

    GeneralLaser,
    GeneralLaserRange,
    GeneralLaserEnergyHardness,
    GeneralLaserEnergyDamage,

    GeneralOredictionificator,
    GeneralOredictionificatorValidItems,

    GeneralPump,
    GeneralPumpRange,
    GeneralPumpInfiniteFluids,
    GeneralPumpHeavyWater,
    GeneralPumpPlenisherMaxNodes,

    GeneralQe,
    GeneralQeBufferEnergy,
    GeneralQeBufferFluid,
    GeneralQeBufferChemical,

    GeneralSecurity,
    GeneralSecurityEnabled,
    GeneralSecurityOpsBypass,

    GeneralPaste,
    GeneralPasteSaturation,
    GeneralPastePerFood,

    GeneralBoiler,
    GeneralBoilerCapacityWater,
    GeneralBoilerCapacitySteam,
    GeneralBoilerCapacityHeatedCoolant,
    GeneralBoilerCapacityCooledCoolant,
    GeneralBoilerWaterConductivity,
    GeneralBoilerHeatTransfer,

    GeneralTep,
    GeneralTepHeatLoss,
    GeneralTepHeatSolar,
    GeneralTepTempMult,
    GeneralTepCapacityHeat,
    GeneralTepCapacityInput,
    GeneralTepCapacityOutput,

    GeneralSps,
    GeneralSpsAntimatterCost,
    GeneralSpsCapacityOutput,
    GeneralSpsEnergyPer,

    // Tier Config
    TierEnergyCube,
    TierFluidTank,
    TierChemicalTank,
    TierBin,
    TierInduction,
    TierTransmitters,
    TierTransmittersEnergy,
    TierTransmittersFluid,
    TierTransmittersChemical,
    TierTransmittersItem,
    TierTransmittersHeat,

    // Storage Config
    EnergyStorageLaserAmplifier,
    EnergyStorageTractorBeam,
    EnergyStorageTeleporter,
    EnergyStorageSpsPort,

    // Usage Config
    EnergyUsageEnrichmentChamber,
    EnergyUsageCompressor,
    EnergyUsageCombiner,
    EnergyUsageCrusher,
    EnergyUsageMetallurgicInfuser,
    EnergyUsagePurificationChamber,
    EnergyUsageSmelter,
    EnergyUsageMiner,
    EnergyUsagePump,
    EnergyUsageChargepad,
    EnergyUsageCondensentrator,
    EnergyUsageOxidizer,
    EnergyUsageChemicalInfuser,
    EnergyUsageInjectionChamber,
    EnergyUsageSawmill,
    EnergyUsageCdc,
    EnergyUsageWasher,
    EnergyUsageCrystallizer,
    EnergyUsageVibrator,
    EnergyUsagePrc,
    EnergyUsagePlenisher,
    EnergyUsageLaser,
    EnergyUsageAssemblicator,
    EnergyUsageModificationStation,
    EnergyUsageCentrifuge,
    EnergyUsageLiquifier,
    EnergyUsageNucleosynthesizer,
    EnergyUsagePigmentExtractor,
    EnergyUsagePigmentMixer,
    EnergyUsagePainting,
    EnergyUsageDimensionalStabilizer,
    SecondaryChemicalUsageRandomized,

    UsageTeleporter,
    UsageTeleporterBase,
    UsageTeleporterDistance,
    UsageTeleporterPenalty,

    // World Config
    WorldRetrogen,
    WorldRetrogenRespectAvailableTime,
    WorldWorldVersion,
    WorldHeightRangePlateau,
    WorldAnchorType,
    WorldAnchorValue,

    WorldSalt,
    WorldSaltShouldGenerate,
    WorldSaltPerChunk,
    WorldSaltRadiusMin,
    WorldSaltRadiusMax,
    WorldSaltHalfHeight,

    // Gear Config
    GearBaseChargeRate,
    GearDisassembler,
    GearDisassemblerMaxEnergy,
    GearDisassemblerChargeRate,
    GearDisassemblerEnergyUsage,
    GearDisassemblerEnergyUsageWeapon,
    GearDisassemblerMinDamage,
    GearDisassemblerMaxDamage,
    GearDisassemblerAttackSpeed,
    GearDisassemblerSlow,
    GearDisassemblerSlowEnergyChance,
    GearDisassemblerFast,
    GearDisassemblerFastEnergyUsage,
    GearDisassemblerVeinMining,
    GearDisassemblerMiningCount,

    GearBow,
    GearBowMaxEnergy,
    GearBowChargeRate,
    GearBowEnergyUsage,
    GearBowEnergyUsageFlame,

    GearEnergyTablet,
    GearEnergyTabletMaxEnergy,
    GearEnergyTabletChargeRate,

    GearGaugeDropper,
    GearGaugeDropperCapacity,
    GearGaugeDropperTransferRate,

    GearFlamethrower,
    GearFlamethrowerCapacity,
    GearFlamethrowerFillRate,
    GearFlamethrowerDestroyItems,

    GearFreeRunners,
    GearFreeRunnersMaxEnergy,
    GearFreeRunnersChargeRate,
    GearFreeRunnersFallCost,
    GearFreeRunnersFallDamage,

    GearJetpack,
    GearJetpackCapacity,
    GearJetpackFillRate,

    GearPortableTeleporter,
    GearPortableTeleporterMaxEnergy,
    GearPortableTeleporterChargeRate,
    GearPortableTeleporterBase,
    GearPortableTeleporterDistance,
    GearPortableTeleporterPenalty,
    GearPortableTeleporterDelay,

    GearRobit,
    GearRobitMaxEnergy,
    GearRobitChargeRate,

    GearScubaTank,
    GearScubaTankCapacity,
    GearScubaTankFillRate,

    GearCanteen,
    GearCanteenCapacity,
    GearCanteenTransferRate,

    GearMekaTool,
    GearMekaToolCapacity,
    GearMekaToolChargeRate,
    GearMekaToolDamage,
    GearMekaToolAttackSpeed,
    GearMekaToolEfficiency,
    GearMekaToolTeleportationDistance,
    GearMekaToolExtendedVein,

    GearMekaToolEnergyUsage,
    GearMekaToolEnergyUsageSlowChance,
    GearMekaToolEnergyUsageNormal,
    GearMekaToolEnergyUsageFast,
    GearMekaToolEnergyUsageSuperFast,
    GearMekaToolEnergyUsageExtreme,
    GearMekaToolEnergyUsageSilk,
    GearMekaToolEnergyUsageWeapon,
    GearMekaToolHoe,
    GearMekaToolShovel,
    GearMekaToolAxe,
    GearMekaToolShearEntity,
    GearMekaToolShearBlock,
    GearMekaToolEnergyUsageTeleport,

    GearMekaSuit,
    GearMekaSuitHelmetCapacity,
    GearMekaSuitHelmetChargeRate,
    GearMekaSuitChestplateCapacity,
    GearMekaSuitChestplateChargeRate,
    GearMekaSuitLeggingsCapacity,
    GearMekaSuitLeggingsChargeRate,
    GearMekaSuitBootsCapacity,
    GearMekaSuitBootsChargeRate,
    GearMekaSuitChargeRateInventory,
    GearMekaSuitFlightVibrations,
    GearMekaSuitPasteCapacity,
    GearMekaSuitPasteTransferRate,
    GearMekaSuitJetpackCapacity,
    GearMekaSuitJetpackTransferRate,

    GearMekaSuitEnergyUsage,
    GearMekaSuitEnergyUsageHelmetDamage,
    GearMekaSuitEnergyUsageChestplateDamage,
    GearMekaSuitEnergyUsageLeggingsDamage,
    GearMekaSuitEnergyUsageBootsDamage,
    GearMekaSuitEnergyUsageMagic,
    GearMekaSuitEnergyUsageFall,
    GearMekaSuitEnergyUsageJump,
    GearMekaSuitEnergyUsageElytra,
    GearMekaSuitEnergyUsagePotion,
    GearMekaSuitEnergyUsageSprint,
    GearMekaSuitEnergyUsageFlight,
    GearMekaSuitEnergyUsageVision,
    GearMekaSuitEnergyUsageSwim,
    GearMekaSuitEnergyUsageFood,
    GearMekaSuitEnergyUsageMagnet,

    GearMekaSuitDamageAbsorption,
    GearMekaSuitAbsorptionFall,
    GearMekaSuitAbsorptionMagic,
    GearMekaSuitAbsorptionUnspecified,

    // Startup config
    StartupGear,
    StartupFreeRunnersArmored,
    StartupFreeRunnersArmor,
    StartupFreeRunnersToughness,
    StartupFreeRunnersKnockbackResistance,

    StartupJetpackArmored,
    StartupJetpackArmor,
    StartupJetpackToughness,
    StartupJetpackKnockbackResistance,

    StartupMekaSuitArmorHelmet,
    StartupMekaSuitArmorChestplate,
    StartupMekaSuitArmorLeggings,
    StartupMekaSuitArmorBoots,
    StartupMekaSuitToughness,
    StartupMekaSuitKnockbackResistance,

    // ProjectE integration configs
    PeContentsProcessor,
    PeMapperChemicalChemicalToChemical,
    PeMapperCrystallizer,
    PeMapperDissolution,
    PeMapperChemicalToChemical,
    PeMapperCombiner,
    PeMapperElectrolysis,
    PeMapperWashing,
    PeMapperEvaporating,
    PeMapperItemChemicalToItem,
    PeMapperItemToChemical,
    PeMapperItemToItem,
    PeMapperPressurizedReaction,
    PeMapperRotary,
    PeMapperSawing,
}

const fn entry(
    key: &'static str,
    title: &'static str,
    tooltip: &'static str,
) -> StaticConfigTranslation {
    StaticConfigTranslation {
        key,
        title,
        tooltip,
        button: None,
    }
}

const fn entry_btn(
    key: &'static str,
    title: &'static str,
    tooltip: &'static str,
    button: &'static str,
) -> StaticConfigTranslation {
    StaticConfigTranslation {
        key,
        title,
        tooltip,
        button: Some(button),
    }
}

impl MekanismConfigTranslations {
    /// Returns the static descriptor for this translation entry.
    pub const fn descriptor(self) -> StaticConfigTranslation {
        match self {
            // Client config
            Self::ClientAccessibility => entry_btn(
                "configuration.mekanism.client.accessibility",
                "Accessibility Settings",
                "Settings for configuring Accessibility settings provided by Mekanism. Note: Some settings such as HUD scale, may be located throughout the rest of this config.",
                "Edit Accessibility Settings",
            ),
            Self::ClientWhiteRadialText => entry(
                "configuration.mekanism.client.accessibility.white_radial_text",
                "White Radial Text",
                "Tries to force all text rendered as part of radial menus to be white instead of the color of the slice's mode.",
            ),
            Self::ClientEnergyColor => entry(
                "configuration.mekanism.client.accessibility.energy.color",
                "Energy Color",
                "The color of energy when displayed as the durability bar on items.",
            ),
            Self::ClientScrollModeChange => entry(
                "configuration.mekanism.client.accessibility.mode_change.scroll",
                "Scroll Mode Change",
                "Allows changing the mode of held items by holding sneak and using the scroll wheel.",
            ),

            Self::ClientSounds => entry_btn(
                "configuration.mekanism.client.sounds",
                "Sound Settings",
                "Settings for configuring Mekanism's Sounds",
                "Edit Sound Settings",
            ),
            Self::ClientBaseSoundVolume => entry(
                "configuration.mekanism.client.sounds.base_volume",
                "Base Sound Volume",
                "Adjust Mekanism sounds' base volume. < 1 is softer, higher is louder.",
            ),
            Self::ClientPlayerSoundsEnabled => entry(
                "configuration.mekanism.client.sounds.player.enable",
                "Enable Player Sounds",
                "Play sounds for when any player is using a Jetpack, Scuba Mask, Flamethrower, or Gravitational Modulating Unit. This also affects playing the Radiation clicking sound.",
            ),
            Self::ClientMachineSoundsEnabled => entry(
                "configuration.mekanism.client.sounds.machine.enable",
                "Enable Machine Sounds",
                "Play sounds for active machines.",
            ),

            Self::ClientRendering => entry_btn(
                "configuration.mekanism.client.rendering",
                "Rendering Settings",
                "Settings for adjusting how Mekanism renders certain blocks and how many particles Mekanism adds.",
                "Edit Rendering Settings",
            ),
            Self::ClientOpaqueTransmitters => entry(
                "configuration.mekanism.client.transmitters.opaque",
                "Opaque Transmitters",
                "If true, renders sides for Universal Cables, Mechanical Pipes, Pressurized Tubes, Logistical Transporters, and Thermodynamic Conductors instead of rendering their contents. If transmitters are causing you fps issues, this should hopefully help.",
            ),
            Self::ClientBeRenderRange => entry(
                "configuration.mekanism.client.render_range.block_entity",
                "BE Render Range",
                "Range at which Block Entity Renderers added by Mekanism can render at, for example the contents of multiblocks. Vanilla defaults the rendering range for BERs to 64 for most blocks (for example chests), but uses a range of 256 for blocks like beacons and end gateways. Lowering this will likely increase your performance, at the cost of multiblock contents and wind generators 'popping' in",
            ),

            Self::ClientParticle => entry_btn(
                "configuration.mekanism.client.particle",
                "Particle Settings",
                "Settings for configuring Mekanism's Particles",
                "Edit Particle Settings",
            ),
            Self::ClientParticleMultiblockFormation => entry(
                "configuration.mekanism.client.particle.multiblock_formation",
                "Multiblock Formation",
                "When multiblock forms, represent that by red sparkles around the multiblock. If this is disabled a notification message will display on the action bar instead.",
            ),
            Self::ClientParticleMachineEffects => entry(
                "configuration.mekanism.client.particle.machine_effects",
                "Machine Effects",
                "Show particles when machines active.",
            ),
            Self::ClientParticleRadiationRadius => entry(
                "configuration.mekanism.client.particle.radiation.radius",
                "Radiation Particle Radius",
                "How far (in blocks) from the player radiation particles can spawn.",
            ),
            Self::ClientParticleRadiationCount => entry(
                "configuration.mekanism.client.particle.radiation.count",
                "Radiation Particle Count",
                "How many particles spawn when rendering radiation effects (scaled by radiation level).",
            ),
            Self::ClientParticleMagneticAttraction => entry(
                "configuration.mekanism.client.particle.magnetic_attraction",
                "Magnetic Attraction",
                "Show bolts between the player and items when the Magnetic Attraction Unit is pulling items towards a player.",
            ),
            Self::ClientParticleToolAoe => entry(
                "configuration.mekanism.client.particle.tool_aoe",
                "Tool AOE",
                "Show bolts for various AOE tool behaviors such as tilling, debarking, and vein mining.",
            ),

            Self::ClientHud => entry_btn(
                "configuration.mekanism.client.hud",
                "HUD Settings",
                "Settings for configuring Mekanism's HUD",
                "Edit HUD Settings",
            ),
            Self::ClientHudEnabled => entry(
                "configuration.mekanism.client.hud.enabled",
                "Enabled",
                "Enable a HUD that displays information about equipped Mekanism items, and displays additional information when wearing a MekaSuit Helmet.",
            ),
            Self::ClientHudScale => entry(
                "configuration.mekanism.client.hud.scale",
                "Scale",
                "Scale of the text displayed on the HUD.",
            ),
            Self::ClientHudReverse => entry(
                "configuration.mekanism.client.hud.reverse",
                "Reverse",
                "Reverses the HUD's text alignment and compass rendering to the right side of the screen, and moves the MekaSuit module rendering to the left side. Warning: This may cause subtitles to overlap parts of the HUD such as the compass.",
            ),
            Self::ClientHudOpacity => entry(
                "configuration.mekanism.client.hud.opacity",
                "Opacity",
                "Opacity of HUD used by MekaSuit.",
            ),
            Self::ClientHudColor => entry(
                "configuration.mekanism.client.hud.color",
                "Color",
                "Color (RGB) of HUD used by MekaSuit.",
            ),
            Self::ClientHudColorWarning => entry(
                "configuration.mekanism.client.hud.color.warning",
                "Warning Color",
                "Color (RGB) of warning HUD elements used by MekaSuit.",
            ),
            Self::ClientHudColorDanger => entry(
                "configuration.mekanism.client.hud.color.danger",
                "Danger Color",
                "Color (RGB) of danger HUD elements used by MekaSuit.",
            ),
            Self::ClientHudJitter => entry(
                "configuration.mekanism.client.hud.jitter",
                "Jitter",
                "Visual jitter of the MekaSuit HUD, seen when moving the player's head. Higher values increases the amount of jitter.",
            ),
            Self::ClientHudCompass => entry(
                "configuration.mekanism.client.hud.compass",
                "Compass",
                "Display a fancy compass when the MekaSuit Helmet is worn.",
            ),
            Self::ClientHudSubtitleAvoid => entry(
                "configuration.mekanism.client.hud.avoid_subtitles",
                "Avoid Subtitle Overlap",
                "Shift the HUD elements when sound subtitles are being displayed to avoid overlap",
            ),
            Self::ClientHudMekaSuitEnergyBar => entry(
                "configuration.mekanism.client.hud.mekasuit.energy_bar",
                "MekaSuit Energy Bar",
                "Enables rendering an energy bar above the armor bar that displays the total energy of the currently equipped MekaSuit.",
            ),

            Self::ClientQio => entry_btn(
                "configuration.mekanism.client.qio",
                "QIO Settings",
                "Settings for configuring Mekanism's QIO",
                "Edit QIO Settings",
            ),
            Self::ClientQioSortType => entry(
                "configuration.mekanism.client.qio.sort.type",
                "Sort Type",
                "Sorting strategy when viewing items in a QIO Dashboard.",
            ),
            Self::ClientQioSortDirection => entry(
                "configuration.mekanism.client.qio.sort.direction",
                "Sort Direction",
                "Sorting direction when viewing items in a QIO Dashboard.",
            ),
            Self::ClientQioSlotsX => entry(
                "configuration.mekanism.client.qio.slots.x",
                "Slots Wide",
                "Number of slots to view horizontally on a QIO Dashboard.",
            ),
            Self::ClientQioSlotsY => entry(
                "configuration.mekanism.client.qio.slots.y",
                "Slots Tall",
                "Number of slots to view vertically on a QIO Dashboard.",
            ),
            Self::ClientQioAutoFocus => entry(
                "configuration.mekanism.client.qio.auto_focus",
                "Auto-Focus",
                "Determines whether the search bar is automatically focused when a QIO Dashboard is opened.",
            ),
            Self::ClientQioRejectsDestination => entry(
                "configuration.mekanism.client.qio.rejects.destination",
                "Transfer Rejects To Inventory",
                "Determines if items in a QIO crafting window should be moved to the player's inventory or the frequency first when replacing the items in the crafting grid using a recipe viewer.",
            ),

            Self::ClientLastWindowPositions => entry_btn(
                "configuration.mekanism.client.last_window_positions",
                "Last Window Positions",
                "Stores the last position various windows were in when they were closed, and whether they are pinned. In general these values should not be modified manually.",
                "Edit Window Positions",
            ),
            Self::ClientLastWindowPositionsX => entry(
                "configuration.mekanism.client.last_window_positions.x",
                "X Component",
                "The x component of this window's last position.",
            ),
            Self::ClientLastWindowPositionsY => entry(
                "configuration.mekanism.client.last_window_positions.y",
                "Y Component",
                "The y component of this window's last position.",
            ),
            Self::ClientLastWindowPositionsPinned => entry(
                "configuration.mekanism.client.last_window_positions.pinned",
                "Pinned",
                "Determines whether this window is pinned, and should open automatically when the GUI is reopened.",
            ),

            // Common / Local Config
            Self::CommonCompactDisplayEnergyThreshold => entry(
                "configuration.mekanism.common.compact_display.energy",
                "Compact Energy Display",
                "Threshold at which energy starts being displayed in abbreviated form using SI prefixes.",
            ),
            Self::CommonUnitTemperature => entry(
                "configuration.mekanism.common.unit.temperature",
                "Temperature Unit",
                "Displayed temperature unit in Mekanism GUIs (client) and network reader readings (server).",
            ),
            Self::CommonDecayTimers => entry(
                "configuration.mekanism.common.decay_timers",
                "Decay Timers",
                "Display the time it will take for radiation to decay when readings are above safe levels. Set this to false on the client side to disable MekaSuit Geiger and Dosimeter Unit timers. Set this to false on the server side to disable handheld Geiger Counter and Dosimeter timers.",
            ),
            Self::CommonCopyBlockData => entry(
                "configuration.mekanism.common.copy_block_data",
                "Copy Block Data",
                "Determines whether machine configuration data is copied when using middle click. If this is set to false no data will be copied and the default instance of the stack will be returned.",
            ),
            Self::CommonHolidays => entry(
                "configuration.mekanism.common.holidays",
                "Holidays",
                "Should holiday greetings and easter eggs play for holidays (ex: Christmas and New Years) on the client. Also controls whether Robits with the default skin should have their skin randomized on the server.",
            ),

            // General Config
            Self::GeneralAlphaWarning => entry(
                "configuration.mekanism.general.misc.alpha_warning",
                "Alpha Warning",
                "Display Mekanism's alpha warning when joining the game if Mekanism is currently in alpha. Dev mode only setting.",
            ),
            Self::GeneralPacketLogging => entry(
                "configuration.mekanism.general.misc.packet_logging",
                "Debug Packet Logging",
                "Log Mekanism packet names. Debug setting.",
            ),
            Self::GeneralChunkloading => entry(
                "configuration.mekanism.general.misc.chunkloading",
                "Allow Chunkloading",
                "Controls whether Mekanism allows players to load chunks. If this is disabled, neither the Anchor Upgrade nor the Dimensional Stabilizer will provide any functionality.",
            ),
            Self::GeneralDeactivationDelay => entry(
                "configuration.mekanism.general.misc.deactivation_delay.block",
                "Block Deactivation Delay",
                "How many ticks must pass until a block's active state is synced with the client when the block stops being active. This prevents rapid state changes that can cause lag. Note: Mekanism's blocks always sync immediately when they go from inactive to active; this only controls the time it takes to go from active to inactive.",
            ),
            Self::GeneralAestheticDamage => entry(
                "configuration.mekanism.general.misc.aesthetic_damage",
                "Aesthetic World Damage",
                "If enabled, lasers can break blocks and the flamethrower can start fires.",
            ),
            Self::GeneralAlloyUpgrading => entry(
                "configuration.mekanism.general.misc.alloy_upgrading",
                "Alloy Transmitter Upgrading",
                "Allow upgrading Universal Cables, Mechanical Pipes, Pressurized Tubes, Logistical Transporters, and Thermodynamic Conductors by right clicking them with the next tier of alloy.",
            ),
            Self::GeneralUpgradeMultiplier => entry(
                "configuration.mekanism.general.misc.upgrade_multiplier",
                "Max Upgrade Multiplier",
                "Base factor for working out machine performance with upgrades - UpgradeModifier * (UpgradesInstalled/UpgradesPossible).",
            ),
            Self::GeneralRateSna => entry(
                "configuration.mekanism.general.misc.rate.sna",
                "Peak SNA Processing Rate",
                "Peak processing rate in mB/t for the Solar Neutron Activator. Note: It can go higher than this value in some extreme environments.",
            ),

            Self::GeneralHeater => entry_btn(
                "configuration.mekanism.general.heater",
                "Heater Settings",
                "Settings for configuring heaters",
                "Edit Heater Settings",
            ),
            Self::GeneralFuelwoodHeat => entry(
                "configuration.mekanism.general.heater.fuelwood.heat",
                "Fuelwood Heat per Tick",
                "Amount of heat produced per fuel tick of a fuel's burn time in the Fuelwood Heater.",
            ),
            Self::GeneralFuelwoodDuration => entry(
                "configuration.mekanism.general.heater.fuelwood.duration",
                "Fuelwood Burn Duration",
                "Number of ticks to burn an item at in a Fuelwood Heater. Use this config option to effectively make Fuelwood Heaters burn faster but produce the same amount of heat per item.",
            ),
            Self::GeneralResistiveEfficiency => entry(
                "configuration.mekanism.general.heater.resistive.efficiency",
                "Resistive Heater Efficiency",
                "How much heat energy is created from one FE in the Resistive Heater.",
            ),

            Self::GeneralFillRate => entry_btn(
                "configuration.mekanism.general.fill_rate",
                "Item Fill Rate",
                "Settings for configuring the fill rates of tanks that are stored on items.",
                "Edit Item Fill Rate",
            ),
            Self::GeneralFillRateFluid => entry(
                "configuration.mekanism.general.fill_rate.fluid",
                "Fluid Item Fill Rate",
                "Rate in mB/t at which generic fluid storage items can be filled or emptied.",
            ),
            Self::GeneralFillRateChemical => entry(
                "configuration.mekanism.general.fill_rate.chemical",
                "Chemical Item Fill Rate",
                "Rate in mB/t at which generic chemical storage items can be filled or emptied.",
            ),

            Self::GeneralCardboard => entry_btn(
                "configuration.mekanism.general.cardboard",
                "Cardboard Box",
                "Settings for configuring Cardboard Boxes",
                "Edit Cardboard Box",
            ),
            Self::GeneralCardboardStrictUnboxing => entry(
                "configuration.mekanism.general.cardboard.strict_unboxing",
                "Strict Unboxing",
                "Enable this to disable unboxing any block that has a fluid that would be vaporized on placement, instead of trying to vaporize it and leave the remainder of the block. For example with this disabled trying to unbox a waterlogged slab in the nether will leave just the slab, but with this enabled the cardboard box won't open.",
            ),
            Self::GeneralCardboardModBlacklist => entry_btn(
                "configuration.mekanism.general.cardboard.mod_blacklist",
                "Cardboard Box Mod Blacklist",
                "Any modids added to this list will not be able to have any of their blocks, picked up by the cardboard box. For example: [\"mekanism\"]",
                "Edit Blacklist",
            ),

            Self::GeneralDynamicTank => entry_btn(
                "configuration.mekanism.general.dynamic_tank",
                "Dynamic Tank Settings",
                "Settings for configuring Dynamic Tanks",
                "Edit Dynamic Tank Settings",
            ),
            Self::GeneralDynamicTankCapacity => entry(
                "configuration.mekanism.general.dynamic_tank.capacity",
                "Capacity Per Block",
                "Amount of mB that each block of the dynamic tank contributes to the volume. Total Capacity = volume * mBPerTank",
            ),

            Self::GeneralAutoEject => entry_btn(
                "configuration.mekanism.general.auto_eject",
                "Auto Eject Settings",
                "Settings for configuring Auto Eject from block entities",
                "Edit Ejection Settings",
            ),
            Self::GeneralAutoEjectRateFluid => entry(
                "configuration.mekanism.general.auto_eject.rate.fluid",
                "Fluid Rate",
                "Rate in mB/t at which fluid gets auto ejected from block entities.",
            ),
            Self::GeneralAutoEjectRateChemical => entry(
                "configuration.mekanism.general.auto_eject.rate.chemical",
                "Chemical Rate",
                "Rate in mB/t at which chemicals gets auto ejected from block entities.",
            ),
            Self::GeneralAutoEjectExcess => entry(
                "configuration.mekanism.general.auto_eject.excess",
                "Excess Percentage",
                "The percentage of a tank's capacity to leave contents in when set to dumping excess.",
            ),

            Self::GeneralPrefilledTanks => entry_btn(
                "configuration.mekanism.general.prefilled_tanks",
                "Prefilled Tanks",
                "Settings for configuring Prefilled Tanks",
                "Edit Prefilled Tanks",
            ),
            Self::GeneralPrefilledTanksFluid => entry(
                "configuration.mekanism.general.prefilled_tanks.fluid",
                "Fluid Tanks",
                "Add filled variants of creative fluid tanks to creative/recipe viewers for all registered fluids.",
            ),
            Self::GeneralPrefilledTanksChemical => entry(
                "configuration.mekanism.general.prefilled_tanks.chemical",
                "Chemical Tanks",
                "Add filled variants of creative chemical tanks to creative/recipe viewers for all registered chemicals. Note: This includes radioactive ones that normally can't be stored in chemical tanks.",
            ),

            Self::GeneralEnergyConversion => entry_btn(
                "configuration.mekanism.general.energy_conversion",
                "Energy Conversion Rate",
                "Settings for configuring Energy Conversions",
                "Edit Conversion Rates",
            ),
            Self::GeneralEnergyConversionSteam => entry(
                "configuration.mekanism.general.energy_conversion.steam",
                "Steam Energy Density",
                "Maximum Joules per mB of Steam. Also affects Thermoelectric Boiler.",
            ),

            Self::GeneralRadiation => entry_btn(
                "configuration.mekanism.general.radiation",
                "Radiation Settings",
                "Settings for configuring Radiation",
                "Edit Radiation Settings",
            ),
            Self::GeneralRadiationEnabled => entry(
                "configuration.mekanism.general.radiation.enabled",
                "Enabled",
                "Enable worldwide radiation effects.",
            ),
            Self::GeneralRadiationChunkRadius => entry(
                "configuration.mekanism.general.radiation.chunk_radius",
                "Chunk Check Radius",
                "The radius of chunks checked when running radiation calculations. The algorithm is efficient, but don't abuse it by making this crazy high.",
            ),
            Self::GeneralRadiationDecayRateSource => entry(
                "configuration.mekanism.general.radiation.decay_rate.source",
                "Source Decay Rate",
                "Radiation sources are multiplied by this constant roughly once per second to represent their emission decay. At the default rate, it takes roughly 10 hours to remove a 1,000 Sv/h (crazy high) source.",
            ),
            Self::GeneralRadiationDecayRateTarget => entry(
                "configuration.mekanism.general.radiation.decay_rate.target",
                "Target Decay Rate",
                "Radiated objects and entities are multiplied by this constant roughly once per second to represent their dosage decay.",
            ),
            Self::GeneralRadiationMinSeverity => entry(
                "configuration.mekanism.general.radiation.min_severity",
                "Negative Effects Min Severity",
                "Defines the minimum severity radiation dosage severity (scale of 0 to 1) for which negative effects can take place. Set to 1 to disable negative effects completely.",
            ),
            Self::GeneralRadiationBarrelCapacity => entry(
                "configuration.mekanism.general.radiation.barrel.capacity",
                "Waste Barrel Capacity",
                "Amount of chemical (mB) that can be stored in a Radioactive Waste Barrel.",
            ),
            Self::GeneralRadiationBarrelDecayFrequency => entry(
                "configuration.mekanism.general.radiation.barrel.decay.frequency",
                "Waste Barrel Process Frequency",
                "Number of ticks required for radioactive chemical stored in a Radioactive Waste Barrel to decay radioactiveWasteBarrelDecayAmount mB.",
            ),
            Self::GeneralRadiationBarrelDecayAmount => entry(
                "configuration.mekanism.general.radiation.barrel.decay.amount",
                "Waste Barrel Decay Amount",
                "Number of mB of chemical that decay every radioactiveWasteBarrelProcessTicks ticks when stored in a Radioactive Waste Barrel. Set to zero to disable decay all together. (Chemicals in the mekanism:waste_barrel_decay_blacklist tag will not decay).",
            ),

            Self::GeneralMiner => entry_btn(
                "configuration.mekanism.general.miner",
                "Digital Miner",
                "Settings for configuring the Digital Miner",
                "Edit Digital Miner",
            ),
            Self::GeneralMinerSilkMultiplier => entry(
                "configuration.mekanism.general.miner.silk",
                "Silk Touch Energy Multiplier",
                "Energy multiplier for using silk touch mode with the Digital Miner.",
            ),
            Self::GeneralMinerMaxRadius => entry(
                "configuration.mekanism.general.miner.max_radius",
                "Max Radius",
                "Maximum radius in blocks that the Digital Miner can reach. Increasing this may have negative effects on stability and memory usage. We strongly recommend you leave this at the default value.",
            ),
            Self::GeneralMinerTickRate => entry(
                "configuration.mekanism.general.miner.ticks_per_mine",
                "Ticks Per Mine",
                "Number of ticks required to mine a single block with a Digital Miner (without any upgrades).",
            ),
            Self::GeneralMinerEasyFilters => entry(
                "configuration.mekanism.general.miner.easy_filters",
                "Easy Miner Filters",
                "Allows dragging items from recipe viewers into the target slot of Digital Miner filters. This allows selecting specific blocks without having to acquire an instance of the block first.",
            ),

            Self::GeneralLaser => entry_btn(
                "configuration.mekanism.general.laser",
                "Laser Settings",
                "Settings for configuring Lasers",
                "Edit Laser Settings",
            ),
            Self::GeneralLaserRange => entry(
                "configuration.mekanism.general.laser.range",
                "Range",
                "How far in blocks a laser can travel.",
            ),
            Self::GeneralLaserEnergyHardness => entry(
                "configuration.mekanism.general.laser.energy.hardness",
                "Energy Per Hardness",
                "Energy needed to destroy or attract blocks with a Laser (per block hardness level).",
            ),
            Self::GeneralLaserEnergyDamage => entry(
                "configuration.mekanism.general.laser.energy.damage",
                "Energy Per Damage",
                "Energy used per half heart of damage being transferred to entities.",
            ),

            Self::GeneralOredictionificator => entry_btn(
                "configuration.mekanism.general.oredictionificator",
                "Oredictionificator Settings",
                "Settings for configuring the Oredictionificator",
                "Edit Oredictionificator",
            ),
            Self::GeneralOredictionificatorValidItems => entry_btn(
                "configuration.mekanism.general.oredictionificator.valid_filters.item",
                "Valid Item Filters",
                "The list of valid tag prefixes for the Oredictionificator. Note: It is highly recommended to only include well known/defined tag prefixes otherwise it is very easy to potentially add accidental conversions for things that are not actually equivalent.",
                "Edit Filters",
            ),

            Self::GeneralPump => entry_btn(
                "configuration.mekanism.general.pump",
                "Pump Settings",
                "Settings for configuring Electric Pumps and Fluidic Plenishers",
                "Edit Pump Settings",
            ),
            Self::GeneralPumpRange => entry(
                "configuration.mekanism.general.pump.range",
                "Range",
                "Maximum block distance to pull fluid from for the Electric Pump.",
            ),
            Self::GeneralPumpInfiniteFluids => entry(
                "configuration.mekanism.general.pump.infinite_fluids",
                "Drain Infinite Fluids",
                "If enabled and the waterSourceConversion game rule is enabled makes Water blocks be removed from the world on pump. Similarly behavior for the lavaSourceConversion game rule and Lava",
            ),
            Self::GeneralPumpHeavyWater => entry(
                "configuration.mekanism.general.pump.heavy_water",
                "Heavy Water Amount",
                "Amount of Heavy Water in mB that is extracted per block of Water by the Electric Pump with a Filter Upgrade.",
            ),
            Self::GeneralPumpPlenisherMaxNodes => entry(
                "configuration.mekanism.general.pump.plenisher.max_nodes",
                "Max Plenisher Nodes",
                "The number of blocks Fluidic Plenisher attempts to place fluid in before stopping.",
            ),

            Self::GeneralQe => entry_btn(
                "configuration.mekanism.general.qe",
                "Quantum Entangloporter",
                "Settings for configuring Quantum Entangloporters",
                "Edit Entangloporter Settings",
            ),
            Self::GeneralQeBufferEnergy => entry(
                "configuration.mekanism.general.qe.buffer.energy",
                "Energy Buffer",
                "Maximum energy buffer (FE) of an Entangoloporter frequency - i.e. the maximum transfer per tick per frequency. Default is the ultimate energy cube's capacity.",
            ),
            Self::GeneralQeBufferFluid => entry(
                "configuration.mekanism.general.qe.buffer.fluid",
                "Fluid Buffer",
                "Maximum fluid buffer (mB) of an Entangoloporter frequency - i.e. the maximum transfer per tick per frequency. Default is the ultimate fluid tank's capacity.",
            ),
            Self::GeneralQeBufferChemical => entry(
                "configuration.mekanism.general.qe.buffer.chemical",
                "Chemical Buffer",
                "Maximum chemical buffer (mB) of an Entangoloporter frequency - i.e. the maximum transfer per tick per frequency. Default is the ultimate chemical tank's capacity.",
            ),

            Self::GeneralSecurity => entry_btn(
                "configuration.mekanism.general.security",
                "Block security/protection Settings",
                "Settings for configuring Mekanism's security system",
                "Edit Block security/protection Settings",
            ),
            Self::GeneralSecurityEnabled => entry(
                "configuration.mekanism.general.security.enabled",
                "Allow Protection",
                "Enable the security system. This allows players to prevent other players from accessing their machines. Does NOT affect Frequencies.",
            ),
            Self::GeneralSecurityOpsBypass => entry(
                "configuration.mekanism.general.security.ops_bypass",
                "Operator Bypass",
                "If this is enabled then players with the 'mekanism.bypass_security' permission (default for ops) can bypass block and item security restrictions.",
            ),

            Self::GeneralPaste => entry_btn(
                "configuration.mekanism.general.paste",
                "Nutritional Paste",
                "Settings for configuring Nutritional Paste",
                "Edit Nutritional Paste",
            ),
            Self::GeneralPasteSaturation => entry(
                "configuration.mekanism.general.paste.saturation",
                "Saturation",
                "Saturation level of Nutritional Paste when eaten.",
            ),
            Self::GeneralPastePerFood => entry(
                "configuration.mekanism.general.paste.per_food",
                "Paste per Food",
                "How much mB of Nutritional Paste equates to one 'half-food'.",
            ),

            Self::GeneralBoiler => entry_btn(
                "configuration.mekanism.general.boiler",
                "Thermoelectric Boiler",
                "Settings for configuring Boilers",
                "Edit Boiler Settings",
            ),
            Self::GeneralBoilerCapacityWater => entry(
                "configuration.mekanism.general.boiler.capacity.water",
                "Water Capacity Per Block",
                "Amount of fluid (mB) that each block of the boiler's water portion contributes to the volume. Max = volume * waterPerTank",
            ),
            Self::GeneralBoilerCapacitySteam => entry(
                "configuration.mekanism.general.boiler.capacity.steam",
                "Steam Capacity Per Block",
                "Amount of steam (mB) that each block of the boiler's steam portion contributes to the volume. Max = volume * steamPerTank",
            ),
            Self::GeneralBoilerCapacityHeatedCoolant => entry(
                "configuration.mekanism.general.boiler.capacity.heated_coolant",
                "Heated Coolant Capacity Per Block",
                "Amount of steam (mB) that each block of the boiler's heated coolant portion contributes to the volume. Max = volume * heatedCoolantPerTank",
            ),
            Self::GeneralBoilerCapacityCooledCoolant => entry(
                "configuration.mekanism.general.boiler.capacity.cooled_coolant",
                "Cooled Capacity Per Block",
                "Amount of steam (mB) that each block of the boiler's cooled coolant portion contributes to the volume. Max = volume * cooledCoolantPerTank",
            ),
            Self::GeneralBoilerWaterConductivity => entry(
                "configuration.mekanism.general.boiler.water_conductivity",
                "Water Conductivity",
                "How much Boiler heat is immediately usable to convert water to steam.",
            ),
            Self::GeneralBoilerHeatTransfer => entry(
                "configuration.mekanism.general.boiler.heat_transfer",
                "Superheating Heat Transfer",
                "Amount of heat each Boiler heating element produces.",
            ),

            Self::GeneralTep => entry_btn(
                "configuration.mekanism.general.tep",
                "Thermal Evaporation Plant",
                "Settings for configuring Thermal Evaporation Plants",
                "Edit TEP Settings",
            ),
            Self::GeneralTepHeatLoss => entry(
                "configuration.mekanism.general.tep.heat.loss",
                "Heat Dissipation",
                "Thermal Evaporation Plant heat loss per tick.",
            ),
            Self::GeneralTepHeatSolar => entry(
                "configuration.mekanism.general.tep.heat.solar",
                "Heat per Solar",
                "Heat to absorb per Solar Panel array installed on a Thermal Evaporation Plant.",
            ),
            Self::GeneralTepTempMult => entry(
                "configuration.mekanism.general.tep.temperature_multiplier",
                "Temperature Multiplier",
                "Ratio of temperature to output amount produced.",
            ),
            Self::GeneralTepCapacityHeat => entry(
                "configuration.mekanism.general.tep.capacity.heat",
                "Heat Capacity",
                "Heat capacity of Thermal Evaporation Plant layers. This increases the amount of energy needed to increase temperature.",
            ),
            Self::GeneralTepCapacityInput => entry(
                "configuration.mekanism.general.tep.capacity.input",
                "Input Tank Capacity Per Block",
                "Amount of fluid (mB) that each block of the evaporation plant contributes to the input tank capacity. Max = volume * fluidPerTank",
            ),
            Self::GeneralTepCapacityOutput => entry(
                "configuration.mekanism.general.tep.capacity.output",
                "Output Tank Capacity",
                "Amount of output fluid (mB) that the evaporation plant can store.",
            ),

            Self::GeneralSps => entry_btn(
                "configuration.mekanism.general.sps",
                "SPS Settings",
                "Settings for configuring the Supercritical Phase Shifter",
                "Edit SPS Settings",
            ),
            Self::GeneralSpsAntimatterCost => entry(
                "configuration.mekanism.general.sps.antimatter_cost",
                "Polonium Per Antimatter",
                "How much polonium in mB must be processed to make 1 mB of antimatter. The input tank capacity is 2x this value.",
            ),
            Self::GeneralSpsCapacityOutput => entry(
                "configuration.mekanism.general.sps.capacity.output",
                "Output Tank Capacity",
                "Amount of antimatter in mB that the SPS can store.",
            ),
            Self::GeneralSpsEnergyPer => entry(
                "configuration.mekanism.general.sps.energy_per",
                "Energy Per Polonium",
                "Energy needed to process 1 mB of input (inputPerAntimatter * energyPerInput = energy to produce 1 mB of antimatter).",
            ),

            // Tier Config
            Self::TierEnergyCube => entry_btn(
                "configuration.mekanism.tier.energy_cube",
                "Energy Cubes",
                "Settings for configuring Energy Cubes",
                "Edit Energy Cubes",
            ),
            Self::TierFluidTank => entry_btn(
                "configuration.mekanism.tier.fluid_tank",
                "Fluid Tanks",
                "Settings for configuring Fluid Tanks",
                "Edit Fluid Tanks",
            ),
            Self::TierChemicalTank => entry_btn(
                "configuration.mekanism.tier.chemical_tank",
                "Chemical Tanks",
                "Settings for configuring Chemical Tanks",
                "Edit Chemical Tanks",
            ),
            Self::TierBin => entry_btn(
                "configuration.mekanism.tier.bin",
                "Bins",
                "Settings for configuring Bins",
                "Edit Bin Settings",
            ),
            Self::TierInduction => entry_btn(
                "configuration.mekanism.tier.induction",
                "Induction Matrix",
                "Settings for configuring Induction Cells and Providers",
                "Edit Matrix Settings",
            ),
            Self::TierTransmitters => entry_btn(
                "configuration.mekanism.tier.transmitter",
                "Transmitters",
                "Settings for configuring Transmitters",
                "Edit Transmitter Settings",
            ),
            Self::TierTransmittersEnergy => entry_btn(
                "configuration.mekanism.tier.transmitter.energy",
                "Universal Cables",
                "Settings for configuring Universal Cables",
                "Edit Cable Settings",
            ),
            Self::TierTransmittersFluid => entry_btn(
                "configuration.mekanism.tier.transmitter.fluid",
                "Mechanical Pipes",
                "Settings for configuring Mechanical Pipes",
                "Edit Pipe Settings",
            ),
            Self::TierTransmittersChemical => entry_btn(
                "configuration.mekanism.tier.transmitter.chemical",
                "Pressurized Tubes",
                "Settings for configuring Pressurized Tubes",
                "Edit Tube Settings",
            ),
            Self::TierTransmittersItem => entry_btn(
                "configuration.mekanism.tier.transmitter.item",
                "Logistical Transporters",
                "Settings for configuring Logistical Transporters",
                "Edit Transporter Settings",
            ),
            Self::TierTransmittersHeat => entry_btn(
                "configuration.mekanism.tier.transmitter.heat",
                "Thermodynamic Conductors",
                "Settings for configuring Thermodynamic Conductors",
                "Edit Conductor Settings",
            ),

            // Storage Config
            Self::EnergyStorageLaserAmplifier => entry(
                "configuration.mekanism.capacity.laser_amplifier.energy",
                "Laser Amplifier Energy Capacity",
                "Base energy capacity of: Laser Amplifier",
            ),
            Self::EnergyStorageTractorBeam => entry(
                "configuration.mekanism.capacity.laser_tractor_beam.energy",
                "Laser Tractor Beam Energy Capacity",
                "Base energy capacity of: Laser Tractor Beam",
            ),
            Self::EnergyStorageTeleporter => entry(
                "configuration.mekanism.capacity.teleporter.energy",
                "Teleporter Energy Capacity",
                "Base energy capacity of: Teleporter",
            ),
            Self::EnergyStorageSpsPort => entry(
                "configuration.mekanism.capacity.sps_port.energy",
                "SPS Port Energy Capacity",
                "Base energy capacity of: SPS Port. Also defines max output rate.",
            ),

            // Usage Config
            Self::EnergyUsageEnrichmentChamber => entry(
                "configuration.mekanism.usage.enrichment_chamber.energy",
                "Enrichment Chamber Energy Usage",
                "Energy per operation of: Enrichment Chamber",
            ),
            Self::EnergyUsageCompressor => entry(
                "configuration.mekanism.usage.osmium_compressor.energy",
                "Osmium Compressor Energy Usage",
                "Energy per operation of: Osmium Compressor",
            ),
            Self::EnergyUsageCombiner => entry(
                "configuration.mekanism.usage.combiner.energy",
                "Combiner Energy Usage",
                "Energy per operation of: Combiner",
            ),
            Self::EnergyUsageCrusher => entry(
                "configuration.mekanism.usage.crusher.energy",
                "Crusher Energy Usage",
                "Energy per operation of: Crusher",
            ),
            Self::EnergyUsageMetallurgicInfuser => entry(
                "configuration.mekanism.usage.metallurgic_infuser.energy",
                "Metallurgic Infuser Energy Usage",
                "Energy per operation of: Metallurgic Infuser",
            ),
            Self::EnergyUsagePurificationChamber => entry(
                "configuration.mekanism.usage.purification_chamber.energy",
                "Purification Chamber Energy Usage",
                "Energy per operation of: Purification Chamber",
            ),
            Self::EnergyUsageSmelter => entry(
                "configuration.mekanism.usage.energized_smelter.energy",
                "Energized Smelter Energy Usage",
                "Energy per operation of: Energized Smelter",
            ),
            Self::EnergyUsageMiner => entry(
                "configuration.mekanism.usage.digital_miner.energy",
                "Digital Miner Energy Usage",
                "Energy per operation of: Digital Miner",
            ),
            Self::EnergyUsagePump => entry(
                "configuration.mekanism.usage.electric_pump.energy",
                "Electric Pump Energy Usage",
                "Energy per operation of: Electric Pump",
            ),
            Self::EnergyUsageChargepad => entry(
                "configuration.mekanism.usage.chargepad.energy",
                "Chargepad Energy Usage",
                "Energy that can be transferred at once per charge operation.",
            ),
            Self::EnergyUsageCondensentrator => entry(
                "configuration.mekanism.usage.rotary_condensentrator.energy",
                "Rotary Condensentrator Energy Usage",
                "Energy per operation of: Rotary Condensentrator",
            ),
            Self::EnergyUsageOxidizer => entry(
                "configuration.mekanism.usage.chemical_oxidizer.energy",
                "Chemical Oxidizer Energy Usage",
                "Energy per operation of: Chemical Oxidizer",
            ),
            Self::EnergyUsageChemicalInfuser => entry(
                "configuration.mekanism.usage.chemical_infuser.energy",
                "Chemical Infuser Energy Usage",
                "Energy per operation of: Chemical Infuser",
            ),
            Self::EnergyUsageInjectionChamber => entry(
                "configuration.mekanism.usage.chemical_injection_chamber.energy",
                "Chemical Injection Chamber Energy Usage",
                "Energy per operation of: Chemical Injection Chamber",
            ),
            Self::EnergyUsageSawmill => entry(
                "configuration.mekanism.usage.precision_sawmill.energy",
                "Precision Sawmill Energy Usage",
                "Energy per operation of: Precision Sawmill",
            ),
            Self::EnergyUsageCdc => entry(
                "configuration.mekanism.usage.chemical_dissolution_chamber.energy",
                "Chemical Dissolution Chamber Energy Usage",
                "Energy per operation of: Chemical Dissolution Chamber",
            ),
            Self::EnergyUsageWasher => entry(
                "configuration.mekanism.usage.chemical_washer.energy",
                "Chemical Washer Energy Usage",
                "Energy per operation of: Chemical Washer",
            ),
            Self::EnergyUsageCrystallizer => entry(
                "configuration.mekanism.usage.chemical_crystallizer.energy",
                "Chemical Crystallizer Energy Usage",
                "Energy per operation of: Chemical Crystallizer",
            ),
            Self::EnergyUsageVibrator => entry(
                "configuration.mekanism.usage.seismic_vibrator.energy",
                "Seismic Vibrator Energy Usage",
                "Energy per operation of: Seismic Vibrator",
            ),
            Self::EnergyUsagePrc => entry(
                "configuration.mekanism.usage.pressurized_reaction_chamber.energy",
                "Pressurized Reaction Chamber Energy Usage",
                "Energy per operation of: Pressurized Reaction Chamber",
            ),
            Self::EnergyUsagePlenisher => entry(
                "configuration.mekanism.usage.fluidic_plenisher.energy",
                "Fluidic Plenisher Energy Usage",
                "Energy per operation of: Fluidic Plenisher",
            ),
            Self::EnergyUsageLaser => entry(
                "configuration.mekanism.usage.laser.energy",
                "Laser Energy Usage",
                "Energy per operation of: Laser",
            ),
            Self::EnergyUsageAssemblicator => entry(
                "configuration.mekanism.usage.formulaic_assemblicator.energy",
                "Formulaic Assemblicator Energy Usage",
                "Energy per operation of: Formulaic Assemblicator",
            ),
            Self::EnergyUsageModificationStation => entry(
                "configuration.mekanism.usage.modification_station.energy",
                "Modification Station Energy Usage",
                "Energy per operation of: Modification Station",
            ),
            Self::EnergyUsageCentrifuge => entry(
                "configuration.mekanism.usage.isotopic_centrifuge.energy",
                "Isotopic Centrifuge Energy Usage",
                "Energy per operation of: Isotopic Centrifuge",
            ),
            Self::EnergyUsageLiquifier => entry(
                "configuration.mekanism.usage.nutritional_liquifier.energy",
                "Nutritional Liquifier Energy Usage",
                "Energy per operation of: Nutritional Liquifier",
            ),
            Self::EnergyUsageNucleosynthesizer => entry(
                "configuration.mekanism.usage.nucleosynthesizer.energy",
                "Nucleosynthesizer Energy Usage",
                "Energy per operation of: Nucleosynthesizer",
            ),
            Self::EnergyUsagePigmentExtractor => entry(
                "configuration.mekanism.usage.pigment_extractor.energy",
                "Pigment Extractor Energy Usage",
                "Energy per operation of: Pigment Extractor",
            ),
            Self::EnergyUsagePigmentMixer => entry(
                "configuration.mekanism.usage.pigment_mixer.energy",
                "Pigment Mixer Energy Usage",
                "Energy per operation of: Pigment Mixer",
            ),
            Self::EnergyUsagePainting => entry(
                "configuration.mekanism.usage.painting_machine.energy",
                "Painting Machine Energy Usage",
                "Energy per operation of: Painting Machine",
            ),
            Self::EnergyUsageDimensionalStabilizer => entry(
                "configuration.mekanism.usage.stabilizer.energy",
                "Dimensional Stabilizer Energy Usage",
                "Energy per chunk per tick.",
            ),
            Self::SecondaryChemicalUsageRandomized => entry(
                "configuration.mekanism.usage.secondary.chemical.random",
                "Randomized  Secondary Chemical Usage",
                "If enabled, Chemical Dissolution Chambers, Chemical Injectors, and Purification Chambers will consume a semi randomized amount of chemical each operation.",
            ),

            Self::UsageTeleporter => entry_btn(
                "configuration.mekanism.usage.teleporter",
                "Teleporter",
                "Settings for configuring Teleporter Energy Usage",
                "Edit Teleporter",
            ),
            Self::UsageTeleporterBase => entry(
                "configuration.mekanism.usage.teleporter.base",
                "Base Energy Usage",
                "Base energy cost for teleporting an entity.",
            ),
            Self::UsageTeleporterDistance => entry(
                "configuration.mekanism.usage.teleporter.distance",
                "Distance Energy Usage",
                "FE per unit of distance travelled during teleportation - sqrt(xDiff^2 + yDiff^2 + zDiff^2).",
            ),
            Self::UsageTeleporterPenalty => entry(
                "configuration.mekanism.usage.teleporter.penalty.dimension",
                "Dimension Energy Penalty",
                "Flat additional cost for interdimensional teleportation. Distance is still taken into account minimizing energy cost based on dimension scales.",
            ),

            // World Config
            Self::WorldRetrogen => entry(
                "configuration.mekanism.world.retrogen",
                "Retrogen",
                "Allows chunks to retrogen Mekanism salt and ore blocks. In general when enabling this you also want to bump the userWorldGenVersion.",
            ),
            Self::WorldRetrogenRespectAvailableTime => entry(
                "configuration.mekanism.world.retrogen.respect_available_time",
                "Respect Available Time",
                "Only attempt to retrogen chunks while there is time left during the current tick.",
            ),
            Self::WorldWorldVersion => entry(
                "configuration.mekanism.world.world_version",
                "User World Version",
                "Change this value to cause Mekanism to regen its ore in all loaded chunks that have a version lower than this.",
            ),
            Self::WorldHeightRangePlateau => entry(
                "configuration.mekanism.world.height_range.plateau",
                "Plateau",
                "Half length of short side of trapezoid, only used if the shape is Trapezoid. A value of zero means the shape is a triangle.",
            ),
            Self::WorldAnchorType => entry(
                "configuration.mekanism.world.height_range.anchor.type",
                "Anchor Type",
                "The type of anchor. This is used to define how the value is used in calculating the y-level.",
            ),
            Self::WorldAnchorValue => entry(
                "configuration.mekanism.world.height_range.anchor.value",
                "Value",
                "Value used for calculating the y-level for the anchor based on the type.",
            ),

            Self::WorldSalt => entry_btn(
                "configuration.mekanism.world.salt",
                "Salt Generation Settings",
                "Generation Settings for salt.",
                "Edit Salt Settings",
            ),
            Self::WorldSaltShouldGenerate => entry(
                "configuration.mekanism.world.salt.generate",
                "Should Generate",
                "Determines if salt should be added to world generation.",
            ),
            Self::WorldSaltPerChunk => entry(
                "configuration.mekanism.world.salt.per_chunk",
                "Per Chunk",
                "Chance that salt generates in a chunk.",
            ),
            Self::WorldSaltRadiusMin => entry(
                "configuration.mekanism.world.salt.radius.min",
                "Min Radius",
                "Base radius of a vein of salt.",
            ),
            Self::WorldSaltRadiusMax => entry(
                "configuration.mekanism.world.salt.radius.max",
                "Min Radius",
                "Extended variability (spread) for the radius in a vein of salt.",
            ),
            Self::WorldSaltHalfHeight => entry(
                "configuration.mekanism.world.salt.half_height",
                "Half Height",
                "Number of blocks to extend up and down when placing a vein of salt.",
            ),

            // Gear Config
            Self::GearBaseChargeRate => entry(
                "configuration.mekanism.gear.base.charge_rate",
                "Base Charge Rate",
                "Percentage of max energy that items without specific charge rate configs can accept per tick.",
            ),
            Self::GearDisassembler => entry_btn(
                "configuration.mekanism.gear.disassembler",
                "Atomic Disassembler",
                "Settings for configuring the Atomic Disassembler",
                "Edit Disassembler Settings",
            ),
            Self::GearDisassemblerMaxEnergy => entry(
                "configuration.mekanism.gear.disassembler.max_energy",
                "Max Energy",
                "Maximum amount of energy the Atomic Disassembler can contain.",
            ),
            Self::GearDisassemblerChargeRate => entry(
                "configuration.mekanism.gear.disassembler.charge_rate",
                "Charge Rate",
                "Percentage of max energy the Atomic Disassembler can accept per tick.",
            ),
            Self::GearDisassemblerEnergyUsage => entry(
                "configuration.mekanism.gear.disassembler.energy_usage",
                "Energy Usage",
                "Energy usage of the Atomic Disassembler.",
            ),
            Self::GearDisassemblerEnergyUsageWeapon => entry(
                "configuration.mekanism.gear.disassembler.energy_usage.weapon",
                "Energy Usage Weapon",
                "Energy cost of using the Atomic Disassembler as a weapon.",
            ),
            Self::GearDisassemblerMinDamage => entry(
                "configuration.mekanism.gear.disassembler.damage.min",
                "Min Damage",
                "The bonus attack damage of the Atomic Disassembler when it is out of power. (Value is in number of half hearts)",
            ),
            Self::GearDisassemblerMaxDamage => entry(
                "configuration.mekanism.gear.disassembler.damage.max",
                "Max Damage",
                "The bonus attack damage of the Atomic Disassembler when it has at least energyUsageWeapon power stored. (Value is in number of half hearts)",
            ),
            Self::GearDisassemblerAttackSpeed => entry(
                "configuration.mekanism.gear.disassembler.attack_speed",
                "Attack Speed",
                "Attack speed of the Atomic Disassembler.",
            ),
            Self::GearDisassemblerSlow => entry(
                "configuration.mekanism.gear.disassembler.slow",
                "Slow Mode Enabled",
                "Enable the 'Slow' mode for the Atomic Disassembler.",
            ),
            Self::GearDisassemblerSlowEnergyChance => entry(
                "configuration.mekanism.gear.disassembler.slow.energy_chance",
                "Slow Energy Chance",
                "Chance of the Atomic Disassembler using the base energy usage when set to 'Slow' mode.",
            ),
            Self::GearDisassemblerFast => entry(
                "configuration.mekanism.gear.disassembler.fast",
                "Fast Mode Enabled",
                "Enable the 'Fast' mode for the Atomic Disassembler.",
            ),
            Self::GearDisassemblerFastEnergyUsage => entry(
                "configuration.mekanism.gear.disassembler.fast.energy_usage",
                "Fast Energy Usage",
                "Energy usage of the Atomic Disassembler when mining using the 'Fast' mode.",
            ),
            Self::GearDisassemblerVeinMining => entry(
                "configuration.mekanism.gear.disassembler.vein_mining",
                "Vein Mining",
                "Enable the 'Vein Mining' mode for the Atomic Disassembler. This mode is limited to vein mining just ores and logs.",
            ),
            Self::GearDisassemblerMiningCount => entry(
                "configuration.mekanism.gear.disassembler.mining_count",
                "Vein Mining Block Count",
                "The max number of blocks the Atomic Disassembler can mine using the 'Vein Mining' mode. Requires veinMining to be enabled.",
            ),

            Self::GearBow => entry_btn(
                "configuration.mekanism.gear.bow",
                "Electric Bow",
                "Settings for configuring the Electric Bow",
                "Edit Electric Bow",
            ),
            Self::GearBowMaxEnergy => entry(
                "configuration.mekanism.gear.bow.max_energy",
                "Max Energy",
                "Maximum amount of energy the Electric Bow can contain.",
            ),
            Self::GearBowChargeRate => entry(
                "configuration.mekanism.gear.bow.charge_rate",
                "Charge Rate",
                "Percentage of max energy the Electric Bow can accept per tick.",
            ),
            Self::GearBowEnergyUsage => entry(
                "configuration.mekanism.gear.bow.energy_usage",
                "Energy Usage",
                "Energy cost of using the Electric Bow.",
            ),
            Self::GearBowEnergyUsageFlame => entry(
                "configuration.mekanism.gear.bow.energy_usage.flame",
                "Flame Energy Usage",
                "Energy cost of using the Electric Bow with flame mode active.",
            ),

            Self::GearEnergyTablet => entry_btn(
                "configuration.mekanism.gear.energy_table",
                "Energy Tablet",
                "Settings for configuring Energy Tablets",
                "Edit Energy Tablet",
            ),
            Self::GearEnergyTabletMaxEnergy => entry(
                "configuration.mekanism.gear.energy_table.max_energy",
                "Max Energy",
                "Maximum amount of energy the Energy Tablet can contain.",
            ),
            Self::GearEnergyTabletChargeRate => entry(
                "configuration.mekanism.gear.energy_table.charge_rate",
                "Charge Rate",
                "Percentage of max energy the Energy Tablet can accept per tick.",
            ),

            Self::GearGaugeDropper => entry_btn(
                "configuration.mekanism.gear.gauge_dropper",
                "Gauge Dropper",
                "Settings for configuring Gauge Droppers",
                "Edit Gauge Dropper",
            ),
            Self::GearGaugeDropperCapacity => entry(
                "configuration.mekanism.gear.gauge_dropper.capacity",
                "Capacity",
                "Capacity in mB of gauge droppers.",
            ),
            Self::GearGaugeDropperTransferRate => entry(
                "configuration.mekanism.gear.gauge_dropper.transfer_rate",
                "Transfer Rate",
                "Rate in mB/t at which a gauge dropper can be filled or emptied.",
            ),

            Self::GearFlamethrower => entry_btn(
                "configuration.mekanism.gear.flamethrower",
                "Flamethrower",
                "Settings for configuring the Flamethrower",
                "Edit Flamethrower",
            ),
            Self::GearFlamethrowerCapacity => entry(
                "configuration.mekanism.gear.flamethrower.capacity",
                "Capacity",
                "Flamethrower tank capacity in mB.",
            ),
            Self::GearFlamethrowerFillRate => entry(
                "configuration.mekanism.gear.flamethrower.fill_rate",
                "Fill Rate",
                "Rate in mB/t at which a Flamethrower's tank can accept hydrogen.",
            ),
            Self::GearFlamethrowerDestroyItems => entry(
                "configuration.mekanism.gear.flamethrower.destroy_items",
                "Destroy Item Entities",
                "Determines whether or not the Flamethrower can destroy item entities the flame hits if it fails to smelt them.",
            ),

            Self::GearFreeRunners => entry_btn(
                "configuration.mekanism.gear.free_runners",
                "Free Runner",
                "Settings for configuring Free Runners",
                "Edit Free Runner",
            ),
            Self::GearFreeRunnersMaxEnergy => entry(
                "configuration.mekanism.gear.free_runners.max_energy",
                "Max Energy",
                "Maximum amount of energy Free Runners can contain.",
            ),
            Self::GearFreeRunnersChargeRate => entry(
                "configuration.mekanism.gear.free_runners.charge_rate",
                "Charge Rate",
                "Percentage of max energy the Free Runners can accept per tick.",
            ),
            Self::GearFreeRunnersFallCost => entry(
                "configuration.mekanism.gear.free_runners.fall.energy",
                "Fall Energy Cost",
                "Energy cost multiplier for reducing fall damage with free runners. Energy cost is: FallDamage * fallEnergyCost. (1 FallDamage is 1 half heart)",
            ),
            Self::GearFreeRunnersFallDamage => entry(
                "configuration.mekanism.gear.free_runners.fall.reduction",
                "Fall Damage Reduction Ratio",
                "Percent of damage taken from falling that can be absorbed by Free Runners when they have enough power.",
            ),

            Self::GearJetpack => entry_btn(
                "configuration.mekanism.gear.jetpack",
                "Jetpack",
                "Settings for configuring Jetpacks",
                "Edit Jetpack",
            ),
            Self::GearJetpackCapacity => entry(
                "configuration.mekanism.gear.jetpack.capacity",
                "Capacity",
                "Jetpack tank capacity in mB.",
            ),
            Self::GearJetpackFillRate => entry(
                "configuration.mekanism.gear.jetpack.fill_rate",
                "Fill Rate",
                "Rate in mB/t at which a Jetpack's tank can accept hydrogen.",
            ),

            Self::GearPortableTeleporter => entry_btn(
                "configuration.mekanism.gear.portable_teleporter",
                "Portable Teleporter",
                "Settings for configuring the Portable Teleporter",
                "Edit Portable Teleporter",
            ),
            Self::GearPortableTeleporterMaxEnergy => entry(
                "configuration.mekanism.gear.portable_teleporter.max_energy",
                "Max Energy",
                "Maximum amount of energy the Portable Teleporter can contain.",
            ),
            Self::GearPortableTeleporterChargeRate => entry(
                "configuration.mekanism.gear.portable_teleporter.charge_rate",
                "Charge Rate",
                "Percentage of max energy the Portable Teleporter can accept per tick.",
            ),
            Self::GearPortableTeleporterBase => entry(
                "configuration.mekanism.gear.portable_teleporter.base",
                "Base Energy Usage",
                "Base energy cost for teleporting the player.",
            ),
            Self::GearPortableTeleporterDistance => entry(
                "configuration.mekanism.gear.portable_teleporter.distance",
                "Distance Energy Usage",
                "FE per unit of distance travelled during teleportation - sqrt(xDiff^2 + yDiff^2 + zDiff^2).",
            ),
            Self::GearPortableTeleporterPenalty => entry(
                "configuration.mekanism.gear.portable_teleporter.penalty.dimension",
                "Dimension Energy Penalty",
                "Flat additional cost for interdimensional teleportation. Distance is still taken into account minimizing energy cost based on dimension scales.",
            ),
            Self::GearPortableTeleporterDelay => entry(
                "configuration.mekanism.gear.portable_teleporter.delay",
                "Teleportation Delay",
                "Delay in ticks before a player is teleported after clicking the Teleport button in the portable teleporter.",
            ),

            Self::GearRobit => entry_btn(
                "configuration.mekanism.gear.robit",
                "Robit",
                "Settings for configuring Robits",
                "Edit Robit",
            ),
            Self::GearRobitMaxEnergy => entry(
                "configuration.mekanism.gear.robit.max_energy",
                "Max Energy",
                "Maximum amount of energy the Robit can contain.",
            ),
            Self::GearRobitChargeRate => entry(
                "configuration.mekanism.gear.robit.charge_rate",
                "Charge Rate",
                "Percentage of max energy the Robit can accept per tick.",
            ),

            Self::GearScubaTank => entry_btn(
                "configuration.mekanism.gear.scuba_tank",
                "Scuba Tank",
                "Settings for configuring Scuba Tanks",
                "Edit Scuba Tank",
            ),
            Self::GearScubaTankCapacity => entry(
                "configuration.mekanism.gear.scuba_tank.capacity",
                "Capacity",
                "Scuba Tank capacity in mB.",
            ),
            Self::GearScubaTankFillRate => entry(
                "configuration.mekanism.gear.scuba_tank.fill_rate",
                "Fill Rate",
                "Rate in mB/t at which a Scuba Tank can accept oxygen.",
            ),

            Self::GearCanteen => entry_btn(
                "configuration.mekanism.gear.canteen",
                "Canteen",
                "Settings for configuring Canteens",
                "Edit Canteen",
            ),
            Self::GearCanteenCapacity => entry(
                "configuration.mekanism.gear.canteen.capacity",
                "Capacity",
                "Maximum amount in mB of Nutritional Paste storable by the Canteen.",
            ),
            Self::GearCanteenTransferRate => entry(
                "configuration.mekanism.gear.canteen.transfer_rate",
                "Transfer Rate",
                "Rate in mB/t at which Nutritional Paste can be transferred into a Canteen.",
            ),

            Self::GearMekaTool => entry_btn(
                "configuration.mekanism.gear.meka_tool",
                "Meka-Tool",
                "Settings for configuring the Meka-Tool",
                "Edit Meka-Tool",
            ),
            Self::GearMekaToolCapacity => entry(
                "configuration.mekanism.gear.meka_tool.capacity",
                "Max Energy",
                "Energy capacity of the Meka-Tool without any installed upgrades. Quadratically scaled by upgrades.",
            ),
            Self::GearMekaToolChargeRate => entry(
                "configuration.mekanism.gear.meka_tool.charge_rate",
                "Charge Rate",
                "Percentage of max energy the Meka-Tool can accept per tick.",
            ),
            Self::GearMekaToolDamage => entry(
                "configuration.mekanism.gear.meka_tool.damage",
                "Base Damage",
                "Base bonus damage applied by the Meka-Tool without using any energy.",
            ),
            Self::GearMekaToolAttackSpeed => entry(
                "configuration.mekanism.gear.meka_tool.attack_speed",
                "Attack Speed",
                "Attack speed of the Meka-Tool.",
            ),
            Self::GearMekaToolEfficiency => entry(
                "configuration.mekanism.gear.meka_tool.efficiency",
                "Efficiency",
                "Efficiency of the Meka-Tool with energy but without any upgrades.",
            ),
            Self::GearMekaToolTeleportationDistance => entry(
                "configuration.mekanism.gear.meka_tool.teleportation_distance",
                "Max Teleportation Distance",
                "Maximum distance a player can teleport with the Meka-Tool.",
            ),
            Self::GearMekaToolExtendedVein => entry(
                "configuration.mekanism.gear.meka_tool.extended_vein",
                "Extended Vein Mining",
                "Enable the 'Extended Vein Mining' mode for the Meka-Tool. Allows vein mining everything, instead of being limited to just ores and logs.",
            ),

            Self::GearMekaToolEnergyUsage => entry_btn(
                "configuration.mekanism.gear.meka_tool.energy_usage",
                "Energy Usage",
                "Settings for configuring the Meka-Tool's Energy Usage",
                "Edit Energy Usage",
            ),
            Self::GearMekaToolEnergyUsageSlowChance => entry(
                "configuration.mekanism.gear.meka_tool.energy_usage.slow.chance",
                "Slow Energy Chance",
                "Chance of the Meka-Tool using the base energy usage when set to 'Slow' mode.",
            ),
            Self::GearMekaToolEnergyUsageNormal => entry(
                "configuration.mekanism.gear.meka_tool.energy_usage.normal",
                "Normal",
                "Energy usage of the Meka-Tool.",
            ),
            Self::GearMekaToolEnergyUsageFast => entry(
                "configuration.mekanism.gear.meka_tool.energy_usage.fast",
                "Fast",
                "Energy usage of the Meka-Tool when set to 'Fast' excavation speed.",
            ),
            Self::GearMekaToolEnergyUsageSuperFast => entry(
                "configuration.mekanism.gear.meka_tool.energy_usage.super_fast",
                "Super Fast",
                "Energy usage of the Meka-Tool when set to 'Super Fast' excavation speed.",
            ),
            Self::GearMekaToolEnergyUsageExtreme => entry(
                "configuration.mekanism.gear.meka_tool.energy_usage.extreme",
                "Extreme",
                "Energy usage of the Meka-Tool when set to 'Extreme' excavation speed.",
            ),
            Self::GearMekaToolEnergyUsageSilk => entry(
                "configuration.mekanism.gear.meka_tool.energy_usage.silk",
                "Silk Touch",
                "Additional energy used when mining with Silk touch with the Meka-Tool.",
            ),
            Self::GearMekaToolEnergyUsageWeapon => entry(
                "configuration.mekanism.gear.meka_tool.energy_usage.weapon",
                "Weapon",
                "Energy cost of using the Meka-Tool to deal 4 units of damage.",
            ),
            Self::GearMekaToolHoe => entry(
                "configuration.mekanism.gear.meka_tool.hoe",
                "Hoe",
                "Energy cost of using the Meka-Tool as a hoe.",
            ),
            Self::GearMekaToolShovel => entry(
                "configuration.mekanism.gear.meka_tool.shovel",
                "Shovel",
                "Energy cost of using the Meka-Tool as a shovel for making paths and dowsing campfires.",
            ),
            Self::GearMekaToolAxe => entry(
                "configuration.mekanism.gear.meka_tool.axe",
                "Axe",
                "Energy cost of using the Meka-Tool as an axe for stripping logs, scraping, or removing wax.",
            ),
            Self::GearMekaToolShearEntity => entry(
                "configuration.mekanism.gear.meka_tool.shear.entity",
                "Shear Entities",
                "Energy cost of using the Meka-Tool to shear entities.",
            ),
            Self::GearMekaToolShearBlock => entry(
                "configuration.mekanism.gear.meka_tool.shear.block",
                "Shear Blocks",
                "Energy cost of using the Meka-Tool to carefully shear and trim blocks.",
            ),
            Self::GearMekaToolEnergyUsageTeleport => entry(
                "configuration.mekanism.gear.meka_tool.energy_usage.teleport",
                "Teleport Energy Usage",
                "Energy cost of using the Meka-Tool to teleport one block.",
            ),

            Self::GearMekaSuit => entry_btn(
                "configuration.mekanism.gear.meka_suit",
                "MekaSuit",
                "Settings for configuring the MekaSuit",
                "Edit MekaSuit",
            ),
            Self::GearMekaSuitHelmetCapacity => entry(
                "configuration.mekanism.gear.meka_suit.capacity.helmet.energy",
                "Helmet Max Energy",
                "Energy capacity of MekaSuit Helmet without any installed upgrades. Quadratically scaled by upgrades.",
            ),
            Self::GearMekaSuitHelmetChargeRate => entry(
                "configuration.mekanism.gear.meka_suit.charge_rate.helmet",
                "Helmet Charge Rate",
                "Percentage of max energy the MekaSuit Helmet can accept per tick.",
            ),
            Self::GearMekaSuitChestplateCapacity => entry(
                "configuration.mekanism.gear.meka_suit.capacity.chestplate.energy",
                "Bodyarmor Max Energy",
                "Energy capacity of MekaSuit Bodyarmor without any installed upgrades. Quadratically scaled by upgrades.",
            ),
            Self::GearMekaSuitChestplateChargeRate => entry(
                "configuration.mekanism.gear.meka_suit.charge_rate.chestplate",
                "Bodyarmor Charge Rate",
                "Percentage of max energy the MekaSuit Bodyarmor can accept per tick.",
            ),
            Self::GearMekaSuitLeggingsCapacity => entry(
                "configuration.mekanism.gear.meka_suit.capacity.leggings.energy",
                "Pants Max Energy",
                "Energy capacity of MekaSuit Pants without any installed upgrades. Quadratically scaled by upgrades.",
            ),
            Self::GearMekaSuitLeggingsChargeRate => entry(
                "configuration.mekanism.gear.meka_suit.charge_rate.leggings",
                "Pants Charge Rate",
                "Percentage of max energy the MekaSuit Pants can accept per tick.",
            ),
            Self::GearMekaSuitBootsCapacity => entry(
                "configuration.mekanism.gear.meka_suit.capacity.boots.energy",
                "Boots Max Energy",
                "Energy capacity of MekaSuit Boots without any installed upgrades. Quadratically scaled by upgrades.",
            ),
            Self::GearMekaSuitBootsChargeRate => entry(
                "configuration.mekanism.gear.meka_suit.charge_rate.boots",
                "Boots Charge Rate",
                "Percentage of max energy the MekaSuit Boots can accept per tick",
            ),
            Self::GearMekaSuitChargeRateInventory => entry(
                "configuration.mekanism.gear.meka_suit.charge_rate.inventory",
                "Inventory Charge Rate",
                "Charge rate of inventory items in FE/t when charging the player's inventory with the Charge Distribution Unit.",
            ),
            Self::GearMekaSuitFlightVibrations => entry(
                "configuration.mekanism.gear.meka_suit.gravitational_vibrations",
                "Gravitational Vibrations",
                "Should the Gravitational Modulation unit give off vibrations that can be detected by Sculk Sensors and Shriekers when in use.",
            ),
            Self::GearMekaSuitPasteCapacity => entry(
                "configuration.mekanism.gear.meka_suit.paste.capacity",
                "Nutritional Paste Capacity",
                "Maximum amount in mB of Nutritional Paste storable by the nutritional injection unit.",
            ),
            Self::GearMekaSuitPasteTransferRate => entry(
                "configuration.mekanism.gear.meka_suit.paste.transfer_rate",
                "Nutritional Paste Transfer Rate",
                "Rate in mB/t at which Nutritional Paste can be transferred into the nutritional injection unit.",
            ),
            Self::GearMekaSuitJetpackCapacity => entry(
                "configuration.mekanism.gear.meka_suit.jetpack.capacity",
                "Jetpack Hydrogen Capacity",
                "Maximum amount in mB of Hydrogen storable per installed jetpack unit.",
            ),
            Self::GearMekaSuitJetpackTransferRate => entry(
                "configuration.mekanism.gear.meka_suit.jetpack.transfer_rate",
                "Jetpack Transfer Rate",
                "Rate in mB/t at which Hydrogen can be transferred into the jetpack unit.",
            ),

            Self::GearMekaSuitEnergyUsage => entry_btn(
                "configuration.mekanism.gear.meka_suit.energy_usage",
                "Energy Usage",
                "Settings for configuring the MekaSuit's Energy Usage",
                "Edit Energy Usage",
            ),
            Self::GearMekaSuitEnergyUsageHelmetDamage => entry(
                "configuration.mekanism.gear.meka_suit.energy_usage.helmet.damage",
                "Helmet Damage Reduction",
                "Energy usage of MekaSuit Helmet per unit of damage applied.",
            ),
            Self::GearMekaSuitEnergyUsageChestplateDamage => entry(
                "configuration.mekanism.gear.meka_suit.energy_usage.chestplate.damage",
                "Bodyarmor Damage Reduction",
                "Energy usage of MekaSuit Bodyarmor per unit of damage applied.",
            ),
            Self::GearMekaSuitEnergyUsageLeggingsDamage => entry(
                "configuration.mekanism.gear.meka_suit.energy_usage.leggings.damage",
                "Pants Damage Reduction",
                "Energy usage of MekaSuit Pants per unit of damage applied.",
            ),
            Self::GearMekaSuitEnergyUsageBootsDamage => entry(
                "configuration.mekanism.gear.meka_suit.energy_usage.boots.damage",
                "Boots Damage Reduction",
                "Energy usage of MekaSuit Boots per unit of damage applied.",
            ),
            Self::GearMekaSuitEnergyUsageMagic => entry(
                "configuration.mekanism.gear.meka_suit.energy_usage.magic",
                "Magic Prevention",
                "Energy cost multiplier for reducing magic damage via the inhalation purification unit. Energy cost is: MagicDamage * magicReduce. (1 MagicDamage is 1 half heart).",
            ),
            Self::GearMekaSuitEnergyUsageFall => entry(
                "configuration.mekanism.gear.meka_suit.energy_usage.fall",
                "Fall Reduction",
                "Energy cost multiplier for reducing fall damage with MekaSuit Boots. Energy cost is: FallDamage * fall. (1 FallDamage is 1 half heart)",
            ),
            Self::GearMekaSuitEnergyUsageJump => entry(
                "configuration.mekanism.gear.meka_suit.energy_usage.jump",
                "Jump Boost",
                "Energy usage of MekaSuit when adding 0.1 to jump motion.",
            ),
            Self::GearMekaSuitEnergyUsageElytra => entry(
                "configuration.mekanism.gear.meka_suit.energy_usage.elytra",
                "Elytra",
                "Energy usage per second of the MekaSuit when flying with the Elytra Unit.",
            ),
            Self::GearMekaSuitEnergyUsagePotion => entry(
                "configuration.mekanism.gear.meka_suit.energy_usage.potion",
                "Potion Effect Speedup",
                "Energy usage of MekaSuit when lessening a potion effect.",
            ),
            Self::GearMekaSuitEnergyUsageSprint => entry(
                "configuration.mekanism.gear.meka_suit.energy_usage.sprint",
                "Sprint Boost",
                "Energy usage of MekaSuit when adding 0.1 to sprint motion.",
            ),
            Self::GearMekaSuitEnergyUsageFlight => entry(
                "configuration.mekanism.gear.meka_suit.energy_usage.flight",
                "Gravitational Modulation",
                "Energy usage of MekaSuit per tick when flying via Gravitational Modulation.",
            ),
            Self::GearMekaSuitEnergyUsageVision => entry(
                "configuration.mekanism.gear.meka_suit.energy_usage.vision",
                "Vision Enhancement",
                "Energy usage of MekaSuit per tick of using vision enhancement.",
            ),
            Self::GearMekaSuitEnergyUsageSwim => entry(
                "configuration.mekanism.gear.meka_suit.energy_usage.swim",
                "Hydrostatic Repulsion",
                "Energy usage of MekaSuit per tick of using hydrostatic repulsion.",
            ),
            Self::GearMekaSuitEnergyUsageFood => entry(
                "configuration.mekanism.gear.meka_suit.energy_usage.food",
                "Nutritional Injection",
                "Energy usage of MekaSuit per half-food of nutritional injection.",
            ),
            Self::GearMekaSuitEnergyUsageMagnet => entry(
                "configuration.mekanism.gear.meka_suit.energy_usage.magnet",
                "Magnetic Attraction",
                "Energy usage of MekaSuit per tick of attracting a single item.",
            ),

            Self::GearMekaSuitDamageAbsorption => entry_btn(
                "configuration.mekanism.gear.meka_suit.damage_absorption",
                "MekaSuit Damage Absorption",
                "Settings for configuring damage absorption of the MekaSuit",
                "Edit Absorption Ratios",
            ),
            Self::GearMekaSuitAbsorptionFall => entry(
                "configuration.mekanism.gear.meka_suit.damage_absorption.fall",
                "Fall Damage Ratio",
                "Percent of damage taken from falling that can be absorbed by MekaSuit Boots when they have enough power.",
            ),
            Self::GearMekaSuitAbsorptionMagic => entry(
                "configuration.mekanism.gear.meka_suit.damage_absorption.magic",
                "Magic Damage Ratio",
                "Percent of damage taken from magic damage that can be absorbed by MekaSuit Helmet with Purification unit when it has enough power.",
            ),
            Self::GearMekaSuitAbsorptionUnspecified => entry(
                "configuration.mekanism.gear.meka_suit.damage_absorption.unspecified",
                "Unspecified Damage Ratio",
                "Percent of damage taken from other non explicitly supported damage types that don't bypass armor when the MekaSuit has enough power and a full suit is equipped. Note: Support for specific damage types can be added by adding an entry for the damage type in the mekanism:mekasuit_absorption data map.",
            ),

            // Startup config
            Self::StartupGear => entry_btn(
                "configuration.mekanism.startup.gear",
                "Gear Settings",
                "Settings for configuring Mekanism's gear settings. This config is not synced automatically between client and server. It is highly recommended to ensure you are using the same values for this config on the server and client.",
                "Edit Gear Settings",
            ),
            Self::StartupFreeRunnersArmored => entry_btn(
                "configuration.mekanism.gear.free_runners.armored",
                "Armored Free Runners",
                "Settings for configuring Armored Free Runners",
                "Edit Free Runner Settings",
            ),
            Self::StartupFreeRunnersArmor => entry(
                "configuration.mekanism.gear.free_runners.armored.armor",
                "Armor",
                "Armor value of the Armored Free Runners",
            ),
            Self::StartupFreeRunnersToughness => entry(
                "configuration.mekanism.gear.free_runners.armored.toughness",
                "Toughness",
                "Toughness value of the Armored Free Runners.",
            ),
            Self::StartupFreeRunnersKnockbackResistance => entry(
                "configuration.mekanism.gear.free_runners.armored.knockback_resistance",
                "Knockback Resistance",
                "Knockback resistance value of the Armored Free Runners.",
            ),

            Self::StartupJetpackArmored => entry_btn(
                "configuration.mekanism.gear.jetpack.armored",
                "Armored Jetpack",
                "Settings for configuring Armored Jetpacks",
                "Edit Jetpack Settings",
            ),
            Self::StartupJetpackArmor => entry(
                "configuration.mekanism.gear.jetpack.armored.armor",
                "Armor",
                "Armor value of the Armored Jetpacks",
            ),
            Self::StartupJetpackToughness => entry(
                "configuration.mekanism.gear.jetpack.armored.toughness",
                "Toughness",
                "Toughness value of the Armored Jetpacks.",
            ),
            Self::StartupJetpackKnockbackResistance => entry(
                "configuration.mekanism.gear.jetpack.armored.knockback_resistance",
                "Knockback Resistance",
                "Knockback resistance value of the Armored Jetpacks.",
            ),

            Self::StartupMekaSuitArmorHelmet => entry(
                "configuration.mekanism.gear.meka_suit.armor.helmet",
                "Helmet Armor",
                "Armor value of MekaSuit Helmets.",
            ),
            Self::StartupMekaSuitArmorChestplate => entry(
                "configuration.mekanism.gear.meka_suit.armor.chestplate",
                "BodyArmor Armor",
                "Armor value of MekaSuit BodyArmor.",
            ),
            Self::StartupMekaSuitArmorLeggings => entry(
                "configuration.mekanism.gear.meka_suit.armor.leggings",
                "Pants Armor",
                "Armor value of MekaSuit Pants.",
            ),
            Self::StartupMekaSuitArmorBoots => entry(
                "configuration.mekanism.gear.meka_suit.armor.boots",
                "Boots Armor",
                "Armor value of MekaSuit Boots.",
            ),
            // Exact upstream key with double dot (`".gear.meka_suit.toughness"` in MekanismConfigTranslations.java:524)
            Self::StartupMekaSuitToughness => entry(
                "configuration.mekanism..gear.meka_suit.toughness",
                "Toughness",
                "Toughness value of the MekaSuit.",
            ),
            Self::StartupMekaSuitKnockbackResistance => entry(
                "configuration.mekanism.gear.meka_suit.knockback_resistance",
                "Knockback Resistance",
                "Knockback resistance value of the MekaSuit.",
            ),

            // ProjectE integration configs
            Self::PeContentsProcessor => entry_btn(
                "configuration.mekanism.projecte.data_component_processor.contents",
                "Mek Contents Processor",
                "Increases the EMC value of any Mekanism items by the value of the stored or installed contents",
                "Edit Mek Contents Processor",
            ),
            Self::PeMapperChemicalChemicalToChemical => entry_btn(
                "configuration.mekanism.projecte.mapper.chemical_chemical_to_chemical",
                "Mekanism CC2C",
                "Maps Mekanism chemical infuser and pigment mixer recipes.",
                "Edit Mekanism CC2C",
            ),
            Self::PeMapperCrystallizer => entry_btn(
                "configuration.mekanism.projecte.mapper.chemical_crystallizer",
                "Mekanism Crystallizer",
                "Maps Mekanism crystallizing recipes.",
                "Edit Mekanism Crystallizer",
            ),
            Self::PeMapperDissolution => entry_btn(
                "configuration.mekanism.projecte.mapper.chemical_dissolution",
                "Mekanism Dissolution",
                "Maps Mekanism dissolution recipes.",
                "Edit Mekanism Dissolution",
            ),
            Self::PeMapperChemicalToChemical => entry_btn(
                "configuration.mekanism.projecte.mapper.chemical_to_chemical",
                "Mekanism C2C",
                "Maps Mekanism activating and centrifuging recipes.",
                "Edit Mekanism C2C",
            ),
            Self::PeMapperCombiner => entry_btn(
                "configuration.mekanism.projecte.mapper.combiner",
                "Mekanism Combiner",
                "Maps Mekanism combiner recipes.",
                "Edit Mekanism Combiner",
            ),
            Self::PeMapperElectrolysis => entry_btn(
                "configuration.mekanism.projecte.mapper.electrolysis",
                "Mekanism Electrolysis",
                "Maps Mekanism electrolytic separator recipes.",
                "Edit Mekanism Electrolysis",
            ),
            Self::PeMapperWashing => entry_btn(
                "configuration.mekanism.projecte.mapper.washing",
                "Mekanism Washing",
                "Maps Mekanism washing recipes.",
                "Edit Mekanism Washing",
            ),
            Self::PeMapperEvaporating => entry_btn(
                "configuration.mekanism.projecte.mapper.evaporating",
                "Mekanism Evaporating",
                "Maps Mekanism evaporating recipes.",
                "Edit Mekanism Evaporating",
            ),
            Self::PeMapperItemChemicalToItem => entry_btn(
                "configuration.mekanism.projecte.mapper.item_chemical_to_item",
                "Mekanism IC2I",
                "Maps Mekanism Machine recipes that go from item, chemical to item. (Compressing, Purifying, Injecting, Metallurgic Infusing, Painting, Nucleosynthesizing)",
                "Edit Mekanism IC2I",
            ),
            Self::PeMapperItemToChemical => entry_btn(
                "configuration.mekanism.projecte.mapper.item_to_chemical",
                "Mekanism I2C",
                "Maps Mekanism item stack to chemical recipes. (Chemical conversion, Oxidizing, Pigment Extracting)",
                "Edit Mekanism I2C",
            ),
            Self::PeMapperItemToItem => entry_btn(
                "configuration.mekanism.projecte.mapper.item_to_item",
                "Mekanism Item To Item",
                "Maps Mekanism Machine recipes that go from item to item. (Crushing, Enriching, Smelting)",
                "Edit Mekanism Item To Item",
            ),
            Self::PeMapperPressurizedReaction => entry_btn(
                "configuration.mekanism.projecte.mapper.pressurized_reaction",
                "Mekanism PRC",
                "Maps Mekanism pressurized reaction recipes. (Disabled by default)",
                "Edit Mekanism PRC",
            ),
            Self::PeMapperRotary => entry_btn(
                "configuration.mekanism.projecte.mapper.rotary",
                "Mekanism Rotary",
                "Maps Mekanism rotary condensentrator recipes.",
                "Edit Mekanism Rotary",
            ),
            Self::PeMapperSawing => entry_btn(
                "configuration.mekanism.projecte.mapper.sawing",
                "Mekanism Sawing",
                "Maps Mekanism sawmill recipes. (Disabled by default, due to causing various EMC values to be removed pertaining to charcoal/wood)",
                "Edit Mekanism Sawing",
            ),
        }
    }
}

impl HasTranslationKey for MekanismConfigTranslations {
    fn translation_key(&self) -> &str {
        self.descriptor().key
    }
}

impl IConfigTranslation for MekanismConfigTranslations {
    fn title(&self) -> &str {
        self.descriptor().title
    }

    fn tooltip(&self) -> &str {
        self.descriptor().tooltip
    }

    fn button(&self) -> Option<&str> {
        self.descriptor().button
    }
}

/// Dynamic per-tier config translations (`MekanismConfigTranslations.TierTranslations`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TierTranslations {
    pub first: Option<ConfigTranslation>,
    pub second: Option<ConfigTranslation>,
    pub third: Option<ConfigTranslation>,
}

impl TierTranslations {
    fn tier_key(kind: &str, tier: &str, path: &str) -> String {
        format!("configuration.mekanism.tier.{kind}.{tier}.{path}")
    }

    pub fn create(
        base_tier: BaseTier,
        kind: &str,
        storage_tooltip: Option<&dyn Fn(&str) -> String>,
        output_tooltip: Option<&dyn Fn(&str) -> String>,
        rate_suffix: &str,
    ) -> Self {
        let tier_name = base_tier.simple_name();
        let key = base_tier.lower_name();
        Self {
            first: storage_tooltip.map(|f| {
                ConfigTranslation::new(
                    Self::tier_key(kind, key, "storage"),
                    format!("{tier_name} Storage"),
                    f(tier_name),
                )
            }),
            second: output_tooltip.map(|f| {
                ConfigTranslation::new(
                    Self::tier_key(kind, key, "rate"),
                    format!("{tier_name}{rate_suffix}"),
                    f(tier_name),
                )
            }),
            third: None,
        }
    }

    pub fn energy_cube(tier: BaseTier) -> Self {
        Self::create(
            tier,
            "energy_cube",
            Some(&|name| format!("Capacity of {name} energy cubes.")),
            Some(&|name| format!("Output rate of {name} energy cubes.")),
            " Output Rate",
        )
    }

    pub fn fluid_tank(tier: BaseTier) -> Self {
        Self::create(
            tier,
            "fluid_tank",
            Some(&|name| format!("Capacity of {name} fluid tanks in mB.")),
            Some(&|name| format!("Output rate in mB of {name} fluid tanks.")),
            " Output Rate",
        )
    }

    pub fn chemical_tank(tier: BaseTier) -> Self {
        Self::create(
            tier,
            "chemical_tank",
            Some(&|name| format!("Capacity of {name} chemical tanks in mB.")),
            Some(&|name| format!("Output rate in mB of {name} chemical tanks.")),
            " Output Rate",
        )
    }

    pub fn bin(tier: BaseTier) -> Self {
        Self::create(
            tier,
            "bin",
            Some(&|name| format!("The number of items {name} bins can store.")),
            None,
            " Output Rate",
        )
    }

    pub fn induction_cell(tier: BaseTier) -> Self {
        Self::create(
            tier,
            "induction.cell",
            Some(&|name| format!("Maximum energy {name} induction cells can store.")),
            None,
            " Output Rate",
        )
    }

    pub fn induction_provider(tier: BaseTier) -> Self {
        Self::create(
            tier,
            "induction.provider",
            None,
            Some(&|name| {
                format!("Maximum energy {name} induction providers can output or accept.")
            }),
            " Output Rate",
        )
    }

    pub fn cable(tier: BaseTier) -> Self {
        Self::create(
            tier,
            "transmitter.energy",
            Some(&|name| format!("Capacity of {name} universal cables in FE.")),
            None,
            " Output Rate",
        )
    }

    pub fn pipe(tier: BaseTier) -> Self {
        Self::create(
            tier,
            "transmitter.fluid",
            Some(&|name| format!("Capacity of {name} mechanical pipes in mB.")),
            Some(&|name| format!("Pump rate of {name} mechanical pipes in mB/t.")),
            " Pull Rate",
        )
    }

    pub fn tube(tier: BaseTier) -> Self {
        Self::create(
            tier,
            "transmitter.chemical",
            Some(&|name| format!("Capacity of {name} pressurized tubes in mB.")),
            Some(&|name| format!("Pump rate of {name} pressurized tubes in mB/t.")),
            " Pull Rate",
        )
    }

    pub fn transporter(tier: BaseTier) -> Self {
        let tier_name = tier.simple_name();
        let key = tier.lower_name();
        Self {
            first: Some(ConfigTranslation::new(
                Self::tier_key("transmitter.item", key, "pull_rate"),
                format!("{tier_name} Pull Rate"),
                format!(
                    "Item throughput rate of {tier_name} logistical transporters in items/half second. This value assumes a target tick rate of 20 ticks per second."
                ),
            )),
            second: Some(ConfigTranslation::new(
                Self::tier_key("transmitter.item", key, "speed"),
                format!("{tier_name} Transfer Speed"),
                format!(
                    "Five times the travel speed in m/s of {tier_name} logistical transporter. This value assumes a target tick rate of 20 ticks per second."
                ),
            )),
            third: None,
        }
    }

    pub fn conductor(tier: BaseTier) -> Self {
        let tier_name = tier.simple_name();
        let key = tier.lower_name();
        Self {
            first: Some(ConfigTranslation::new(
                Self::tier_key("transmitter.heat", key, "inverse_conduction"),
                format!("{tier_name} Inverse Conduction"),
                format!("Conduction value of {tier_name} thermodynamic conductors."),
            )),
            second: Some(ConfigTranslation::new(
                Self::tier_key("transmitter.heat", key, "heat_capacity"),
                format!("{tier_name} Heat Capacity"),
                format!("Heat capacity of {tier_name} thermodynamic conductors."),
            )),
            third: Some(ConfigTranslation::new(
                Self::tier_key("transmitter.heat", key, "insulation"),
                format!("{tier_name} Insulation"),
                format!("Insulation value of {tier_name} thermodynamic conductor."),
            )),
        }
    }
}

/// Dynamic per-ore config translations (`MekanismConfigTranslations.OreConfigTranslations`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OreConfigTranslations {
    pub top_level: ConfigTranslation,
    pub should_generate: ConfigTranslation,
}

impl OreConfigTranslations {
    fn ore_key(ore: &str, path: &str) -> String {
        format!("configuration.mekanism.world.{ore}.{path}")
    }

    pub fn create(ore: &str) -> Self {
        let name = format_and_capitalize(ore);
        Self {
            top_level: ConfigTranslation::with_button(
                Self::ore_key(ore, "top_level"),
                format!("{name} Generation Settings"),
                format!("Generation Settings for {name} ore."),
                format!("Edit {name} Settings"),
            ),
            should_generate: ConfigTranslation::new(
                Self::ore_key(ore, "generate"),
                "Should Generate",
                format!("Determines if {name} ore should be added to world generation."),
            ),
        }
    }
}

/// Dynamic per-ore-vein config translations (`MekanismConfigTranslations.OreVeinConfigTranslations`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OreVeinConfigTranslations {
    pub top_level: ConfigTranslation,
    pub should_generate: ConfigTranslation,
    pub per_chunk: ConfigTranslation,
    pub max_vein_size: ConfigTranslation,
    pub discard_chance_on_air_exposure: ConfigTranslation,
    pub distribution_shape: ConfigTranslation,
    pub min_inclusive: ConfigTranslation,
    pub max_inclusive: ConfigTranslation,
}

impl OreVeinConfigTranslations {
    fn vein_key(ore: &str, vein: &str, path: &str) -> String {
        format!("configuration.mekanism.world.{ore}.{vein}.{path}")
    }

    pub fn create(ore: &str, vein: &str) -> Self {
        let capitalized_ore = format_and_capitalize(ore);
        let capitalized_vein = format_and_capitalize(vein);
        let name = format!("{capitalized_vein} {capitalized_ore} Vein");
        Self {
            top_level: ConfigTranslation::section(
                Self::vein_key(ore, vein, "top_level"),
                format!("{capitalized_vein} Vein"),
                format!("{name} Generation Settings."),
            ),
            should_generate: ConfigTranslation::new(
                Self::vein_key(ore, vein, "generate"),
                "Should Generate",
                format!(
                    "Determines if {name}s should be added to world generation. Note: Requires generating {ore} ore to be enabled."
                ),
            ),
            per_chunk: ConfigTranslation::new(
                Self::vein_key(ore, vein, "per_chunk"),
                "Per Chunk",
                format!("Chance that {name}s generates in a chunk."),
            ),
            max_vein_size: ConfigTranslation::new(
                Self::vein_key(ore, vein, "max_size"),
                "Max Size",
                format!("Maximum number of blocks in a {name}."),
            ),
            discard_chance_on_air_exposure: ConfigTranslation::new(
                Self::vein_key(ore, vein, "discard_chance"),
                "Discard Chance",
                format!(
                    "Chance that blocks that are directly exposed to air in a {name} are not placed."
                ),
            ),
            distribution_shape: ConfigTranslation::new(
                Self::vein_key(ore, vein, "shape"),
                "Distribution shape",
                format!("Distribution shape for placing {name}s."),
            ),
            min_inclusive: ConfigTranslation::section(
                Self::vein_key(ore, vein, "min"),
                "Min Anchor",
                format!(
                    "Minimum (inclusive) height anchor for {name}s. This defines the minimum y-level that {name}s can spawn at."
                ),
            ),
            max_inclusive: ConfigTranslation::section(
                Self::vein_key(ore, vein, "max"),
                "Max Anchor",
                format!(
                    "Maximum (inclusive) height anchor for {name}s. This defines the maximum y-level that {name}s can spawn at."
                ),
            ),
        }
    }
}
