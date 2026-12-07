// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

/// Trait for enums that support wrapping increment, decrement, and filtered stepping.
pub trait IncrementalEnum: Copy + Eq + Sized {
    /// Total number of variants in the enum.
    fn value_count() -> usize;

    /// Returns the variant at `index` (clamped/defaulted by implementor on out-of-bounds).
    fn by_index(index: usize) -> Self;

    /// Zero-based ordinal of this variant.
    fn ordinal(self) -> usize;

    /// Returns the variant at `index`, wrapping negative and out-of-range indices via Euclidean modulo.
    fn by_index_wrapping(index: isize) -> Self {
        let count = Self::value_count() as isize;
        debug_assert!(count > 0);
        Self::by_index(index.rem_euclid(count) as usize)
    }

    /// Returns the next variant matching `is_valid`, or `self` if no other variant matches.
    fn next_matching(self, mut is_valid: impl FnMut(Self) -> bool) -> Self {
        let mut next = Self::by_index_wrapping(self.ordinal() as isize + 1);
        while !is_valid(next) {
            if next == self {
                return next;
            }
            next = Self::by_index_wrapping(next.ordinal() as isize + 1);
        }
        next
    }

    /// Returns the previous variant matching `is_valid`, or `self` if no other variant matches.
    fn previous_matching(self, mut is_valid: impl FnMut(Self) -> bool) -> Self {
        let mut prev = Self::by_index_wrapping(self.ordinal() as isize - 1);
        while !is_valid(prev) {
            if prev == self {
                return prev;
            }
            prev = Self::by_index_wrapping(prev.ordinal() as isize - 1);
        }
        prev
    }

    /// Returns the next variant, wrapping around to the start.
    fn next(self) -> Self {
        self.next_matching(|_| true)
    }

    /// Returns the previous variant, wrapping around to the end.
    fn previous(self) -> Self {
        self.previous_matching(|_| true)
    }

    /// Returns the variant offset by `shift` (wrapping). Assumes all variants are valid.
    fn adjust(self, shift: isize) -> Self {
        if shift == 0 {
            self
        } else {
            Self::by_index_wrapping(self.ordinal() as isize + shift)
        }
    }

    /// Steps by `shift` valid elements matching `is_valid`.
    fn adjust_matching(self, mut shift: isize, mut is_valid: impl FnMut(Self) -> bool) -> Self {
        let mut result = self;
        while shift < 0 {
            shift += 1;
            result = result.previous_matching(&mut is_valid);
        }
        while shift > 0 {
            shift -= 1;
            result = result.next_matching(&mut is_valid);
        }
        result
    }
}

/// Extension of [`IncrementalEnum`] whose variants can be dynamically disabled.
pub trait DisableableEnum: IncrementalEnum {
    /// Returns `true` if this variant is currently enabled.
    fn is_enabled(self) -> bool;

    /// Returns the next enabled variant, or `self` if none are enabled.
    fn next_enabled(self) -> Self {
        self.next_matching(Self::is_enabled)
    }

    /// Returns the next enabled variant that also satisfies `is_valid`.
    fn next_enabled_matching(self, mut is_valid: impl FnMut(Self) -> bool) -> Self {
        self.next_matching(|e| e.is_enabled() && is_valid(e))
    }

    /// Returns the previous enabled variant, or `self` if none are enabled.
    fn previous_enabled(self) -> Self {
        self.previous_matching(Self::is_enabled)
    }

    /// Returns the previous enabled variant that also satisfies `is_valid`.
    fn previous_enabled_matching(self, mut is_valid: impl FnMut(Self) -> bool) -> Self {
        self.previous_matching(|e| e.is_enabled() && is_valid(e))
    }

    /// Steps by `shift` enabled variants.
    fn adjust_enabled(self, shift: isize) -> Self {
        self.adjust_matching(shift, Self::is_enabled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[repr(usize)]
    enum Sample {
        A = 0,
        B = 1,
        C = 2,
        D = 3,
    }

    impl IncrementalEnum for Sample {
        fn value_count() -> usize {
            4
        }

        fn by_index(index: usize) -> Self {
            match index {
                0 => Self::A,
                1 => Self::B,
                2 => Self::C,
                3 => Self::D,
                _ => Self::A,
            }
        }

        fn ordinal(self) -> usize {
            self as usize
        }
    }

    impl DisableableEnum for Sample {
        fn is_enabled(self) -> bool {
            !matches!(self, Self::B | Self::D)
        }
    }

    #[test]
    fn incremental_wrapping_and_filtering() {
        assert_eq!(Sample::D.next(), Sample::A);
        assert_eq!(Sample::A.previous(), Sample::D);
        assert_eq!(Sample::A.adjust(-1), Sample::D);
        assert_eq!(Sample::A.adjust(5), Sample::B);
        assert_eq!(Sample::B.adjust(0), Sample::B);
        assert_eq!(Sample::A.next_matching(|_| false), Sample::A);
        assert_eq!(Sample::A.previous_matching(|_| false), Sample::A);
    }

    #[test]
    fn disableable_skips_disabled_variants() {
        assert_eq!(Sample::A.next_enabled(), Sample::C);
        assert_eq!(Sample::C.next_enabled(), Sample::A);
        assert_eq!(Sample::A.previous_enabled(), Sample::C);
        assert_eq!(Sample::B.adjust_enabled(1), Sample::C);
        assert_eq!(Sample::B.adjust_enabled(-1), Sample::A);
        assert_eq!(
            Sample::A.next_enabled_matching(|s| s == Sample::A),
            Sample::A
        );
    }
}
