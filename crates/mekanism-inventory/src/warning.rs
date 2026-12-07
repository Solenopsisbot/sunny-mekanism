// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Slot warning tracking (`mekanism.common.inventory.warning`).
//!
//! Covers:
//! - [`SupportsWarning`][]: `inventory/warning/ISupportsWarning.java`
//! - [`WarningTrackerApi`][]: `inventory/warning/IWarningTracker.java`
//! - [`WarningTracker`][]: `inventory/warning/WarningTracker.java`, with [`WarningType`]

use mekanism_api::text::translate;
use mod_api::Text;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// A re-evaluated warning condition (`BooleanSupplier` in Mekanism).
pub type WarningSupplier = Arc<dyn Fn() -> bool + Send + Sync>;

/// Adds one warning condition to a warning sink (`Consumer<ISupportsWarning>` in `MekanismTileEntity`).
pub type WarningAdder = Arc<dyn Fn(&dyn SupportsWarning) + Send + Sync>;

/// Combines two warning conditions, where either being true raises the warning
/// (`ISupportsWarning#compound`).
pub fn compound_warning(
    existing: Option<WarningSupplier>,
    new_supplier: WarningSupplier,
) -> WarningSupplier {
    match existing {
        None => new_supplier,
        Some(existing) => Arc::new(move || existing() || new_supplier()),
    }
}

/// Something that can be handed warning conditions (`ISupportsWarning`).
pub trait SupportsWarning {
    /// Tracks `supplier` as a warning of `warning_type` and returns it unchanged, so calls chain
    /// (`ISupportsWarning#warning`).
    fn warning(&self, warning_type: WarningType, supplier: WarningSupplier) -> WarningSupplier;
}

/// Read/clear surface of a warning tracker (`IWarningTracker`).
pub trait WarningTrackerApi {
    /// Tracks `supplier` as a warning of `warning_type` (`IWarningTracker#trackWarning`).
    fn track_warning(
        &self,
        warning_type: WarningType,
        supplier: WarningSupplier,
    ) -> WarningSupplier;

    /// Returns `true` if any tracked condition is currently true (`IWarningTracker#hasWarning`).
    fn has_warning(&self) -> bool;

    /// Returns one translated message per warning type with a true condition
    /// (`IWarningTracker#getWarnings`).
    fn warnings(&self) -> Vec<Text>;

    /// Forgets every tracked condition (`IWarningTracker#clearTrackedWarnings`).
    fn clear_tracked_warnings(&self);
}

/// Collects the warning conditions of one machine or slot set (`WarningTracker`).
#[derive(Default)]
pub struct WarningTracker {
    warnings: Mutex<BTreeMap<WarningType, Vec<WarningSupplier>>>,
}

impl WarningTracker {
    /// Creates an empty tracker.
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<WarningType, Vec<WarningSupplier>>> {
        self.warnings.lock().expect("warning tracker poisoned")
    }
}

impl SupportsWarning for WarningTracker {
    fn warning(&self, warning_type: WarningType, supplier: WarningSupplier) -> WarningSupplier {
        self.track_warning(warning_type, supplier)
    }
}

impl WarningTrackerApi for WarningTracker {
    fn track_warning(
        &self,
        warning_type: WarningType,
        supplier: WarningSupplier,
    ) -> WarningSupplier {
        self.lock()
            .entry(warning_type)
            .or_insert_with(|| Vec::with_capacity(warning_type.expected_warnings()))
            .push(Arc::clone(&supplier));
        supplier
    }

    fn clear_tracked_warnings(&self) {
        self.lock().clear();
    }

    fn has_warning(&self) -> bool {
        self.lock().values().flatten().any(|supplier| supplier())
    }

    fn warnings(&self) -> Vec<Text> {
        let mut messages = Vec::new();
        let mut has_not_enough_energy_warning = false;
        for (warning_type, suppliers) in self.lock().iter() {
            if *warning_type == WarningType::NotEnoughEnergyReducedRate
                && has_not_enough_energy_warning
            {
                continue;
            }
            if suppliers.iter().any(|supplier| supplier()) {
                messages.push(translate(warning_type.translation_key()));
                if *warning_type == WarningType::NotEnoughEnergy {
                    // One "not enough energy" message is enough; the reduced-rate one is dropped.
                    has_not_enough_energy_warning = true;
                }
            }
        }
        messages
    }
}

/// One kind of warning a machine can show (`WarningTracker.WarningType`).
///
/// The order is Mekanism's: it decides the order warnings are listed in, because Java's
/// `EnumMap` iterates in declaration order (`WarningTracker.java:83-84`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WarningType {
    /// The input cannot produce the machine's output (`INPUT_DOESNT_PRODUCE_OUTPUT`).
    InputDoesntProduceOutput,
    /// No recipe matches the input (`NO_MATCHING_RECIPE`).
    NoMatchingRecipe,
    /// The output slot has no room (`NO_SPACE_IN_OUTPUT`).
    NoSpaceInOutput,
    /// The output slot has no room and the overflow slot is full too
    /// (`NO_SPACE_IN_OUTPUT_OVERFLOW`).
    NoSpaceInOutputOverflow,
    /// The machine has no energy (`NOT_ENOUGH_ENERGY`).
    NotEnoughEnergy,
    /// The machine has some energy but runs at a reduced rate
    /// (`NOT_ENOUGH_ENERGY_REDUCED_RATE`).
    NotEnoughEnergyReducedRate,
    /// The Oredictionificator's filter is invalid (`INVALID_OREDICTIONIFICATOR_FILTER`).
    InvalidOredictionificatorFilter,
    /// A filter holds a blacklisted element (`FILTER_HAS_BLACKLISTED_ELEMENT`).
    FilterHasBlacklistedElement,
    /// The redstone signal the machine needs is absent (`REDSTONE_SIGNAL_ABSENT`).
    RedstoneSignalAbsent,
    /// The redstone signal the machine refuses is present (`REDSTONE_SIGNAL_PRESENT`).
    RedstoneSignalPresent,
    /// The machine needs a redstone pulse (`REDSTONE_PULSE_REQUIRED`).
    RedstonePulseRequired,
}

impl WarningType {
    /// Every warning type, in Mekanism's declaration order.
    pub const VALUES: [Self; 11] = [
        Self::InputDoesntProduceOutput,
        Self::NoMatchingRecipe,
        Self::NoSpaceInOutput,
        Self::NoSpaceInOutputOverflow,
        Self::NotEnoughEnergy,
        Self::NotEnoughEnergyReducedRate,
        Self::InvalidOredictionificatorFilter,
        Self::FilterHasBlacklistedElement,
        Self::RedstoneSignalAbsent,
        Self::RedstoneSignalPresent,
        Self::RedstonePulseRequired,
    ];

    /// Returns this type's ordinal (`WarningType.ordinal`).
    pub const fn ordinal(self) -> usize {
        match self {
            Self::InputDoesntProduceOutput => 0,
            Self::NoMatchingRecipe => 1,
            Self::NoSpaceInOutput => 2,
            Self::NoSpaceInOutputOverflow => 3,
            Self::NotEnoughEnergy => 4,
            Self::NotEnoughEnergyReducedRate => 5,
            Self::InvalidOredictionificatorFilter => 6,
            Self::FilterHasBlacklistedElement => 7,
            Self::RedstoneSignalAbsent => 8,
            Self::RedstoneSignalPresent => 9,
            Self::RedstonePulseRequired => 10,
        }
    }

    /// Returns the `MekanismLang` translation key of this warning (`WarningType.langEntry`).
    pub const fn translation_key(self) -> &'static str {
        match self {
            Self::InputDoesntProduceOutput => "gui.mekanism.issues.input_doesnt_produce_output",
            Self::NoMatchingRecipe => "gui.mekanism.issues.no_recipe",
            Self::NoSpaceInOutput => "gui.mekanism.issues.no_space",
            Self::NoSpaceInOutputOverflow => "gui.mekanism.issues.no_space.overflow",
            Self::NotEnoughEnergy => "gui.mekanism.issues.no_energy",
            Self::NotEnoughEnergyReducedRate => "gui.mekanism.issues.no_energy.reduced_rate",
            Self::InvalidOredictionificatorFilter => {
                "gui.mekanism.issues.invalid_oredictionificator_filter"
            }
            Self::FilterHasBlacklistedElement => {
                "gui.mekanism.issues.filter_has_blacklisted_element"
            }
            Self::RedstoneSignalAbsent => "gui.mekanism.issues.redstone_signal_absent",
            Self::RedstoneSignalPresent => "gui.mekanism.issues.redstone_signal_present",
            Self::RedstonePulseRequired => "gui.mekanism.issues.redstone_pulse_required",
        }
    }

    /// Returns the number of warnings of this type to make room for
    /// (`WarningType.expectedWarnings`).
    pub const fn expected_warnings(self) -> usize {
        match self {
            Self::InvalidOredictionificatorFilter => 4,
            Self::FilterHasBlacklistedElement => 5,
            _ => 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn always(value: bool) -> WarningSupplier {
        Arc::new(move || value)
    }

    #[test]
    fn warnings_list_in_type_order_and_energy_suppresses_reduced_rate() {
        let tracker = WarningTracker::new();
        // Registered out of order on purpose: the listing follows the type, not the registration.
        tracker.track_warning(WarningType::RedstoneSignalPresent, always(true));
        tracker.track_warning(WarningType::NotEnoughEnergyReducedRate, always(true));
        tracker.track_warning(WarningType::NoMatchingRecipe, always(true));
        tracker.track_warning(WarningType::NotEnoughEnergy, always(true));

        assert!(tracker.has_warning());
        assert_eq!(
            tracker.warnings(),
            vec![
                translate("gui.mekanism.issues.no_recipe"),
                translate("gui.mekanism.issues.no_energy"),
                translate("gui.mekanism.issues.redstone_signal_present"),
            ]
        );
    }

    #[test]
    fn only_the_first_true_condition_of_a_type_is_reported() {
        let tracker = WarningTracker::new();
        tracker.track_warning(WarningType::NoSpaceInOutput, always(false));
        tracker.track_warning(WarningType::NoSpaceInOutput, always(true));
        tracker.track_warning(WarningType::NoSpaceInOutput, always(true));

        assert_eq!(
            tracker.warnings(),
            vec![translate("gui.mekanism.issues.no_space")]
        );

        tracker.clear_tracked_warnings();
        assert!(!tracker.has_warning());
        assert!(tracker.warnings().is_empty());
    }

    #[test]
    fn compound_warning_is_or_and_keeps_the_original_suppliers() {
        let left = Arc::new(AtomicBool::new(false));
        let right = Arc::new(AtomicBool::new(false));
        let (l, r) = (Arc::clone(&left), Arc::clone(&right));
        let combined = compound_warning(
            Some(Arc::new(move || l.load(Ordering::Relaxed))),
            Arc::new(move || r.load(Ordering::Relaxed)),
        );

        assert!(!combined());
        left.store(true, Ordering::Relaxed);
        assert!(combined());
        left.store(false, Ordering::Relaxed);
        right.store(true, Ordering::Relaxed);
        assert!(combined());
    }

    #[test]
    fn expected_warning_counts_match_upstream() {
        assert_eq!(
            WarningType::InvalidOredictionificatorFilter.expected_warnings(),
            4
        );
        assert_eq!(
            WarningType::FilterHasBlacklistedElement.expected_warnings(),
            5
        );
        assert_eq!(WarningType::NoSpaceInOutput.expected_warnings(), 1);
        assert_eq!(WarningType::VALUES.len(), 11);
        for (index, warning) in WarningType::VALUES.into_iter().enumerate() {
            assert_eq!(warning.ordinal(), index);
        }
    }
}
