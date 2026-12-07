// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! One transmitter block's numbers, resolved from its family and its base tier.
//!
//! Java asks the block's `AttributeTier` for a tier object (`CableTier`, `PipeTier`, `TubeTier`,
//! `ConductorTier`, `TransporterTier`) and the tier object asks `MekanismConfig` for its configured
//! capacity, transfer rate or thermal constants. The tier enums live in package A7
//! (`mekanism::tier`), whose crate sits above every content crate, so a content crate cannot import
//! them; the numbers are what a transmitter actually uses, so this module resolves the numbers from
//! `mekanism_config::TierConfig` directly, with A7's unconfigured base values as the fallback.
//! `docs/gaps/port-e6.md` records the split.
//!
//! [`BaseTier`] is the block's own tier (`AttributeSet::base_tier`), so nothing here invents a
//! second vocabulary: a block declares one base tier and the family it belongs to decides which
//! config table answers.

use mekanism_api::heat::{DEFAULT_HEAT_CAPACITY, HeatCapacitor};
use mekanism_api::tier::BaseTier;
use mekanism_config::MekanismConfig;
use mekanism_config::tier::BUCKET_VOLUME;
use mekanism_transmitters::Kind;

/// Vanilla's `SharedConstants.TICKS_PER_SECOND`, the unit a transporter tier's speed is quoted in.
pub const TICKS_PER_SECOND: i32 = 20;

/// `MekanismUtils.TICKS_PER_HALF_SECOND`: how often a transporter pulls.
pub const TICKS_PER_HALF_SECOND: i32 = 10;

/// A thermodynamic conductor's thermal constants (`ConductorTier`'s three configured values and
/// its tint).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConductorStats {
    /// `ConductorTier#getInverseConduction`.
    pub inverse_conduction: f64,
    /// `ConductorTier#getInverseConductionInsulation`.
    pub inverse_conduction_insulation: f64,
    /// `ConductorTier#getHeatCapacity`.
    pub heat_capacity: f64,
    /// `ConductorTier#getBaseColor`, the tint E10 draws the segment with.
    pub color: [f64; 4],
}

/// What one transmitter block can do, resolved from its family and its base tier.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FamilyStats {
    /// Its family, which picks the config table and the network kind.
    pub family: Kind,
    /// The block's base tier ordinal (`BaseTier::ordinal`), as the tile saves it.
    pub tier: u8,
    /// What the block's own buffer holds (`getCapacity`): joules, millibuckets of fluid or of
    /// chemical. Zero for a conductor, whose buffer is its heat capacitor, and for a transporter.
    pub capacity: i64,
    /// How much one tick of a PULL side takes in (`getTransferRate`/`getPullAmount`). Zero for a
    /// family with no per-tick limit, which is the cable; a pipeline reads the network's room
    /// instead (`UniversalCable.getAvailablePull`).
    pub pull_rate: i64,
    /// A conductor's thermal constants, `None` for every other family.
    pub conductor: Option<ConductorStats>,
    /// A transporter's travel speed: progress points per tick, 100 per block
    /// (`TransporterTier#getSpeed`).
    pub speed: i32,
}

impl FamilyStats {
    /// The `CellSpec` the network registry wants for this block
    /// (`TileEntityTransmitter.onWorldJoin` → `CellSpec`).
    pub fn cell_spec(&self) -> mekanism_transmitters::CellSpec {
        if self.family == Kind::Heat {
            mekanism_transmitters::CellSpec::conductor(self.tier)
        } else {
            mekanism_transmitters::CellSpec::buffered(
                self.family,
                self.tier,
                self.capacity,
                self.pull_rate,
            )
        }
    }
}

/// `CableTier#getBaseCapacity`, in joules per tick.
pub const fn cable_base_capacity(tier: BaseTier) -> i64 {
    match tier {
        BaseTier::Basic => 8_000,
        BaseTier::Advanced => 128_000,
        BaseTier::Elite => 1_024_000,
        BaseTier::Ultimate => 8_192_000,
        BaseTier::Creative => i64::MAX,
    }
}

/// `PipeTier#getBaseCapacity`, in millibuckets.
pub const fn pipe_base_capacity(tier: BaseTier) -> i64 {
    match tier {
        BaseTier::Basic => 2 * BUCKET_VOLUME,
        BaseTier::Advanced => 8 * BUCKET_VOLUME,
        BaseTier::Elite => 32 * BUCKET_VOLUME,
        BaseTier::Ultimate => 128 * BUCKET_VOLUME,
        BaseTier::Creative => i64::MAX,
    }
}

/// `PipeTier#getBaseTransferRate`, in millibuckets per tick.
pub const fn pipe_base_transfer_rate(tier: BaseTier) -> i32 {
    match tier {
        BaseTier::Basic => (BUCKET_VOLUME / 4) as i32,
        BaseTier::Advanced => BUCKET_VOLUME as i32,
        BaseTier::Elite => 8 * BUCKET_VOLUME as i32,
        BaseTier::Ultimate => 32 * BUCKET_VOLUME as i32,
        BaseTier::Creative => i32::MAX,
    }
}

/// `TubeTier#getBaseCapacity`, in millibuckets.
pub const fn tube_base_capacity(tier: BaseTier) -> i64 {
    match tier {
        BaseTier::Basic => 4 * BUCKET_VOLUME,
        BaseTier::Advanced => 16 * BUCKET_VOLUME,
        BaseTier::Elite => 256 * BUCKET_VOLUME,
        BaseTier::Ultimate => 1_024 * BUCKET_VOLUME,
        BaseTier::Creative => i64::MAX,
    }
}

/// `TubeTier#getBaseTransferRate`, in millibuckets per tick.
pub const fn tube_base_transfer_rate(tier: BaseTier) -> i32 {
    match tier {
        BaseTier::Basic => 750,
        BaseTier::Advanced => 2 * BUCKET_VOLUME as i32,
        BaseTier::Elite => 64 * BUCKET_VOLUME as i32,
        BaseTier::Ultimate => 256 * BUCKET_VOLUME as i32,
        BaseTier::Creative => i32::MAX,
    }
}

/// `ConductorTier#getBaseConduction`, the same for every tier.
pub const CONDUCTOR_BASE_CONDUCTION: f64 = 5.0;

/// `ConductorTier#getBaseConductionInsulation`.
pub const fn conductor_base_insulation(tier: BaseTier) -> f64 {
    match tier {
        BaseTier::Basic => 10.0,
        BaseTier::Advanced => 400.0,
        BaseTier::Elite => 8_000.0,
        BaseTier::Ultimate => 100_000.0,
        BaseTier::Creative => 100_000.0,
    }
}

/// `ConductorTier#getBaseColor` (`Color.rgbad(0.2, 0.2, 0.2, 1)`), the same for every tier.
pub const CONDUCTOR_BASE_COLOR: [f64; 4] = [0.2, 0.2, 0.2, 1.0];

/// `TransporterTier#getBasePull`: items pulled per half-second.
pub const fn transporter_base_pull(tier: BaseTier) -> i32 {
    match tier {
        BaseTier::Basic => 1,
        BaseTier::Advanced => 16,
        BaseTier::Elite => 32,
        BaseTier::Ultimate => 64,
        BaseTier::Creative => 64,
    }
}

/// `TransporterTier#getBaseSpeed`: progress points per tick.
pub const fn transporter_base_speed(tier: BaseTier) -> i32 {
    match tier {
        BaseTier::Basic => 5,
        BaseTier::Advanced => 10,
        BaseTier::Elite => 20,
        BaseTier::Ultimate => 50,
        BaseTier::Creative => 50,
    }
}

/// The numbers of `family`'s transmitter at `tier`, read from the live tier config with the
/// unconfigured base values as the fallback (each `*Tier` enum's own `getBase*` pair).
pub fn spec_for(family: Kind, tier: BaseTier) -> FamilyStats {
    let tiers = MekanismConfig::tiers();
    match family {
        Kind::Energy => FamilyStats {
            family,
            tier: tier.ordinal() as u8,
            capacity: tiers
                .cable(tier)
                .map_or_else(|| cable_base_capacity(tier), |c| c.get_or_default()),
            // `UniversalCable.getAvailablePull` is the container's room, not a per-tick rate.
            pull_rate: 0,
            conductor: None,
            speed: 0,
        },
        Kind::Fluid => FamilyStats {
            family,
            tier: tier.ordinal() as u8,
            capacity: tiers
                .pipe(tier)
                .map_or_else(|| pipe_base_capacity(tier), |p| p.capacity.get_or_default()),
            pull_rate: i64::from(tiers.pipe(tier).map_or_else(
                || pipe_base_transfer_rate(tier),
                |p| p.pull_amount.get_or_default(),
            )),
            conductor: None,
            speed: 0,
        },
        Kind::Chemical => FamilyStats {
            family,
            tier: tier.ordinal() as u8,
            capacity: tiers
                .tube(tier)
                .map_or_else(|| tube_base_capacity(tier), |t| t.capacity.get_or_default()),
            pull_rate: i64::from(tiers.tube(tier).map_or_else(
                || tube_base_transfer_rate(tier),
                |t| t.pull_amount.get_or_default(),
            )),
            conductor: None,
            speed: 0,
        },
        Kind::Heat => {
            let conductor = tiers.conductor(tier);
            FamilyStats {
                family,
                tier: tier.ordinal() as u8,
                // A conductor's buffer is its heat capacitor, which is not `capacity` here.
                capacity: 0,
                pull_rate: 0,
                conductor: Some(ConductorStats {
                    inverse_conduction: conductor.map_or(CONDUCTOR_BASE_CONDUCTION, |c| {
                        c.inverse_conduction.get_or_default()
                    }),
                    inverse_conduction_insulation: conductor.map_or_else(
                        || conductor_base_insulation(tier),
                        |c| c.insulation.get_or_default(),
                    ),
                    heat_capacity: conductor
                        .map_or(DEFAULT_HEAT_CAPACITY, |c| c.heat_capacity.get_or_default()),
                    color: CONDUCTOR_BASE_COLOR,
                }),
                speed: 0,
            }
        }
        Kind::Item => FamilyStats {
            family,
            tier: tier.ordinal() as u8,
            capacity: 0,
            pull_rate: i64::from(tiers.transporter(tier).map_or_else(
                || transporter_base_pull(tier),
                |t| t.pull_amount.get_or_default(),
            )),
            conductor: None,
            speed: tiers.transporter(tier).map_or_else(
                || transporter_base_speed(tier),
                |t| t.speed.get_or_default(),
            ),
        },
    }
}

/// A conductor's heat capacitor capacity as the network's own buffer figure: the tier's
/// `getHeatCapacity()` is the capacitor's heat capacity, and [`HeatCapacitor`] is what a
/// conductor's cell lends the network (package E5 keeps `Box<dyn TileHeatHandler>`).
///
/// Kept here so [`spec_for`] and the tile agree on the number the tooltip shows.
pub fn conductor_heat_capacity(stats: &FamilyStats) -> f64 {
    stats.conductor.map_or(0.0, |c| c.heat_capacity)
}

/// Whether `HeatCapacitor` is the type the network's heat step drives, re-exported so a caller of
/// [`conductor_heat_capacity`] need not import the API's heat module.
pub type ConductorCapacitor = dyn HeatCapacitor;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cable_capacities_are_mekanisms_configured_ones() {
        // `CableTier` base capacities (`CableTier.java`), the values in a fresh config.
        assert_eq!(cable_base_capacity(BaseTier::Basic), 8_000);
        assert_eq!(cable_base_capacity(BaseTier::Advanced), 128_000);
        assert_eq!(cable_base_capacity(BaseTier::Elite), 1_024_000);
        assert_eq!(cable_base_capacity(BaseTier::Ultimate), 8_192_000);
        for tier in [
            BaseTier::Basic,
            BaseTier::Advanced,
            BaseTier::Elite,
            BaseTier::Ultimate,
        ] {
            let stats = spec_for(Kind::Energy, tier);
            assert_eq!(stats.capacity, cable_base_capacity(tier), "{tier:?}");
            assert_eq!(stats.pull_rate, 0, "a cable pulls what fits");
            assert_eq!(stats.tier as usize, tier.ordinal());
        }
    }

    #[test]
    fn pipe_and_tube_rates_are_mekanisms_configured_ones() {
        // `PipeTier`: 2/8/32/128 buckets and 250/1000/8000/32000 mB a tick.
        assert_eq!(pipe_base_capacity(BaseTier::Basic), 2_000);
        assert_eq!(pipe_base_transfer_rate(BaseTier::Basic), 250);
        assert_eq!(pipe_base_transfer_rate(BaseTier::Elite), 8_000);
        // `TubeTier`: 4/16/256/1024 buckets and 750/2000/64000/256000 mB a tick.
        assert_eq!(tube_base_capacity(BaseTier::Basic), 4_000);
        assert_eq!(tube_base_transfer_rate(BaseTier::Basic), 750);
        assert_eq!(tube_base_transfer_rate(BaseTier::Ultimate), 256_000);
        let pipe = spec_for(Kind::Fluid, BaseTier::Elite);
        assert_eq!((pipe.capacity, pipe.pull_rate), (32_000, 8_000));
        let tube = spec_for(Kind::Chemical, BaseTier::Advanced);
        assert_eq!((tube.capacity, tube.pull_rate), (16_000, 2_000));
    }

    #[test]
    fn a_conductor_carries_its_thermal_constants_and_no_buffer() {
        let basic = spec_for(Kind::Heat, BaseTier::Basic);
        let conductor = basic.conductor.expect("a conductor's constants");
        assert_eq!(conductor.inverse_conduction, 5.0);
        assert_eq!(conductor.inverse_conduction_insulation, 10.0);
        assert_eq!(conductor.heat_capacity, DEFAULT_HEAT_CAPACITY);
        assert_eq!(conductor.color, CONDUCTOR_BASE_COLOR);
        assert_eq!(basic.capacity, 0);
        assert_eq!(basic.pull_rate, 0);
        assert_eq!(
            spec_for(Kind::Heat, BaseTier::Elite)
                .conductor
                .expect("constants")
                .inverse_conduction_insulation,
            8_000.0
        );
        assert_eq!(conductor_heat_capacity(&basic), DEFAULT_HEAT_CAPACITY);
    }

    #[test]
    fn a_transporter_carries_its_pull_and_speed() {
        // `TransporterTier`: pull 1/16/32/64 and speed 5/10/20/50.
        let basic = spec_for(Kind::Item, BaseTier::Basic);
        assert_eq!((basic.pull_rate, basic.speed), (1, 5));
        let ultimate = spec_for(Kind::Item, BaseTier::Ultimate);
        assert_eq!((ultimate.pull_rate, ultimate.speed), (64, 50));
    }

    #[test]
    fn the_cell_spec_is_the_familys_buffer_and_rate() {
        let spec = spec_for(Kind::Fluid, BaseTier::Advanced).cell_spec();
        assert_eq!(spec.kind, Kind::Fluid);
        assert_eq!(spec.capacity, 8_000);
        assert_eq!(spec.pull_rate, 1_000);
        let conductor = spec_for(Kind::Heat, BaseTier::Advanced).cell_spec();
        assert_eq!(conductor.capacity, 0, "a conductor's share is its heat");
        assert_eq!(conductor.kind, Kind::Heat);
    }
}
