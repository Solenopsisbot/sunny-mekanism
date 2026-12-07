// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Statistical and angle-wrapping helpers (`mekanism.common.util.StatUtils`).

use std::f64::consts::E;
use std::sync::{Arc, Mutex};

use mekanism_config::{MekanismConfig, UsageConfig};
use mod_api::{LegacyRandomSource, RandomSource};

/// The stream behind Java's static `StatUtils.rand`. A clone draws from the same sequence.
#[derive(Clone)]
pub struct StatRandom(Arc<Mutex<LegacyRandomSource>>);

impl StatRandom {
    /// An independently seeded Java legacy sequence, for replay.
    pub fn seeded(seed: i64) -> Self {
        Self(Arc::new(Mutex::new(LegacyRandomSource::new(seed))))
    }

    /// Read the world-restart setting at machine construction. All statistical machines share
    /// one sequence. A failed OS seed refuses construction and a later attempt can retry it.
    pub fn configured() -> Result<Option<Self>, StatSeedError> {
        static STREAM: Mutex<Option<StatRandom>> = Mutex::new(None);
        Self::for_config(MekanismConfig::usage(), &STREAM, getrandom::getrandom)
    }

    fn for_config(
        config: &UsageConfig,
        shared: &Mutex<Option<Self>>,
        fill_seed: impl FnOnce(&mut [u8]) -> Result<(), getrandom::Error>,
    ) -> Result<Option<Self>, StatSeedError> {
        if !config.randomized_consumption.get() {
            return Ok(None);
        }
        let mut shared = shared.lock().expect("StatUtils stream initialization");
        if let Some(stream) = shared.as_ref() {
            return Ok(Some(stream.clone()));
        }
        let mut seed = [0; 8];
        fill_seed(&mut seed).map_err(StatSeedError)?;
        let stream = Self::seeded(i64::from_ne_bytes(seed));
        *shared = Some(stream.clone());
        Ok(Some(stream))
    }

    /// One `nextDouble` from the shared stream at the cached recipe's usage decision.
    pub fn sample(&self, mean: f64) -> i32 {
        inverse_poisson(mean, || {
            self.0.lock().expect("StatUtils random").next_double()
        })
    }
}

/// The operating system could not seed the shared chemical consumption stream.
#[derive(Debug)]
pub struct StatSeedError(getrandom::Error);

impl std::fmt::Display for StatSeedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "cannot seed Mekanism chemical consumption: {}", self.0)
    }
}

impl std::error::Error for StatSeedError {}

/// `1 / sqrt(2 * pi)`, used in Stirling's approximation for [`inverse_poisson`].
pub const STIRLING_COEFF: f64 = 0.398_942_280_401_432_7; // 1 / sqrt(2 * PI)

/// Samples an integer from Mekanism's Stirling-approximated inverse Poisson distribution
/// (`StatUtils.inversePoisson`), taking a uniform `sample` in `[0.0, 1.0)`.
pub fn inverse_poisson_with_sample(mean: f64, sample: f64) -> i32 {
    let r = sample * mod_api::java_math::exp(mean);
    let mut m: i32 = 0;
    let mut p = 1.0_f64;
    let stirling_value = mean * E;
    let m_bound = 3.0 * mean.ceil();
    while p < r && f64::from(m) < m_bound {
        m += 1;
        let mf = f64::from(m);
        p += STIRLING_COEFF / mf.sqrt() * mod_api::java_math::pow(stirling_value / mf, mf);
    }
    m
}

/// Samples from [`inverse_poisson_with_sample`] using the supplied `[0.0, 1.0)` random source.
pub fn inverse_poisson(mean: f64, next_double: impl FnOnce() -> f64) -> i32 {
    inverse_poisson_with_sample(mean, next_double())
}

/// Minimum of a non-empty slice of `f64` values (`StatUtils.min`), following Java `Math.min`
/// semantics (propagates `NaN`). Returns `None` if `vals` is empty.
pub fn min_f64(vals: &[f64]) -> Option<f64> {
    let (&first, rest) = vals.split_first()?;
    Some(rest.iter().copied().fold(first, java_min_f64))
}

/// Maximum of a non-empty slice of `f64` values (`StatUtils.max`), following Java `Math.max`
/// semantics (propagates `NaN`). Returns `None` if `vals` is empty.
pub fn max_f64(vals: &[f64]) -> Option<f64> {
    let (&first, rest) = vals.split_first()?;
    Some(rest.iter().copied().fold(first, java_max_f64))
}

#[inline]
fn java_min_f64(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a == 0.0 && b == 0.0 {
        if a.is_sign_negative() { a } else { b }
    } else if a < b {
        a
    } else {
        b
    }
}

#[inline]
fn java_max_f64(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a == 0.0 && b == 0.0 {
        if a.is_sign_positive() { a } else { b }
    } else if a > b {
        a
    } else {
        b
    }
}

/// Wraps an angle in degrees into `[0.0, 360.0)` (`StatUtils.wrapDegrees`).
///
/// Unlike vanilla's `Mth.wrapDegrees` (`[-180, 180)`), Mekanism's helper wraps into `[0, 360)`.
pub fn wrap_degrees(mut angle: f32) -> f32 {
    angle %= 360.0;
    if angle < 0.0 {
        angle += 360.0;
    }
    angle
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_usage_config_selects_one_shared_stream_and_retries_a_failed_seed() {
        let config = UsageConfig::new();
        let shared = Mutex::new(None);
        // UsageConfig.java:113–115 defaults to true. An unavailable seed cannot start a stream.
        assert!(
            StatRandom::for_config(&config, &shared, |_| Err(getrandom::Error::UNEXPECTED))
                .is_err()
        );
        config.randomized_consumption.set(false);
        assert!(
            StatRandom::for_config(&config, &shared, |_| panic!(
                "constant use requested entropy"
            ))
            .unwrap()
            .is_none()
        );
        config.randomized_consumption.set(true);
        let first = StatRandom::for_config(&config, &shared, |bytes| {
            bytes.copy_from_slice(&402_i64.to_ne_bytes());
            Ok(())
        })
        .unwrap()
        .unwrap();
        let second = StatRandom::for_config(&config, &shared, |_| panic!("reseeded StatUtils"))
            .unwrap()
            .unwrap();
        // StatUtils.java:14–24 with Java Legacy seed 402, mean 1.
        assert_eq!(
            [first.sample(1.0), second.sample(1.0), first.sample(1.0)],
            [2, 0, 1]
        );
    }

    #[test]
    fn wrap_degrees_normalizes_to_0_360() {
        assert_eq!(wrap_degrees(0.0), 0.0);
        assert_eq!(wrap_degrees(360.0), 0.0);
        assert_eq!(wrap_degrees(450.0), 90.0);
        assert_eq!(wrap_degrees(-90.0), 270.0);
        assert_eq!(wrap_degrees(-720.0), 0.0);
        assert_eq!(wrap_degrees(-1.5), 358.5);
    }

    #[test]
    fn min_and_max_handle_slices_and_nan() {
        assert_eq!(min_f64(&[]), None);
        assert_eq!(max_f64(&[]), None);
        assert_eq!(min_f64(&[3.0, -1.5, 2.0]), Some(-1.5));
        assert_eq!(max_f64(&[3.0, -1.5, 2.0]), Some(3.0));
        assert!(min_f64(&[1.0, f64::NAN, 2.0]).unwrap().is_nan());
        assert!(max_f64(&[1.0, f64::NAN, 2.0]).unwrap().is_nan());
    }

    #[test]
    fn inverse_poisson_bounds_and_monotonicity() {
        // sample = 0.0 -> r = 0 -> p = 1 >= 0 -> m = 0
        assert_eq!(inverse_poisson_with_sample(5.0, 0.0), 0);
        // mean = 0 -> m_bound = 0 -> m = 0
        assert_eq!(inverse_poisson_with_sample(0.0, 0.99), 0);
        // mean = 4.0, sample = 0.999999 -> caps at 3 * ceil(4.0) = 12
        let high = inverse_poisson_with_sample(4.0, 0.999_999);
        assert!(high <= 12);
        let mid = inverse_poisson_with_sample(4.0, 0.5);
        assert!(mid >= 1 && mid <= high);
    }
}
