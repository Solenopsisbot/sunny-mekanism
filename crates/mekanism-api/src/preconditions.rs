// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Precondition checks useful for implementing Mekanism handlers.

use std::fmt;

/// Error returned when a Mekanism handler precondition fails.
#[derive(Clone, Debug, PartialEq)]
pub enum PreconditionError {
    /// A signed integer value was negative.
    NegativeI64(i64),
    /// A floating-point value was negative.
    NegativeF64(f64),
    /// A heat capacity value was less than `1.0`.
    InvalidHeatCapacity(f64),
}

impl fmt::Display for PreconditionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NegativeI64(v) => write!(f, "Expected value to be non-negative: {v}"),
            Self::NegativeF64(v) => write!(f, "Expected value to be non-negative: {v}"),
            Self::InvalidHeatCapacity(v) => {
                write!(f, "Expected heat capacity to be at least one: {v}")
            }
        }
    }
}

impl std::error::Error for PreconditionError {}

/// Ensures `value >= 0`, returning [`PreconditionError::NegativeI64`] otherwise.
pub fn check_non_negative_i64(value: i64) -> Result<i64, PreconditionError> {
    if value < 0 {
        Err(PreconditionError::NegativeI64(value))
    } else {
        Ok(value)
    }
}

/// Ensures `value >= 0.0` (matching Java's `value < 0` check), returning [`PreconditionError::NegativeF64`] otherwise.
pub fn check_non_negative_f64(value: f64) -> Result<f64, PreconditionError> {
    if value < 0.0 {
        Err(PreconditionError::NegativeF64(value))
    } else {
        Ok(value)
    }
}

/// Ensures `value >= 1.0` (matching Java's `value < 1` check), returning [`PreconditionError::InvalidHeatCapacity`] otherwise.
pub fn check_heat_capacity(value: f64) -> Result<f64, PreconditionError> {
    if value < 1.0 {
        Err(PreconditionError::InvalidHeatCapacity(value))
    } else {
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_negative_checks() {
        assert_eq!(check_non_negative_i64(0), Ok(0));
        assert_eq!(check_non_negative_i64(42), Ok(42));
        assert_eq!(
            check_non_negative_i64(-1).unwrap_err().to_string(),
            "Expected value to be non-negative: -1"
        );

        assert_eq!(check_non_negative_f64(0.0), Ok(0.0));
        assert_eq!(check_non_negative_f64(-0.0), Ok(-0.0));
        assert!(check_non_negative_f64(-0.1).is_err());
    }

    #[test]
    fn heat_capacity_check() {
        assert_eq!(check_heat_capacity(1.0), Ok(1.0));
        assert_eq!(check_heat_capacity(100.0), Ok(100.0));
        assert_eq!(
            check_heat_capacity(0.5).unwrap_err().to_string(),
            "Expected heat capacity to be at least one: 0.5"
        );
    }
}
