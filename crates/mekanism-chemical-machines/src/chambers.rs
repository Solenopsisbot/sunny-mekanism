// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Chemical Injection Chamber and the Purification Chamber (`TileEntityChemicalInjectionChamber`,
//! `TileEntityPurificationChamber`).
//!
//! The two chambers differ in their block and recipe type. Both select statistical mechanics from
//! `MekanismConfig.usage.randomizedConsumption` when constructed. Their shared frame is
//! `TileEntityAdvancedElectricMachine`, which package E1 already ported: the item input at (64, 17),
//! the chemical slot at (64, 53), the output at (116, 35), the charging slot at (39, 35), the
//! 210-unit tank, the per-tick chemical drain with the saved `used_so_far` and the two cached-recipe
//! shapes ([`cached_item_chemical`](mekanism_machines::advanced::cached_item_chemical)).
//!
//! What is this crate's is the two recipe types: each is a [`Held`] wrapper over package B5b's
//! recipe, so the machine's cache can name it (see [`crate::recipe`]).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TRACKED_ERROR_TYPES` | [`ADVANCED_ELECTRIC_ERRORS`] (E1's frame constant) |
//! | `BASE_TICKS_REQUIRED = 10 * 20` | [`CHAMBER_BASE_TICKS`] |
//! | `MAX_GAS = 210` | [`MAX_CHAMBER_GAS`] |
//! | `getRecipeType()` | [`MachineRecipe::find`] over `injecting`/`purifying` |
//! | `createNewCachedRecipe` | [`cached_item_chemical`] |
//! | `useStatisticalMechanics()` | [`StatRandom::configured`] |

use std::sync::Arc;
use std::sync::atomic::Ordering;

use mekanism_api::PreconditionError;
use mekanism_api::chemical::{ChemicalResource, ChemicalStack};
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_inventory::slot::{EnergyInventorySlot, InputInventorySlot, OutputInventorySlot};
use mekanism_machines::advanced::{
    ADVANCED_ELECTRIC_BASE_TICKS, ADVANCED_ELECTRIC_ERRORS, MAX_GAS, accepts_chemical,
    advanced_slots, cached_item_chemical, chemical_usage, configure_chemical_usage,
};
use mekanism_machines::base::{LookupKind, Machine, MachineListener, Recipes, Upgrades, accepts};
use mekanism_machines::conversions::EnergyConversionTable;
use mekanism_machines::recipe::{MachineRecipe, ProgressMachine};
use mekanism_recipes::basic::{BasicInjectingRecipe, BasicPurifyingRecipe};
use mekanism_recipes::cache::CachedRecipe;
use mekanism_util::stat::{StatRandom, StatSeedError};
use mod_api::{ItemStack, ServerHost};

use crate::recipe::Held;

/// `TileEntityAdvancedElectricMachine.BASE_TICKS_REQUIRED`: `10 * SharedConstants.TICKS_PER_SECOND`.
pub const CHAMBER_BASE_TICKS: i32 = ADVANCED_ELECTRIC_BASE_TICKS;

/// `TileEntityAdvancedElectricMachine.MAX_GAS`: the tank's capacity, 210 units.
pub const MAX_CHAMBER_GAS: i64 = MAX_GAS;

impl MachineRecipe for Held<BasicInjectingRecipe> {
    type Kind = ();

    fn find(machine: &Machine, (): (), cache_index: i32) -> Option<Arc<Self>> {
        let process = machine
            .slots
            .process(cache_index)
            .expect("the injection chamber's item slots");
        let item = process.item_input();
        let chemical = machine.slots.chemical_input();
        let table = machine.table()?;
        table
            .injecting
            .cache
            .find_first_recipe(&item, &chemical)
            .map(|recipe| Arc::new(Held::new(Arc::clone(recipe))))
    }

    fn cached(
        machine: &Machine,
        (): (),
        cache_index: i32,
        recipe: Arc<Self>,
    ) -> Box<dyn CachedRecipe<Self>> {
        cached_item_chemical(machine, cache_index, recipe, chemical_usage(machine))
    }
}

impl MachineRecipe for Held<BasicPurifyingRecipe> {
    type Kind = ();

    fn find(machine: &Machine, (): (), cache_index: i32) -> Option<Arc<Self>> {
        let process = machine
            .slots
            .process(cache_index)
            .expect("the purification chamber's item slots");
        let item = process.item_input();
        let chemical = machine.slots.chemical_input();
        let table = machine.table()?;
        table
            .purifying
            .cache
            .find_first_recipe(&item, &chemical)
            .map(|recipe| Arc::new(Held::new(Arc::clone(recipe))))
    }

    fn cached(
        machine: &Machine,
        (): (),
        cache_index: i32,
        recipe: Arc<Self>,
    ) -> Box<dyn CachedRecipe<Self>> {
        cached_item_chemical(machine, cache_index, recipe, chemical_usage(machine))
    }
}

/// Construction can fail while building the machine or seeding its statistical usage stream.
#[derive(Debug)]
pub enum ChamberError {
    Machine(PreconditionError),
    RandomSeed(StatSeedError),
}

impl From<PreconditionError> for ChamberError {
    fn from(error: PreconditionError) -> Self {
        Self::Machine(error)
    }
}

impl From<StatSeedError> for ChamberError {
    fn from(error: StatSeedError) -> Self {
        Self::RandomSeed(error)
    }
}

impl std::fmt::Display for ChamberError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Machine(error) => error.fmt(f),
            Self::RandomSeed(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for ChamberError {}

/// A chemical chamber: the shared `TileEntityAdvancedElectricMachine` frame over one recipe type.
pub struct Chamber<R: MachineRecipe<Kind = ()>> {
    /// The machine and its one recipe cache.
    pub machine: ProgressMachine<R>,
}

impl<R: MachineRecipe<Kind = ()> + 'static> Chamber<R> {
    /// The advanced electric machine over `block_id`, with Java's slot layout: the item input at
    /// (64, 17), the chemical slot at (64, 53), the output at (116, 35) and the charging slot at
    /// (39, 35).
    pub(crate) fn build(
        block_id: &'static str,
        lookup: LookupKind,
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
        stream: Option<StatRandom>,
    ) -> Result<Self, PreconditionError> {
        let block_type = block_type(block_id).expect("a declared machine");
        let listener = MachineListener::new();
        let input = InputInventorySlot::at_validated(
            accepts(recipes.clone(), lookup),
            Some(listener.contents()),
            64,
            17,
        );
        let output = OutputInventorySlot::at(Some(listener.contents()), 116, 35);
        let mut machine = Machine::with_recipes(
            block_type,
            &ADVANCED_ELECTRIC_ERRORS,
            CHAMBER_BASE_TICKS,
            advanced_slots(
                &recipes,
                lookup,
                &input,
                &output,
                &listener,
                stream.is_none(),
            ),
            upgrades,
            recheck_offset,
            recipes.clone(),
            listener.clone(),
        )?
        .with_used_so_far();
        configure_chemical_usage(&mut machine, stream);
        let container = machine.energy_container();
        machine.slots.energy = Some(EnergyInventorySlot::fill_or_convert(
            container,
            Arc::new(EnergyConversionTable::new(recipes)),
            Some(listener.contents()),
            39,
            35,
        ));
        Ok(Self {
            machine: ProgressMachine::new(machine, ()),
        })
    }

    /// `TileEntityAdvancedElectricMachine.onUpdateServer`.
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        self.machine.tick(host)
    }

    /// The chemical the current operation has spent (`usedSoFar`).
    pub fn used_so_far(&self) -> i32 {
        self.machine
            .machine
            .used_so_far
            .as_ref()
            .map_or(0, |used| used.load(Ordering::Relaxed))
    }

    /// Whether the tank takes `chemical` (`containsRecipeB`, the tank's validator).
    pub fn accepts_chemical(&self, kind: LookupKind, chemical: &ChemicalResource) -> bool {
        accepts_chemical(&self.machine.machine.recipes, kind, chemical)
    }

    /// Whether `input` is something the type has a recipe for (`containsRecipeAB`'s item half, the
    /// item slot's own validator).
    pub fn contains_recipe(&self, kind: LookupKind, input: &Option<ItemStack>) -> bool {
        self.machine
            .machine
            .table()
            .is_some_and(|table| kind.contains(&table, input))
    }

    /// The chemical the tank holds (`chemicalTank.resource()`), with its amount.
    pub fn chemical(&self) -> ChemicalStack {
        self.machine.machine.slots.chemical_input()
    }
}

impl Chamber<Held<BasicInjectingRecipe>> {
    /// `TileEntityChemicalInjectionChamber`: `mekanism:chemical_injection_chamber`, the
    /// `mekanism:injecting` type and the shared advanced electric frame.
    pub fn injection_chamber(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, ChamberError> {
        Ok(Self::build(
            "mekanism:chemical_injection_chamber",
            LookupKind::Injecting,
            upgrades,
            recheck_offset,
            recipes,
            StatRandom::configured()?,
        )?)
    }
}

impl Chamber<Held<BasicPurifyingRecipe>> {
    /// `TileEntityPurificationChamber`: `mekanism:purification_chamber`, the `mekanism:purifying`
    /// type and the shared advanced electric frame.
    pub fn purification_chamber(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, ChamberError> {
        Ok(Self::build(
            "mekanism:purification_chamber",
            LookupKind::Purifying,
            upgrades,
            recheck_offset,
            recipes,
            StatRandom::configured()?,
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dissolution::DissolutionChamber;
    use crate::test_support::{charge, fill_tank, host, item, put, table};
    use mekanism_api::resource::ResourceContainer;

    #[test]
    fn chambers_share_the_java_draw_order_through_a_stall_and_a_zero_use_tick() {
        // Mekanism ae01d09a, StatUtils.java:14–24 evaluated with java.util.Random(402L).
        // The first four draws at mean one are [2, 0, 1, 0]. With mean ten the fourth is 6.
        let stream = StatRandom::seeded(402);
        let recipes = Recipes::fixed(table());
        let mut host = host();
        let mut injecting = Chamber::<Held<BasicInjectingRecipe>>::build(
            "mekanism:chemical_injection_chamber",
            LookupKind::Injecting,
            Upgrades::none(&[]),
            0,
            recipes.clone(),
            Some(stream.clone()),
        )
        .unwrap();
        let mut dissolution = DissolutionChamber::with_usage(
            Upgrades::for_block(block_type("mekanism:chemical_dissolution_chamber").unwrap()),
            0,
            recipes,
            Some(stream),
        )
        .unwrap();
        let input = injecting.machine.machine.slots.input.clone().unwrap();
        let tank = injecting.machine.machine.slots.tank.clone().unwrap();
        put(&input, item("minecraft:coal", 1));
        fill_tank(&tank, "mekanism:hydrogen", 1);
        charge(&injecting.machine.machine, &mut host);
        injecting.tick(&mut host);
        assert_eq!(tank.amount_as_long(), 1);
        assert_eq!(input.as_item_stack(), Some(item("minecraft:coal", 1)));
        assert_eq!(injecting.machine.machine.state.lock().progress, 0);
        assert_eq!(injecting.used_so_far(), 0);

        let ore = dissolution.machine.machine.slots.input.clone().unwrap();
        put(&ore, item("minecraft:iron_ore", 1));
        // A restored over-capacity container still holds its full long amount.
        const STORED: i64 = 3_000_000_000;
        fill_tank(&dissolution.input_tank, "mekanism:hydrogen", STORED);
        charge(&dissolution.machine.machine, &mut host);
        dissolution.tick(&mut host);
        assert_eq!(dissolution.machine.machine.state.lock().progress, 1);
        assert_eq!(dissolution.input_tank.amount_as_long(), STORED);
        assert_eq!(dissolution.used_so_far(), 0);

        fill_tank(&tank, "mekanism:hydrogen", 10);
        injecting.tick(&mut host);
        assert_eq!(tank.amount_as_long(), 9);
        assert_eq!(injecting.machine.machine.state.lock().progress, 1);
        assert_eq!(injecting.used_so_far(), 1);

        // UpgradeUtils.java:107–114: four speed upgrades, no chemical upgrades, max eight.
        // The loaded component requests recalculation before the next server recipe tick.
        let mut saved = mod_api::Compound::new();
        dissolution.machine.save(&mut saved);
        saved.insert(
            "component_upgrade".into(),
            mod_api::Tag::compound([(
                "upgrades",
                mod_api::Tag::compound([("mekanism:speed", mod_api::Tag::Int(4))]),
            )]),
        );
        dissolution.machine.load(&saved);
        assert!(dissolution.machine.machine.tick_upgrades(&mut host));
        dissolution.machine.recalculate_upgrades();
        charge(&dissolution.machine.machine, &mut host);
        dissolution.tick(&mut host);
        assert_eq!(dissolution.used_so_far(), 6);
        assert_eq!(dissolution.input_tank.amount_as_long(), STORED - 6);
        assert_eq!(ore.as_item_stack(), Some(item("minecraft:iron_ore", 1)));
    }

    #[test]
    fn only_a_statistical_chamber_reserves_its_gas_from_external_extraction() {
        // TileEntityAdvancedElectricMachine.java:148–150,181–183.
        use mekanism_api::AutomationType::{External, Manual};
        use mod_api::HostTransaction;
        let mut host = host();
        let recipes = Recipes::fixed(table());
        let oxygen = ChemicalResource::parse("mekanism:oxygen").unwrap();
        for (stream, external) in [(None, 1), (Some(StatRandom::seeded(0)), 0)] {
            let chamber = Chamber::<Held<BasicPurifyingRecipe>>::build(
                "mekanism:purification_chamber",
                LookupKind::Purifying,
                Upgrades::none(&[]),
                0,
                recipes.clone(),
                stream,
            )
            .unwrap();
            let tank = chamber.machine.machine.slots.tank.as_ref().unwrap();
            fill_tank(tank, "mekanism:oxygen", 10);
            host.transaction(|host, tx| {
                assert_eq!(tank.extract(&oxygen, 1, host, tx, External)?, external);
                assert_eq!(tank.extract(&oxygen, 1, host, tx, Manual)?, 1);
                Ok::<_, mekanism_api::resource::TransferError>(())
            })
            .unwrap();
            assert_eq!(tank.amount_as_long(), 9 - i64::from(external));
        }
    }
}
