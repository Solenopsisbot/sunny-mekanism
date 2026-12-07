// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The numbers an induction cell and an induction provider carry.
//!
//! Java asks the block's `AttributeTier` for an `InductionCellTier`/`InductionProviderTier`, and
//! the tier asks `MekanismConfig` for its configured storage or output
//! (`InductionCellTier#getMaxEnergy`, `InductionProviderTier#getOutput`). The tier enums live in
//! package A7 (`mekanism::tier`), whose crate sits above every content crate, so this module
//! resolves the numbers from `mekanism_config::TierConfig` directly and keeps A7's unconfigured base
//! values as the fallback — the same split package E6's `tier` module uses for the transmitters
//! (`docs/gaps/port-e6.md`).
//!
//! The values, from `config/tier/InductionCellTier` and `…ProviderTier`:
//!
//! | Tier | Cell storage (J) | Provider output (J/t) |
//! |---|---:|---:|
//! | Basic | 8 000 000 000 | 256 000 |
//! | Advanced | 64 000 000 000 | 2 048 000 |
//! | Elite | 512 000 000 000 | 16 384 000 |
//! | Ultimate | 4 000 000 000 000 | 131 072 000 |

use mekanism_api::tier::BaseTier;
use mekanism_config::MekanismConfig;
use mekanism_config::tier::{INDUCTION_CELL_DEFAULTS, INDUCTION_PROVIDER_DEFAULTS};

/// One induction cell's storage in joules (`InductionCellTier#getMaxEnergy`).
pub fn cell_capacity(tier: BaseTier) -> i64 {
    configured(
        MekanismConfig::tiers().induction_cell(tier),
        tier,
        &INDUCTION_CELL_DEFAULTS,
    )
}

/// One induction provider's transfer rate in joules per tick
/// (`InductionProviderTier#getOutput`).
pub fn provider_output(tier: BaseTier) -> i64 {
    configured(
        MekanismConfig::tiers().induction_provider(tier),
        tier,
        &INDUCTION_PROVIDER_DEFAULTS,
    )
}

/// The configured value for `tier`, or the base default when the config has no such tier.
fn configured(
    value: Option<&mekanism_config::value::CachedLongValue>,
    tier: BaseTier,
    defaults: &[(BaseTier, i64); 4],
) -> i64 {
    match value {
        Some(value) => value.get(),
        None => defaults
            .iter()
            .find(|(known, _)| *known == tier)
            .map_or(0, |(_, value)| *value),
    }
}
