// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's twelve advancement triggers (`mekanism.common.advancements.triggers`).
//!
//! A NeoForge mod registers a `CriterionTrigger` and calls `SimpleCriterionTrigger.trigger`; in
//! Sunrise the advancement file names the trigger (`mekanism:sps_experiment`) and the mod calls
//! `PlayerRef::trigger_criterion` with a matcher. So each trigger here is a [`Trigger`] naming
//! its id, plus the [`CriterionTest`] that reads the criterion's own fields the way Java's
//! `TriggerInstance` codec does:
//!
//! | id | conditions the matcher reads | Java |
//! |---|---|---|
//! | `mekanism:alloy_upgrade` | none | `AlloyUpgradeTrigger` |
//! | `mekanism:block_laser` | none | `BlockLaserTrigger` |
//! | `mekanism:configuration_card` | `copy` (bool) | `ConfigurationCardTrigger` |
//! | `mekanism:change_robit_skin` | `skin` (optional id) | `ChangeRobitSkinTrigger` |
//! | `mekanism:damage` | `damage` (damage type id), `killed` (bool) | `MekanismDamageTrigger` |
//! | `mekanism:logged_in` | none (vanilla `PlayerTrigger`) | `MekanismCriteriaTriggers` |
//! | `mekanism:sps_experiment` | `type` (entity type predicate) | `SPSExperimentTrigger` |
//! | `mekanism:teleport` | none (vanilla `PlayerTrigger`) | `MekanismCriteriaTriggers` |
//! | `mekanism:unbox_cardboard_box` | none | `UnboxCardboardBoxTrigger` |
//! | `mekanism:use_gauge_dropper` | `action` (any/fill/drain/dump) | `UseGaugeDropperTrigger` |
//! | `mekanism:use_tier_installer` | `action` (any/basic/advanced/elite/ultimate) | `UseTierInstallerTrigger` |
//! | `mekanism:view_vibrations` | none | `ViewVibrationsTrigger` |
//!
//! The engine tests the criterion's `player` predicate itself, after the matcher, as
//! `SimpleCriterionTrigger` does.

use mod_api::serde_json::Value;
use mod_api::{CriterionContext, CriterionTest, CriterionTestError, EntityTypeKey, Identifier};

/// The trigger ids `MekanismCriteriaTriggers` registers (`MekanismCriteriaTriggers.java:27-47`,
/// fields at `:35-46`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Trigger {
    AlloyUpgrade,
    BlockLaser,
    ConfigurationCard,
    ChangeRobitSkin,
    Damage,
    LoggedIn,
    SpsExperiment,
    Teleport,
    UnboxCardboardBox,
    UseGaugeDropper,
    UseTierInstaller,
    ViewVibrations,
}

impl Trigger {
    /// Every trigger, in registration order.
    pub const ALL: [Self; 12] = [
        Self::AlloyUpgrade,
        Self::BlockLaser,
        Self::ConfigurationCard,
        Self::ChangeRobitSkin,
        Self::Damage,
        Self::LoggedIn,
        Self::SpsExperiment,
        Self::Teleport,
        Self::UnboxCardboardBox,
        Self::UseGaugeDropper,
        Self::UseTierInstaller,
        Self::ViewVibrations,
    ];

    /// The registered trigger name (`MekanismCriteriaTriggers.register`'s first argument).
    pub const fn id(self) -> &'static str {
        match self {
            Self::AlloyUpgrade => "mekanism:alloy_upgrade",
            Self::BlockLaser => "mekanism:block_laser",
            Self::ConfigurationCard => "mekanism:configuration_card",
            Self::ChangeRobitSkin => "mekanism:change_robit_skin",
            Self::Damage => "mekanism:damage",
            Self::LoggedIn => "mekanism:logged_in",
            Self::SpsExperiment => "mekanism:sps_experiment",
            Self::Teleport => "mekanism:teleport",
            Self::UnboxCardboardBox => "mekanism:unbox_cardboard_box",
            Self::UseGaugeDropper => "mekanism:use_gauge_dropper",
            Self::UseTierInstaller => "mekanism:use_tier_installer",
            Self::ViewVibrations => "mekanism:view_vibrations",
        }
    }

    /// The id as a validated [`Identifier`].
    pub fn identifier(self) -> Identifier {
        Identifier::parse(self.id()).expect("Mekanism trigger ids are valid identifiers")
    }

    /// The trigger matching a namespaced `id`, if it is one of Mekanism's twelve.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|trigger| trigger.id() == id)
    }
}

/// A trigger that carries no condition of its own: every open criterion of it matches
/// (`this.trigger(player, ConstantPredicates.alwaysTrue())`).
#[derive(Clone, Copy, Debug, Default)]
pub struct AlwaysTrue;

impl CriterionTest for AlwaysTrue {
    fn test(&mut self, _: &dyn CriterionContext) -> Result<bool, CriterionTestError> {
        Ok(true)
    }
}

/// `ConfigurationCardTrigger`: a criterion with `copy: true` matches a copy, `copy: false` a paste
/// (`ConfigurationCardTrigger.java:39-47`, the field at `:29`).
pub struct ConfigurationCard {
    /// `true` for a copy, `false` for a paste.
    pub copy: bool,
}

impl CriterionTest for ConfigurationCard {
    fn test(&mut self, criterion: &dyn CriterionContext) -> Result<bool, CriterionTestError> {
        Ok(bool_field(criterion.conditions(), "copy", "configuration_card")? == self.copy)
    }
}

/// `ChangeRobitSkinTrigger`: a criterion with no `skin` matches any skin, one with `skin` matches
/// that skin (`ChangeRobitSkinTrigger.java:26-34`, `skin` codec at `:33`).
pub struct ChangeRobitSkin<'a> {
    /// The skin the Robit was changed to (`ResourceKey<RobitSkin>`).
    pub skin: &'a str,
}

impl CriterionTest for ChangeRobitSkin<'_> {
    fn test(&mut self, criterion: &dyn CriterionContext) -> Result<bool, CriterionTestError> {
        let Some(expected) = optional_string(criterion.conditions(), "skin")? else {
            return Ok(true);
        };
        let expected = identifier_value(expected, "skin", "change_robit_skin")?;
        let actual = identifier_value(self.skin, "skin", "change_robit_skin")?;
        Ok(expected == actual)
    }
}

/// `MekanismDamageTrigger`: the damage type matches, and when the criterion asks for a kill the
/// player must have died from it (`MekanismDamageTrigger.java:26-44`; `damage` at `:42`, `killed`
/// at `:43`).
pub struct MekanismDamage<'a> {
    /// The damage type (`ResourceKey<DamageType>`), `mekanism:radiation` and the like.
    pub damage_type: &'a str,
    /// Whether the player died from it (`player.isDeadOrDying()`, or a hardcore totem use).
    pub died: bool,
}

impl CriterionTest for MekanismDamage<'_> {
    fn test(&mut self, criterion: &dyn CriterionContext) -> Result<bool, CriterionTestError> {
        let conditions = criterion.conditions();
        let expected_damage = identifier_value(
            string_field(conditions, "damage", "damage")?,
            "damage",
            "damage",
        )?;
        let killed = bool_field(conditions, "killed", "damage")?;
        let actual_damage = identifier_value(self.damage_type, "damage", "damage")?;
        Ok((!killed || self.died) && expected_damage == actual_damage)
    }
}

/// `SPSExperimentTrigger`: the experiment's entity type matches the criterion's `type` predicate
/// (`SPSExperimentTrigger.java:29-31`, the field at `:35`).
pub struct SpsExperiment {
    /// Type of the entity the experiment acted on.
    pub entity_type: EntityTypeKey,
}

impl CriterionTest for SpsExperiment {
    fn test(&mut self, criterion: &dyn CriterionContext) -> Result<bool, CriterionTestError> {
        // The criterion codec requires "type"; the context also supports optional predicates.
        if criterion.conditions().get("type").is_none() {
            return Err(CriterionTestError::Refused(
                "sps_experiment criterion has no type".to_owned(),
            ));
        }
        criterion.entity_type("type", self.entity_type)
    }
}

/// The actions a Gauge Dropper use can be filed under (`UseGaugeDropperTrigger.UseDropperAction`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UseDropperAction {
    /// Any use (`ANY`).
    Any,
    /// Fill a gauge (`FILL`).
    Fill,
    /// Drain a gauge (`DRAIN`).
    Drain,
    /// Dump the dropper (`DUMP`).
    Dump,
}

impl UseDropperAction {
    /// The serialized name (`getSerializedName`), which is the criterion's `action` value.
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Fill => "fill",
            Self::Drain => "drain",
            Self::Dump => "dump",
        }
    }

    /// The action a criterion's `action` names (`UseDropperAction.CODEC`,
    /// `UseGaugeDropperTrigger.java:34`), or `None` for a name Java would not decode.
    pub fn from_serialized_name(name: &str) -> Option<Self> {
        [Self::Any, Self::Fill, Self::Drain, Self::Dump]
            .into_iter()
            .find(|action| action.serialized_name() == name)
    }
}

/// `UseGaugeDropperTrigger`: `action` is `any` or the action used
/// (`UseGaugeDropperTrigger.java:24-47`, the field at `:46`).
pub struct UseGaugeDropper {
    /// The action the player performed.
    pub action: UseDropperAction,
}

impl CriterionTest for UseGaugeDropper {
    fn test(&mut self, criterion: &dyn CriterionContext) -> Result<bool, CriterionTestError> {
        let raw = string_field(criterion.conditions(), "action", "use_gauge_dropper")?;
        let expected = UseDropperAction::from_serialized_name(raw).ok_or_else(|| {
            CriterionTestError::Refused(format!(
                "use_gauge_dropper criterion has unknown action '{raw}'"
            ))
        })?;
        Ok(expected == UseDropperAction::Any || expected == self.action)
    }
}

/// The tiers a Tier Installer can be used at (`UseTierInstallerTrigger.TierUsed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TierUsed {
    /// Any tier (`ANY`).
    Any,
    /// A basic installer (`BASIC`).
    Basic,
    /// An advanced installer (`ADVANCED`).
    Advanced,
    /// An elite installer (`ELITE`).
    Elite,
    /// An ultimate installer (`ULTIMATE`).
    Ultimate,
}

impl TierUsed {
    /// The serialized name (`getSerializedName`), which is the criterion's `action` value.
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Basic => "basic",
            Self::Advanced => "advanced",
            Self::Elite => "elite",
            Self::Ultimate => "ultimate",
        }
    }

    /// The tier used, or `None` for `ANY` (`TierUsed.baseTier`).
    pub const fn tier(self) -> Option<mekanism_api::tier::BaseTier> {
        match self {
            Self::Any => None,
            Self::Basic => Some(mekanism_api::tier::BaseTier::Basic),
            Self::Advanced => Some(mekanism_api::tier::BaseTier::Advanced),
            Self::Elite => Some(mekanism_api::tier::BaseTier::Elite),
            Self::Ultimate => Some(mekanism_api::tier::BaseTier::Ultimate),
        }
    }

    /// The tier a criterion's `action` names, or `None` for a name Java would not encode.
    pub fn from_serialized_name(name: &str) -> Option<Self> {
        [
            Self::Any,
            Self::Basic,
            Self::Advanced,
            Self::Elite,
            Self::Ultimate,
        ]
        .into_iter()
        .find(|tier| tier.serialized_name() == name)
    }
}

/// `UseTierInstallerTrigger`: `action` is `any` or the tier used
/// (`UseTierInstallerTrigger.java:29-31`, the field at `:46`).
pub struct UseTierInstaller {
    /// The tier the player installed.
    pub tier: mekanism_api::tier::BaseTier,
}

impl CriterionTest for UseTierInstaller {
    fn test(&mut self, criterion: &dyn CriterionContext) -> Result<bool, CriterionTestError> {
        let raw = string_field(criterion.conditions(), "action", "use_tier_installer")?;
        let used = TierUsed::from_serialized_name(raw).ok_or_else(|| {
            CriterionTestError::Refused(format!(
                "use_tier_installer criterion has unknown action '{raw}'"
            ))
        })?;
        Ok(used == TierUsed::Any || used.tier() == Some(self.tier))
    }
}

fn identifier_value(
    value: &str,
    key: &str,
    trigger: &str,
) -> Result<Identifier, CriterionTestError> {
    Identifier::parse(value).map_err(|_| {
        CriterionTestError::Refused(format!(
            "{trigger} criterion's {key} '{value}' is not a valid identifier"
        ))
    })
}

fn string_field<'a>(
    conditions: &'a Value,
    key: &str,
    trigger: &str,
) -> Result<&'a str, CriterionTestError> {
    match conditions.get(key) {
        Some(Value::String(value)) => Ok(value),
        Some(_) => Err(CriterionTestError::Refused(format!(
            "{trigger} criterion's {key} is not a string"
        ))),
        None => Err(CriterionTestError::Refused(format!(
            "{trigger} criterion has no {key}"
        ))),
    }
}

fn optional_string<'a>(
    conditions: &'a Value,
    key: &str,
) -> Result<Option<&'a str>, CriterionTestError> {
    match conditions.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value)),
        Some(_) => Err(CriterionTestError::Refused(format!(
            "criterion's {key} is not a string"
        ))),
    }
}

fn bool_field(conditions: &Value, key: &str, trigger: &str) -> Result<bool, CriterionTestError> {
    match conditions.get(key) {
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(CriterionTestError::Refused(format!(
            "{trigger} criterion's {key} is not a boolean"
        ))),
        None => Err(CriterionTestError::Refused(format!(
            "{trigger} criterion has no {key}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::tier::BaseTier;
    use mod_api::{ItemStack, prelude::EntitiesHost, testing::FakeHost};

    struct ConditionsOnly(Value);

    impl CriterionContext for ConditionsOnly {
        fn conditions(&self) -> &Value {
            &self.0
        }
        fn entity_type(&self, _: &str, _: EntityTypeKey) -> Result<bool, CriterionTestError> {
            unreachable!()
        }
        fn item(&self, _: &str, _: &ItemStack) -> Result<bool, CriterionTestError> {
            unreachable!()
        }
    }

    struct ExperimentContext {
        conditions: Value,
        creeper: EntityTypeKey,
    }

    impl CriterionContext for ExperimentContext {
        fn conditions(&self) -> &Value {
            &self.conditions
        }
        fn entity_type(
            &self,
            field: &str,
            kind: EntityTypeKey,
        ) -> Result<bool, CriterionTestError> {
            Ok(self.conditions[field] == "#c:creepers" && kind == self.creeper)
        }
        fn item(&self, _: &str, _: &ItemStack) -> Result<bool, CriterionTestError> {
            unreachable!()
        }
    }

    #[test]
    fn trigger_table_matches_mekanism_criteria_triggers_in_order() {
        // MekanismCriteriaTriggers.java:35-46 registers twelve triggers in declaration order.
        let expected = [
            "mekanism:alloy_upgrade",
            "mekanism:block_laser",
            "mekanism:configuration_card",
            "mekanism:change_robit_skin",
            "mekanism:damage",
            "mekanism:logged_in",
            "mekanism:sps_experiment",
            "mekanism:teleport",
            "mekanism:unbox_cardboard_box",
            "mekanism:use_gauge_dropper",
            "mekanism:use_tier_installer",
            "mekanism:view_vibrations",
        ];
        let actual: Vec<&str> = Trigger::ALL.into_iter().map(Trigger::id).collect();
        assert_eq!(actual, expected);
        for trigger in Trigger::ALL {
            assert_eq!(Trigger::from_id(trigger.id()), Some(trigger));
            assert_eq!(trigger.identifier().as_str(), trigger.id());
        }
        assert_eq!(Trigger::from_id("minecraft:summoned_entity"), None);
    }

    #[test]
    fn change_robit_skin_matches_absent_or_exact_skin_and_refuses_invalid_id() {
        // ChangeRobitSkinTrigger.java:26-34; robit_aesthetics.json omits `conditions` (Value::Null).
        let mut trigger = ChangeRobitSkin {
            skin: "mekanism:pride",
        };
        assert_eq!(trigger.test(&ConditionsOnly(Value::Null)), Ok(true));
        assert_eq!(
            trigger.test(&ConditionsOnly(mod_api::serde_json::json!({}))),
            Ok(true)
        );
        assert_eq!(
            trigger.test(&ConditionsOnly(
                mod_api::serde_json::json!({"skin": "mekanism:pride"})
            )),
            Ok(true)
        );
        assert_eq!(
            trigger.test(&ConditionsOnly(
                mod_api::serde_json::json!({"skin": "mekanism:trans"})
            )),
            Ok(false)
        );
        assert!(
            trigger
                .test(&ConditionsOnly(
                    mod_api::serde_json::json!({"skin": "NOT A VALID ID!"})
                ))
                .is_err()
        );
    }

    #[test]
    fn configuration_card_distinguishes_copy_and_paste_criteria() {
        // ConfigurationCardTrigger.java:22-30; configuration_copying.json:7-16.
        let copy_cond = ConditionsOnly(mod_api::serde_json::json!({"copy": true}));
        let paste_cond = ConditionsOnly(mod_api::serde_json::json!({"copy": false}));
        assert_eq!(ConfigurationCard { copy: true }.test(&copy_cond), Ok(true));
        assert_eq!(
            ConfigurationCard { copy: true }.test(&paste_cond),
            Ok(false)
        );
        assert_eq!(
            ConfigurationCard { copy: false }.test(&copy_cond),
            Ok(false)
        );
        assert_eq!(
            ConfigurationCard { copy: false }.test(&paste_cond),
            Ok(true)
        );
        assert!(
            ConfigurationCard { copy: true }
                .test(&ConditionsOnly(mod_api::serde_json::json!({})))
                .is_err()
        );
    }

    #[test]
    fn mekanism_damage_enforces_damage_type_killed_flag_and_validates_both_fields() {
        // MekanismDamageTrigger.java:26-44; radiation_poisoning.json, radiation_poisoning_death.json, laser_death.json.
        let rad_hurt = ConditionsOnly(
            mod_api::serde_json::json!({"damage": "mekanism:radiation", "killed": false}),
        );
        let rad_kill = ConditionsOnly(
            mod_api::serde_json::json!({"damage": "mekanism:radiation", "killed": true}),
        );
        let laser_kill = ConditionsOnly(
            mod_api::serde_json::json!({"damage": "mekanism:laser", "killed": true}),
        );

        let mut survived_rad = MekanismDamage {
            damage_type: "mekanism:radiation",
            died: false,
        };
        assert_eq!(survived_rad.test(&rad_hurt), Ok(true));
        assert_eq!(survived_rad.test(&rad_kill), Ok(false));
        assert_eq!(survived_rad.test(&laser_kill), Ok(false));

        let mut died_rad = MekanismDamage {
            damage_type: "mekanism:radiation",
            died: true,
        };
        assert_eq!(died_rad.test(&rad_hurt), Ok(true));
        assert_eq!(died_rad.test(&rad_kill), Ok(true));
        assert_eq!(died_rad.test(&laser_kill), Ok(false));

        // Malformed `killed` is refused even when `damage` does not match (codec validates both).
        assert!(
            survived_rad
                .test(&ConditionsOnly(
                    mod_api::serde_json::json!({"damage": "mekanism:laser", "killed": "yes"})
                ))
                .is_err()
        );
    }

    #[test]
    fn gauge_dropper_and_tier_installer_match_any_or_exact_and_refuse_unknown_enum() {
        // UseGaugeDropperTrigger.java:24-47 (cleaning_gauges.json) and UseTierInstallerTrigger.java:24-56 (factory.json).
        let any = ConditionsOnly(mod_api::serde_json::json!({"action": "any"}));
        let dump = ConditionsOnly(mod_api::serde_json::json!({"action": "dump"}));
        let fill = ConditionsOnly(mod_api::serde_json::json!({"action": "fill"}));
        let bogus = ConditionsOnly(mod_api::serde_json::json!({"action": "bogus"}));

        let mut dropper = UseGaugeDropper {
            action: UseDropperAction::Dump,
        };
        assert_eq!(dropper.test(&any), Ok(true));
        assert_eq!(dropper.test(&dump), Ok(true));
        assert_eq!(dropper.test(&fill), Ok(false));
        assert!(dropper.test(&bogus).is_err());

        let elite = ConditionsOnly(mod_api::serde_json::json!({"action": "elite"}));
        let basic = ConditionsOnly(mod_api::serde_json::json!({"action": "basic"}));
        let mut installer = UseTierInstaller {
            tier: BaseTier::Elite,
        };
        assert_eq!(installer.test(&any), Ok(true));
        assert_eq!(installer.test(&elite), Ok(true));
        assert_eq!(installer.test(&basic), Ok(false));
        assert!(installer.test(&bogus).is_err());
    }

    #[test]
    fn sps_experiment_requires_the_experimented_type_to_match_the_criterion() {
        // SPSExperimentTrigger.java:29-35 and sps_experiment_creeper.json:6.
        let mut host = FakeHost::new();
        host.level.entity(10, "minecraft:creeper");
        host.level.entity(11, "minecraft:pig");
        host.resolve_entity_types().unwrap();
        let creeper = host.entity(10).unwrap().kind(&host).unwrap();
        let pig = host.entity(11).unwrap().kind(&host).unwrap();
        let mut context = ExperimentContext {
            conditions: mod_api::serde_json::json!({"type": "#c:creepers"}),
            creeper,
        };
        let mut experiment = SpsExperiment {
            entity_type: creeper,
        };
        assert_eq!(experiment.test(&context), Ok(true));
        experiment.entity_type = pig;
        assert_eq!(experiment.test(&context), Ok(false));
        context.conditions = mod_api::serde_json::json!({});
        assert!(experiment.test(&context).is_err());
    }
}
