// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Component-backed heat capacitors (`mekanism.common.component.containers.heat.*`):
//! - [`HeatCapacitorData`] (`mekanism:heat`)
//! - [`ComponentBackedHeatCapacitor`]
//! - [`HeatCapacitorBuilder`]

use crate::containers::{ComponentBackedAccess, ContainerCreator};
use crate::nbt_codec::tag_as_f64;
use mekanism_api::heat::{AMBIENT_TEMP, DEFAULT_HEAT_CAPACITY, EPSILON, HeatError, mth_equal};
use mekanism_api::preconditions::{PreconditionError, check_heat_capacity, check_non_negative_f64};
use mekanism_api::serialization_constants;
use mod_api::{
    Component, ComponentId, Compound, ItemPlace, JavaString, ServerHost, Tag, TransactionContext,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::sync::Arc;

/// Persistent heat capacitor state attached to items (`mekanism:heat`,
/// `mekanism.common.component.containers.heat.HeatCapacitorData`).
///
/// Serialized format:
/// `{ "heat"?: <non-neg double>, "heat_capacity"?: <double >= 1.0, default 1.0> }`.
/// Absent `"heat"` represents ambient temperature (`AMBIENT_TEMP * capacity`).
#[derive(Clone, Copy, Debug)]
pub struct HeatCapacitorData {
    heat: Option<f64>,
    capacity: f64,
}

impl PartialEq for HeatCapacitorData {
    fn eq(&self, other: &Self) -> bool {
        let heat_eq = match (self.heat, other.heat) {
            (Some(a), Some(b)) => a.to_bits() == b.to_bits(),
            (None, None) => true,
            _ => false,
        };
        heat_eq && self.capacity.to_bits() == other.capacity.to_bits()
    }
}

impl Eq for HeatCapacitorData {}

impl Default for HeatCapacitorData {
    fn default() -> Self {
        Self::ambient(DEFAULT_HEAT_CAPACITY).expect("default heat capacity is valid")
    }
}

impl HeatCapacitorData {
    /// Creates a validated [`HeatCapacitorData`] (`heat >= 0.0` if present, `capacity >= 1.0`).
    pub fn new(heat: Option<f64>, capacity: f64) -> Result<Self, PreconditionError> {
        if let Some(h) = heat {
            check_non_negative_f64(h)?;
        }
        check_heat_capacity(capacity)?;
        Ok(Self { heat, capacity })
    }

    /// Creates a [`HeatCapacitorData`] with explicit stored `heat` and `capacity`.
    pub fn with_values(heat: f64, capacity: f64) -> Result<Self, PreconditionError> {
        Self::new(Some(heat), capacity)
    }

    /// Creates an ambient [`HeatCapacitorData`] (`heat = None`) with `capacity`.
    pub fn ambient(capacity: f64) -> Result<Self, PreconditionError> {
        Self::new(None, capacity)
    }

    /// Returns the explicit stored heat, or `None` when at ambient temperature.
    pub const fn heat(self) -> Option<f64> {
        self.heat
    }

    /// Returns the heat capacity (`>= 1.0`).
    pub const fn capacity(self) -> f64 {
        self.capacity
    }

    /// Returns `true` if no explicit heat is stored (`heat.is_none()`).
    pub const fn is_ambient(self) -> bool {
        self.heat.is_none()
    }

    /// Returns the temperature in Kelvin (`heat / capacity`, or `AMBIENT_TEMP` when ambient).
    pub fn temperature(self) -> f64 {
        match self.heat {
            Some(h) => h / self.capacity,
            None => AMBIENT_TEMP,
        }
    }

    /// Returns stored heat, or `AMBIENT_TEMP * capacity` when ambient.
    pub fn heat_or_ambient(self) -> f64 {
        self.heat.unwrap_or(AMBIENT_TEMP * self.capacity)
    }

    /// Returns an updated copy with `heat`, or `self` unchanged if `mth_equal(heat_or_ambient, heat)`.
    pub fn with_heat(self, heat: f64) -> Result<Self, PreconditionError> {
        check_non_negative_f64(heat)?;
        if mth_equal(self.heat_or_ambient(), heat) {
            return Ok(self);
        }
        Ok(Self {
            heat: Some(heat),
            capacity: self.capacity,
        })
    }

    /// Returns an updated copy with `heat_capacity`, or `self` unchanged if
    /// `mth_equal(capacity, heat_capacity)`.
    pub fn with_capacity(self, heat_capacity: f64) -> Result<Self, PreconditionError> {
        check_heat_capacity(heat_capacity)?;
        if mth_equal(self.capacity, heat_capacity) {
            return Ok(self);
        }
        Ok(Self {
            heat: self.heat,
            capacity: heat_capacity,
        })
    }

    /// Encodes as `{ "heat"?: <double>, "heat_capacity"?: <double> }` (omitting `"heat_capacity"`
    /// when equal to `1.0`, matching `optionalFieldOf("heat_capacity", 1D)`).
    pub fn to_tag(self) -> Tag {
        let mut map = Compound::new();
        if let Some(h) = self.heat {
            map.insert(
                JavaString::from(serialization_constants::HEAT_STORED),
                Tag::Double(h.to_bits()),
            );
        }
        if self.capacity != 1.0 {
            map.insert(
                JavaString::from(serialization_constants::HEAT_CAPACITY),
                Tag::Double(self.capacity.to_bits()),
            );
        }
        Tag::Compound(map)
    }

    /// Decodes from `{ "heat"?: <non-neg double>, "heat_capacity"?: <>= 1.0 double> }`.
    pub fn from_tag(tag: &Tag) -> Option<Self> {
        let Tag::Compound(map) = tag else {
            return None;
        };
        let heat = match map.get(&JavaString::from(serialization_constants::HEAT_STORED)) {
            None => None,
            Some(v) => Some(tag_as_f64(v)?),
        };
        let capacity = match map.get(&JavaString::from(serialization_constants::HEAT_CAPACITY)) {
            None => 1.0,
            Some(v) => tag_as_f64(v)?,
        };
        Self::new(heat, capacity).ok()
    }
}

#[derive(Serialize, Deserialize)]
struct HeatCapacitorDataSerde {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    heat: Option<f64>,
    #[serde(default = "default_heat_capacity", skip_serializing_if = "is_one")]
    heat_capacity: f64,
}

const fn default_heat_capacity() -> f64 {
    1.0
}

fn is_one(v: &f64) -> bool {
    *v == 1.0
}

impl Serialize for HeatCapacitorData {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        HeatCapacitorDataSerde {
            heat: self.heat,
            heat_capacity: self.capacity,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for HeatCapacitorData {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = HeatCapacitorDataSerde::deserialize(deserializer)?;
        Self::new(raw.heat, raw.heat_capacity).map_err(serde::de::Error::custom)
    }
}

/// Typed [`mod_api::Component`] descriptor for `mekanism:heat`.
#[derive(Clone, Copy, Debug, Default)]
pub struct HeatCapacitorDataComponent;

impl Component for HeatCapacitorDataComponent {
    type Value = HeatCapacitorData;

    fn id(&self) -> &str {
        "mekanism:heat"
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        HeatCapacitorData::from_tag(value)
    }

    fn encode(&self, value: Self::Value) -> Tag {
        value.to_tag()
    }
}

/// Heat capacitor backed by the `mekanism:heat` data component on an [`ItemPlace`]
/// (`mekanism.common.component.containers.heat.ComponentBackedHeatCapacitor`).
pub struct ComponentBackedHeatCapacitor {
    access: ComponentBackedAccess,
    component_id: ComponentId,
    inverse_conduction: f64,
    inverse_insulation: f64,
}

impl ComponentBackedHeatCapacitor {
    /// Creates a component-backed heat capacitor bound to `place`.
    pub fn new(place: ItemPlace, inverse_conduction: f64, inverse_insulation: f64) -> Self {
        Self {
            access: ComponentBackedAccess::new(place, None),
            component_id: ComponentId::new("mekanism:heat").expect("valid component id"),
            inverse_conduction,
            inverse_insulation,
        }
    }

    /// Reads the current [`HeatCapacitorData`] from the item's `mekanism:heat` component.
    pub fn current(&self, host: &mut dyn ServerHost) -> Option<HeatCapacitorData> {
        let tag = self.access.read_component(host, &self.component_id)?;
        HeatCapacitorData::from_tag(&tag)
    }

    /// Temperature in Kelvin (returns [`AMBIENT_TEMP`] if no backing data exists).
    pub fn temperature(&self, host: &mut dyn ServerHost) -> f64 {
        self.current(host)
            .map_or(AMBIENT_TEMP, HeatCapacitorData::temperature)
    }

    /// Inverse conduction coefficient.
    pub const fn inverse_conduction(&self) -> f64 {
        self.inverse_conduction
    }

    /// Inverse insulation coefficient.
    pub const fn inverse_insulation(&self) -> f64 {
        self.inverse_insulation
    }

    /// Heat capacity (returns [`DEFAULT_HEAT_CAPACITY`] if no backing data exists).
    pub fn heat_capacity(&self, host: &mut dyn ServerHost) -> f64 {
        self.current(host)
            .map_or(DEFAULT_HEAT_CAPACITY, HeatCapacitorData::capacity)
    }

    /// Stored heat (returns `AMBIENT_TEMP * DEFAULT_HEAT_CAPACITY` if no backing data exists).
    pub fn heat(&self, host: &mut dyn ServerHost) -> f64 {
        self.current(host)
            .map_or(AMBIENT_TEMP * DEFAULT_HEAT_CAPACITY, |d| {
                d.heat_or_ambient()
            })
    }

    /// Returns `true` if the capacitor is at ambient temperature or has no backing data.
    pub fn is_ambient_temperature(&self, host: &mut dyn ServerHost) -> bool {
        self.current(host).is_none_or(HeatCapacitorData::is_ambient)
    }

    fn update_contents(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        transform: impl FnOnce(HeatCapacitorData) -> Result<HeatCapacitorData, PreconditionError>,
    ) -> Result<bool, HeatError> {
        let Some(current) = self.current(host) else {
            return Ok(false);
        };
        let next = transform(current)?;
        if next == current {
            return Ok(false);
        }
        self.access
            .write_component(host, tx, &self.component_id, next.to_tag())
            .map_err(|_| HeatError::InvalidTransaction)
    }

    /// Sets stored heat inside `tx` (`setHeat`).
    pub fn set_heat(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        heat: f64,
    ) -> Result<bool, HeatError> {
        check_non_negative_f64(heat)?;
        self.update_contents(host, tx, |cur| cur.with_heat(heat))
    }

    /// Sets heat capacity inside `tx` (`setHeatCapacity`).
    pub fn set_heat_capacity(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        capacity: f64,
    ) -> Result<bool, HeatError> {
        self.update_contents(host, tx, |cur| cur.with_capacity(capacity))
    }

    /// Sets both heat and capacity inside `tx` (`setHeatAndCapacity`).
    pub fn set_heat_and_capacity(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        heat: f64,
        capacity: f64,
    ) -> Result<bool, HeatError> {
        self.update_contents(host, tx, |cur| cur.with_heat(heat)?.with_capacity(capacity))
    }

    /// Applies a heat delta `transfer` if `|transfer| > EPSILON` (`handleHeat`).
    pub fn handle_heat(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        transfer: f64,
    ) -> Result<bool, HeatError> {
        if transfer.abs() > EPSILON {
            self.update_contents(host, tx, |cur| {
                let next = (cur.heat_or_ambient() + transfer).max(0.0);
                cur.with_heat(next)
            })
        } else {
            Ok(false)
        }
    }

    /// Copies state from `other` into this capacitor (`copyContents`).
    pub fn copy_from_data(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        other: HeatCapacitorData,
    ) -> Result<bool, HeatError> {
        if self.current(host) == Some(other) {
            return Ok(false);
        }
        self.access
            .write_component(host, tx, &self.component_id, other.to_tag())
            .map_err(|_| HeatError::InvalidTransaction)
    }

    /// Serializes current state under `"state"` (`serialize`).
    pub fn serialize_tag(&self, host: &mut dyn ServerHost, output: &mut Compound) {
        if let Some(current) = self.current(host) {
            output.insert(
                JavaString::from(serialization_constants::STATE),
                current.to_tag(),
            );
        }
    }

    /// Deserializes state from `"state"` into the item inside `tx` (`deserialize`).
    pub fn deserialize_tag(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        input: &Compound,
    ) -> Result<bool, HeatError> {
        if let Some(state) = input
            .get(&JavaString::from(serialization_constants::STATE))
            .and_then(HeatCapacitorData::from_tag)
        {
            return self.copy_from_data(host, tx, state);
        }
        Ok(false)
    }
}

/// Factory for single-capacitor `mekanism:heat` creators
/// (`mekanism.common.component.containers.heat.HeatCapacitorBuilder`).
pub struct HeatCapacitorBuilder;

impl HeatCapacitorBuilder {
    /// Creates a creator for a standard [`ComponentBackedHeatCapacitor`].
    pub fn basic_creator(
        heat_capacity: f64,
        inverse_conduction: f64,
        inverse_insulation: f64,
    ) -> Result<
        Arc<dyn ContainerCreator<ComponentBackedHeatCapacitor, HeatCapacitorData>>,
        PreconditionError,
    > {
        Self::creator(heat_capacity, move |place| {
            ComponentBackedHeatCapacitor::new(place, inverse_conduction, inverse_insulation)
        })
    }

    /// Creates a creator with custom capacitor construction and default `default_heat_capacity`.
    pub fn creator<C: Send + Sync + 'static>(
        default_heat_capacity: f64,
        factory: impl Fn(ItemPlace) -> C + Send + Sync + 'static,
    ) -> Result<Arc<dyn ContainerCreator<C, HeatCapacitorData>>, PreconditionError> {
        let init_storage = HeatCapacitorData::ambient(default_heat_capacity)?;
        Ok(Arc::new(BaseHeatCapacitorCreator {
            factory: Box::new(factory),
            init_storage,
        }))
    }
}

struct BaseHeatCapacitorCreator<C> {
    factory: Box<dyn Fn(ItemPlace) -> C + Send + Sync>,
    init_storage: HeatCapacitorData,
}

impl<C: Send + Sync + 'static> ContainerCreator<C, HeatCapacitorData>
    for BaseHeatCapacitorCreator<C>
{
    fn total_containers(&self) -> usize {
        1
    }

    fn init_storage(&self) -> HeatCapacitorData {
        self.init_storage
    }

    fn create(&self, place: ItemPlace, _container_index: usize) -> C {
        (self.factory)(place)
    }
}
