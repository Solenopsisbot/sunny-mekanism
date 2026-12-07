// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `TileEntityFluidicPlenisher`: putting fluid back into the world around and below the machine.
//!
//! The plenisher has two phases. Until it has mapped an area (`finishedCalc`), every operation walks
//! one step of a flood fill from the block below: it takes the first active node whose chunk is
//! loaded, places one bucket of its fluid there if it can, then adds that node's five neighbours
//! (all but `UP`) that still need fluid, and marks the node used. When the used set reaches
//! `general.maxPlenisherNodes` — or the fill runs out of places to go — the area is called done and
//! every later operation just keeps the block below filled. **Each operation places at most one
//! bucket and visits one node plus five neighbours**, so the walk is bounded per tick.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `BASE_TICKS_REQUIRED = TICKS_PER_SECOND` | [`BASE_TICKS_REQUIRED`] |
//! | `MAX_FLUID = 10 * BUCKET_VOLUME` | [`crate::tanks::MAX_FLUID`] |
//! | `activeNodes` (`ObjectLinkedOpenHashSet`) | [`FluidicPlenisher::active_nodes`] |
//! | `usedNodes` (`ObjectOpenHashSet`) | [`FluidicPlenisher::used_nodes`] |
//! | `doPlenish` | [`FluidicPlenisher::do_plenish`] |
//! | `canReplace(level, pos, checkNodes, isPathfinding)` | [`FluidicPlenisher::can_replace`] |
//! | `recalculateUpgrades` | [`FluidicPlenisher::recalculate_upgrades`] |
//! | `reset` (the sneak-click) | [`FluidicPlenisher::reset`] |
//! | `saveAdditional`/`loadAdditional` | [`FluidicPlenisher::save`], [`FluidicPlenisher::load`] |

use std::collections::HashSet;
use std::sync::{Arc, OnceLock};

use mekanism_api::PreconditionError;
use mekanism_api::energy::EnergyContainer;
use mekanism_api::resource::ResourceContainer;
use mekanism_api::upgrade::ids as upgrade_ids;
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_config::MekanismConfig;
use mekanism_containers::fluid::BasicFluidTank;
use mekanism_inventory::slot::{BasicInventorySlot, EnergyInventorySlot, FluidInventorySlot};
use mekanism_machine_screens::MachineReadout;
use mekanism_machine_screens::readout::{TankKind, tracked_tank};
use mekanism_machines::base::{Machine, MachineListener, MachineSlots, Recipes, Upgrades};
use mekanism_screens::screen::MekanismScreen;
use mekanism_tile::menu_data::{BaseValues, MenuPlan, MenuScalar, MenuValues, TrackedList, track};
use mekanism_util::upgrade::get_ticks;
use mod_api::{
    Direction, FluidKey, FluidResource, Host, HostBlockStates, HostTransaction, JavaString,
    LevelRef, ServerHost, Tag,
};

use crate::common::{TransferAbort, can_function, pos_tag, read_pos_tag, set_active};
use crate::place::{DIRECTIONS, MachinePlace, offset};
use crate::pump::SourceBlock;
use crate::tanks;

/// `TileEntityFluidicPlenisher.BASE_TICKS_REQUIRED`: one second.
pub const BASE_TICKS_REQUIRED: i32 = 20;

/// The block this machine is declared as.
pub const BLOCK_ID: &str = "mekanism:fluidic_plenisher";

/// The menu's name for `finishedCalc`, which the server tracks and the screen reads.
pub const FINISHED_CALC: &str = "finished_calc";

/// The menu's name for `usedEnergy`.
pub const USED_ENERGY: &str = "used_energy";

/// The plenisher (`TileEntityFluidicPlenisher`).
pub struct FluidicPlenisher {
    /// The machine's state, energy buffer, upgrades and save keys.
    pub machine: Machine,
    /// The tile's fixed world position for its input tank's validation.
    place: Arc<OnceLock<MachinePlace>>,
    /// The fluid it is placing (`fluidTank`).
    pub tank: Arc<BasicFluidTank>,
    /// The container that fills the tank (`inputSlot = FluidInventorySlot.fill`).
    pub input_slot: Arc<FluidInventorySlot>,
    /// The slot a drained container moves to (`outputSlot`).
    pub output_slot: Arc<BasicInventorySlot>,
    /// The charging slot (`energySlot`).
    pub energy_slot: Arc<EnergyInventorySlot>,
    /// `activeNodes`: the positions the fill still has to visit, in insertion order.
    active_nodes: Vec<[i32; 3]>,
    /// `usedNodes`: the positions it has already decided about.
    used_nodes: HashSet<[i32; 3]>,
    /// `finishedCalc`: whether the area is mapped and only the block below is kept filled.
    finished_calc: bool,
    /// `ticksRequired`: 20, shortened by speed upgrades.
    ticks_required: i32,
    /// `operatingTicks`.
    operating_ticks: i32,
    /// `usedEnergy`: whether the last tick spent any.
    used_energy: bool,
}

impl FluidicPlenisher {
    /// The plenisher: its tank, the container slot that fills it (28, 20), the slot a drained
    /// container moves to (28, 51) and the charging slot (143, 35).
    pub fn new(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        let block_type = block_type(BLOCK_ID).expect("a declared machine");
        let listener = MachineListener::new();
        let place = Arc::new(OnceLock::<MachinePlace>::new());
        let tank_place = Arc::clone(&place);
        let tank = Arc::new(BasicFluidTank::input(
            tanks::MAX_FLUID,
            move |host, resource| {
                let Some(at) = tank_place.get() else {
                    return false;
                };
                resource.fluid().key().is_some_and(|fluid| {
                    at.level.fluid_placeable(host, at.below(), fluid) == Some(true)
                })
            },
            Some(listener.contents()),
        )?);
        let output_slot =
            mekanism_inventory::slot::OutputInventorySlot::at(Some(listener.contents()), 28, 51);
        let input_slot = FluidInventorySlot::fill(
            Arc::clone(&tank) as Arc<dyn mekanism_api::fluid::FluidTank>,
            Some(listener.contents()),
            28,
            20,
        );
        let mut machine = Machine::with_recipes(
            block_type,
            &[],
            BASE_TICKS_REQUIRED,
            MachineSlots::of(
                Some(Arc::clone(input_slot.handler().base())),
                Some(Arc::clone(output_slot.base())),
            )
            // `getFluidTanks()`' order for the menu: the plenisher's tank is filled by its slot,
            // which `with_fluid` would also declare as the machine's fluid slot; the list is all
            // the menu reads, so the order is stated here (`docs/gaps/port-w32.md`).
            .with_fluid_tank_order(vec![Arc::clone(&tank)]),
            upgrades,
            recheck_offset,
            recipes.clone(),
            listener.clone(),
        )?;
        let energy_slot = EnergyInventorySlot::fill_or_convert(
            machine.energy_container(),
            Arc::new(mekanism_machines::conversions::EnergyConversionTable::new(
                recipes,
            )),
            Some(listener.contents()),
            143,
            35,
        );
        machine.slots.energy = Some(Arc::clone(&energy_slot));
        let mut plenisher = Self {
            place,
            machine,
            tank,
            input_slot,
            output_slot: Arc::clone(output_slot.base()),
            energy_slot,
            active_nodes: Vec::new(),
            used_nodes: HashSet::new(),
            finished_calc: false,
            ticks_required: BASE_TICKS_REQUIRED,
            operating_ticks: 0,
            used_energy: false,
        };
        plenisher.recalculate_upgrades();
        Ok(plenisher)
    }

    /// `onUpdateServer`: the charging slot and the container slot move their fluid, then the
    /// operation places one bucket.
    pub fn tick(&mut self, host: &mut dyn ServerHost, place: MachinePlace) -> bool {
        self.place.get_or_init(|| place);
        self.energy_slot.fill_container_or_convert(host);
        self.input_slot.fill_tank_from_slot(host, &self.output_slot);
        let mut client_energy_used = 0;
        if can_function(&self.machine) && self.tank.amount_as_long() >= tanks::BUCKET {
            let energy_per_tick = self.machine.energy.energy_per_tick();
            let placed = host.transaction(|host, tx| -> Result<bool, ()> {
                let extracted = self
                    .machine
                    .energy
                    .inner()
                    .extract_energy(
                        energy_per_tick,
                        host,
                        tx,
                        mekanism_api::AutomationType::Internal,
                    )
                    .map_err(|e| log::error!("Extracting plenisher energy: {e}"))?;
                if extracted != energy_per_tick {
                    return Err(());
                }
                self.operating_ticks += 1;
                if self.operating_ticks >= self.ticks_required {
                    self.operating_ticks = 0;
                    let stored = self.tank.as_stack();
                    let Some(fluid) = stored.resource() else {
                        return Err(());
                    };
                    let Some(fluid) = fluid.fluid().key() else {
                        return Err(());
                    };
                    if self.finished_calc() {
                        // The block below is all that is left: one bucket into it.
                        let below = place.below();
                        if self.can_replace(host, place, below, false, false)
                            && self.place_bucket(host, place, below, fluid)?
                        {
                            return Ok(true);
                        }
                        return Err(());
                    }
                    self.do_plenish(host, place, fluid)?;
                    return Ok(true);
                }
                // Still mapping: the operation spends its energy on the fill either way.
                if !self.finished_calc() {
                    return Ok(true);
                }
                Err(())
            });
            if placed == Ok(true) {
                client_energy_used = energy_per_tick;
            }
        }
        self.used_energy = client_energy_used > 0;
        set_active(&self.machine, client_energy_used > 0);
        false
    }

    /// `doPlenish`: one step of the fill, inside the operation's transaction.
    fn do_plenish(
        &mut self,
        host: &mut dyn ServerHost,
        place: MachinePlace,
        fluid: FluidKey,
    ) -> Result<(), ()> {
        if self.used_nodes.len() >= MekanismConfig::general().max_plenisher_nodes.get() as usize {
            self.finished_calc = true;
            return Ok(());
        }
        if self.active_nodes.is_empty() {
            if self.used_nodes.is_empty() {
                let below = place.below();
                if !self.can_replace(host, place, below, true, true) {
                    self.finished_calc = true;
                    return Ok(());
                }
                self.active_nodes.push(below);
            } else {
                self.finished_calc = true;
                return Ok(());
            }
        }
        let mut to_remove: Vec<[i32; 3]> = Vec::new();
        let active = self.active_nodes.clone();
        for node in &active {
            if place.is_block_loaded(host, *node) {
                // The one node this operation acts on: its bucket, then its neighbours.
                if self.can_replace(host, place, *node, true, false) {
                    self.place_bucket(host, place, *node, fluid)?;
                }
                for direction in DIRECTIONS {
                    if direction == Direction::Up {
                        continue;
                    }
                    let neighbour = offset(*node, direction.normal());
                    if place.is_block_loaded(host, neighbour)
                        && self.can_replace(host, place, neighbour, true, true)
                        && !self.active_nodes.contains(&neighbour)
                    {
                        self.active_nodes.push(neighbour);
                    }
                }
                to_remove.push(*node);
                break;
            }
            to_remove.push(*node);
        }
        for node in &to_remove {
            self.used_nodes.insert(*node);
        }
        self.active_nodes.retain(|node| !to_remove.contains(node));
        Ok(())
    }

    /// Commit one bucket only if the destination also accepted it (TileEntityFluidicPlenisher.java:189-194).
    fn place_bucket(
        &self,
        host: &mut dyn ServerHost,
        place: MachinePlace,
        pos: [i32; 3],
        fluid: FluidKey,
    ) -> Result<bool, ()> {
        let resource = FluidResource::of(&mod_api::FluidStack::new(fluid, tanks::BUCKET as u32));
        match host.transaction(|host, tx| {
            let extracted = self
                .tank
                .extract(
                    &resource,
                    tanks::BUCKET as i32,
                    host,
                    tx,
                    mekanism_api::AutomationType::Internal,
                )
                .map_err(|e| TransferAbort::Failed(format!("bucket extraction: {e}")))?;
            if extracted == tanks::BUCKET as i32
                && place
                    .level
                    .place_fluid(host, pos, fluid, None, true, tx)
                    .map_err(|e| TransferAbort::Failed(format!("placing fluid: {e:?}")))?
            {
                Ok(())
            } else {
                Err(TransferAbort::Refused)
            }
        }) {
            Ok(()) => Ok(true),
            Err(mod_api::TransactionError::Aborted(TransferAbort::Refused)) => Ok(false),
            Err(e) => {
                log::error!("Plenishing {pos:?}: {e}");
                Err(())
            }
        }
    }

    /// `canReplace(level, pos, checkNodes, isPathfinding)`: whether the fill may put its fluid at
    /// `pos`.
    ///
    /// `check_nodes` refuses a position the fill has already decided about, and `is_pathfinding`
    /// says whether a source block there can be walked through (it can while mapping an area, not
    /// when the finished fill keeps the block below topped up). The world read is [`block_facts`];
    /// the rule is [`replaceable_by`].
    pub fn can_replace(
        &self,
        host: &dyn ServerHost,
        place: MachinePlace,
        pos: [i32; 3],
        check_nodes: bool,
        is_pathfinding: bool,
    ) -> bool {
        // An unknown block (an unloaded chunk) cannot be filled.
        let Some(facts) = block_facts(host, place, pos) else {
            return false;
        };
        let stored = self.tank.as_stack();
        let fluid = stored.resource().and_then(|r| r.fluid().key());
        replaceable_by(
            &facts,
            self.used_nodes.contains(&pos),
            check_nodes,
            is_pathfinding,
            fluid.map(|fluid| move || place.level.fluid_placeable(host, pos, fluid) == Some(true)),
        )
    }

    /// Whether the fill has mapped its area (`finishedCalc`, which the screen shows).
    pub fn finished_calc(&self) -> bool {
        self.finished_calc
    }

    /// Whether the last tick spent energy (`usedEnergy`).
    pub fn used_energy(&self) -> bool {
        self.used_energy
    }

    /// The machine's own tracked scalars, by the names the menu tracks them under: `finishedCalc`
    /// and `usedEnergy` (`TileEntityFluidicPlenisher.java:320-326`).
    pub fn menu_value(&self, name: &str) -> Option<MenuScalar> {
        match name {
            FINISHED_CALC => Some(MenuScalar::Bool(self.finished_calc)),
            USED_ENERGY => Some(MenuScalar::Bool(self.used_energy)),
            _ => None,
        }
    }

    /// The positions the fill still has to visit (`activeNodes`), in insertion order.
    pub fn active_nodes(&self) -> &[[i32; 3]] {
        &self.active_nodes
    }

    /// The positions it has decided about (`usedNodes`).
    pub fn used_nodes(&self) -> &HashSet<[i32; 3]> {
        &self.used_nodes
    }

    /// `getTicksRequired`: 20, and five with four speed upgrades.
    pub const fn ticks_required(&self) -> i32 {
        self.ticks_required
    }

    /// `reset()`: forget the mapped area and start again.
    pub fn reset(&mut self) {
        self.active_nodes.clear();
        self.used_nodes.clear();
        self.finished_calc = false;
    }

    /// `recalculateUpgrades`: the speed upgrade shortens the operation.
    pub fn recalculate_upgrades(&mut self) {
        self.machine.recalculate_upgrades();
        let speed = self
            .machine
            .upgrades
            .installed(upgrade_ids::SPEED)
            .min(i32::MAX as u32) as i32;
        let Some(speed_max) = self.machine.upgrades.max_lookup().speed_max else {
            self.ticks_required = BASE_TICKS_REQUIRED;
            return;
        };
        self.ticks_required = get_ticks(BASE_TICKS_REQUIRED, speed, speed_max);
    }

    /// The values the plenisher's menu tracks: a `TileEntityMekanism`'s, since it is not a recipe
    /// machine.
    pub fn tracked_values(&self) -> BaseValues {
        self.machine.menu_values()
    }

    /// `TileEntityFluidicPlenisher.addContainerTrackers`
    /// (`TileEntityFluidicPlenisher.java:320-326`): the base list, then `finishedCalc` and
    /// `usedEnergy`.
    pub fn track_container(&self, tracked: &mut TrackedList) -> MenuPlan {
        let mut plan = track(tracked, &self.tracked_values());
        plan.track_machine(tracked, FINISHED_CALC, self.finished_calc);
        plan.track_machine(tracked, USED_ENERGY, self.used_energy);
        plan
    }

    /// The layout of the values [`Self::track_container`] tracks, for the client's decode.
    pub fn menu_plan(&self) -> MenuPlan {
        let mut tracked = TrackedList::new();
        self.track_container(&mut tracked)
    }

    /// `GuiFluidicPlenisher.addGuiElements`, over the values the menu tracks: the inner screen of
    /// the energy, the finished flag and the stored fluid, the down arrow, the power bar, the fluid
    /// gauge and the energy tab.
    pub fn add_elements(
        &self,
        screen: &mut MekanismScreen,
        read: &MachineReadout,
        values: &MenuValues,
    ) {
        let fluid = tracked_tank(values, 0, crate::tanks::MAX_FLUID, TankKind::Fluid);
        let flags = values.clone();
        let finished: Arc<dyn Fn() -> bool + Send + Sync> =
            Arc::new(move || flags.bool_at(FINISHED_CALC));
        mekanism_machine_screens::simple::fluidic_plenisher(screen, read, &fluid, finished);
    }

    /// `saveAdditional`: the tile's own state, the operation's tick, whether the area is done and
    /// both node sets.
    pub fn save(&self, tag: &mut mod_api::Compound) {
        self.machine.save(tag);
        self.save_fields(tag);
    }

    /// Writes this tile's fields after the base machine has saved its state and upgrades.
    pub fn save_fields(&self, tag: &mut mod_api::Compound) {
        tag.insert(
            JavaString::from(mekanism_api::serialization_constants::PROGRESS),
            Tag::Int(self.operating_ticks),
        );
        tag.insert(
            JavaString::from(mekanism_api::serialization_constants::FINISHED),
            Tag::Byte(i8::from(self.finished_calc())),
        );
        if !self.active_nodes.is_empty() {
            tag.insert(
                JavaString::from(mekanism_api::serialization_constants::ACTIVE_NODES),
                Tag::List(self.active_nodes.iter().map(|pos| pos_tag(*pos)).collect()),
            );
        }
        if !self.used_nodes.is_empty() {
            tag.insert(
                JavaString::from(mekanism_api::serialization_constants::USED_NODES),
                Tag::List(self.used_nodes.iter().map(|pos| pos_tag(*pos)).collect()),
            );
        }
    }

    /// `loadAdditional`.
    pub fn load(&mut self, host: &dyn Host, tag: &mod_api::Compound) {
        self.machine.load_with_host(host, tag);
        self.operating_ticks = match tag.get(&JavaString::from(
            mekanism_api::serialization_constants::PROGRESS,
        )) {
            Some(Tag::Int(value)) => *value,
            _ => 0,
        };
        self.finished_calc = matches!(
            tag.get(&JavaString::from(
                mekanism_api::serialization_constants::FINISHED
            )),
            Some(Tag::Byte(1))
        );
        for key in [
            mekanism_api::serialization_constants::ACTIVE_NODES,
            mekanism_api::serialization_constants::USED_NODES,
        ] {
            if let Some(Tag::List(entries)) = tag.get(&JavaString::from(key)) {
                for entry in entries {
                    if let Some(pos) = read_pos_tag(entry) {
                        if key == mekanism_api::serialization_constants::ACTIVE_NODES {
                            self.active_nodes.push(pos);
                        } else {
                            self.used_nodes.insert(pos);
                        }
                    }
                }
            }
        }
    }
}

/// The level a plenisher places into, for a caller that has only the host.
pub fn level_of(place: MachinePlace) -> LevelRef {
    place.level
}

/// What the level says about one position for [`replaceable_by`]
/// (`BlockState`/`FluidState`/`BlockState.isAir`/`canBeReplaced`/`LiquidBlockContainer`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlockFacts {
    /// The block there is air (`state.isAir()`).
    pub air: bool,
    /// The fluid the block holds, if any (`state.getFluidState()`), and whether it is a source.
    pub fluid: Option<SourceBlock>,
    /// `state.canBeReplaced()`.
    pub replaceable: bool,
    /// The block is a `LiquidBlockContainer` (`BlockState.getBlock() instanceof LiquidBlockContainer`).
    pub liquid_container: bool,
}

/// `canReplace`'s rule, given what the level says about the position.
/// A filled tank asks the level about that particular fluid after the air and fluid-state checks.
pub fn replaceable_by(
    facts: &BlockFacts,
    used: bool,
    check_nodes: bool,
    is_pathfinding: bool,
    tank_fluid: Option<impl FnOnce() -> bool>,
) -> bool {
    if check_nodes && used {
        return false;
    }
    if facts.air {
        return true;
    }
    if let Some(source) = &facts.fluid {
        // There is a fluid in the spot: a source only while mapping, any flowing block always.
        return if source.source { is_pathfinding } else { true };
    }
    match tank_fluid {
        // An empty tank: anything replaceable, or a liquid container that could take fluid.
        None => facts.replaceable || facts.liquid_container,
        // A fluid to place: anything it can replace, or a liquid container that could hold it.
        Some(placeable) => placeable(),
    }
}

/// `WorldUtils.getBlockState` + the state's block facts at `pos`: `None` when the chunk is not
/// loaded.
pub fn block_facts(
    host: &dyn ServerHost,
    place: MachinePlace,
    pos: [i32; 3],
) -> Option<BlockFacts> {
    let state = place.block_state(host, pos)?;
    let states = host.block_states();
    let fluid = state
        .fluid_state(&states)
        .filter(|fluid| !fluid.is_empty())
        .map(|fluid| SourceBlock {
            fluid: fluid.fluid,
            source: fluid.is_source(),
        });
    Some(BlockFacts {
        air: states.is_air(state)?,
        fluid,
        replaceable: states.replaceable(state)?,
        liquid_container: states.is_liquid_block_container(state)?,
    })
}
