// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `TileEntityGenerator`'s state, and the readings a generator's tick needs from the world
//! (`GeneratorEnv`).
//!
//! Java's `TileEntityGenerator` is a `TileEntityMekanism` with an output-only energy container and
//! a cached list of neighbours to push to. In the port the state and the arithmetic are here and
//! the generator kinds next to it. The module's block entity Part owns these values and
//! exposes their buffers to neighbours.
//!
//! # The readings, not the world
//!
//! A generator's tick reads at most seven things from the world: the sun's brightness, whether it
//! can see the sun, whether the sky is clear above it, the world's height limits, its logical
//! height, whether it is in an ultrawarm dimension, and how many of its sides touch lava. Those are
//! [`GeneratorEnv`], filled once per tick at the edge, so the arithmetic below is a plain function
//! of numbers and can be tested against Java's values (`crates/mekanism-machines/PORTING.md` §3.8
//! takes the same reading for the recipes).
//!
//! Where a reading has no Sunrise equivalent yet it is still a plain number here and the gap is
//! recorded: the sun's brightness is `EnvironmentAttributes.SKY_LIGHT_FACTOR` (`docs/gaps/port-a6.md`),
//! and the cooking-fuel burn time a heat or bio generator divides by is a data component
//! (`docs/gaps/port-f1a.md`).

use mekanism_api::energy::EnergyContainer;
use mekanism_capabilities::energy::{BasicEnergyContainer, VariableCapacityEnergyContainer};
use mod_api::{HostTransaction, ServerHost};
use std::sync::Arc;

/// Adapts a generator's single fuel tank through the standard Mekanism handler.
pub struct FuelTank<C>(pub Arc<C>);

impl<R, C> mekanism_api::resource::MekanismResourceHandler<R> for FuelTank<C>
where
    R: Clone + PartialEq + Send + Sync + 'static,
    C: mekanism_api::resource::ResourceContainer<R>,
{
    type Container = C;
    fn containers(&self) -> &[C] {
        std::slice::from_ref(self.0.as_ref())
    }
}

/// Item slots in Java handler order. The engine owns the saved stacks. Each
/// conversion and its write back to the resident slot share one transaction.
pub struct GeneratorInventory {
    energy: Arc<mekanism_inventory::slot::EnergyInventorySlot>,
    fuel: Option<FuelSlot>,
}

pub enum FuelSlot {
    Chemical(Arc<mekanism_inventory::slot::ChemicalInventorySlot>),
    Fluid {
        slot: Arc<mekanism_inventory::slot::FluidInventorySlot>,
        fluid: &'static str,
        value: crate::slots::FluidFuelCalculator,
    },
}

impl FuelSlot {
    pub fn chemical(tank: Arc<dyn mekanism_api::chemical::ChemicalTank>) -> Self {
        Self::Chemical(mekanism_inventory::slot::ChemicalInventorySlot::fill(
            tank, None, 17, 35,
        ))
    }

    pub fn heat(tank: Arc<dyn mekanism_api::fluid::FluidTank>) -> Self {
        let bucket = mod_api::Identifier::parse("minecraft:lava_bucket").expect("lava bucket id");
        Self::Fluid {
            slot: mekanism_inventory::slot::FluidInventorySlot::fill(tank, None, 17, 35),
            fluid: crate::slots::LAVA_FLUID,
            value: Arc::new(move |host, item| {
                crate::slots::heat_fuel_value(
                    host.item_burn_time(item.item()).unwrap_or_default(),
                    host.item_key(&bucket)
                        .and_then(|key| host.item_burn_time(key))
                        .unwrap_or_default(),
                )
            }),
        }
    }

    pub fn bio(
        tank: Arc<dyn mekanism_api::fluid::FluidTank>,
        config: Arc<crate::config::GeneratorsConfig>,
    ) -> Self {
        let item_tag = mod_api::Identifier::parse(crate::tags::BIO_FUEL_TAG).expect("biofuel tag");
        let block_tag = mod_api::Identifier::parse("c:fuels/block/bio").expect("biofuel block tag");
        Self::Fluid {
            slot: mekanism_inventory::slot::FluidInventorySlot::fill(tank, None, 17, 35),
            fluid: crate::slots::BIOETHANOL_FLUID,
            value: Arc::new(move |host, item| {
                let tags = host.tags();
                let matches = |tag| {
                    tags.key(tag)
                        .and_then(|key| item.item().is_in_tag(tags, key.typed()))
                        == Some(true)
                };
                crate::slots::bio_fuel_value(
                    config.bio_fuel_per_item.get(),
                    matches(&item_tag),
                    matches(&block_tag),
                )
            }),
        }
    }

    fn base(&self) -> &mekanism_inventory::slot::BasicInventorySlot {
        match self {
            Self::Chemical(slot) => slot.handler().base(),
            Self::Fluid { slot, .. } => slot.handler().base(),
        }
    }
}

impl GeneratorInventory {
    pub fn bind(
        generator: &Generator,
        fuel: Option<FuelSlot>,
        entity: mod_api::BlockEntityRef,
        contents: &[Option<mod_api::ItemStack>; 2],
    ) -> Self {
        let energy = mekanism_inventory::slot::EnergyInventorySlot::drain(
            generator.energy_container(),
            None,
            143,
            35,
        );
        let energy_index = u32::from(fuel.is_some());
        energy.base().bind_container_slot(
            entity,
            energy_index,
            contents[energy_index as usize].as_ref(),
        );
        if let Some(fuel) = &fuel {
            fuel.base()
                .bind_container_slot(entity, 0, contents[0].as_ref());
        }
        Self { energy, fuel }
    }

    pub fn tick(&self, host: &mut dyn ServerHost) {
        Self::transfer(host, self.energy.base(), |host| {
            self.energy.drain_container_into_slot(host)
        });
        if let Some(fuel) = &self.fuel {
            Self::transfer(host, fuel.base(), |host| match fuel {
                FuelSlot::Chemical(slot) => slot.fill_tank_in_place(host),
                FuelSlot::Fluid { slot, fluid, value } => {
                    crate::slots::fill_or_burn(host, slot, fluid, value)
                }
            });
        }
    }

    fn transfer(
        host: &mut dyn ServerHost,
        slot: &mekanism_inventory::slot::BasicInventorySlot,
        transfer: impl FnOnce(&mut dyn ServerHost) -> bool,
    ) {
        if let Err(error) = slot.refresh_container(host) {
            log::error!("Cannot read generator inventory: {error:?}");
            return;
        }
        if !slot.is_empty() {
            match host.transaction(|host, _| transfer(host).then_some(()).ok_or(())) {
                Ok(()) | Err(mod_api::TransactionError::Aborted(())) => {}
                Err(error) => log::error!("Generator inventory transfer failed: {error:?}"),
            }
        }
    }
}

/// Runs a generator transfer that commits only when all required operations succeed.
/// An incomplete transfer rolls back and returns `Ok(None)`, preserving actual transaction errors.
pub fn conditional_transfer<T, E>(
    host: &mut dyn ServerHost,
    transfer: impl FnOnce(&mut dyn ServerHost, &mod_api::TransactionContext) -> Result<Option<T>, E>,
) -> Result<Option<T>, mod_api::TransactionError<E>> {
    use mod_api::TransactionError;
    match host.transaction(|host, tx| transfer(host, tx).map_err(Some)?.ok_or(None)) {
        Ok(value) => Ok(Some(value)),
        Err(TransactionError::Aborted(None)) => Ok(None),
        Err(TransactionError::Aborted(Some(error))) => Err(TransactionError::Aborted(error)),
        Err(TransactionError::InvalidContext) => Err(TransactionError::InvalidContext),
        Err(TransactionError::Unavailable) => Err(TransactionError::Unavailable),
        Err(TransactionError::CommitRefused) => Err(TransactionError::CommitRefused),
    }
}

/// The readable state of the world around a generator, filled once per tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GeneratorEnv {
    /// The sun's brightness at the generator, `0..=1` (`LightLevelUtils.getSunBrightness`: the
    /// `minecraft:sky_light_factor` environment attribute, which includes vanilla's rain penalty).
    pub sun_brightness: f32,
    /// Whether the generator can see the sun at all (`LightLevelUtils.canSeeSun`).
    pub sees_sun: bool,
    /// Whether the block above a wind generator's top cell can see the sky, and that cell is not
    /// fluid-logged (`TileEntityWindGenerator.getMultiplier`).
    pub sky_clear: bool,
    /// The world's minimum build height (`Level.getMinY`).
    pub min_y: i32,
    /// The world's maximum build height (`Level.getMaxY`).
    pub max_y: i32,
    /// The dimension's logical height (`DimensionType.logicalHeight`).
    pub logical_height: i32,
    /// Whether the dimension is ultrawarm, which vanilla uses only for the Nether
    /// (`TileEntityHeatGenerator.getBoost`).
    pub ultrawarm: bool,
    /// How many sides of the generator touch lava, counting the block itself when it is
    /// lava-logged, so `0..=7`.
    pub lava_sides: i32,
    /// The dimension carries the `c:no_wind` tag (`MekanismAPITags.DimensionTypes.NO_WIND`).
    pub no_wind: bool,
}

impl Default for GeneratorEnv {
    fn default() -> Self {
        Self {
            sun_brightness: 0.0,
            sees_sun: false,
            sky_clear: false,
            min_y: -64,
            max_y: 319,
            logical_height: 384,
            ultrawarm: false,
            lava_sides: 0,
            no_wind: false,
        }
    }
}

impl GeneratorEnv {
    /// A clear midday in the overworld: brightness 1, the sun visible, the sky clear.
    pub fn midday() -> Self {
        Self {
            sun_brightness: 1.0,
            sees_sun: true,
            sky_clear: true,
            ..Self::default()
        }
    }

    /// The env with the sun hidden, as night or a roofed room gives.
    pub fn without_sun(mut self) -> Self {
        self.sun_brightness = 0.0;
        self.sees_sun = false;
        self
    }
}

/// The generator base (`TileEntityGenerator`): an output-only energy buffer, the active flag and
/// the production the last tick made.
///
/// The buffer is `VariableCapacityEnergyContainer.output` over the block type's
/// `AttributeEnergyStorage` capacity, so a config change takes effect on the next read, and energy
/// may be extracted by anything but only inserted by the generator itself
/// (`EnergyContainerBuilder.generatorCreator`).
pub struct Generator {
    energy: BasicEnergyContainer,
    capacity: i64,
    active: bool,
    last_production: i32,
}

impl Generator {
    /// A generator whose buffer holds `capacity` energy.
    pub fn new(capacity: i64) -> Self {
        let energy = VariableCapacityEnergyContainer::output(move || capacity, None)
            .expect("a generator's fixed capacity is non-negative");
        Self {
            energy,
            capacity,
            active: false,
            last_production: 0,
        }
    }

    /// The energy container, as a capability hands it out.
    pub fn energy_container(&self) -> Arc<dyn EnergyContainer> {
        Arc::new(self.energy.clone())
    }

    /// Another handle to this simulation's transactional buffer.
    pub fn buffer(&self) -> BasicEnergyContainer {
        self.energy.clone()
    }

    /// A Sunrise endpoint over the same journalled buffer.
    pub fn endpoint(&self) -> impl mod_api::EnergyHandler + use<> {
        mekanism_api::energy::EnergyHandlerAdapter::external(self.energy.clone())
    }

    /// The buffer's capacity.
    pub const fn capacity(&self) -> i64 {
        self.capacity
    }

    /// Stored energy.
    pub fn stored(&self) -> i64 {
        self.energy.amount_as_long()
    }

    /// Whether the generator produced anything last tick (`setActive`).
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// Sets the active flag (`setActive`).
    pub fn set_active(&mut self, active: bool) {
        self.active = active;
    }

    /// What the last tick produced (`getProductionRate`).
    pub const fn last_production(&self) -> i32 {
        self.last_production
    }

    /// Records what this tick produced (`lastProductionAmount`).
    pub fn set_last_production(&mut self, amount: i32) {
        self.last_production = amount;
    }

    /// Inserts `amount` energy in a transaction and records what fitted, which is what every
    /// generator's tick does (`energyContainer.insert(amount, transaction, AutomationType.INTERNAL)`).
    ///
    /// Returns the energy that fitted. A failed transaction records 0, as Java's aborted
    /// sub-transaction leaves the buffer unchanged.
    pub fn produce(&mut self, host: &mut dyn ServerHost, amount: i32) -> i32 {
        if amount <= 0 {
            self.last_production = 0;
            return 0;
        }
        let energy = &self.energy;
        let inserted = match host.transaction(|host, tx| {
            energy.insert_energy(amount, host, tx, mekanism_api::AutomationType::Internal)
        }) {
            Ok(inserted) => inserted,
            Err(error) => {
                log::error!("Generator energy production failed: {error:?}");
                self.last_production = 0;
                return 0;
            }
        };
        self.last_production = inserted;
        inserted
    }

    /// Sets the stored energy directly, for a load or a test.
    pub fn set_stored(&self, amount: i64, host: &mut dyn ServerHost) -> bool {
        host.transaction(|host, tx| {
            self.energy
                .set_energy(amount, Some((host, tx)))
                .map_err(|error| format!("{error:?}"))
        })
        .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::testing::FakeHost;

    #[test]
    fn binding_restores_java_handler_order_for_fuelled_and_solar_generators() {
        // TileEntityGasGenerator.java:67-72 adds fuel then energy.
        // TileEntitySolarGenerator.java:52-55 adds only energy, at index zero.
        use mod_api::prelude::ItemsHost;
        use mod_api::{Identifier, ItemStack, LevelHost};

        let mut host = FakeHost::new();
        let id = Identifier::parse("minecraft:stone").unwrap();
        host.registries.resolve_items([id.clone()]).unwrap();
        let item = host.item_key(&id).unwrap();
        let first = ItemStack::new(item, 2).unwrap();
        let second = ItemStack::new(item, 3).unwrap();
        host.level.block_entity([0, 0, 0]).with_items(2);
        let entity = LevelHost::block_entity(&host, [0, 0, 0]).unwrap();
        let gas = crate::gas::GasGenerator::new(100, 100);
        let slots = GeneratorInventory::bind(
            &gas.base,
            Some(FuelSlot::chemical(gas.fuel_tank.clone())),
            entity,
            &[Some(first.clone()), Some(second.clone())],
        );
        assert_eq!(
            slots.fuel.unwrap().base().as_item_stack(),
            Some(first.clone())
        );
        assert_eq!(slots.energy.base().as_item_stack(), Some(second));
        let slots = GeneratorInventory::bind(
            &Generator::new(100),
            None,
            entity,
            &[Some(first.clone()), None],
        );
        assert_eq!(slots.energy.base().as_item_stack(), Some(first));
    }

    #[test]
    fn incomplete_fuel_transfers_restore_the_buffer_and_surface_faults() {
        // FluidFuelInventorySlot.fillOrBurn commits only after the whole conversion fits.
        let mut host = FakeHost::new();
        let generator = Generator::new(10);
        let energy = generator.energy_container();
        for refuse in [false, true] {
            let outcome = conditional_transfer(&mut host, |host, tx| {
                energy.insert_energy(20, host, tx, mekanism_api::AutomationType::Internal)?;
                if refuse {
                    Err(mekanism_api::energy::EnergyTransferError::InvalidTransaction)
                } else {
                    Ok(None::<()>)
                }
            });
            if refuse {
                assert_eq!(
                    outcome,
                    Err(mod_api::TransactionError::Aborted(
                        mekanism_api::energy::EnergyTransferError::InvalidTransaction
                    ))
                );
            } else {
                assert_eq!(outcome, Ok(None));
            }
            assert_eq!(generator.stored(), 0);
        }
    }

    #[test]
    fn a_generator_buffer_fills_and_reports_what_fitted() {
        let mut host = FakeHost::new();
        let mut generator = Generator::new(240);
        assert_eq!(generator.capacity(), 240);
        assert_eq!(generator.produce(&mut host, 2), 2);
        assert_eq!(generator.stored(), 2);
        assert_eq!(generator.last_production(), 2);
        // The buffer is 240, so only 238 of the next 300 fit.
        assert_eq!(generator.produce(&mut host, 300), 238);
        assert_eq!(generator.stored(), 240);
        assert_eq!(generator.produce(&mut host, 2), 0);
        assert_eq!(generator.last_production(), 0);
    }

    #[test]
    fn energy_can_be_extracted_by_anything_but_inserted_only_internally() {
        let generator = Generator::new(240);
        let energy = generator.energy_container();
        assert!(energy.is_valid_for_extraction(mekanism_api::AutomationType::External));
        assert!(!energy.is_valid_for_insertion(mekanism_api::AutomationType::External));
        assert!(energy.is_valid_for_insertion(mekanism_api::AutomationType::Internal));
    }

    #[test]
    fn the_environment_defaults_are_the_overworlds_limits() {
        let env = GeneratorEnv::default();
        assert_eq!(env.min_y, -64);
        assert_eq!(env.max_y, 319);
        assert_eq!(env.logical_height, 384);
        assert!(!env.ultrawarm);
        assert_eq!(GeneratorEnv::midday().sun_brightness, 1.0);
        assert!(!GeneratorEnv::midday().without_sun().sees_sun);
    }
}
