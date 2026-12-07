// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Energy transfer, charging, and transfer-rate helpers (`mekanism.common.util.EnergyUtils`).
//!
//! Multi-target fair distribution (`emit` over `EnergyHandlerTarget`, `IEnergyContainer`, and
//! `ComponentBackedEnergyHandler`) depends on packages A2, A9, and E5 and is deferred there.

use mekanism_api::math::clamp_to_int;
use mod_api::{
    EnergyHandler, HostTransaction, ITEM_ENERGY, ItemPlace, Overanswered, ServerHost,
    TransactionContext, TransactionError,
};

/// Computes a per-tick energy transfer rate as a percentage of `max_energy`, floored at `1`
/// (`EnergyUtils.calculateRate`).
pub fn calculate_rate(percentage_rate: f64, max_energy: i64) -> i32 {
    clamp_to_int(max_energy as f64 * percentage_rate / 100.0).max(1)
}

/// Transfers up to `amount` energy from `charge_from` into `handler_to_charge` inside transaction
/// `tx` (`EnergyUtils.charge(EnergyHandler, EnergyHandler, int, TransactionContext)`).
///
/// Mirrors Mekanism's two-step pattern: simulates insertion into `handler_to_charge` first, then
/// extracts and inserts in a nested transaction that commits only when the full extracted amount
/// was accepted.
pub fn charge(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    charge_from: &dyn EnergyHandler,
    handler_to_charge: &dyn EnergyHandler,
    amount: u32,
) -> Result<u32, TransactionError<Overanswered>> {
    if !host.transaction_matches(Some(tx)) {
        return Err(TransactionError::InvalidContext);
    }
    if amount == 0 {
        return Ok(0);
    }

    // Step 1: simulate how much handler_to_charge can accept (aborted nested transaction).
    let to_transfer: u32 = match host.transaction(|host, sim_tx| {
        let accepted = handler_to_charge
            .insert(host, sim_tx, amount)
            .map_err(Err)?;
        Err::<(), _>(Ok(accepted))
    }) {
        Err(TransactionError::Aborted(Ok(accepted))) => accepted,
        Err(TransactionError::Aborted(Err(err))) => return Err(err),
        Err(TransactionError::InvalidContext) => return Err(TransactionError::InvalidContext),
        Err(TransactionError::Unavailable) => return Err(TransactionError::Unavailable),
        Err(TransactionError::CommitRefused) => return Err(TransactionError::CommitRefused),
        Ok(()) => 0,
    };

    if to_transfer == 0 {
        return Ok(0);
    }

    // Step 2: extract from charge_from and insert into handler_to_charge atomically.
    match host.transaction(|host, sub_tx| {
        let extracted = charge_from
            .extract(host, sub_tx, to_transfer)
            .map_err(Err)?;
        if extracted > 0 {
            let inserted = handler_to_charge
                .insert(host, sub_tx, extracted)
                .map_err(Err)?;
            if inserted == extracted {
                return Ok(extracted);
            }
        }
        Err(Ok(()))
    }) {
        Ok(transferred) => Ok(transferred),
        Err(TransactionError::Aborted(Ok(()))) => Ok(0),
        Err(TransactionError::Aborted(Err(err))) => Err(err),
        Err(TransactionError::InvalidContext) => Err(TransactionError::InvalidContext),
        Err(TransactionError::Unavailable) => Err(TransactionError::Unavailable),
        Err(TransactionError::CommitRefused) => Err(TransactionError::CommitRefused),
    }
}

/// Charges the [`ITEM_ENERGY`] capability exposed by `item_place` from `charge_from`
/// (`EnergyUtils.charge(EnergyHandler, ItemAccess, int, TransactionContext)`).
pub fn charge_item_place(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    charge_from: &dyn EnergyHandler,
    item_place: &ItemPlace,
    amount: u32,
) -> Result<u32, TransactionError<Overanswered>> {
    if !host.transaction_matches(Some(tx)) {
        return Err(TransactionError::InvalidContext);
    }
    if amount == 0 {
        return Ok(0);
    }
    let Some(target) = item_place.capability(host, &ITEM_ENERGY) else {
        return Ok(0);
    };
    charge(host, tx, charge_from, &target, amount)
}

/// Charges all energy-capable items across `slot_count` slots produced by `slot_place`, optionally
/// skipping `slot_to_skip` (`EnergyUtils.chargeContents`).
pub fn charge_contents(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    charge_from: &dyn EnergyHandler,
    slot_count: usize,
    slot_place: impl Fn(usize) -> ItemPlace,
    amount: u32,
    slot_to_skip: Option<usize>,
) -> Result<u32, TransactionError<Overanswered>> {
    if !host.transaction_matches(Some(tx)) {
        return Err(TransactionError::InvalidContext);
    }
    let mut charged: u32 = 0;
    for slot in 0..slot_count {
        if slot_to_skip == Some(slot) {
            continue;
        }
        let place = slot_place(slot);
        charged += charge_item_place(host, tx, charge_from, &place, amount - charged)?;
        if charged == amount {
            break;
        }
    }
    Ok(charged)
}

/// Emits up to `energy_to_send` to a single [`EnergyHandler`] target inside a committed nested
/// transaction (`EnergyUtils.emit` single-target fast path).
pub fn emit_single(
    host: &mut dyn ServerHost,
    target: &dyn EnergyHandler,
    energy_to_send: i64,
) -> Result<u32, TransactionError<Overanswered>> {
    if energy_to_send <= 0 {
        return Ok(0);
    }
    let capped = energy_to_send.min(i64::from(u32::MAX)) as u32;
    host.transaction(|host, sub_tx| target.insert(host, sub_tx, capped))
        .map_err(|err| match err {
            TransactionError::InvalidContext => TransactionError::InvalidContext,
            TransactionError::Unavailable => TransactionError::Unavailable,
            TransactionError::CommitRefused => TransactionError::CommitRefused,
            TransactionError::Aborted(inner) => inner,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::ENERGY;
    use mod_api::testing::{FakeBattery, FakeHost};

    #[test]
    fn calculate_rate_floors_at_one_and_scales_percentage() {
        assert_eq!(calculate_rate(5.0, 10_000), 500);
        assert_eq!(calculate_rate(0.5, 100), 1);
        assert_eq!(calculate_rate(0.0, 10_000), 1);
        assert_eq!(calculate_rate(100.0, i64::MAX), i32::MAX);
    }

    #[test]
    fn charge_transfers_energy_transactionally_between_handlers() {
        let mut host = FakeHost::new();
        let level = host.level.level();
        host.level.block_entity([0, 64, 0]).energy = Some(FakeBattery::new(500, 1_000));
        host.level.block_entity([1, 64, 0]).energy = Some(FakeBattery::new(800, 1_000));

        let server: &mut dyn ServerHost = &mut host;
        let source = level.capability(server, &ENERGY, [0, 64, 0], None).unwrap();
        let dest = level.capability(server, &ENERGY, [1, 64, 0], None).unwrap();

        let moved = server
            .transaction(|host, tx| charge(host, tx, &source, &dest, 400))
            .unwrap();
        // Dest only had 200 space left, so only 200 should move.
        assert_eq!(moved, 200);
        assert_eq!(source.amount(server), 300);
        assert_eq!(dest.amount(server), 1_000);
    }
}
