// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `TileEntityExponentialMachine`: a machine whose speed upgrade doubles the work instead of
//! shortening the operation.
//!
//! The layer owns three things: `baselineMaxOperations`, which is `2^installed speed upgrades`;
//! `hasVariableEnergyUsage`, which decides whether the energy a tick actually spent is shown
//! instead of the per-tick cost; and the `clientEnergyUsed` field that value is kept in. Its
//! `setCommonSettings` adds the energy requirements, the exponential baseline and
//! `setConsumeEnergyPerOperation(!hasVariableEnergyUsage)`.

use mekanism_recipes::MekanismRecipe;
use mekanism_recipes::cache::CachedRecipe;

/// `TileEntityExponentialMachine`'s state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exponential {
    has_variable_energy_usage: bool,
    baseline_max_operations: i32,
    client_energy_used: i32,
}

impl Exponential {
    /// A machine with one operation per tick and no speed upgrades.
    pub const fn new(has_variable_energy_usage: bool) -> Self {
        Self {
            has_variable_energy_usage,
            baseline_max_operations: 1,
            client_energy_used: 0,
        }
    }

    /// Whether the machine's energy use changes with the operation count
    /// (`hasVariableEnergyUsage`).
    pub const fn has_variable_energy_usage(&self) -> bool {
        self.has_variable_energy_usage
    }

    /// The operations per tick from the speed upgrades (`getBaselineMaxOperations`).
    pub const fn baseline_max_operations(&self) -> i32 {
        self.baseline_max_operations
    }

    /// `recalculateUpgrades`: a speed upgrade change sets the baseline to `2^installed`.
    ///
    /// Java's `(int) Math.pow(2, totalInstalled)`: the shift is not used, so a count of 31 or more
    /// saturates at `i32::MAX` instead of overflowing.
    pub fn recalculate_speed(&mut self, speed_installed: i32) {
        self.baseline_max_operations = 2f64.powi(speed_installed) as i32;
    }

    /// `upgradeInfoIsExponential`: the speed upgrade is the one that doubles.
    pub fn upgrade_info_is_exponential(&self, upgrade_id: &str) -> bool {
        upgrade_id == mekanism_api::upgrade::ids::SPEED
    }

    /// `getEnergyUsed`: what the machine shows, which for a variable machine is the energy the
    /// last tick actually spent.
    pub const fn energy_used(&self, active: bool, energy_per_tick: i32) -> i32 {
        if self.has_variable_energy_usage {
            self.client_energy_used
        } else if active {
            energy_per_tick
        } else {
            0
        }
    }

    /// `updateAndProcessRecipe`'s bookkeeping: the energy a tick spent, or zero when no recipe ran.
    pub fn note_energy_used(&mut self, before: i64, after: i64, ran: bool) {
        self.client_energy_used = if ran {
            i64::from(0)
                .max(before - after)
                .clamp(0, i64::from(i32::MAX)) as i32
        } else {
            0
        };
    }

    /// The machine's part of `setCommonSettings`: the exponential baseline, and whether energy is
    /// charged per operation or once per tick.
    pub fn apply_settings<R: MekanismRecipe + 'static>(&self, recipe: &mut dyn CachedRecipe<R>) {
        let baseline = self.baseline_max_operations;
        recipe
            .core_mut()
            .set_baseline_max_operations(move || baseline)
            .set_consume_energy_per_operation(!self.has_variable_energy_usage);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every speed upgrade doubles the baseline, and a large count saturates as Java's cast does.
    #[test]
    fn speed_upgrades_double_the_baseline() {
        let mut machine = Exponential::new(false);
        assert_eq!(machine.baseline_max_operations(), 1);
        machine.recalculate_speed(1);
        assert_eq!(machine.baseline_max_operations(), 2);
        machine.recalculate_speed(4);
        assert_eq!(machine.baseline_max_operations(), 16);
        machine.recalculate_speed(8);
        assert_eq!(machine.baseline_max_operations(), 256);
        machine.recalculate_speed(0);
        assert_eq!(machine.baseline_max_operations(), 1);
        machine.recalculate_speed(40);
        assert_eq!(machine.baseline_max_operations(), i32::MAX);
        assert!(machine.upgrade_info_is_exponential(mekanism_api::upgrade::ids::SPEED));
        assert!(!machine.upgrade_info_is_exponential(mekanism_api::upgrade::ids::ENERGY));
    }

    /// A fixed-use machine shows its per-tick cost while running and zero while idle; a variable one
    /// shows what the last tick spent.
    #[test]
    fn the_shown_energy_use_depends_on_the_machine_s_kind() {
        let mut fixed = Exponential::new(false);
        assert_eq!(fixed.energy_used(false, 250), 0);
        assert_eq!(fixed.energy_used(true, 250), 250);
        fixed.note_energy_used(1_000, 750, true);
        assert_eq!(
            fixed.energy_used(true, 250),
            250,
            "a fixed machine ignores it"
        );

        let mut variable = Exponential::new(true);
        variable.note_energy_used(1_000, 750, true);
        assert_eq!(variable.energy_used(true, 250), 250);
        // A tick that ran nothing spent nothing.
        variable.note_energy_used(750, 750, false);
        assert_eq!(variable.energy_used(true, 250), 0);
        // The energy can never go up.
        variable.note_energy_used(500, 600, true);
        assert_eq!(variable.energy_used(true, 250), 0);
    }
}
