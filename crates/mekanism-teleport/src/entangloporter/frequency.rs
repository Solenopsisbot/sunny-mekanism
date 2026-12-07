// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! A quantum entangloporter network (`mekanism.common.content.entangloporter.InventoryFrequency`):
//! one shared buffer of energy, fluid, chemical, items and heat that every entangloporter on it
//! reads and writes.
//!
//! Java's class is a B3 [`Frequency`] that *is* the buffer: `storedEnergy`, `storedFluid`,
//! `storedChemical`, `storedItem` and `storedHeat` are created in its constructor from the
//! `general.quantum_entangloporter` buffer sizes, and its `handleEject` walks the entangloporter
//! blocks on the network (`activeQEs`) collecting what each one's side config ejects into (that
//! half is [`eject`](super::eject)).
//!
//! # Saving
//!
//! `InventoryFrequency.CODEC` writes the identity, the energy, the fluid, the chemical, the item
//! and the heat. The world save supplies the live registry context for the resource identities.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use mekanism_api::ContentsListener;
use mekanism_api::heat::{DEFAULT_HEAT_CAPACITY, DEFAULT_INVERSE_CONDUCTION};
use mekanism_api::inventory::InventorySlot;
use mekanism_api::resource::ResourceContainer;
use mekanism_api::security::SecurityMode;
use mekanism_capabilities::energy::{BasicEnergyContainer, VariableCapacityEnergyContainer};
use mekanism_components::nbt_codec::{format_uuid, parse_uuid_str};
use mekanism_config::MekanismConfig;
use mekanism_containers::chemical::VariableCapacityChemicalTank;
use mekanism_containers::fluid::VariableCapacityFluidTank;
use mekanism_containers::heat::BasicHeatCapacitor;
use mekanism_inventory::BasicInventorySlot;
use mekanism_security::frequency::{Frequency, FrequencyBase, FrequencyKey, FrequencyType};
use mod_api::{BlockEntityRef, GlobalPos, LevelRef, ServerHost};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The inverse insulation of the shared heat capacitor
/// (`BasicHeatCapacitor.create(HeatAPI.DEFAULT_HEAT_CAPACITY, HeatAPI.DEFAULT_INVERSE_CONDUCTION,
/// 1_000, null, this)`).
pub const INVERSE_INSULATION: f64 = 1_000.0;

/// The fields `InventoryFrequency.CODEC` writes, less the three resources (see the module docs).
#[derive(Serialize, Deserialize)]
struct InventoryFrequencyStored {
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    owner: Option<String>,
    #[serde(default)]
    owner_name: String,
    security_mode: SecurityMode,
    energy: i64,
    heat: f64,
    heat_capacity: f64,
}

/// One entangloporter network's shared buffer (`InventoryFrequency`).
pub struct InventoryFrequency {
    base: FrequencyBase,
    /// The entangloporters on the network (`activeQEs`), in the order they joined.
    active_qes: Mutex<Vec<GlobalPos>>,
    /// The game time of the last push (`lastEject`); `-1` before the first.
    last_eject: i64,
    buffers: Arc<Buffers>,
    /// The heat and heat capacity the last read saw, for the host-free save.
    last_heat: Mutex<(f64, f64)>,
    /// `onContentsChanged`: the buffer changed, so the frequency needs saving.
    contents_changed: Arc<AtomicBool>,
}

/// The five containers shared by every resident selecting this frequency.
pub struct Buffers {
    pub energy: BasicEnergyContainer,
    pub fluid: VariableCapacityFluidTank,
    pub chemical: VariableCapacityChemicalTank,
    pub item: Arc<BasicInventorySlot>,
    pub heat: BasicHeatCapacitor,
}

impl InventoryFrequency {
    /// A network with empty containers (`InventoryFrequency(String, UUID, SecurityMode)`).
    ///
    /// The capacities are `general.quantum_entangloporter`'s energy, fluid and chemical buffers;
    /// `None` when the configured numbers make an invalid container.
    pub fn new(
        name: impl Into<String>,
        owner: Option<u128>,
        owner_name: impl Into<String>,
        security_mode: SecurityMode,
    ) -> Option<Self> {
        let base = FrequencyBase::new(
            FrequencyType::Inventory,
            name,
            owner,
            owner_name,
            security_mode,
        )?;
        let contents_changed = Arc::new(AtomicBool::new(false));
        let listener: Option<Arc<dyn ContentsListener>> =
            Some(Arc::new(ContentsChanged(Arc::clone(&contents_changed))));
        let general = MekanismConfig::general();
        let energy_capacity = general.entangloporter_energy_buffer.get_or_default();
        let fluid_capacity = general.entangloporter_fluid_buffer.get_or_default();
        let chemical_capacity = general.entangloporter_chemical_buffer.get_or_default();
        let energy =
            VariableCapacityEnergyContainer::create(move || energy_capacity, listener.clone())
                .inspect_err(|error| {
                    log::error!("creating entangloporter energy buffer: {error:?}")
                })
                .ok()?;
        let fluid = VariableCapacityFluidTank::create(move || fluid_capacity, listener.clone());
        let chemical =
            VariableCapacityChemicalTank::create(move || chemical_capacity, listener.clone());
        let item = BasicInventorySlot::at(listener.clone(), 0, 0);
        let heat = BasicHeatCapacitor::create_full(
            DEFAULT_HEAT_CAPACITY,
            DEFAULT_INVERSE_CONDUCTION,
            INVERSE_INSULATION,
            None,
            listener,
        )
        .inspect_err(|error| log::error!("creating entangloporter heat capacitor: {error:?}"))
        .ok()?;
        Some(Self {
            base,
            active_qes: Mutex::default(),
            last_eject: -1,
            buffers: Arc::new(Buffers {
                energy,
                fluid,
                chemical,
                item,
                heat,
            }),
            last_heat: Mutex::new((0.0, DEFAULT_HEAT_CAPACITY)),
            contents_changed,
        })
    }

    pub fn buffers(&self) -> &Arc<Buffers> {
        &self.buffers
    }

    /// The one item slot the network holds (`getInventorySlots`).
    pub fn inventory_slots(&self) -> Vec<Arc<dyn InventorySlot>> {
        vec![Arc::clone(&self.buffers.item) as Arc<dyn InventorySlot>]
    }

    /// The one item slot, for a caller that wants the concrete type.
    pub fn item_slot(&self) -> &Arc<BasicInventorySlot> {
        &self.buffers.item
    }

    /// The network's energy buffer (`getEnergyContainer`).
    pub fn energy(&self) -> &BasicEnergyContainer {
        &self.buffers.energy
    }

    /// The shared fluid tank (`getFluidTanks`' one entry).
    pub fn fluid_tank(&self) -> &VariableCapacityFluidTank {
        &self.buffers.fluid
    }

    /// The shared chemical tank (`getChemicalTanks`' one entry).
    pub fn chemical_tank(&self) -> &VariableCapacityChemicalTank {
        &self.buffers.chemical
    }

    /// The shared heat capacitor (`getHeatCapacitor`).
    pub fn heat_capacitor(&self) -> &BasicHeatCapacitor {
        &self.buffers.heat
    }

    /// The blocks on the network (`getActiveCoords`), in the order they joined.
    pub fn active_qes(&self) -> Vec<GlobalPos> {
        self.active_qes.lock().unwrap().clone()
    }

    /// Records an entangloporter as using the network (`update`'s `activeQEs.put`).
    pub fn add_block(&mut self, coords: GlobalPos) {
        let mut active = self.active_qes.lock().unwrap();
        if !active.contains(&coords) {
            active.push(coords);
        }
    }

    /// Forgets an entangloporter (`onDeactivate`'s `activeQEs.remove`).
    pub fn remove_block(&self, coords: &GlobalPos) {
        self.active_qes
            .lock()
            .unwrap()
            .retain(|existing| existing != coords);
    }

    /// `handleEject`'s guard: `isValid() && !activeQEs.isEmpty() && lastEject != gameTime`.
    pub fn can_eject(&self, game_time: i64) -> bool {
        self.base.is_valid()
            && !self.active_qes.lock().unwrap().is_empty()
            && self.last_eject != game_time
    }

    /// Arms the once-per-tick guard (`lastEject = gameTime`).
    pub fn begin_eject(&mut self, game_time: i64) {
        self.last_eject = game_time;
    }

    /// Whether the buffer changed since the last save (`onContentsChanged`).
    pub fn take_contents_changed(&self) -> bool {
        self.contents_changed.swap(false, Ordering::Relaxed)
    }

    /// Reads the heat and heat capacity the file records (`getHeat`, `getHeatCapacity`), which
    /// need a host; the entangloporter's tick calls this once per tick.
    pub fn record_heat(&self, host: &mut dyn ServerHost) {
        let heat = mekanism_api::heat::HeatCapacitor::heat(&self.buffers.heat, host);
        let capacity = mekanism_api::heat::HeatHandler::heat_capacity(&self.buffers.heat, host);
        *self
            .last_heat
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = (heat, capacity);
    }

    /// The stored amount of each resource, for a test or a readout: `(fluid, chemical, items)`.
    pub fn amounts(&self) -> (i64, i64, i64) {
        (
            ResourceContainer::amount_as_long(&self.buffers.fluid),
            ResourceContainer::amount_as_long(&self.buffers.chemical),
            ResourceContainer::amount_as_long(&*self.buffers.item),
        )
    }
}

/// The contents listener that marks the frequency dirty (`IContentsListener` on the frequency).
struct ContentsChanged(Arc<AtomicBool>);

impl ContentsListener for ContentsChanged {
    fn on_contents_changed(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

impl Serialize for InventoryFrequency {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let (heat, heat_capacity) = *self
            .last_heat
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        InventoryFrequencyStored {
            name: self.base.name().to_owned(),
            owner: self.base.owner().map(format_uuid),
            owner_name: self.base.owner_name().to_owned(),
            security_mode: self.base.security_mode(),
            energy: mekanism_api::energy::EnergyContainer::amount_as_long(&self.buffers.energy),
            heat,
            heat_capacity,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for InventoryFrequency {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let stored = InventoryFrequencyStored::deserialize(deserializer)?;
        let owner = match stored.owner {
            Some(owner) => Some(
                parse_uuid_str(&owner)
                    .ok_or_else(|| serde::de::Error::custom("invalid inventory owner UUID"))?,
            ),
            None => None,
        };
        let frequency = Self::new(stored.name, owner, stored.owner_name, stored.security_mode)
            .ok_or_else(|| serde::de::Error::custom("invalid inventory frequency identity"))?;
        mekanism_api::energy::EnergyContainer::set_energy(
            &frequency.buffers.energy,
            stored.energy,
            None,
        )
        .map_err(serde::de::Error::custom)?;
        // `setHeatAndCapacity`: a capacitor that never ticked still reads what the file held.
        mekanism_api::heat::HeatCapacitor::set_heat_capacity(
            &frequency.buffers.heat,
            stored.heat_capacity,
            None,
        )
        .map_err(serde::de::Error::custom)?;
        mekanism_api::heat::HeatCapacitor::set_heat(&frequency.buffers.heat, stored.heat, None)
            .map_err(serde::de::Error::custom)?;
        *frequency
            .last_heat
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = (stored.heat, stored.heat_capacity);
        Ok(frequency)
    }
}

impl Frequency for InventoryFrequency {
    fn base(&self) -> &FrequencyBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut FrequencyBase {
        &mut self.base
    }

    fn create(
        host: &dyn ServerHost,
        key: &FrequencyKey,
        owner: Option<u128>,
        security_mode: SecurityMode,
    ) -> Option<Self> {
        let name = match key {
            FrequencyKey::Name(name) => name.clone(),
            FrequencyKey::Uuid(owner) => format_uuid(*owner),
        };
        let mut frequency = Self::new(name, owner, "", security_mode)?;
        frequency.resolve_owner_name(host);
        Some(frequency)
    }

    fn update(&mut self, host: &mut dyn ServerHost, level: LevelRef, tile: BlockEntityRef) -> bool {
        match tile
            .position(host)
            .and_then(|pos| crate::teleporter::global_pos(host, level, pos))
        {
            Some(coords) => {
                self.add_block(coords);
                false
            }
            None => false,
        }
    }

    fn on_deactivate(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        tile: BlockEntityRef,
    ) -> bool {
        match tile
            .position(host)
            .and_then(|pos| crate::teleporter::global_pos(host, level, pos))
        {
            Some(coords) => {
                self.remove_block(&coords);
                false
            }
            None => false,
        }
    }

    fn encode(&self, host: &dyn ServerHost) -> serde_json::Result<serde_json::Value> {
        use super::save::encode;
        let mut data = serde_json::to_value(self)?;
        let buffers = &self.buffers;
        data["item"] = encode(
            host,
            &mekanism_api::inventory::ItemResourceCodec,
            &*buffers.item,
        )?;
        data["fluid"] = encode(
            host,
            &mekanism_api::fluid::FluidResourceCodec,
            &buffers.fluid,
        )?;
        data["chemical"] = encode(
            host,
            &mekanism_api::chemical::ChemicalResourceCodec,
            &buffers.chemical,
        )?;
        Ok(data)
    }

    fn decode(host: &dyn ServerHost, value: &serde_json::Value) -> serde_json::Result<Self> {
        let mut frequency: Self = serde_json::from_value(value.clone())?;
        use super::save::restore;
        let buffers = &frequency.buffers;
        restore(
            host,
            &mekanism_api::inventory::ItemResourceCodec,
            &*buffers.item,
            value.get("item"),
        )?;
        restore(
            host,
            &mekanism_api::fluid::FluidResourceCodec,
            &buffers.fluid,
            value.get("fluid"),
        )?;
        restore(
            host,
            &mekanism_api::chemical::ChemicalResourceCodec,
            &buffers.chemical,
            value.get("chemical"),
        )?;
        frequency.resolve_names(host);
        Ok(frequency)
    }
}
