// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The two heaters (`TileEntityResistiveHeater`, `TileEntityFuelwoodHeater`) and the energy-only
//! tile the first one is.
//!
//! Neither is a recipe machine. The resistive heater spends a player-set number of joules a tick
//! and turns `resistiveEfficiency` of them into heat; the fuelwood heater burns fuel, `heatPerFuelTick`
//! per tick of it, for up to `fuelwoodTickMultiplier` ticks a game tick. Both own one heat
//! capacitor (package C3's `BasicHeatCapacitor`, its `ITileHeatHandler.simulate` in
//! [`crate::heat`]) and report the two losses their screens show.
//!
//! | Mekanism | Here |
//! |---|---|
//! | [`ResistiveHeater`] | `TileEntityResistiveHeater` |
//! | [`FuelwoodHeater`] | `TileEntityFuelwoodHeater` |
//! | `ResistiveHeaterEnergyContainer` | package B1's `mekanism_capabilities::energy::ResistiveHeaterEnergyContainer` |
//! | `HeatInventorySlot` | `EnergyInventorySlot.fillOrConvert` / `FuelInventorySlot.forFuel` |
//! | `HEAT_CAPACITY`/`INVERSE_CONDUCTION`/`INVERSE_INSULATION` | [`crate::heat`]'s three constants |
//! | `addContainerTrackers`' three values | [`ResistiveHeater::track_container`] |

use std::sync::Arc;

use mekanism_api::AutomationType;
use mekanism_api::energy::EnergyContainer;
use mekanism_api::heat::HeatTransfer;
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_capabilities::energy::ResistiveHeaterEnergyContainer;
use mekanism_config::MekanismConfig;
use mekanism_containers::heat::AmbientTempSupplier;
use mekanism_inventory::slot::EnergyInventorySlot;
use mekanism_machines::base::{
    EnergyTile, MachineListener, Recipes, SharedTicks, Upgrades, energy_attribute,
};
use mekanism_machines::conversions::EnergyConversionTable;
use mekanism_tile::facts::TileFacts;
use mekanism_tile::interfaces::TilePos;
use mekanism_tile::menu_data::{
    BaseValues, DoubleBits, MenuPlan, MenuScalar, MenuShape, SyncValue, TrackedList, track,
};
use mekanism_tile::state::SharedState;
use mod_api::{Compound, HostTransaction, JavaString, ServerHost};

use crate::heat::{AdjacentHeat, HeatTile};

/// `TileEntityResistiveHeater.BASE_USAGE`: the heater's starting energy usage, 100 J a tick.
pub const RESISTIVE_HEATER_BASE_USAGE: i32 = 100;

/// `TileEntityResistiveHeater.DEFAULT_SOUND_SCALE`.
pub const DEFAULT_SOUND_SCALE: f32 = 1.0;

/// The values this tile's own class tracks after the base list
/// (`TileEntityResistiveHeater.java:163-171`), in Java's order: the two losses and the energy the
/// last tick spent.
pub const EXTRA_VALUES: [(&str, usize); 3] = [
    ("transfer_loss", <DoubleBits as SyncValue>::WIDTH),
    ("environment_loss", <DoubleBits as SyncValue>::WIDTH),
    ("energy_used", <i32 as SyncValue>::WIDTH),
];

/// `GeneralConfig.resistiveHeaterEfficiency`'s key: the fraction of the energy turned into heat.
pub fn resistive_efficiency() -> f64 {
    MekanismConfig::general().resistive_heater_efficiency.get()
}

/// The Resistive Heater (`TileEntityResistiveHeater`).
pub struct ResistiveHeater {
    /// The block type's facts (`getBlockType`) and the active flag's state.
    pub state: SharedState,
    /// The support flags the block type declares.
    pub facts: TileFacts,
    /// `energyContainer`: the player-adjustable buffer
    /// (`ResistiveHeaterEnergyContainer`).
    pub energy: ResistiveHeaterEnergyContainer<EnergyTile>,
    /// `heatCapacitor`.
    pub heat: HeatTile,
    /// `energySlot`.
    pub energy_slot: Arc<EnergyInventorySlot>,
    /// `lastTransferLoss`.
    pub last_transfer_loss: f64,
    /// `lastEnvironmentLoss`.
    pub last_environment_loss: f64,
    /// `clientEnergyUsed`: the energy the last tick spent, which the menu and the energy tab show.
    pub energy_used: i32,
    /// `soundScale`: the running-sound volume, which the update packet carries.
    pub sound_scale: f32,
    /// The tile's identity, for the core mod's heat capability (`getTileGlobalPos`).
    pub tile: Option<TilePos>,
    /// What the tile's containers tell the machine (`markForSave`).
    pub listener: MachineListener,
}

impl ResistiveHeater {
    /// The heater over its block type, with the charging slot at (15, 35).
    pub fn new(
        recipes: Recipes,
        ambient: Arc<dyn AmbientTempSupplier>,
        adjacent: Option<AdjacentHeat>,
        tile: Option<TilePos>,
    ) -> Self {
        let block_type = block_type("mekanism:resistive_heater").expect("a declared machine");
        let listener = MachineListener::new();
        let facts = TileFacts::of(block_type, true);
        let state = SharedState::empty();
        let ticks = Arc::new(SharedTicks::new(1));
        let energy_tile = Arc::new(EnergyTile::new(
            energy_attribute(block_type),
            // `AttributeUpgradeSupport.MUFFLING_ONLY`: no speed, no energy upgrade.
            Upgrades::none(&[mekanism_api::upgrade::ids::MUFFLING]),
            ticks,
        ));
        let energy = ResistiveHeaterEnergyContainer::create(energy_tile, Some(listener.contents()))
            .expect("a valid energy container");
        let heat = HeatTile::new(ambient, Some(listener.contents()), adjacent);
        let energy_slot = EnergyInventorySlot::fill_or_convert(
            Arc::new(energy.clone()) as Arc<dyn EnergyContainer>,
            Arc::new(EnergyConversionTable::new(recipes)),
            Some(listener.contents()),
            15,
            35,
        );
        Self {
            state,
            facts,
            energy,
            heat,
            energy_slot,
            last_transfer_loss: 0.0,
            last_environment_loss: 0.0,
            energy_used: 0,
            sound_scale: DEFAULT_SOUND_SCALE,
            tile,
            listener,
        }
    }

    /// `TileEntityResistiveHeater.onUpdateServer`: the charging slot fills the buffer, one tick's
    /// energy becomes heat at `resistiveEfficiency`, and the heat simulation's two halves are
    /// recorded.
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        let mut send_update = false;
        let heat = &self.heat;
        let energy = &self.energy;
        self.energy_slot.fill_container_or_convert(host);
        let can_function = self.can_function();
        let effects = host.transaction(
            |host, tx| -> Result<(i32, HeatTransfer), mekanism_api::energy::EnergyTransferError> {
                let used = if can_function {
                    let per_tick = energy.energy_per_tick();
                    let used =
                        energy.extract_energy(per_tick, host, tx, AutomationType::Internal)?;
                    if used > 0 {
                        heat.handle_heat(host, f64::from(used) * resistive_efficiency(), tx)?;
                    }
                    used
                } else {
                    0
                };
                let transfer = heat.simulate(host, tx)?;
                Ok((used, transfer))
            },
        );
        let effects = match effects {
            Ok(effects) => effects,
            Err(error) => {
                log::error!("resistive_heater tick rolled back: {error:?}");
                return false;
            }
        };
        heat.record(host);
        self.energy_used = effects.0;
        self.last_environment_loss = effects.1.environment_transfer;
        self.last_transfer_loss = effects.1.adjacent_transfer;
        self.set_active(effects.0 > 0);
        // `(float) (clientEnergyUsed / 100_000D)`, compared with `Math.abs` so a running sound is
        // only resent when it moved by more than a hundredth.
        let new_sound_scale = f64::from(effects.0) / 100_000.0;
        if (new_sound_scale - f64::from(self.sound_scale)).abs() > 0.01 {
            self.sound_scale = new_sound_scale as f32;
            send_update = true;
        }
        send_update
    }

    /// `getTemperature()`.
    pub fn temperature(&self, host: &mut dyn ServerHost) -> f64 {
        self.heat.temperature(host)
    }

    /// `getEnergyUsed()`: the energy the last tick spent.
    pub fn energy_used(&self) -> i32 {
        self.energy_used
    }

    /// `getLastTransferLoss()`.
    pub fn last_transfer_loss(&self) -> f64 {
        self.last_transfer_loss
    }

    /// `getLastEnvironmentLoss()`.
    pub fn last_environment_loss(&self) -> f64 {
        self.last_environment_loss
    }

    /// `getEnergyUsake` (`getEnergyPerTick`).
    pub fn energy_per_tick(&self) -> i32 {
        self.energy.energy_per_tick()
    }

    /// `setEnergyUsageFromPacket` / `updateEnergyUsage`: the player's new rate, which also resizes
    /// the buffer.
    pub fn set_energy_usage(&self, usage: i32) {
        self.energy.update_energy_usage(usage);
    }

    /// `getVolume()`: `Mth.sqrt(soundScale)`.
    pub fn volume(&self) -> f32 {
        self.sound_scale.max(0.0).sqrt()
    }

    /// `writeConfigurationData`/`setConfigurationData`: the configured usage in the item's config
    /// data (`SerializationConstants.ENERGY_USAGE`).
    pub fn write_energy_usage(&self, tag: &mut Compound) {
        tag.insert(
            mod_api::JavaString::from(mekanism_api::serialization_constants::ENERGY_USAGE),
            mod_api::Tag::Int(self.energy.energy_per_tick()),
        );
    }

    /// `setConfigurationData`: reads the usage the item carried.
    pub fn set_energy_usage_from_tag(&self, tag: &Compound) {
        if let Some(mod_api::Tag::Int(usage)) = tag.get(&JavaString::from(
            mekanism_api::serialization_constants::ENERGY_USAGE,
        )) {
            self.energy.update_energy_usage(*usage);
        }
    }

    /// `writeReducedUpdatedTag`: the running sound's scale.
    pub fn write_update_tag(&self, tag: &mut Compound) {
        tag.insert(
            mod_api::JavaString::from(mekanism_api::serialization_constants::SOUND_SCALE),
            mod_api::Tag::Float(self.sound_scale.to_bits()),
        );
    }

    /// `handleUpdateTag`.
    pub fn read_update_tag(&mut self, tag: &Compound) {
        if let Some(mod_api::Tag::Float(bits)) = tag.get(&JavaString::from(
            mekanism_api::serialization_constants::SOUND_SCALE,
        )) {
            self.sound_scale = f32::from_bits(*bits);
        }
    }

    /// Whether the machine is running (`getActive`).
    pub fn is_active(&self) -> bool {
        self.state.lock().active.current()
    }

    /// `TileEntityMekanism.canFunction`: the redstone mode's activation rule.
    pub fn can_function(&self) -> bool {
        self.state
            .lock()
            .redstone
            .is_redstone_activated(self.facts.supports_redstone)
    }

    fn set_active(&self, active: bool) {
        self.state.lock().active.request(
            active,
            self.facts.is_activatable,
            self.facts.has_active_state,
            mekanism_tile::active::DEFAULT_BLOCK_DEACTIVATION_DELAY,
        );
    }

    /// What a machine screen reads from this machine (package D5a's `MachineReadout`): the energy
    /// tab shows the energy the last tick spent (`tile::getEnergyUsed`).
    pub fn readout(&self) -> mekanism_machine_screens::readout::MachineReadout {
        let energy = Arc::new(self.energy.clone()) as Arc<dyn EnergyContainer>;
        let rates = self.energy.clone();
        let readout = mekanism_machine_screens::readout::MachineReadout::new(
            energy,
            crate::readout::no_errors(),
            crate::readout::active_source(&self.state),
            Arc::new(|| 0.0),
            Arc::new(move || rates.energy_per_tick()),
        );
        // `GuiEnergyTab(gui, container, tile::getEnergyUsed)`: the tab shows what the last tick spent.
        let used = self.energy_used;
        readout.with_energy_used(Arc::new(move || i64::from(used)))
    }

    /// The values `TileEntityMekanism.addContainerTrackers` tracks for this tile
    /// (`TileEntityMekanism.java:925-968`): the redstone set, the heat pair, the energy container
    /// with its adjustable capacity and rate, and `getActive`.
    pub fn menu_values(&self) -> BaseValues {
        let stored = self.heat.stored();
        let heat = Arc::clone(&stored);
        let capacity = Arc::clone(&stored);
        let rates = self.energy.clone();
        BaseValues::new(self.facts, &self.state)
            .with_heat(
                Arc::new(move || heat.heat()),
                Arc::new(move || capacity.capacity()),
            )
            .with_energy(
                Arc::new(self.energy.clone()) as Arc<dyn EnergyContainer>,
                // `ResistiveHeaterEnergyContainer.adjustableRates()`: the player sets the rate, so
                // the capacity and the per-tick rate travel (`TileEntityMekanism.java:957-960`).
                Arc::new(move || rates.energy_per_tick()),
                self.energy.adjustable_rates(),
            )
    }

    /// What this machine tracks: the base list, then [`EXTRA_VALUES`].
    pub fn menu_shape(&self) -> MenuShape {
        let mut shape = self.menu_values().shape();
        shape.extras = EXTRA_VALUES.to_vec();
        shape
    }

    /// The layout of the values [`Self::track_container`] tracks.
    pub fn menu_plan(&self) -> MenuPlan {
        MenuPlan::of(&self.menu_shape())
    }

    /// `TileEntityResistiveHeater.addContainerTrackers`: the base list, then the transfer loss, the
    /// environment loss and `getEnergyUsed` (`TileEntityResistiveHeater.java:163-171`).
    pub fn track_container(&self, tracked: &mut TrackedList) {
        let mut plan = track(tracked, &self.menu_values());
        plan.track_machine(tracked, "transfer_loss", self.last_transfer_loss);
        plan.track_machine(tracked, "environment_loss", self.last_environment_loss);
        plan.track_machine(tracked, "energy_used", self.energy_used);
        debug_assert_eq!(plan, self.menu_plan(), "one layout, both halves");
    }

    /// The machine's own tracked scalars, by the names the menu tracks them under
    /// (`TileEntityResistiveHeater.java:163-171`).
    pub fn menu_value(&self, name: &str) -> Option<MenuScalar> {
        match name {
            "transfer_loss" => Some(MenuScalar::Double(self.last_transfer_loss)),
            "environment_loss" => Some(MenuScalar::Double(self.last_environment_loss)),
            "energy_used" => Some(MenuScalar::Int(self.energy_used)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heat::fixed_ambient;
    use mekanism_api::heat::{AMBIENT_TEMP, HeatHandler};
    use mekanism_containers::heat::BasicHeatCapacitor;
    use mod_api::Direction;

    #[test]
    fn resistive_heater_conducts_to_connected_neighbour_and_falls_back_to_ambient_when_absent() {
        let mut host = crate::test_support::host();
        let sink = BasicHeatCapacitor::create_full(100.0, 1.0, 0.0, None, None).unwrap();
        let adjacent: AdjacentHeat = Arc::new({
            let sink = sink.clone();
            move |_host: &mut dyn ServerHost, side: Direction| {
                (side == Direction::East).then(|| Box::new(sink.clone()) as Box<dyn HeatHandler>)
            }
        });

        let mut connected = ResistiveHeater::new(
            Recipes::installed(),
            fixed_ambient(AMBIENT_TEMP),
            Some(adjacent),
            None,
        );
        let mut isolated = ResistiveHeater::new(
            Recipes::installed(),
            fixed_ambient(AMBIENT_TEMP),
            None,
            None,
        );

        connected.set_energy_usage(1_000);
        isolated.set_energy_usage(1_000);
        host.transaction(|host, tx| -> Result<(), ()> {
            connected
                .energy
                .insert_energy(10_000, host, tx, AutomationType::Internal)
                .unwrap();
            isolated
                .energy
                .insert_energy(10_000, host, tx, AutomationType::Internal)
                .unwrap();
            Ok(())
        })
        .unwrap();

        connected.tick(&mut host);
        isolated.tick(&mut host);

        assert_eq!(connected.energy_used(), 1_000);
        assert!(connected.last_transfer_loss() > 0.0);
        assert!(connected.last_environment_loss() > 0.0);
        assert!(sink.temperature(&mut host) > AMBIENT_TEMP);

        // Absent neighbour produces ambient transfer only (`TileEntityResistiveHeater.java:93`).
        assert_eq!(isolated.energy_used(), 1_000);
        assert_eq!(isolated.last_transfer_loss(), 0.0);
        assert!(isolated.last_environment_loss() > 0.0);
        assert!(isolated.temperature(&mut host) > connected.temperature(&mut host));
    }
}
