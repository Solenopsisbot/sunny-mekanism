// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Seismic Vibrator (`TileEntitySeismicVibrator`).
//!
//! A plain energy machine: it spends its per-tick energy, reads as active, and every two seconds
//! fires the `mekanism:seismic_vibration` game event, which is what the ore scanners listen for.
//! While it vibrates it is in `Mekanism.activeVibrators`, the set a seismic reader asks whether a
//! chunk is being sounded.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `MachineEnergyContainer.input(this, listener)` | [`SeismicVibrator::new`] |
//! | `EnergyInventorySlot.fillOrConvert(energyContainer, …, 143, 35)` | the same |
//! | `onUpdateServer`'s extract-and-active step | [`SeismicVibrator::tick`] |
//! | `ticker % (2 * TICKS_PER_SECOND) == 0` → `gameEvent(SEISMIC_VIBRATION)` | the same |
//! | `Mekanism.activeVibrators` | [`active_vibrators`] |
//! | `onUpdateClient`'s `clientPiston++` | [`SeismicVibrator::client_tick`] |
//! | `addContainerTrackers` (the base list alone) | [`SeismicVibrator::track_container`] |

use std::collections::HashSet;
use std::sync::{Arc, LazyLock, Mutex};

use mekanism_api::AutomationType;
use mekanism_api::energy::EnergyContainer;
use mekanism_api::heat::AMBIENT_TEMP;
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_capabilities::energy::MachineEnergyContainer;
use mekanism_inventory::slot::EnergyInventorySlot;
use mekanism_machines::base::{
    EnergyTile, MachineListener, Recipes, SharedTicks, Upgrades, energy_attribute,
};
use mekanism_machines::conversions::EnergyConversionTable;
use mekanism_tile::facts::TileFacts;
use mekanism_tile::interfaces::TilePos;
use mekanism_tile::menu_data::{BaseValues, MenuPlan, MenuShape, TrackedList, track};
use mekanism_tile::state::SharedState;
use mod_api::{HostTransaction, ServerHost};

/// `SharedConstants.TICKS_PER_SECOND`.
pub const TICKS_PER_SECOND: i32 = 20;

/// The game event a vibrating vibrator fires (`MekanismGameEvents.SEISMIC_VIBRATION`).
pub const SEISMIC_VIBRATION_EVENT: &str = "mekanism:seismic_vibration";

/// `Mekanism.activeVibrators`: the tiles that are currently sounding their chunk.
///
/// The seismic reader (`SeismicReader`) asks it whether a chunk is being vibrated; package E20's
/// worldgen reader and this machine are the only users.
pub fn active_vibrators() -> &'static Mutex<HashSet<TilePos>> {
    static ACTIVE: LazyLock<Mutex<HashSet<TilePos>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
    &ACTIVE
}

/// Whether the vibrator at `tile` is in [`active_vibrators`].
pub fn is_active_vibrator(tile: &TilePos) -> bool {
    active_vibrators()
        .lock()
        .expect("the active vibrator set poisoned")
        .contains(tile)
}

/// The Seismic Vibrator (`TileEntitySeismicVibrator`).
pub struct SeismicVibrator {
    /// The block type's facts (`getBlockType`) and the active flag's state.
    pub state: SharedState,
    /// The support flags the block type declares.
    pub facts: TileFacts,
    /// The energy buffer (`MachineEnergyContainer.input(this, …)`).
    pub energy: MachineEnergyContainer<EnergyTile>,
    /// `energySlot`.
    pub energy_slot: Arc<EnergyInventorySlot>,
    /// `ticker`: the tile's own tick count, which the two-second event is timed by.
    pub ticker: i32,
    /// `clientPiston`: the piston's client-side animation frame (`onUpdateClient`).
    pub client_piston: i32,
    /// What the tile's containers tell the machine (`markForSave`, `unpause`).
    pub listener: MachineListener,
    /// The tile's identity in [`active_vibrators`] (`getTileGlobalPos`), once it has a level.
    tile: Option<TilePos>,
}

impl SeismicVibrator {
    /// The vibrator over its block type, with the charging slot at (143, 35).
    pub fn new(recheck_offset: i32, recipes: Recipes, tile: Option<TilePos>) -> Self {
        let _ = recheck_offset;
        let block_type = block_type("mekanism:seismic_vibrator").expect("a declared machine");
        let listener = MachineListener::new();
        let facts = TileFacts::of(block_type, true);
        let state = SharedState::empty();
        let ticks = Arc::new(SharedTicks::new(1));
        let energy_tile = Arc::new(EnergyTile::new(
            energy_attribute(block_type),
            Upgrades::none(&[]),
            ticks,
        ));
        let energy = MachineEnergyContainer::input(energy_tile, Some(listener.contents()))
            .expect("a valid energy container");
        let energy_slot = EnergyInventorySlot::fill_or_convert(
            Arc::new(energy.clone()) as Arc<dyn EnergyContainer>,
            Arc::new(EnergyConversionTable::new(recipes)),
            Some(listener.contents()),
            143,
            35,
        );
        Self {
            state,
            facts,
            energy,
            energy_slot,
            ticker: 0,
            client_piston: 0,
            listener,
            tile,
        }
    }

    /// The tile's identity in [`active_vibrators`], which the core mod sets when the block entity
    /// is created (`getTileGlobalPos`).
    pub fn set_tile(&mut self, tile: Option<TilePos>) {
        if let Some(old) = self.tile.as_ref()
            && self.tile != tile
        {
            active_vibrators()
                .lock()
                .expect("the active vibrator set poisoned")
                .remove(old);
        }
        self.tile = tile;
        self.update_active_vibrators();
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

    /// `TileEntitySeismicVibrator.onUpdateServer`: the charging slot fills the buffer, one tick's
    /// energy is spent, and every two seconds the tile fires its vibration event.
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        self.ticker = self.ticker.wrapping_add(1);
        self.energy_slot.fill_container_or_convert(host);
        let mut is_active = false;
        if self.can_function() {
            let energy_per_tick = self.energy.energy_per_tick();
            // `TileEntitySeismicVibrator.java:78-86`: only commit the energy extraction when the
            // full per-tick cost is available; partial energy is rolled back without activating.
            let extracted: Result<
                (),
                mod_api::TransactionError<Option<mekanism_api::energy::EnergyTransferError>>,
            > = host.transaction(|host, tx| {
                let amount = self
                    .energy
                    .extract_energy(energy_per_tick, host, tx, AutomationType::Internal)
                    .map_err(Some)?;
                if amount == energy_per_tick {
                    Ok(())
                } else {
                    Err(None)
                }
            });
            match extracted {
                Ok(()) => {
                    is_active = true;
                    // Every two seconds allow for a new vibration to be sent.
                    if fires_event_on(self.ticker)
                        && let Some(tile) = self.tile
                    {
                        // `Level.gameEvent(null, SEISMIC_VIBRATION, worldPosition)`: at the
                        // block's centre, with no source entity.
                        let [x, y, z] = tile.pos;
                        tile.level.game_event(
                            host,
                            SEISMIC_VIBRATION_EVENT,
                            [f64::from(x) + 0.5, f64::from(y) + 0.5, f64::from(z) + 0.5],
                            mod_api::GameEventContext {
                                source_entity: None,
                                affected_state: None,
                            },
                        );
                    }
                }
                Err(mod_api::TransactionError::Aborted(None)) => {}
                Err(mod_api::TransactionError::Aborted(Some(error))) => {
                    log::error!("Seismic vibrator energy extraction failed: {error:?}");
                }
                Err(error) => {
                    log::error!("Seismic vibrator energy transaction failed: {error:?}");
                }
            }
        }
        self.set_active(is_active);
        self.update_active_vibrators();
        // `TileEntityMekanism.onUpdateServer` answers false; the active flag syncs through the
        // block state, not an update packet.
        false
    }

    /// `onUpdateClient`: a running vibrator's piston advances a frame.
    pub fn client_tick(&mut self) {
        if self.is_active() {
            self.client_piston = self.client_piston.wrapping_add(1);
        }
    }

    /// `setActive`: the flag, with the block's deactivation delay.
    fn set_active(&self, active: bool) {
        self.state.lock().active.request(
            active,
            self.facts.is_activatable,
            self.facts.has_active_state,
            mekanism_tile::active::DEFAULT_BLOCK_DEACTIVATION_DELAY,
        );
    }

    /// `updateActiveVibrators`: a running vibrator joins the set, an idle one leaves it.
    fn update_active_vibrators(&self) {
        let Some(tile) = self.tile else {
            return;
        };
        let mut active = active_vibrators()
            .lock()
            .expect("the active vibrator set poisoned");
        if self.is_active() {
            active.insert(tile);
        } else {
            active.remove(&tile);
        }
    }

    /// `setRemoved`: the tile stops sounding its chunk.
    pub fn set_removed(&self) {
        if let Some(tile) = self.tile.as_ref() {
            active_vibrators()
                .lock()
                .expect("the active vibrator set poisoned")
                .remove(tile);
        }
    }

    /// The energy per tick the block type declares (`MekanismConfig.usage.seismicVibrator`).
    pub fn energy_per_tick(&self) -> i32 {
        self.energy.energy_per_tick()
    }

    /// What a machine screen reads from this machine (package D5a's `MachineReadout`): the vibrator
    /// has no recipe errors, so its readout answers no warning lamp.
    pub fn readout(&self) -> mekanism_machine_screens::readout::MachineReadout {
        let energy = Arc::new(self.energy.clone()) as Arc<dyn EnergyContainer>;
        let errors = Arc::new(mekanism_tile::prefab::Errors::new(std::iter::empty()));
        let active_state = self.state.clone_handle();
        let active = Arc::clone(&errors);
        let _ = active;
        let rates = self.energy.clone();
        mekanism_machine_screens::readout::MachineReadout::new(
            energy,
            errors,
            Arc::new(move || active_state.lock().active.current()),
            // A vibrator has no progress bar: `getScaledProgress` is not part of its screen.
            Arc::new(|| 0.0),
            Arc::new(move || rates.energy_per_tick()),
        )
    }

    /// The values `TileEntityMekanism.addContainerTrackers` tracks for this tile
    /// (`TileEntityMekanism.java:925-968`): the redstone set, the energy buffer (the amount alone:
    /// the block supports no upgrades and the container's rates are fixed) and `getActive`.
    pub fn menu_values(&self) -> BaseValues {
        let rates = self.energy.clone();
        BaseValues::new(self.facts, &self.state).with_energy(
            Arc::new(self.energy.clone()) as Arc<dyn EnergyContainer>,
            Arc::new(move || rates.energy_per_tick()),
            self.energy.adjustable_rates(),
        )
    }

    /// What this machine tracks: the base list, and nothing of its own.
    pub fn menu_shape(&self) -> MenuShape {
        self.menu_values().shape()
    }

    /// The layout of the values [`Self::track_container`] tracks.
    pub fn menu_plan(&self) -> MenuPlan {
        MenuPlan::of(&self.menu_shape())
    }

    /// `TileEntitySeismicVibrator` overrides no `addContainerTrackers`: the base list is the whole
    /// menu.
    pub fn track_container(&self, tracked: &mut TrackedList) {
        let plan = track(tracked, &self.menu_values());
        debug_assert_eq!(plan, self.menu_plan(), "one layout, both halves");
    }

    /// The ambient temperature the block's heat capability would report; a vibrator has no heat,
    /// so this is the constant `AMBIENT_TEMP` the screen's temperature line would show.
    pub const fn ambient_temperature(&self) -> f64 {
        AMBIENT_TEMP
    }

    /// The charging slot's stack, for a menu (`getEnergyItem`).
    pub fn energy_slot(&self) -> &Arc<EnergyInventorySlot> {
        &self.energy_slot
    }
}

/// The vibrator's registered ticker, kept for the one number Java reads off the tile
/// (`ticker % 40`), so a test can time the event without a level.
pub fn fires_event_on(ticker: i32) -> bool {
    ticker % (2 * TICKS_PER_SECOND) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `ticker % (2 * TICKS_PER_SECOND) == 0`: the vibration is sent on ticks 40, 80, … and not on
    /// the ticks between, and the first tick of a fresh tile is 1, not 0.
    #[test]
    fn the_vibration_event_is_one_per_two_seconds() {
        assert!(!fires_event_on(1));
        assert!(!fires_event_on(39));
        assert!(fires_event_on(40));
        assert!(fires_event_on(80));
    }

    #[test]
    fn partial_energy_is_not_consumed_and_full_energy_fires_vibration_on_tick_40() {
        let mut host = crate::test_support::host();
        let tile = TilePos::new(host.level.level(), [12, 64, -7]);
        let mut vibrator = SeismicVibrator::new(0, Recipes::installed(), Some(tile));
        let per_tick = vibrator.energy_per_tick();
        assert!(per_tick > 1);

        // Seed strictly less than one tick's cost: transaction must roll back completely.
        let partial = per_tick - 1;
        host.transaction(|host, tx| -> Result<(), ()> {
            vibrator
                .energy
                .insert_energy(partial, host, tx, AutomationType::Internal)
                .unwrap();
            Ok(())
        })
        .unwrap();
        vibrator.tick(&mut host);
        assert_eq!(vibrator.energy.amount_as_long(), i64::from(partial));
        assert!(!vibrator.is_active());
        assert!(!is_active_vibrator(&tile));

        // Supply one tick's energy per tick for 39 more ticks (reaching ticker == 40):
        // joins `active_vibrators` and fires `SEISMIC_VIBRATION_EVENT` on tick 40.
        for _ in 0..39 {
            host.transaction(|host, tx| -> Result<(), ()> {
                vibrator
                    .energy
                    .insert_energy(per_tick, host, tx, AutomationType::Internal)
                    .unwrap();
                Ok(())
            })
            .unwrap();
            vibrator.tick(&mut host);
        }
        assert!(vibrator.is_active());
        assert!(is_active_vibrator(&tile));
        assert_eq!(host.game_events.len(), 1);
        assert_eq!(host.game_events[0].event, SEISMIC_VIBRATION_EVENT);

        vibrator.set_removed();
        assert!(!is_active_vibrator(&tile));
    }
}
