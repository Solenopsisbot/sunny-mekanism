// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism API primitives, container interfaces, and gear/security/radiation/robit APIs ported
//! to Sunrise's native mod API (`mod_api`).
//!
//! Covers packages A1 (`text`, `math`, `codec`, `functions`, `transaction`, `tier`, `upgrade`,
//! `event`, `radial`, `lasers`, root types), A2 (`resource`, `energy`, `heat`, `fluid`,
//! `inventory`, `datamaps`, `chemical`), A3 (`gear`, `security`, `radiation`, `robit`) and
//! A7's `MekanismLang` table (every crate and the mod itself name its keys through it).

pub mod automation_type;
pub mod capabilities;
pub mod chemical;
pub mod codec;
pub mod color_map;
pub mod datamaps;
pub mod energy;
pub mod event;
pub mod fluid;
pub mod functions;
pub mod gear;
pub mod heat;
pub mod incremental_enum;
pub mod inventory;
pub mod item_abilities;
pub mod lang;
pub mod lasers;
pub mod math;
pub mod preconditions;
pub mod radial;
pub mod radiation;
pub mod registries;
pub mod relative_side;
pub mod resource;
pub mod robit;
pub mod security;
pub mod serialization_constants;
pub mod tags;
pub mod temperature;
pub mod text;
pub mod tier;
pub mod transaction;
pub mod upgrade;

pub use automation_type::AutomationType;
pub use capabilities::{
    ALLOY_INTERACTION, AlloyInteraction, CONFIG_CARD, CONFIGURABLE, ConfigCardAccess, Configurable,
    EVAPORATION_SOLAR, EvaporationSolar,
};
pub use color_map::SupportsColorMap;
pub use incremental_enum::{DisableableEnum, IncrementalEnum};
pub use lang::MekanismLang;
pub use preconditions::{
    PreconditionError, check_heat_capacity, check_non_negative_f64, check_non_negative_i64,
};
pub use relative_side::RelativeSide;
pub use temperature::TemperatureUnit;

use mod_api::{Host, ItemResource, ItemStack};
use std::sync::atomic::{AtomicBool, Ordering};

/// The version of the Mekanism API classes (`MekanismAPI.API_VERSION`).
pub const API_VERSION: &str = "10.8.0";
/// Mekanism's Mod ID (`MekanismAPI.MEKANISM_MODID`).
pub const MEKANISM_MODID: &str = "mekanism";
/// Mekanism Additions' Mod ID (`MekanismAPI.ADDITIONS_MODID`).
pub const ADDITIONS_MODID: &str = "mekanismadditions";
/// Mekanism Generators' Mod ID (`MekanismAPI.GENERATORS_MODID`).
pub const GENERATORS_MODID: &str = "mekanismgenerators";
/// Mekanism Tools' Mod ID (`MekanismAPI.TOOLS_MODID`).
pub const TOOLS_MODID: &str = "mekanismtools";

static DEBUG_MODE: AtomicBool = AtomicBool::new(false);

/// Returns whether Mekanism debug mode is enabled (`MekanismAPI.debug`).
pub fn debug() -> bool {
    DEBUG_MODE.load(Ordering::Relaxed)
}

/// Sets Mekanism debug mode (`MekanismAPI.debug`).
pub fn set_debug(enabled: bool) {
    DEBUG_MODE.store(enabled, Ordering::Relaxed);
}

/// Callback notified when a handler's contents change (`IContentsListener`).
pub trait ContentsListener: Send + Sync {
    /// Called when the monitored contents change.
    fn on_contents_changed(&self);
}

impl<F: Fn() + Send + Sync> ContentsListener for F {
    fn on_contents_changed(&self) {
        self();
    }
}

/// Helper trait for items dynamically created from a registry-backed data component (`IDynamicItemHelper`).
pub trait DynamicItemHelper: Send + Sync {
    /// The registry entry or key type backing this dynamic item.
    type Entry: ?Sized;

    /// Creates an [`ItemStack`] of `amount` representing `entry` in the current host's item registry.
    fn as_stack(&self, host: &dyn Host, entry: &Self::Entry, amount: u32) -> ItemStack;

    /// Creates an [`ItemStack`] of size `1` representing `entry` in the current host's item registry.
    fn as_single_stack(&self, host: &dyn Host, entry: &Self::Entry) -> ItemStack {
        self.as_stack(host, entry, 1)
    }

    /// Creates an [`ItemResource`] representing `entry` in the current host's item registry.
    fn as_resource(&self, host: &dyn Host, entry: &Self::Entry) -> ItemResource;

    /// Returns the namespaced data component ID storing the entry on items.
    fn data_component_id(&self) -> &'static str;
}

/// Shared interface for Mekanism frequencies (`IFrequency`).
///
/// The concrete `SecurityMode` enum lives in package A3 (`security`); implementors specify it via
/// [`Frequency::Security`].
pub trait Frequency {
    /// Security mode type (typically `SecurityMode`).
    type Security;

    /// Returns the security mode controlling who can view and select this frequency.
    fn security(&self) -> Self::Security;

    /// Returns `true` unless the frequency is still loading from disk.
    fn is_valid(&self) -> bool;

    /// Returns the frequency's display name.
    fn name(&self) -> &str;

    /// Returns the owner's UUID, or `None` if loaded with incomplete data.
    fn owner(&self) -> Option<u128>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_constants_match_mekanism_10_8() {
        assert_eq!(API_VERSION, "10.8.0");
        assert_eq!(MEKANISM_MODID, "mekanism");
        assert_eq!(ADDITIONS_MODID, "mekanismadditions");
        assert_eq!(GENERATORS_MODID, "mekanismgenerators");
        assert_eq!(TOOLS_MODID, "mekanismtools");
    }

    #[test]
    fn contents_listener_works_with_closures() {
        use std::sync::atomic::AtomicUsize;
        let hits = AtomicUsize::new(0);
        let listener = || {
            hits.fetch_add(1, Ordering::Relaxed);
        };
        ContentsListener::on_contents_changed(&listener);
        ContentsListener::on_contents_changed(&listener);
        assert_eq!(hits.load(Ordering::Relaxed), 2);
    }
}
