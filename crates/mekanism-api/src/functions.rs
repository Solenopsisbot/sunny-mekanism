// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Constant predicates and suppliers (`mekanism.api.functions.ConstantPredicates`).
//!
//! Java primitive functional interfaces (`ByteSupplier`, `FloatSupplier`, `ShortSupplier`,
//! `CharPredicate`, `CharUnaryOperator`, `IntObjectToIntFunction`, `ToFloatFunction`,
//! `TriConsumer`) are replaced by standard Rust `Fn`/`FnMut` closures.

use crate::AutomationType;

/// Returns `true` for any single input.
pub const fn always_true<T>(_: &T) -> bool {
    true
}

/// Returns `false` for any single input.
pub const fn always_false<T>(_: &T) -> bool {
    false
}

/// Returns `true` for any pair of inputs.
pub const fn always_true_bi<T, U>(_: &T, _: &U) -> bool {
    true
}

/// Returns `false` for any pair of inputs.
pub const fn always_false_bi<T, U>(_: &T, _: &U) -> bool {
    false
}

/// Returns `true` only when `automation_type` is [`AutomationType::Internal`].
pub const fn internal_only<T>(_: &T, automation_type: AutomationType) -> bool {
    automation_type.is_internal()
}

/// Returns `true` when `automation_type` is not [`AutomationType::External`].
pub const fn not_external<T>(_: &T, automation_type: AutomationType) -> bool {
    !automation_type.is_external()
}

/// Returns `true` only when `automation_type` is [`AutomationType::Manual`].
pub const fn manual_only<T>(_: &T, automation_type: AutomationType) -> bool {
    automation_type.is_manual()
}

/// Constant `0i32` supplier.
pub const fn zero_i32() -> i32 {
    0
}

/// Constant `0i64` supplier.
pub const fn zero_i64() -> i64 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automation_predicates() {
        assert!(internal_only(&(), AutomationType::Internal));
        assert!(!internal_only(&(), AutomationType::External));
        assert!(!internal_only(&(), AutomationType::Manual));

        assert!(not_external(&(), AutomationType::Internal));
        assert!(not_external(&(), AutomationType::Manual));
        assert!(!not_external(&(), AutomationType::External));

        assert!(manual_only(&(), AutomationType::Manual));
        assert!(!manual_only(&(), AutomationType::Internal));
        assert!(!manual_only(&(), AutomationType::External));
    }
}
