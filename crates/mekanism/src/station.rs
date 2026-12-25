// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The modification station's three resident slots and the operations that share them.

use crate::ReportError as _;
use crate::content::{MachineMenu, storage};
use mekanism_api::energy::EnergyContainer;
use mekanism_api::gear::{AnyModule, ModuleData};
use mekanism_api::resource::{LargeResourceStack, ResourceContainer};
use mekanism_api::{AutomationType, ContentsListener, PreconditionError};
use mekanism_capabilities::energy::MachineEnergyContainer;
use mekanism_components::registry::descriptors::MODULE_TYPE;
use mekanism_gear::{Helper, InstalledModules, Modules};
use mekanism_inventory::slot::{
    BasicInventorySlot, ContainerSlotType, EnergyInventorySlot, InputInventorySlot, SlotOverlay,
};
use mekanism_machines::base::{EnergyTile, Recipes, SharedTicks, Upgrades, energy_attribute};
use mekanism_machines::conversions::EnergyConversionTable;
use mekanism_standalone::modification_station::{BASE_TICKS_REQUIRED, ModificationStationState};
use mod_api::{
    BlockEntityRef, Component, ComponentId, Compound, ENTITY_ITEMS, Host, HostTransaction,
    Identifier, ItemPlace, ItemResource, ItemStack, PlayerRef, Registrar, ResourceHandler,
    ServerHost, SnapshotJournal, TransactionContext,
};
use std::sync::{Arc, LazyLock, Mutex};

/// TileEntityModificationStation.getInitialInventory adds the module, target, then charging item.
const LAYOUT: storage::MachineStorageLayout =
    storage::MachineStorageLayout::new(&[Some(0), Some(1), Some(2)], &[0, 1, 2], &[2]);

/// Called with the standalone block and block entity declarations at registration.
pub fn declare_container(registrar: &mut dyn Registrar) {
    storage::declare_container(
        registrar,
        &MachineMenu {
            block: "mekanism:modification_station",
            slots: LAYOUT.block_slots.len(),
            inputs: LAYOUT.inputs,
            outputs: LAYOUT.outputs,
        },
        LAYOUT,
    );
}

fn module_type(host: &dyn Host, resource: &ItemResource) -> Option<&'static ModuleData> {
    static ID: LazyLock<ComponentId> =
        LazyLock::new(|| ComponentId::new(MODULE_TYPE.id()).expect("valid module component"));
    Modules::resolve(host, &MODULE_TYPE.decode(&resource.value(host, &ID)?)?)
}

#[derive(Debug)]
enum StationAbort {
    Refused,
    Failed(String),
}

impl StationAbort {
    fn failed(error: impl std::fmt::Debug) -> Self {
        Self::Failed(format!("{error:?}"))
    }
}

/// A refused paired write rolls back silently, just as the Java subtransaction closes without commit.
fn station_result<T>(
    operation: &str,
    result: Result<T, mod_api::TransactionError<StationAbort>>,
) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(mod_api::TransactionError::Aborted(StationAbort::Refused)) => None,
        Err(mod_api::TransactionError::Aborted(StationAbort::Failed(cause))) => {
            log::error!("mekanism: modification station {operation}: {cause}");
            None
        }
        Err(error) => {
            log::error!("mekanism: modification station {operation}: {error:?}");
            None
        }
    }
}

#[derive(Default)]
struct Progress(Mutex<ModificationStationState>);

impl SnapshotJournal for Progress {
    type Snapshot = ModificationStationState;

    fn create_snapshot(&self) -> Self::Snapshot {
        *self.0.lock().expect("station progress poisoned")
    }

    fn revert_to_snapshot(&self, state: Self::Snapshot) {
        *self.0.lock().expect("station progress poisoned") = state;
    }
}

/// Per-block-entity station. The P-A binding owns the inventory's engine indices and rollback.
pub struct Station {
    module: Arc<BasicInventorySlot>,
    target: Arc<BasicInventorySlot>,
    charging: Arc<EnergyInventorySlot>,
    energy: Arc<MachineEnergyContainer<EnergyTile>>,
    progress: Arc<Progress>,
}

impl Station {
    pub fn new(
        block: &'static mekanism_blocks::content::blocktype::BlockType,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        let tile = EnergyTile::new(
            energy_attribute(block),
            Upgrades::none(&[]),
            Arc::new(SharedTicks::new(BASE_TICKS_REQUIRED)),
        );
        let energy = Arc::new(MachineEnergyContainer::input(
            Arc::new(tile),
            listener.clone(),
        )?);
        let module = InputInventorySlot::at_validated(
            |host, item| module_type(host, item).is_some(),
            listener.clone(),
            35,
            118,
        )
        .base()
        .clone();
        module
            .set_slot_type(ContainerSlotType::Normal)
            .set_slot_overlay(Some(SlotOverlay::Module));
        let target = InputInventorySlot::at_capacity(
            1,
            |host, item| Helper::global().is_module_container(host, item.item()),
            listener.clone(),
            125,
            118,
        )
        .base()
        .clone();
        target.set_slot_type(ContainerSlotType::Normal);
        let charging = EnergyInventorySlot::fill_or_convert(
            energy.clone(),
            Arc::new(EnergyConversionTable::new(Recipes::installed())),
            listener,
            151,
            21,
        );
        Ok(Self {
            module,
            target,
            charging,
            energy,
            progress: Arc::default(),
        })
    }

    /// On load, pass the engine container contents in handler order. The standalone removal
    /// callback releases the session through `content::storage::remove_machine`.
    pub fn bind(&self, entity: BlockEntityRef, contents: &[Option<ItemStack>]) -> bool {
        storage::register_machine(
            entity,
            LAYOUT,
            vec![
                self.module.clone(),
                self.target.clone(),
                self.charging.base().clone(),
            ],
            contents,
            None,
        )
    }

    /// The same buffer the back-face energy capability and the charging slot feed.
    pub fn energy(&self) -> &Arc<MachineEnergyContainer<EnergyTile>> {
        &self.energy
    }

    /// Slot 0: loose module items (`TileEntityModificationStation.moduleSlot`).
    pub fn module_slot(&self) -> &Arc<BasicInventorySlot> {
        &self.module
    }

    /// Slot 1: single module-container target (`TileEntityModificationStation.containerSlot`).
    pub fn target_slot(&self) -> &Arc<BasicInventorySlot> {
        &self.target
    }

    /// Slot 2: energy charging / conversion slot (`TileEntityModificationStation.energySlot`).
    pub fn charging_slot(&self) -> &Arc<EnergyInventorySlot> {
        &self.charging
    }

    pub fn state(&self) -> ModificationStationState {
        self.progress.create_snapshot()
    }

    pub fn load_progress(&self, tag: &Compound) {
        self.progress
            .0
            .lock()
            .expect("station progress poisoned")
            .read(tag);
    }

    /// Persist operating progress and the energy buffer (`TileEntityModificationStation.saveAdditional`).
    pub fn save_state(&self, tag: &mut Compound) {
        self.state().write(tag);
        let key = mekanism_api::serialization_constants::ENERGY_CONTAINER;
        tag.remove(&key.into());
        mekanism_components::save_single_to_nbt(tag, key, Some(&self.energy), |e, t| {
            e.serialize_tag(t)
        });
    }

    /// Restore operating progress and the energy buffer (`TileEntityModificationStation.loadAdditional`).
    pub fn load_state(&self, tag: &Compound) {
        self.load_progress(tag);
        mekanism_components::read_single_from_nbt(
            tag,
            mekanism_api::serialization_constants::ENERGY_CONTAINER,
            Some(&self.energy),
            |e, t| e.deserialize_tag(t),
        );
    }

    /// Returns whether the station's progress or energy-used tracker changed.
    pub fn tick(&self, host: &mut dyn ServerHost, can_function: bool) -> bool {
        if [&self.module, &self.target, self.charging.base()]
            .into_iter()
            .any(|slot| {
                slot.refresh_container(host)
                    .reported("refresh station slot")
                    .is_none()
            })
        {
            return false;
        }
        self.charging.fill_container_or_convert(host);
        self.run(host, can_function)
    }

    fn run(&self, host: &mut dyn ServerHost, can_function: bool) -> bool {
        let before = self.state();
        let cost = self.energy.energy_per_tick();
        let install = can_function.then(|| self.installable(host)).flatten();
        let funded = install.is_some() && self.energy.amount_as_long() >= i64::from(cost);
        if !funded && !before.used_energy() && (!can_function || before.operating_ticks() == 0) {
            return false;
        }
        let outcome = host.transaction(|host, tx| {
            if funded
                && self
                    .energy
                    .extract_energy(cost, host, tx, AutomationType::Internal)
                    .map_err(StationAbort::failed)?
                    != cost
            {
                return Err(StationAbort::Refused);
            }
            self.progress
                .update_snapshots(host, tx)
                .map_err(StationAbort::failed)?;
            let complete = self
                .progress
                .0
                .lock()
                .expect("station progress poisoned")
                .advance(can_function, funded.then_some(cost));
            if complete && let Some((module, data, target, container)) = install {
                // Java commits the funded tick even when the paired inventory writes are refused.
                let installed = host.transaction(|host, tx| {
                    let count = self.module.amount_as_int() as u32;
                    let added = self.edit_target(host, tx, target, |host, tx, place| {
                        container
                            .add_module(host, tx, place, data, count)
                            .map_err(StationAbort::failed)
                    })?;
                    if added == 0
                        || self
                            .module
                            .extract(&module, added as i32, host, tx, AutomationType::Internal)
                            .map_err(StationAbort::failed)?
                            != added as i32
                    {
                        return Err(StationAbort::Refused);
                    }
                    Ok(())
                });
                // Java commits the funded tick even when the paired inventory subtransaction aborts.
                let _installed = station_result("install module", installed);
            }
            Ok(())
        });
        station_result("tick", outcome).is_some() && self.state() != before
    }

    fn installable(
        &self,
        host: &dyn Host,
    ) -> Option<(
        ItemResource,
        &'static ModuleData,
        ItemStack,
        InstalledModules,
    )> {
        let module = self.module.resource()?;
        let data = module_type(host, &module)?;
        let target = self.target.as_item_stack()?;
        let container = Helper::global().container(host, &target)?;
        (target.count() == 1 && container.can_install(host, ItemResource::of(&target), data))
            .then_some((module, data, target, container))
    }

    // The external unsided handler is read-only. Lend the single target as an item place to
    // the gear API, then publish its edited stack through the resident slot in the same frame.
    fn edit_target<T>(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        target: ItemStack,
        edit: impl FnOnce(
            &mut dyn ServerHost,
            &TransactionContext,
            &ItemPlace,
        ) -> Result<T, StationAbort>,
    ) -> Result<T, StationAbort> {
        let (result, updated) =
            host.scratch_stack(target.clone(), edit)
                .map_err(|error| match error {
                    mod_api::ScratchError::Aborted(cause) => cause,
                    other => StationAbort::failed(other),
                })?;
        let stack = updated.ok_or(StationAbort::Refused)?;
        if self.target.as_item_stack().as_ref() != Some(&target) || stack.count() != 1 {
            return Err(StationAbort::Refused);
        }
        let contents =
            LargeResourceStack::of(ItemResource::of(&stack), 1).map_err(StationAbort::failed)?;
        self.target
            .set_contents(contents, Some((host, tx)))
            .map_err(StationAbort::failed)?;
        Ok(result)
    }

    /// Enforce block security at `(level, pos)` before removing modules (`BlockSecurityUtils`).
    /// Returns `0` without mutating the station or player inventory when access is denied.
    pub fn remove_module_checked(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        level: mod_api::LevelRef,
        pos: mod_api::BlockPos,
        module: &Identifier,
        all: bool,
    ) -> u32 {
        if !mekanism_security::security::block::can_access(host, player, level, pos) {
            return 0;
        }
        self.remove_module(host, player, module, all)
    }

    /// Called after the packet handler validates the open station and the player's access.
    /// Returns the number actually returned to the player's inventory.
    pub fn remove_module(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        module: &Identifier,
        all: bool,
    ) -> u32 {
        if self
            .target
            .refresh_container(host)
            .reported("refresh station target")
            .is_none()
        {
            return 0;
        }
        self.remove(host, player, module, all)
    }

    fn remove(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        module: &Identifier,
        all: bool,
    ) -> u32 {
        let Some(target) = self
            .target
            .as_item_stack()
            .filter(|stack| stack.count() == 1)
        else {
            return 0;
        };
        let Some(container) = Helper::global().container(host, &target) else {
            return 0;
        };
        let Some(entry) = container.module(module) else {
            return 0;
        };
        let installed = entry.installed_count();
        if installed == 0 {
            return 0;
        }
        let data = entry.data();
        // TileEntityModificationStation.java:139–155 constructs the loose module before removal.
        let Some(Some(item)) = Helper::global()
            .module_stack(host, module, 1)
            .reported(format_args!("build removed module {module}"))
        else {
            return 0;
        };
        let Some(inventory) = player
            .body(host)
            .and_then(|body| body.entity().capability(host, &ENTITY_ITEMS, ()))
        else {
            return 0;
        };
        let removed = host.transaction(|host, tx| {
            let count = inventory
                .insert(
                    host,
                    tx,
                    &ItemResource::of(&item),
                    if all { installed } else { 1 },
                )
                .map_err(StationAbort::failed)?;
            if count == 0 {
                return Err(StationAbort::Refused);
            }
            self.edit_target(host, tx, target, |host, tx, place| {
                if container
                    .remove_module(host, tx, place, data, count)
                    .map_err(StationAbort::failed)?
                {
                    Ok(count)
                } else {
                    Err(StationAbort::Refused)
                }
            })
        });
        station_result("remove module", removed).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_blocks::{attribute::types::AttributeEnergy, content::blocktype::BlockType};
    use mod_api::prelude::PlayersHost;
    use mod_api::{Tag, testing::FakeHost};

    fn put(slot: &BasicInventorySlot, stack: &ItemStack) {
        let contents =
            LargeResourceStack::of(ItemResource::of(stack), i64::from(stack.count())).unwrap();
        slot.set_contents(contents, None).unwrap();
    }

    // The core tests share the frozen item table and module-support cache. As in the tweaker
    // tests, stone represents the supported target. The loose item carries its own type patch.
    fn fixture() -> (FakeHost, Station, ItemStack, Identifier) {
        static BLOCK: LazyLock<BlockType> = LazyLock::new(|| {
            let mut block = BlockType::tile(
                "mekanism:modification_station",
                "description.mekanism.modification_station",
            );
            // UsageConfig.java:97–98 and MekanismBlockTypes.java:556.
            block.add(AttributeEnergy::new(Arc::new(|| 10), Arc::new(|| 10)));
            block
        });
        let mut host = FakeHost::new();
        let stack = crate::gear_test_target(&mut host);
        let id = Identifier::parse("mekanism:jetpack_unit").unwrap();
        host.data_maps.set(
            mekanism_gear::helper::ITEM_REGISTRY,
            mekanism_gear::helper::SUPPORTED_MODULES,
            &[(
                "minecraft:stone",
                Tag::List(vec![Tag::String("mekanism:jetpack_unit".into())]),
            )],
        );
        Helper::global().process_data_maps(&host);
        let station = Station::new(&BLOCK, None).unwrap();
        put(&station.target, &stack);
        (host, station, stack, id)
    }

    fn installed(station: &Station, host: &FakeHost, id: &Identifier) -> u32 {
        Helper::global()
            .container(host, &station.target.as_item_stack().unwrap())
            .unwrap()
            .installed_count(id)
    }

    #[test]
    fn an_unregistered_module_has_no_loose_stack() {
        // ModuleHelper.java:115–120 uses the registered module type for the loose item.
        let host = FakeHost::new();
        let id = Identifier::parse("mekanism:missing_module").unwrap();
        assert!(matches!(
            Helper::global().module_stack(&host, &id, 1),
            Ok(None)
        ));
    }

    #[test]
    fn ten_funded_ticks_install_only_the_room_in_the_target() {
        let (mut host, station, _, id) = fixture();
        // TileEntityModificationStation.java:93–117; MekanismModules.java:144–148 caps jetpacks at four.
        put(
            &station.module,
            &Helper::global()
                .module_stack(&host, &id, 6)
                .unwrap()
                .unwrap(),
        );
        station.energy.set_energy(99, None).unwrap();
        for tick in 1..10 {
            assert!(station.run(&mut host, true));
            assert_eq!(station.state().operating_ticks(), tick);
            assert_eq!(station.module.amount_as_int(), 6);
            assert_eq!(installed(&station, &host, &id), 0);
        }
        assert!(station.run(&mut host, true));
        assert_eq!(station.energy.amount_as_long(), 9);
        assert_eq!(station.state().operating_ticks(), 0);
        station.energy.set_energy(100, None).unwrap();
        for _ in 0..9 {
            station.run(&mut host, true);
        }
        let aborted = host.transaction(|host, _| {
            station.run(host, true);
            assert_eq!(station.module.amount_as_int(), 2);
            Err::<(), _>(())
        });
        assert!(aborted.is_err());
        assert_eq!(station.state().operating_ticks(), 9);
        assert_eq!(station.module.amount_as_int(), 6);
        assert_eq!(installed(&station, &host, &id), 0);
        assert_eq!(station.energy.amount_as_long(), 10);
        station.run(&mut host, true);
        assert_eq!(installed(&station, &host, &id), 4);
        assert_eq!(station.module.amount_as_int(), 2);
        assert_eq!(station.energy.amount_as_long(), 0);
    }

    #[test]
    fn removal_returns_and_decrements_only_what_fits() {
        let (mut host, station, mut target, id) = fixture();
        // TileEntityModificationStation.java:138–155: insert one or all and remove the actual insertion.
        let modules = InstalledModules::new(
            vec![mekanism_gear::Module::new(Modules::module(&id).unwrap(), 4).unwrap()],
            Default::default(),
        );
        mekanism_gear::ModuleContainerCodec
            .write_to_stack(&host, &mut target, &modules)
            .unwrap();
        put(&station.target, &target);
        host.join(7, 1);
        host.resolve_entity_types().unwrap();
        let player = host.player(7).unwrap();
        let loose = Helper::global()
            .module_stack(&host, &id, 1)
            .unwrap()
            .unwrap();
        let filler = ItemResource::of(&target).to_stack(64).unwrap();
        for slot in 0..36 {
            host.players
                .get_mut(7)
                .unwrap()
                .slots
                .insert(slot, filler.clone());
        }
        let returned = ItemResource::of(&loose);
        host.players
            .get_mut(7)
            .unwrap()
            .slots
            .insert(8, returned.to_stack(62).unwrap());
        assert_eq!(station.remove(&mut host, player, &id, false), 1);
        assert_eq!(installed(&station, &host, &id), 3);
        assert_eq!(
            host.players.get_mut(7).unwrap().slots[&8],
            returned.to_stack(63).unwrap()
        );

        let aborted = host.transaction(|host, _| {
            assert_eq!(station.remove(host, player, &id, true), 1);
            Err::<(), _>(())
        });
        assert!(aborted.is_err());
        assert_eq!(installed(&station, &host, &id), 3);
        assert_eq!(
            host.players.get_mut(7).unwrap().slots[&8],
            returned.to_stack(63).unwrap()
        );

        assert_eq!(station.remove(&mut host, player, &id, true), 1);
        assert_eq!(installed(&station, &host, &id), 2);
        assert_eq!(
            host.players.get_mut(7).unwrap().slots[&8],
            returned.to_stack(64).unwrap()
        );
        let before = station.target.as_item_stack();
        assert_eq!(station.remove(&mut host, player, &id, true), 0);
        assert_eq!(station.target.as_item_stack(), before);
        assert_eq!(
            host.players.get_mut(7).unwrap().slots[&8],
            returned.to_stack(64).unwrap()
        );
    }

    fn station_block_type() -> &'static BlockType {
        static BLOCK: LazyLock<BlockType> = LazyLock::new(|| {
            let mut block = BlockType::tile(
                "mekanism:modification_station",
                "description.mekanism.modification_station",
            );
            // UsageConfig.java:97–98 and MekanismBlockTypes.java:556.
            block.add(AttributeEnergy::new(Arc::new(|| 10), Arc::new(|| 10)));
            block
        });
        &BLOCK
    }

    static P72_STATION_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn p72_addon_module_install_save_reopen_and_remove_with_exact_energy() {
        use mekanism_test_host::TestHost;
        use mod_api::prelude::{ItemsHost, PlayersHost};
        use mod_api::{ModEntry, Mods, Tag, TransactionError};

        // Oracles: TileEntityModificationStation.java:98-155 (10 ticks x 10 FE/tick),
        // GeneratorsModules.java:18-24 (solar_recharging_unit & geothermal_generator_unit: rare, max 8).
        let _serial = P72_STATION_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        struct CoreModulesFixture;
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for CoreModulesFixture {
            fn register(&self, r: &mut dyn Registrar, _: &mod_api::RegistrationContext) {
                Modules::declare_all(r);
            }
        }
        let mods = || -> Mods {
            vec![
                ModEntry::new("mekanism", Box::new(CoreModulesFixture)),
                ModEntry::new(
                    mekanism_generators_mod::MODID,
                    Box::new(mekanism_generators_mod::MekanismGenerators),
                ),
            ]
            .into()
        };
        mod_api::testing::with_mods(mods(), || {
            let recorded = mod_api::testing::run_parts(&mods()).unwrap();
            mod_api::__private::part_tests::install_parts_fixture(&mods()).unwrap();
            let mut host = TestHost::default();
            let item_ids: std::collections::BTreeSet<&str> = recorded
                .item_keys()
                .into_iter()
                .chain([
                    "minecraft:stone",
                    "mekanism:module",
                    "mekanism:mekasuit_helmet",
                    "mekanism:mekasuit_pants",
                ])
                .collect();
            host.fake
                .registries
                .resolve_items(
                    item_ids
                        .into_iter()
                        .map(|id| Identifier::parse(id).unwrap()),
                )
                .unwrap();
            let helmet_id = Identifier::parse("mekanism:mekasuit_helmet").unwrap();
            let pants_id = Identifier::parse("mekanism:mekasuit_pants").unwrap();
            let solar_id = Identifier::parse("mekanismgenerators:solar_recharging_unit").unwrap();
            let geo_id = Identifier::parse("mekanismgenerators:geothermal_generator_unit").unwrap();
            // Keep minecraft:stone supported for parallel core tweaker/station tests.
            host.fake.data_maps.set(
                mekanism_gear::helper::ITEM_REGISTRY,
                mekanism_gear::helper::SUPPORTED_MODULES,
                &[
                    (
                        "minecraft:stone",
                        Tag::List(vec![Tag::String("mekanism:jetpack_unit".into())]),
                    ),
                    (
                        helmet_id.as_str(),
                        Tag::List(vec![Tag::String(solar_id.as_str().into())]),
                    ),
                    (
                        pants_id.as_str(),
                        Tag::List(vec![Tag::String(geo_id.as_str().into())]),
                    ),
                ],
            );
            Helper::global().process_data_maps(&host);

            let helmet = ItemStack::of(host.item_key(&helmet_id).unwrap());
            let pants = ItemStack::of(host.item_key(&pants_id).unwrap());
            let solar_loose_10 = Helper::global()
                .module_stack(&host, &solar_id, 10)
                .unwrap()
                .expect("registered Generators solar module");
            let geo_loose_3 = Helper::global()
                .module_stack(&host, &geo_id, 3)
                .unwrap()
                .expect("registered Generators geothermal module");

            // Helmet rejects geothermal module cleanly with zero ticks and zero energy spent.
            let station = Station::new(station_block_type(), None).unwrap();
            station.energy().set_energy(200, None).unwrap();
            put(station.target_slot(), &helmet);
            put(station.module_slot(), &geo_loose_3);
            assert!(!station.run(&mut host, true));
            assert_eq!(station.energy().amount_as_long(), 200);
            assert_eq!(station.state().operating_ticks(), 0);
            assert_eq!(station.module_slot().amount_as_int(), 3);

            // Seed 10 solar modules onto helmet; run 9 ticks (90 FE consumed), then save & reopen.
            put(station.module_slot(), &solar_loose_10);
            for tick in 1..=9 {
                assert!(station.run(&mut host, true));
                assert_eq!(station.state().operating_ticks(), tick);
            }
            assert_eq!(station.energy().amount_as_long(), 110);
            assert_eq!(station.module_slot().amount_as_int(), 10);
            assert_eq!(installed(&station, &host.fake, &solar_id), 0);

            let mut saved = Compound::new();
            station.save_state(&mut saved);
            let saved_module = station.module_slot().as_item_stack().unwrap();
            let saved_target = station.target_slot().as_item_stack().unwrap();
            drop(station);

            let reopened = Station::new(station_block_type(), None).unwrap();
            reopened.load_state(&saved);
            put(reopened.module_slot(), &saved_module);
            put(reopened.target_slot(), &saved_target);
            assert_eq!(reopened.state().operating_ticks(), 9);
            assert_eq!(reopened.energy().amount_as_long(), 110);

            // Aborted 10th tick rolls back progress, energy, module slot, and target atomically.
            let abort = host.transaction(|host, _| -> Result<(), ()> {
                assert!(reopened.run(host, true));
                assert_eq!(reopened.module_slot().amount_as_int(), 2);
                assert_eq!(reopened.energy().amount_as_long(), 100);
                Err(())
            });
            assert_eq!(abort, Err(TransactionError::Aborted(())));
            assert_eq!(reopened.state().operating_ticks(), 9);
            assert_eq!(reopened.energy().amount_as_long(), 110);
            assert_eq!(reopened.module_slot().amount_as_int(), 10);
            assert_eq!(installed(&reopened, &host.fake, &solar_id), 0);

            // Committed 10th tick installs max 8 solar units, leaves 2 loose, spends final 10 FE.
            assert!(reopened.run(&mut host, true));
            assert_eq!(reopened.state().operating_ticks(), 0);
            assert_eq!(reopened.energy().amount_as_long(), 100);
            assert_eq!(reopened.module_slot().amount_as_int(), 2);
            assert_eq!(installed(&reopened, &host.fake, &solar_id), 8);

            // Remove 1 addon module, verify exact returned loose stack, save & reopen, remove all.
            host.fake.join(7, 1);
            host.fake.resolve_entity_types().unwrap();
            let player = host.player(7).unwrap();
            let expected_one = Helper::global()
                .module_stack(&host, &solar_id, 1)
                .unwrap()
                .unwrap();
            assert_eq!(reopened.remove(&mut host, player, &solar_id, false), 1);
            assert_eq!(installed(&reopened, &host.fake, &solar_id), 7);
            assert_eq!(reopened.energy().amount_as_long(), 100);
            assert_eq!(host.fake.players.get(7).unwrap().slots[&0], expected_one);

            let mut saved_after = Compound::new();
            reopened.save_state(&mut saved_after);
            let target_after = reopened.target_slot().as_item_stack().unwrap();
            drop(reopened);

            let reopened_again = Station::new(station_block_type(), None).unwrap();
            reopened_again.load_state(&saved_after);
            put(reopened_again.target_slot(), &target_after);
            assert_eq!(reopened_again.energy().amount_as_long(), 100);
            assert_eq!(installed(&reopened_again, &host.fake, &solar_id), 7);

            assert_eq!(reopened_again.remove(&mut host, player, &solar_id, true), 7);
            assert_eq!(installed(&reopened_again, &host.fake, &solar_id), 0);
            let expected_eight = Helper::global()
                .module_stack(&host, &solar_id, 8)
                .unwrap()
                .unwrap();
            assert_eq!(host.fake.players.get(7).unwrap().slots[&0], expected_eight);

            // Install 3 geothermal units on pants with exact 100 FE cost.
            put(reopened_again.target_slot(), &pants);
            put(reopened_again.module_slot(), &geo_loose_3);
            for _ in 0..10 {
                assert!(reopened_again.run(&mut host, true));
            }
            assert_eq!(reopened_again.energy().amount_as_long(), 0);
            assert!(reopened_again.module_slot().is_empty());
            assert_eq!(installed(&reopened_again, &host.fake, &geo_id), 3);
        });
    }

    #[test]
    fn p72_station_security_denies_private_non_owner_and_allows_owner_and_trusted() {
        use mekanism_api::security::{
            BLOCK_OWNER, BLOCK_SECURITY, OwnerObject, SecurityMode, SecurityObject,
        };
        use mekanism_security::frequency::manager;
        use mekanism_standalone::security_desk::{self, DeskChange};
        use mekanism_test_host::TestHost;
        use mekanism_tile::component::{ComponentHost, security::PlacedSecurity};
        use mod_api::prelude::{BlockEntitiesHost, ItemsHost, PlayersHost};
        use mod_api::{BlockPos, Direction, ModEntry, Mods, Tag};

        // Oracles: TileEntityModificationStation.java:139-155, TileEntitySecurityDesk.java:124-142.
        let _serial = P72_STATION_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        struct TestHostAdapter(std::sync::Weak<PlacedSecurity>);
        impl ComponentHost for TestHostAdapter {
            fn facing(&self) -> Direction {
                Direction::North
            }
            fn owner(&self) -> Option<u128> {
                self.0.upgrade()?.component.owner_uuid()
            }
            fn mark_for_save(&self) {}
        }

        #[derive(Clone)]
        struct StationSecurity(Arc<PlacedSecurity>);
        impl OwnerObject for StationSecurity {
            fn owner_uuid(&self, _: &dyn Host) -> Option<u128> {
                self.0.component.owner_uuid()
            }
            fn owner_name(&self, _: &dyn Host) -> Option<String> {
                self.0.component.owner_name()
            }
            fn set_owner_uuid(
                &self,
                host: &mut dyn ServerHost,
                owner: Option<u128>,
                _: Option<&TransactionContext>,
            ) {
                self.0.component.set_owner_uuid(host, owner);
            }
        }
        impl SecurityObject for StationSecurity {
            fn security_mode(&self, _: &dyn Host) -> SecurityMode {
                self.0.component.mode()
            }
            fn set_security_mode(
                &self,
                _: &mut dyn ServerHost,
                mode: SecurityMode,
                _: Option<&TransactionContext>,
            ) {
                self.0.component.set_mode(mode);
            }
        }

        static SHARED_SECURITY: Mutex<Option<StationSecurity>> = Mutex::new(None);
        struct SecuredStationFixture;
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for SecuredStationFixture {
            fn register(&self, r: &mut dyn Registrar, _: &mod_api::RegistrationContext) {
                Modules::declare_all(r);
                r.block_key("mekanism:modification_station");
                let station_be_type = r
                    .block_entity_type("mekanism:modification_station")
                    .blocks(&["mekanism:modification_station"])
                    .build();
                r.block_entity_capability(&BLOCK_OWNER, &station_be_type, |_, _, _, _, offer| {
                    if let Some(sec) = SHARED_SECURITY
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clone()
                    {
                        offer.offer(|| Box::new(sec));
                    }
                });
                r.block_entity_capability(
                    &BLOCK_SECURITY,
                    &station_be_type,
                    |_, _, _, _, offer| {
                        if let Some(sec) = SHARED_SECURITY
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .clone()
                        {
                            offer.offer(|| Box::new(sec));
                        }
                    },
                );
            }
        }
        let mods =
            || -> Mods { vec![ModEntry::new("mekanism", Box::new(SecuredStationFixture))].into() };
        mod_api::testing::with_mods(mods(), || {
            mod_api::__private::part_tests::install_parts_fixture(&mods()).unwrap();
            mekanism_test_host::resolve_block_parts(&["mekanism:modification_station"], &[]);
            let mut host = TestHost::default();
            crate::test_items::resolve(&mut host.fake);
            let jetpack_id = Identifier::parse("mekanism:jetpack_unit").unwrap();
            host.fake.data_maps.set(
                mekanism_gear::helper::ITEM_REGISTRY,
                mekanism_gear::helper::SUPPORTED_MODULES,
                &[(
                    "minecraft:stone",
                    Tag::List(vec![Tag::String(jetpack_id.as_str().into())]),
                )],
            );
            Helper::global().process_data_maps(&host);

            let level = host.fake.level.level();
            let pos = [4, 64, -9];
            host.fake
                .level
                .set_block(pos, "mekanism:modification_station");
            host.fake
                .level
                .block_entity(pos)
                .of_type("mekanism:modification_station");
            let entity = host.block_entity(level, pos).unwrap();

            host.fake.join(7, 1).name = "Owner".into();
            host.fake.join(9, 2).name = "Visitor".into();
            host.fake.join(42, 3).name = "Alex".into();
            host.fake.players.set_profile(42, "Alex");
            host.fake.resolve_entity_types().unwrap();
            let owner = host.player(7).unwrap();
            let visitor = host.player(9).unwrap();
            let trusted = host.player(42).unwrap();

            manager::server_load(&host);
            let placed = Arc::new_cyclic(|weak| {
                PlacedSecurity::new(Arc::new(TestHostAdapter(weak.clone())))
            });
            placed.set_place(level, entity);
            let tile_sec = StationSecurity(placed);
            let mut stack = ItemStack::of(
                host.item_key(&Identifier::parse("minecraft:stone").unwrap())
                    .unwrap(),
            );
            let modules = InstalledModules::new(
                vec![mekanism_gear::Module::new(Modules::module(&jetpack_id).unwrap(), 4).unwrap()],
                Default::default(),
            );
            mekanism_gear::ModuleContainerCodec
                .write_to_stack(&host, &mut stack, &modules)
                .unwrap();

            let station = Station::new(station_block_type(), None).unwrap();
            host.slots.insert((entity, 0), Ok(None));
            host.slots.insert((entity, 1), Ok(Some(stack.clone())));
            host.slots.insert((entity, 2), Ok(None));
            assert!(station.bind(entity, &[None, Some(stack.clone()), None]));
            tile_sec.set_owner_uuid(&mut host, Some(owner.uuid()), None);
            tile_sec.set_security_mode(&mut host, SecurityMode::Private, None);
            *SHARED_SECURITY.lock().unwrap_or_else(|e| e.into_inner()) = Some(tile_sec.clone());

            let block_pos = BlockPos::new(pos[0], pos[1], pos[2]);

            // Private mode: non-owner visitor is denied; station target & visitor inventory unchanged.
            assert_eq!(
                station.remove_module_checked(
                    &mut host,
                    visitor,
                    level,
                    block_pos,
                    &jetpack_id,
                    false,
                ),
                0
            );
            assert_eq!(installed(&station, &host.fake, &jetpack_id), 4);
            assert!(
                host.fake
                    .players
                    .get(visitor.uuid())
                    .unwrap()
                    .slots
                    .is_empty()
            );

            // Private mode: owner is allowed to remove 1 module.
            assert_eq!(
                station.remove_module_checked(
                    &mut host,
                    owner,
                    level,
                    block_pos,
                    &jetpack_id,
                    false,
                ),
                1
            );
            assert_eq!(installed(&station, &host.fake, &jetpack_id), 3);
            assert_eq!(
                host.fake.players.get(owner.uuid()).unwrap().slots[&0].count(),
                1
            );

            // Trusted mode: adding Alex via security frequency permits Alex while denying Visitor.
            tile_sec.set_security_mode(&mut host, SecurityMode::Trusted, None);
            assert_eq!(
                station.remove_module_checked(
                    &mut host,
                    trusted,
                    level,
                    block_pos,
                    &jetpack_id,
                    false,
                ),
                0
            );
            manager::with_manager(|mgr| {
                let change = mgr
                    .edit_security_frequency(owner.uuid(), |freq| {
                        security_desk::add_trusted_by_name(&host, Some(freq), "aLeX")
                    })
                    .unwrap();
                assert_eq!(
                    change,
                    DeskChange {
                        changed: true,
                        validate_access: false,
                    }
                );
            })
            .unwrap();
            assert_eq!(
                station.remove_module_checked(
                    &mut host,
                    trusted,
                    level,
                    block_pos,
                    &jetpack_id,
                    false,
                ),
                1
            );
            assert_eq!(installed(&station, &host.fake, &jetpack_id), 2);
            assert_eq!(
                station.remove_module_checked(
                    &mut host,
                    visitor,
                    level,
                    block_pos,
                    &jetpack_id,
                    false,
                ),
                0
            );

            // Removing Alex from trusted list denies Alex again immediately.
            manager::with_manager(|mgr| {
                let (removed, change) = mgr
                    .edit_security_frequency(owner.uuid(), |freq| {
                        security_desk::remove_trusted(freq, 0)
                    })
                    .unwrap()
                    .expect("alex removed");
                assert_eq!(removed, trusted.uuid());
                assert!(change.changed && change.validate_access);
            })
            .unwrap();
            assert_eq!(
                station.remove_module_checked(
                    &mut host,
                    trusted,
                    level,
                    block_pos,
                    &jetpack_id,
                    false,
                ),
                0
            );
            assert_eq!(installed(&station, &host.fake, &jetpack_id), 2);

            crate::content::storage::remove_machine(entity);
            *SHARED_SECURITY.lock().unwrap_or_else(|e| e.into_inner()) = None;
            manager::reset();
        });
    }
}
