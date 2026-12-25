// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The modules that keep the wearer alive: the inhalation purification unit, the dosimeter and
//! geiger units, and the two markers that the MekaSuit's item reads by hand (radiation shielding
//! and laser dissipation).
//!
//! The purification unit is one of the two modules that absorb damage through a module rather than
//! through the suit: it answers [`CustomModule::damage_absorb_info`] for preventable magic, at
//! `mekaSuitMagicDamageRatio` absorbed for `mekaSuitEnergyUsageMagicReduce` energy per point.

use crate::mekasuit::config;
use mekanism_api::gear::{AnyModule, CustomModule, HudElement};
use mekanism_api::gear::{BasicHudElement, HudColor};
use mekanism_config::MekanismConfig;
use mekanism_radiation::RadiationPackage;
use mod_api::{
    EffectKey, Host, HurtSource, Identifier, ItemPlace, ItemStack, PlayerRef, ServerHost,
    TagMembers, TransactionContext,
};
use std::ops::ControlFlow;
use std::sync::LazyLock;

/// `MekanismAPITags.DamageTypes.IS_PREVENTABLE_MAGIC` damage types.
pub const PREVENTABLE_MAGIC_TYPES: [&str; 4] = [
    "minecraft:magic",
    "minecraft:indirect_magic",
    "minecraft:wither",
    "minecraft:sonic_boom",
];

/// `MekanismAPITags.MobEffects.SPEED_UP_BLACKLIST`.
pub const SPEED_UP_BLACKLIST_TAG: &str = "mekanism:speed_up_blacklist";

/// Returns whether `effect` may be sped up (`MekanismUtils.shouldSpeedUpEffect`,
/// `MekanismUtils.java:398-401`).
pub fn should_speed_up_effect(host: &dyn Host, effect: EffectKey) -> bool {
    static MOB_EFFECT_REGISTRY: LazyLock<Identifier> =
        LazyLock::new(|| Identifier::parse("minecraft:mob_effect").expect("static id"));
    static BLACKLIST: LazyLock<Identifier> =
        LazyLock::new(|| Identifier::parse(SPEED_UP_BLACKLIST_TAG).expect("static id"));
    let Some(effect_id) = effect.id(host) else {
        return true;
    };
    match host.tags().registry_tag(&MOB_EFFECT_REGISTRY, &BLACKLIST) {
        TagMembers::Members(members) => !members.iter().any(|id| id.as_str() == effect_id),
        TagMembers::Missing | TagMembers::Unavailable | _ => true,
    }
}

fn map_effect_category(category: mod_api::EffectCategory) -> EffectCategory {
    match category {
        mod_api::EffectCategory::Beneficial => EffectCategory::Beneficial,
        mod_api::EffectCategory::Harmful => EffectCategory::Harmful,
        mod_api::EffectCategory::Neutral => EffectCategory::Neutral,
        _ => EffectCategory::Neutral,
    }
}

/// `ModuleInhalationPurificationUnit`: absorbs preventable magic and speeds up the effects it
/// handles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InhalationPurificationUnit {
    /// `purification.beneficial`: speed up beneficial effects.
    pub beneficial_effects: bool,
    /// `purification.neutral`: speed up neutral effects.
    pub neutral_effects: bool,
    /// `purification.harmful`: speed up harmful effects.
    pub harmful_effects: bool,
}

/// The effect categories a purification unit can handle (`MobEffectCategory`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EffectCategory {
    /// A helpful effect.
    Beneficial,
    /// A harmful one.
    Harmful,
    /// Neither.
    Neutral,
}

impl InhalationPurificationUnit {
    /// Builds the module from its configs.
    pub fn new(module: &dyn AnyModule) -> Self {
        Self {
            beneficial_effects: module
                .boolean_config_or_false(&config::id(config::PURIFICATION_BENEFICIAL)),
            neutral_effects: module
                .boolean_config_or_false(&config::id(config::PURIFICATION_NEUTRAL)),
            harmful_effects: module
                .boolean_config_or_false(&config::id(config::PURIFICATION_HARMFUL)),
        }
    }

    /// The energy one tick of the unit costs (`mekaSuitEnergyUsagePotionTick`).
    pub fn tick_energy() -> i32 {
        MekanismConfig::gear()
            .meka_suit_energy_usage_potion_tick
            .get()
    }

    /// The magic damage absorbed (`mekaSuitMagicDamageRatio`).
    pub fn magic_damage_ratio() -> f32 {
        MekanismConfig::gear().meka_suit_magic_damage_ratio.get()
    }

    /// The energy per point of absorbed magic damage (`mekaSuitEnergyUsageMagicReduce`).
    pub fn magic_energy_cost() -> i32 {
        MekanismConfig::gear()
            .meka_suit_energy_usage_magic_reduce
            .get()
    }

    /// Whether an effect of `category` is sped up (`canHandle`).
    pub fn handles(&self, category: EffectCategory) -> bool {
        match category {
            EffectCategory::Beneficial => self.beneficial_effects,
            EffectCategory::Harmful => self.harmful_effects,
            EffectCategory::Neutral => self.neutral_effects,
        }
    }

    /// How many times an effect is sped up per tick (`speedupEffect`'s nine passes).
    pub const SPEEDUPS_PER_TICK: usize = 9;

    /// Whether the damage source is preventable magic
    /// (`MekanismAPITags.DamageTypes.IS_PREVENTABLE_MAGIC`).
    pub fn is_preventable_magic(damage_type: &str) -> bool {
        PREVENTABLE_MAGIC_TYPES.contains(&damage_type)
    }
}

impl CustomModule for InhalationPurificationUnit {
    fn tick_server(
        &self,
        module: &dyn AnyModule,
        item_place: &ItemPlace,
        player: PlayerRef,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) {
        // ModuleInhalationPurificationUnit.java:46-65
        if !self.beneficial_effects && !self.neutral_effects && !self.harmful_effects {
            return;
        }
        let Some(body) = player.body(host) else {
            return;
        };
        let Some(living) = crate::damage::living_of(host, body.entity()) else {
            return;
        };
        let usage = Self::tick_energy().max(0) as u32;
        if !module.has_enough_energy_for(host, Some(living), item_place, usage, Some(tx), true) {
            return;
        }
        let mut effects = Vec::new();
        let visited = living.visit_effects(host, &mut |effect| {
            effects.push(effect);
            ControlFlow::Continue(())
        });
        if let Err(error) = visited {
            log::debug!("inhalation purification skipped reading active effects: {error:?}");
            return;
        }
        let handleable: Vec<EffectKey> = effects
            .into_iter()
            .filter(|effect| {
                should_speed_up_effect(host, effect.id)
                    && effect
                        .id
                        .category(host)
                        .is_some_and(|cat| self.handles(map_effect_category(cat)))
            })
            .map(|effect| effect.id)
            .collect();
        for effect_id in handleable {
            if module.use_all_energy(host, Some(living), item_place, usage, Some(tx), true) {
                // `tick_down_effect` returns a changed/no-op bool.
                let _changed =
                    living.tick_down_effect(host, effect_id, Self::SPEEDUPS_PER_TICK as u32);
            } else {
                break;
            }
        }
    }

    fn damage_absorb_info(
        &self,
        _module: &dyn AnyModule,
        damage_source: &HurtSource<'_>,
    ) -> Option<mekanism_api::gear::ModuleDamageAbsorbInfo> {
        let kind = damage_source.damage_type;
        Self::is_preventable_magic(kind).then(|| {
            mekanism_api::gear::ModuleDamageAbsorbInfo::new(
                Self::magic_damage_ratio(),
                Self::magic_energy_cost(),
            )
        })
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// `ModuleDosimeterUnit`: the wearer's own dose on the HUD.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DosimeterUnit;

impl DosimeterUnit {
    /// The HUD icon (`mekanism:hud/dosimeter`).
    pub const ICON: &'static str = "mekanism:hud/dosimeter";

    /// The colour band (`0.1` and up is danger, any dose above the minimum is a warning).
    pub fn color(dose: f64, min_magnitude: f64) -> HudColor {
        if dose < min_magnitude {
            HudColor::Regular
        } else if dose < 0.1 {
            HudColor::Warning
        } else {
            HudColor::Danger
        }
    }

    /// The HUD element for `dose` (`addHUDElements`), or `None` when the unit is disabled.
    pub fn element(dose: f64) -> Box<dyn HudElement> {
        let magnitude = RadiationPackage::min_radiation_magnitude();
        let text = crate::mekasuit::radiation_text(dose, false);
        Box::new(BasicHudElement::new(
            Identifier::parse(Self::ICON).expect("static id"),
            text,
            crate::mekasuit::hud_color_argb(Self::color(dose, magnitude)),
        ))
    }
}

impl CustomModule for DosimeterUnit {
    fn add_hud_elements(
        &self,
        module: &dyn AnyModule,
        _container: &dyn mekanism_api::gear::ModuleContainer,
        stack: &ItemStack,
        _player: PlayerRef,
        _host: &dyn Host,
        out: &mut Vec<Box<dyn HudElement>>,
    ) {
        if !module.is_enabled() {
            return;
        }
        // The dose is an entity attachment the caller reads; the painted text needs the level for
        // its decay timer, which the HUD pass (E11) supplies. GAP: no per-player attachment read
        // from a stack-only hud element here.
        let _ = stack;
        out.push(DosimeterUnit::element(0.0));
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// `ModuleGeigerUnit`: the environment's dose on the HUD.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GeigerUnit;

impl GeigerUnit {
    /// The HUD icon (`mekanism:hud/geiger_counter`).
    pub const ICON: &'static str = "mekanism:hud/geiger_counter";

    /// The colour band: above the baseline is a warning, `0.1` and up a danger.
    pub fn color(magnitude: f64, baseline: f64) -> HudColor {
        if magnitude <= baseline {
            HudColor::Regular
        } else if magnitude < 0.1 {
            HudColor::Warning
        } else {
            HudColor::Danger
        }
    }
}

impl CustomModule for GeigerUnit {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// `ModuleLaserDissipationUnit` marker: the MekaSuit's item reads it to expose the laser
/// dissipation capability.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RadiationShieldingUnit;

impl CustomModule for RadiationShieldingUnit {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The MekaSuit's laser dissipation values per piece (`ItemMekaSuitArmor`'s constructor).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaserDissipation {
    /// `laserDissipation`: the fraction of a laser's energy the piece absorbs.
    pub dissipation: f32,
    /// `laserRefraction`: the fraction it refracts onward.
    pub refraction: f32,
}

impl LaserDissipation {
    /// The helmet's values.
    pub const HELMET: Self = Self {
        dissipation: 0.15,
        refraction: 0.2,
    };
    /// The chestplate's values.
    pub const CHESTPLATE: Self = Self {
        dissipation: 0.3,
        refraction: 0.4,
    };
    /// The leggings' values.
    pub const LEGGINGS: Self = Self {
        dissipation: 0.1875,
        refraction: 0.25,
    };
    /// The boots' values.
    pub const BOOTS: Self = Self {
        dissipation: 0.1125,
        refraction: 0.15,
    };
}
