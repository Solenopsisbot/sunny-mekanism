// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Energy container interface and `mod_api::EnergyHandler` bridge (`mekanism.api.energy`).
//!
//! Mekanism stores energy as signed 64-bit integers (`long`) internally while Sunrise's
//! [`mod_api::EnergyHandler`] exposes lossless `u64` reads.

use crate::AutomationType;
use crate::preconditions::PreconditionError;
use crate::resource::saturated_i64_to_i32;
use crate::serialization_constants;
use crate::transaction::RateLimitError;
use mod_api::{
    Compound, InvalidTransactionContext, JavaString, Overanswered, ServerHost, Tag,
    TransactionContext, TransactionError,
};
use std::fmt;

pub use mod_api::{ENERGY, EnergyHandler, ITEM_ENERGY, move_energy};

/// Error returned by transactional [`EnergyContainer`] operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnergyTransferError {
    /// Energy value or transfer amount was negative.
    NegativeAmount(i64),
    /// Supplied [`TransactionContext`] was not the innermost open transaction on `host`.
    InvalidTransaction,
    /// Per-tick rate limit consumption failed.
    RateLimit(RateLimitError),
}

impl fmt::Display for EnergyTransferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NegativeAmount(v) => write!(f, "Expected value to be non-negative: {v}"),
            Self::InvalidTransaction => f.write_str("invalid transaction context"),
            Self::RateLimit(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for EnergyTransferError {}

impl From<PreconditionError> for EnergyTransferError {
    fn from(err: PreconditionError) -> Self {
        match err {
            PreconditionError::NegativeI64(v) => Self::NegativeAmount(v),
            _ => Self::NegativeAmount(-1),
        }
    }
}

impl From<InvalidTransactionContext> for EnergyTransferError {
    fn from(_: InvalidTransactionContext) -> Self {
        Self::InvalidTransaction
    }
}

impl From<RateLimitError> for EnergyTransferError {
    fn from(err: RateLimitError) -> Self {
        match err {
            RateLimitError::InvalidTransaction => Self::InvalidTransaction,
            other => Self::RateLimit(other),
        }
    }
}

impl EnergyTransferError {
    /// Converts this error into Sunrise's [`TransactionError<Overanswered>`] at an
    /// [`EnergyHandler`] boundary.
    pub fn into_transaction_error(self) -> TransactionError<Overanswered> {
        match self {
            Self::InvalidTransaction => TransactionError::InvalidContext,
            Self::NegativeAmount(_) | Self::RateLimit(_) => TransactionError::Unavailable,
        }
    }
}

/// Generic Mekanism energy container storing `long` (`i64`) energy (`mekanism.api.energy.IEnergyContainer`).
pub trait EnergyContainer: Send + Sync {
    /// Returns the stored energy (`0..=i64::MAX`).
    fn amount_as_long(&self) -> i64;

    /// Returns the energy capacity (`0..=i64::MAX`).
    fn capacity_as_long(&self) -> i64;

    /// Overrides the stored energy (`energy >= 0`), enlisting in `tx` when provided or firing
    /// change listeners immediately when `tx` is `None`.
    fn set_energy(
        &self,
        energy: i64,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), EnergyTransferError>;

    /// Inserts up to `amount` energy inside `tx` using `automation_type`.
    fn insert_energy(
        &self,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError>;

    /// Extracts up to `amount` energy inside `tx` using `automation_type`.
    fn extract_energy(
        &self,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError>;

    /// Returns whether energy may generally be extracted via `automation_type`.
    fn is_valid_for_extraction(&self, _automation_type: AutomationType) -> bool {
        true
    }

    /// Returns whether energy may generally be inserted via `automation_type`.
    fn is_valid_for_insertion(&self, _automation_type: AutomationType) -> bool {
        true
    }

    /// Returns `true` if `amount_as_long() == 0`.
    fn is_empty(&self) -> bool {
        self.amount_as_long() == 0
    }

    /// Returns energy needed to reach capacity (`IEnergyContainer#getNeededAsLong`).
    fn needed_as_long(&self) -> i64 {
        (self.capacity_as_long() - self.amount_as_long()).max(0)
    }

    /// Returns [`Self::needed_as_long`] clamped to `0..=i32::MAX` (`IEnergyContainer#getNeededAsInt`).
    fn needed_as_int(&self) -> i32 {
        saturated_i64_to_i32(self.needed_as_long())
    }

    /// Serializes stored energy under [`serialization_constants::STORED`] when `> 0`.
    fn serialize_tag(&self, output: &mut Compound) {
        let energy = self.amount_as_long();
        if energy > 0 {
            output.insert(
                JavaString::from(serialization_constants::STORED),
                Tag::Long(energy),
            );
        }
    }

    /// Deserializes stored energy from [`serialization_constants::STORED`], defaulting to `0`.
    fn deserialize_tag(&self, input: &Compound) {
        let energy = match input.get(&JavaString::from(serialization_constants::STORED)) {
            Some(Tag::Long(v)) => *v,
            Some(Tag::Int(v)) => i64::from(*v),
            Some(Tag::Short(v)) => i64::from(*v),
            Some(Tag::Byte(v)) => i64::from(*v),
            _ => 0,
        };
        if let Err(error) = self.set_energy(energy, None) {
            log::error!("Failed to load stored energy {energy}: {error}");
        }
    }

    /// Copies stored energy from `other` into this container (`IEnergyContainer#copyContents`).
    fn copy_contents(
        &self,
        other: &dyn EnergyContainer,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), EnergyTransferError> {
        self.set_energy(other.amount_as_long(), tx)
    }
}

/// Bridges any [`EnergyContainer`] onto Sunrise's [`mod_api::EnergyHandler`], defaulting to
/// [`AutomationType::External`] (matching `IEnergyContainer#defaultAutomationType`).
pub struct EnergyHandlerAdapter<C> {
    container: C,
    automation_type: AutomationType,
}

impl<C> EnergyHandlerAdapter<C> {
    /// Adapts `container` for external capability exposure (`AutomationType::External`).
    pub const fn external(container: C) -> Self {
        Self::with_automation(container, AutomationType::External)
    }

    /// Adapts `container` with an explicit [`AutomationType`].
    pub const fn with_automation(container: C, automation_type: AutomationType) -> Self {
        Self {
            container,
            automation_type,
        }
    }

    /// Borrows the wrapped [`EnergyContainer`].
    pub const fn inner(&self) -> &C {
        &self.container
    }
}

impl<C: EnergyContainer> EnergyHandler for EnergyHandlerAdapter<C> {
    fn amount(&self, _host: &mut dyn ServerHost) -> u64 {
        crate::resource::handler_amount(self.container.amount_as_long())
    }

    fn capacity(&self, _host: &mut dyn ServerHost) -> u64 {
        crate::resource::handler_amount(self.container.capacity_as_long())
    }

    fn insert(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let clamped = amount.min(i32::MAX as u32) as i32;
        self.container
            .insert_energy(clamped, host, tx, self.automation_type)
            .map(|n| n as u32)
            .map_err(EnergyTransferError::into_transaction_error)
    }

    fn extract(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let clamped = amount.min(i32::MAX as u32) as i32;
        self.container
            .extract_energy(clamped, host, tx, self.automation_type)
            .map(|n| n as u32)
            .map_err(EnergyTransferError::into_transaction_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preconditions::check_non_negative_i64;
    use mod_api::testing::FakeHost;
    use mod_api::{HostTransaction, SnapshotJournal};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicI64, Ordering};

    struct TestEnergy {
        stored: AtomicI64,
        capacity: i64,
    }

    impl SnapshotJournal for TestEnergy {
        type Snapshot = i64;

        fn create_snapshot(&self) -> Self::Snapshot {
            self.stored.load(Ordering::Acquire)
        }

        fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
            self.stored.store(snapshot, Ordering::Release);
        }
    }

    impl EnergyContainer for Arc<TestEnergy> {
        fn amount_as_long(&self) -> i64 {
            self.stored.load(Ordering::Acquire)
        }

        fn capacity_as_long(&self) -> i64 {
            self.capacity
        }

        fn set_energy(
            &self,
            energy: i64,
            tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
        ) -> Result<(), EnergyTransferError> {
            check_non_negative_i64(energy)?;
            if let Some((host, tx)) = tx {
                self.update_snapshots(host, tx)?;
            }
            self.stored.store(energy, Ordering::Release);
            Ok(())
        }

        fn insert_energy(
            &self,
            amount: i32,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            _automation_type: AutomationType,
        ) -> Result<i32, EnergyTransferError> {
            if amount < 0 {
                return Err(EnergyTransferError::NegativeAmount(i64::from(amount)));
            }
            let to_add = amount.min(self.needed_as_int());
            if to_add > 0 {
                self.set_energy(self.amount_as_long() + i64::from(to_add), Some((host, tx)))?;
            }
            Ok(to_add)
        }

        fn extract_energy(
            &self,
            amount: i32,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            _automation_type: AutomationType,
        ) -> Result<i32, EnergyTransferError> {
            if amount < 0 {
                return Err(EnergyTransferError::NegativeAmount(i64::from(amount)));
            }
            let available = saturated_i64_to_i32(self.amount_as_long());
            let to_remove = amount.min(available);
            if to_remove > 0 {
                self.set_energy(
                    self.amount_as_long() - i64::from(to_remove),
                    Some((host, tx)),
                )?;
            }
            Ok(to_remove)
        }
    }

    #[test]
    fn rejected_saved_energy_preserves_contents() {
        // IEnergyContainer.java:139 passes the stored long to the validating setter.
        let energy = Arc::new(TestEnergy {
            stored: AtomicI64::new(7),
            capacity: 100,
        });
        let mut input = Compound::new();
        input.insert(
            JavaString::from(serialization_constants::STORED),
            Tag::Long(-1),
        );
        energy.deserialize_tag(&input);
        assert_eq!(energy.amount_as_long(), 7);
    }

    #[test]
    fn long_energy_reads_whole_through_mod_api_and_roundtrips_nbt() {
        let energy = Arc::new(TestEnergy {
            stored: AtomicI64::new(5_000_000_000),
            capacity: i64::MAX,
        });
        assert!(!energy.is_empty());
        assert_eq!(energy.needed_as_long(), i64::MAX - 5_000_000_000);
        assert_eq!(energy.needed_as_int(), i32::MAX);

        let mut tag = Compound::new();
        energy.serialize_tag(&mut tag);
        assert_eq!(
            tag.get(&JavaString::from(serialization_constants::STORED)),
            Some(&Tag::Long(5_000_000_000))
        );

        let loaded = Arc::new(TestEnergy {
            stored: AtomicI64::new(0),
            capacity: i64::MAX,
        });
        loaded.deserialize_tag(&tag);
        assert_eq!(loaded.amount_as_long(), 5_000_000_000);

        let adapter = EnergyHandlerAdapter::external(Arc::clone(&energy));
        let mut host = FakeHost::new();
        // Reads are u64 (#7674): the stored long and the whole i64::MAX capacity come through, no u32 clamp.
        assert_eq!(adapter.amount(&mut host), 5_000_000_000);
        assert_eq!(adapter.capacity(&mut host), i64::MAX.unsigned_abs());

        host.transaction(|host, tx| -> Result<(), ()> {
            let taken = adapter.extract(host, tx, 1_000).unwrap();
            assert_eq!(taken, 1_000);
            Ok(())
        })
        .unwrap();
        assert_eq!(energy.amount_as_long(), 4_999_999_000);
    }
}
