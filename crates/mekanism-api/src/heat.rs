// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Heat transfer constants, capability key, heat capacitors, and serialization
//! (`mekanism.api.heat`).

use crate::preconditions::{PreconditionError, check_heat_capacity, check_non_negative_f64};
use crate::serialization_constants;
use mod_api::{
    BlockPos, CapabilityKey, Compound, Host, HostTransaction, InvalidTransactionContext,
    JavaString, LevelRef, ServerHost, Tag, TransactionContext, TransactionError,
};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Block capability key for [`HeatHandler`] (`mekanism:heat`).
pub const HEAT: CapabilityKey<dyn HeatHandler> = CapabilityKey::new("mekanism:heat");

/// Default atmospheric temperature in Kelvin (`HeatAPI.AMBIENT_TEMP`).
pub const AMBIENT_TEMP: f64 = 300.0;
/// Inverse heat transfer coefficient for air (`HeatAPI.AIR_INVERSE_COEFFICIENT`).
pub const AIR_INVERSE_COEFFICIENT: f64 = 10_000.0;
/// Default heat capacity (`HeatAPI.DEFAULT_HEAT_CAPACITY`).
pub const DEFAULT_HEAT_CAPACITY: f64 = 1.0;
/// Default inverse conduction coefficient (`HeatAPI.DEFAULT_INVERSE_CONDUCTION`).
pub const DEFAULT_INVERSE_CONDUCTION: f64 = 1.0;
/// Default inverse insulation coefficient (`HeatAPI.DEFAULT_INVERSE_INSULATION`).
pub const DEFAULT_INVERSE_INSULATION: f64 = 0.0;
/// Threshold below which heat changes are ignored (`HeatAPI.EPSILON`, from `Constants.EPSILON = 1.0E-5F`).
pub const EPSILON: f64 = 1.0e-5_f32 as f64;

/// Computes atmospheric temperature in Kelvin from a biome's temperature modifier (`HeatAPI#getAmbientTemp(double)`).
///
/// The baseline `0.8` (plains) maps to [`AMBIENT_TEMP`] (`300.0` K). `biome_temp` is clamped to
/// `[-5.0, 5.0]` so extreme modded biomes never drop below absolute zero.
pub fn ambient_temp_from_biome_temp(biome_temp: f64) -> f64 {
    let clamped = biome_temp.clamp(-5.0, 5.0);
    AMBIENT_TEMP + 25.0 * (clamped - 0.8)
}

/// Computes atmospheric temperature at `pos` in `level` (`HeatAPI#getAmbientTemp(LevelReader, BlockPos)`).
///
/// Returns [`AMBIENT_TEMP`] when `level` is `None` or the biome/properties cannot be read.
///
/// Note: Sunrise's `LevelRef::biome_properties` currently returns the biome's base temperature
/// rather than vanilla's altitude-adjusted `Biome.getTemperature(BlockPos, int seaLevel)`; see
/// `docs/gaps/port-a2.md`.
pub fn ambient_temp_at(host: &dyn Host, level: Option<LevelRef>, pos: BlockPos) -> f64 {
    let Some(level) = level else {
        return AMBIENT_TEMP;
    };
    let Some(biome) = level.biome_at(host, [pos.x, pos.y, pos.z]) else {
        return AMBIENT_TEMP;
    };
    let Some(props) = level.biome_properties(host, &biome) else {
        return AMBIENT_TEMP;
    };
    ambient_temp_from_biome_temp(f64::from(props.temperature))
}

/// Summary of heat transferred during a simulation step (`HeatAPI.HeatTransfer`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HeatTransfer {
    /// Heat transferred to/from adjacent heat handlers.
    pub adjacent_transfer: f64,
    /// Heat dissipated to/from the surrounding environment.
    pub environment_transfer: f64,
}

impl HeatTransfer {
    /// Creates a new [`HeatTransfer`] record.
    pub const fn new(adjacent_transfer: f64, environment_transfer: f64) -> Self {
        Self {
            adjacent_transfer,
            environment_transfer,
        }
    }
}

/// Error returned by [`HeatCapacitor`] mutation or [`CapacitorState`] construction.
#[derive(Clone, Debug, PartialEq)]
pub enum HeatError {
    /// Heat or heat-capacity precondition failed.
    Precondition(PreconditionError),
    /// Transaction context was invalid or unavailable.
    InvalidTransaction,
}

impl fmt::Display for HeatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Precondition(err) => err.fmt(f),
            Self::InvalidTransaction => f.write_str("invalid transaction context"),
        }
    }
}

impl std::error::Error for HeatError {}

impl From<PreconditionError> for HeatError {
    fn from(err: PreconditionError) -> Self {
        Self::Precondition(err)
    }
}

impl From<InvalidTransactionContext> for HeatError {
    fn from(_: InvalidTransactionContext) -> Self {
        Self::InvalidTransaction
    }
}

/// Capability interface for blocks/tiles participating in heat transfer (`mekanism.api.heat.IHeatHandler`).
pub trait HeatHandler: Send + Sync {
    /// Temperature in Kelvin (always `>= 0.0`).
    fn temperature(&self, host: &mut dyn ServerHost) -> f64;

    /// Inverse conduction coefficient (`>= 1.0`). Larger values restrict heat flow.
    fn inverse_conduction(&self, host: &mut dyn ServerHost) -> f64;

    /// Heat capacity (`>= 1.0`, specific heat × mass).
    fn heat_capacity(&self, host: &mut dyn ServerHost) -> f64;

    /// Applies a heat delta (positive or negative) inside `tx`.
    fn handle_heat(
        &self,
        host: &mut dyn ServerHost,
        transfer: f64,
        tx: &TransactionContext,
    ) -> Result<(), InvalidTransactionContext>;
}

/// Serialized state of a [`HeatCapacitor`] (`IHeatCapacitor.CapacitorState`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CapacitorState {
    heat: f64,
    heat_capacity: f64,
}

impl CapacitorState {
    /// Creates a validated capacitor state (`heat >= 0.0`, `heat_capacity >= 1.0`).
    pub fn new(heat: f64, heat_capacity: f64) -> Result<Self, PreconditionError> {
        check_non_negative_f64(heat)?;
        check_heat_capacity(heat_capacity)?;
        Ok(Self {
            heat,
            heat_capacity,
        })
    }

    /// Stored heat (`>= 0.0`).
    pub const fn heat(self) -> f64 {
        self.heat
    }

    /// Heat capacity (`>= 1.0`).
    pub const fn heat_capacity(self) -> f64 {
        self.heat_capacity
    }

    /// Encodes as `{ "heat": <double>, "heat_capacity": <double> }`.
    pub fn to_tag(self) -> Tag {
        Tag::compound([
            (
                serialization_constants::HEAT_STORED,
                Tag::Double(self.heat.to_bits()),
            ),
            (
                serialization_constants::HEAT_CAPACITY,
                Tag::Double(self.heat_capacity.to_bits()),
            ),
        ])
    }

    /// Decodes from `{ "heat": ..., "heat_capacity": ... }`, defaulting `heat` to `0.0` and
    /// `heat_capacity` to `1.0` (matching `CapacitorState.CODEC`).
    pub fn from_tag(tag: &Tag) -> Option<Self> {
        let Tag::Compound(_) = tag else {
            return None;
        };
        let heat = match tag.get(serialization_constants::HEAT_STORED) {
            Some(v) => tag_as_f64(v)?,
            None => 0.0,
        };
        let heat_capacity = match tag.get(serialization_constants::HEAT_CAPACITY) {
            Some(v) => tag_as_f64(v)?,
            None => 1.0,
        };
        Self::new(heat, heat_capacity).ok()
    }
}

impl Default for CapacitorState {
    fn default() -> Self {
        Self {
            heat: 0.0,
            heat_capacity: DEFAULT_HEAT_CAPACITY,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct RawCapacitorState {
    #[serde(default, rename = "heat")]
    heat: f64,
    #[serde(default = "default_heat_capacity", rename = "heat_capacity")]
    heat_capacity: f64,
}

fn default_heat_capacity() -> f64 {
    DEFAULT_HEAT_CAPACITY
}

impl Serialize for CapacitorState {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        RawCapacitorState {
            heat: self.heat,
            heat_capacity: self.heat_capacity,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for CapacitorState {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = RawCapacitorState::deserialize(deserializer)?;
        Self::new(raw.heat, raw.heat_capacity).map_err(serde::de::Error::custom)
    }
}

pub(crate) fn tag_as_f64(tag: &Tag) -> Option<f64> {
    let v = match tag {
        Tag::Double(bits) => f64::from_bits(*bits),
        Tag::Float(bits) => f64::from(f32::from_bits(*bits)),
        Tag::Long(n) => *n as f64,
        Tag::Int(n) => f64::from(*n),
        Tag::Short(n) => f64::from(*n),
        Tag::Byte(n) => f64::from(*n),
        _ => return None,
    };
    v.is_finite().then_some(v)
}

/// Vanilla `Mth.equal(double, double)` (`|a - b| < 1.0e-5`).
#[inline]
pub fn mth_equal(a: f64, b: f64) -> bool {
    (b - a).abs() < 1.0e-5
}

/// Heat storage capacitor extending [`HeatHandler`] (`mekanism.api.heat.IHeatCapacitor`).
pub trait HeatCapacitor: HeatHandler {
    /// Inverse insulation coefficient (larger values dissipate less heat to the environment).
    fn inverse_insulation(&self, host: &mut dyn ServerHost) -> f64;

    /// Stored heat energy.
    fn heat(&self, host: &mut dyn ServerHost) -> f64;

    /// Overrides stored heat (`>= 0.0`).
    fn set_heat(
        &self,
        heat: f64,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), HeatError>;

    /// Overrides heat capacity (`>= 1.0`).
    fn set_heat_capacity(
        &self,
        new_capacity: f64,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), HeatError>;

    /// Atomically overrides both heat and heat capacity inside a nested transaction so change
    /// listeners fire at most once (`IHeatCapacitor#setHeatAndCapacity`).
    fn set_heat_and_capacity(
        &self,
        heat: f64,
        heat_capacity: f64,
        host: &mut dyn ServerHost,
    ) -> Result<(), HeatError> {
        check_non_negative_f64(heat)?;
        check_heat_capacity(heat_capacity)?;
        match host.transaction(|host, tx| {
            self.set_heat_capacity(heat_capacity, Some((host, tx)))?;
            self.set_heat(heat, Some((host, tx)))
        }) {
            Ok(()) => Ok(()),
            Err(TransactionError::Aborted(err)) => Err(err),
            Err(_) => Err(HeatError::InvalidTransaction),
        }
    }

    /// Returns `true` if this capacitor's temperature equals [`AMBIENT_TEMP`] within vanilla's
    /// `Mth.equal` tolerance (`1.0e-5`).
    fn is_ambient_temperature(&self, host: &mut dyn ServerHost) -> bool {
        mth_equal(self.temperature(host), AMBIENT_TEMP)
    }

    /// Serializes [`CapacitorState`] into `output` under [`serialization_constants::STATE`].
    fn serialize_tag(&self, host: &mut dyn ServerHost, output: &mut Compound) {
        if let Ok(state) = CapacitorState::new(self.heat(host), self.heat_capacity(host)) {
            output.insert(
                JavaString::from(serialization_constants::STATE),
                state.to_tag(),
            );
        }
    }

    /// Deserializes [`CapacitorState`] from `input` under [`serialization_constants::STATE`].
    fn deserialize_tag(&self, host: &mut dyn ServerHost, input: &Compound) {
        if let Some(tag) = input.get(&JavaString::from(serialization_constants::STATE)) {
            let Some(state) = CapacitorState::from_tag(tag) else {
                log::error!("Invalid saved heat capacitor state: {tag:?}");
                return;
            };
            if let Err(error) =
                self.set_heat_and_capacity(state.heat(), state.heat_capacity(), host)
            {
                log::error!("Failed to load heat capacitor: {error}");
            }
        }
    }

    /// Copies heat and capacity from `other` into this capacitor (`IHeatCapacitor#copyContents`).
    fn copy_contents(
        &self,
        other: &dyn HeatCapacitor,
        host: &mut dyn ServerHost,
    ) -> Result<(), HeatError> {
        let heat = other.heat(host);
        let cap = other.heat_capacity(host);
        self.set_heat_and_capacity(heat, cap, host)
    }
}

/// Trait implemented by wrappers around a [`HeatCapacitor`] to expose the innermost capacitor
/// (`HeatCapacitorWrapper#getInternal`).
pub trait HeatCapacitorUnwrap: HeatCapacitor {
    /// Returns the innermost underlying [`HeatCapacitor`].
    fn innermost(&self) -> &dyn HeatCapacitor;
}

/// Delegating wrapper around a [`HeatCapacitor`] (`mekanism.api.heat.HeatCapacitorWrapper`).
pub struct HeatCapacitorWrapper<C> {
    internal: C,
}

impl<C> HeatCapacitorWrapper<C> {
    /// Wraps `internal`.
    pub const fn new(internal: C) -> Self {
        Self { internal }
    }

    /// Borrows the direct wrapped capacitor.
    pub const fn internal(&self) -> &C {
        &self.internal
    }
}

impl<C: HeatCapacitor> HeatHandler for HeatCapacitorWrapper<C> {
    fn temperature(&self, host: &mut dyn ServerHost) -> f64 {
        self.internal.temperature(host)
    }

    fn inverse_conduction(&self, host: &mut dyn ServerHost) -> f64 {
        self.internal.inverse_conduction(host)
    }

    fn heat_capacity(&self, host: &mut dyn ServerHost) -> f64 {
        self.internal.heat_capacity(host)
    }

    fn handle_heat(
        &self,
        host: &mut dyn ServerHost,
        transfer: f64,
        tx: &TransactionContext,
    ) -> Result<(), InvalidTransactionContext> {
        self.internal.handle_heat(host, transfer, tx)
    }
}

impl<C: HeatCapacitor> HeatCapacitor for HeatCapacitorWrapper<C> {
    fn inverse_insulation(&self, host: &mut dyn ServerHost) -> f64 {
        self.internal.inverse_insulation(host)
    }

    fn heat(&self, host: &mut dyn ServerHost) -> f64 {
        self.internal.heat(host)
    }

    fn set_heat(
        &self,
        heat: f64,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), HeatError> {
        self.internal.set_heat(heat, tx)
    }

    fn set_heat_capacity(
        &self,
        new_capacity: f64,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), HeatError> {
        self.internal.set_heat_capacity(new_capacity, tx)
    }

    fn set_heat_and_capacity(
        &self,
        heat: f64,
        heat_capacity: f64,
        host: &mut dyn ServerHost,
    ) -> Result<(), HeatError> {
        self.internal
            .set_heat_and_capacity(heat, heat_capacity, host)
    }

    fn is_ambient_temperature(&self, host: &mut dyn ServerHost) -> bool {
        self.internal.is_ambient_temperature(host)
    }

    fn serialize_tag(&self, host: &mut dyn ServerHost, output: &mut Compound) {
        self.internal.serialize_tag(host, output);
    }

    fn deserialize_tag(&self, host: &mut dyn ServerHost, input: &Compound) {
        self.internal.deserialize_tag(host, input);
    }

    fn copy_contents(
        &self,
        other: &dyn HeatCapacitor,
        host: &mut dyn ServerHost,
    ) -> Result<(), HeatError> {
        self.internal.copy_contents(other, host)
    }
}

impl<C: HeatCapacitor> HeatCapacitorUnwrap for HeatCapacitorWrapper<C> {
    fn innermost(&self) -> &dyn HeatCapacitor {
        &self.internal
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambient_temperature_matches_mekanism_formula() {
        assert_eq!(HEAT.name, "mekanism:heat");
        // Plains (0.8) -> 300.0 K
        assert!((ambient_temp_from_biome_temp(0.8) - 300.0).abs() < 1e-12);
        // Desert (2.0) -> 300 + 25 * 1.2 = 330.0 K
        assert!((ambient_temp_from_biome_temp(2.0) - 330.0).abs() < 1e-12);
        // Snowy (-0.5) -> 300 + 25 * -1.3 = 267.5 K
        assert!((ambient_temp_from_biome_temp(-0.5) - 267.5).abs() < 1e-12);
        // Clamped extremes: -100 -> -5 => 300 + 25 * (-5.8) = 155.0 K (stays > 0 K)
        assert!((ambient_temp_from_biome_temp(-100.0) - 155.0).abs() < 1e-12);
        // +100 -> +5 => 300 + 25 * 4.2 = 405.0 K
        assert!((ambient_temp_from_biome_temp(100.0) - 405.0).abs() < 1e-12);
    }

    #[test]
    fn capacitor_state_validates_and_roundtrips_json_and_nbt() {
        assert!(CapacitorState::new(-0.1, 1.0).is_err());
        assert!(CapacitorState::new(0.0, 0.5).is_err());

        let state = CapacitorState::new(450.5, 2.5).unwrap();
        let tag = state.to_tag();
        assert_eq!(CapacitorState::from_tag(&tag), Some(state));

        // Missing fields default to heat=0, heat_capacity=1.
        let defaults = CapacitorState::from_tag(&Tag::Compound(Compound::new())).unwrap();
        assert_eq!(defaults, CapacitorState::new(0.0, 1.0).unwrap());

        let json = serde_json::to_string(&state).unwrap();
        let from_json: CapacitorState = serde_json::from_str(&json).unwrap();
        assert_eq!(from_json, state);
        let empty_json: CapacitorState = serde_json::from_str("{}").unwrap();
        assert_eq!(empty_json, defaults);
    }
}
