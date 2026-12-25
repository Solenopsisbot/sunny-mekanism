// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.common.recipe.condition`: the two recipe load conditions Mekanism registers
//! (`MekanismRecipeConditions`, `ConditionExistsCondition`, `ModVersionLoadedCondition`).
//!
//! Java's conditions are NeoForge `ICondition`s read from a recipe file's `neoforge:conditions`
//! list; the mod API has the same hook (`Registrar::register_load_condition` and the
//! [`LoadCondition`] trait), so both are ported as handlers rather than re-invented. A file whose
//! conditions do not all hold is skipped before the mod ever sees it, which is how Mekanism's
//! compat packs switch themselves off when their target mod is absent or too old.
//!
//! - [`ModVersionLoadedCondition`] — `{"type":"mekanism:mod_version_loaded","modid":"…",
//!   "version":"2.4.0"}`: true when `modid` is installed and its version is at least `version`,
//!   by Maven's ordering ([`version`]). This is the one Mekanism's own data uses
//!   (`datagen/generated/mekanism/biomeswevegone-compat/…`), and the installed package list is
//!   frozen at startup, so the handler captures it when it is registered.
//! - [`ConditionExistsCondition`] tests an optional child with the owning load's evaluator.
//!   An absent or undecodable child fails the condition, as in Java's lenient optional codec.

pub mod version;

pub use version::ComparableVersion;

use mod_api::serde_json::Value;
use mod_api::{ConditionError, LoadCondition, LoadedMods, Registrar, RegistrationContext};

/// `ConditionExistsCondition`: a nested condition must hold.
pub struct ConditionExistsCondition;

impl LoadCondition for ConditionExistsCondition {
    fn test(
        &self,
        args: &Value,
        conditions: &dyn mod_api::LoadConditionContext,
    ) -> Result<bool, ConditionError> {
        Ok(args
            .get("condition")
            .is_some_and(|nested| conditions.test(nested).unwrap_or(false)))
    }
}

/// `ModVersionLoadedCondition`: `modid` is installed at `version` or later.
pub struct ModVersionLoadedCondition {
    mods: LoadedMods,
}

impl ModVersionLoadedCondition {
    /// The condition over an installed-package view (`IModInfo.getVersion` answers the versions).
    pub fn new(mods: LoadedMods) -> Self {
        Self { mods }
    }

    /// Whether `modid` is installed at a version `min_version` accepts: Java's
    /// `new ComparableVersion(minVersion).compareTo(new ComparableVersion(installed)) <= 0`.
    pub fn holds(&self, modid: &str, min_version: &str) -> bool {
        let Some(package) = self.mods.get(modid) else {
            return false;
        };
        ComparableVersion::parse(min_version)
            .compare(&ComparableVersion::parse(package.version()))
            .is_le()
    }
}

impl LoadCondition for ModVersionLoadedCondition {
    fn test(
        &self,
        args: &Value,
        _conditions: &dyn mod_api::LoadConditionContext,
    ) -> Result<bool, ConditionError> {
        // `SerializationConstants.MODID` and `VERSION`, both required strings.
        let modid = args
            .get("modid")
            .and_then(Value::as_str)
            .ok_or_else(|| ConditionError::new("mekanism:mod_version_loaded needs a `modid`"))?;
        let min_version = args
            .get("version")
            .and_then(Value::as_str)
            .ok_or_else(|| ConditionError::new("mekanism:mod_version_loaded needs a `version`"))?;
        Ok(self.holds(modid, min_version))
    }
}

/// `MekanismRecipeConditions`: declares both conditions (`registerCodec` calls).
///
/// Call from the mod's `register` hook; the installed package list is read from the
/// [`RegistrationContext`] because it is frozen by then and a handler cannot reach the host.
pub fn register_conditions(registrar: &mut dyn Registrar, context: &RegistrationContext) {
    let mods = context.mods().clone();
    registrar.register_load_condition(
        "mekanism:mod_version_loaded",
        ModVersionLoadedCondition::new(mods),
    );
    registrar.register_load_condition("mekanism:condition_exists", ConditionExistsCondition);
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Conditions;
    impl mod_api::LoadConditionContext for Conditions {
        fn test(&self, condition: &Value) -> Result<bool, ConditionError> {
            match condition["type"].as_str() {
                Some("test:enabled") => Ok(true),
                Some("test:disabled") => Ok(false),
                _ => Err(ConditionError::new("unknown condition")),
            }
        }
    }

    /// The condition with no mod installed at all (a fresh process with no packages).
    fn no_mods() -> ModVersionLoadedCondition {
        use mod_api::prelude::ConfigHost;
        ModVersionLoadedCondition::new(mod_api::testing::FakeHost::new().mods())
    }

    #[test]
    fn a_missing_mod_fails_the_condition() {
        // Java: `ModList.get().getModContainerById(modid)` empty → false.
        assert!(!no_mods().holds("biomeswevegone", "0"));
        // `version` is compared, so a "0" threshold would pass an installed mod of any version.
        assert!(!no_mods().holds("biomeswevegone", "9999"));
    }

    #[test]
    fn the_arguments_are_read_from_the_files_json() {
        let condition = no_mods();
        let args = mod_api::serde_json::json!({"modid": "biomeswevegone", "version": "2.4.0"});
        // No such package in a test process, so the answer is Java's "not installed".
        assert_eq!(condition.test(&args, &Conditions), Ok(false));
        assert!(
            condition
                .test(&mod_api::serde_json::json!({"version": "1"}), &Conditions)
                .is_err()
        );
        assert!(
            condition
                .test(&mod_api::serde_json::json!({"modid": "x"}), &Conditions)
                .is_err()
        );
    }

    #[test]
    fn condition_exists_tests_its_lenient_optional_child() {
        // ConditionExistsCondition.java:15-16,29-32.
        for (args, expected) in [
            (mod_api::serde_json::json!({}), false),
            (
                mod_api::serde_json::json!({"condition":{"type":"absent:condition"}}),
                false,
            ),
            (
                mod_api::serde_json::json!({"condition":{"type":"test:disabled"}}),
                false,
            ),
            (
                mod_api::serde_json::json!({"condition":{"type":"test:enabled"}}),
                true,
            ),
        ] {
            assert_eq!(
                ConditionExistsCondition.test(&args, &Conditions),
                Ok(expected)
            );
        }
    }
}
