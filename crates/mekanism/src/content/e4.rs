// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! E4's factories: the fourth row of the content family table ([`super::FAMILIES`]).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TileEntityItemStackToItemStackFactory` | [`Factory`]'s smelting, enriching and crushing kinds |
//! | `TileEntitySawingFactory` | the sawing kind |
//! | `TileEntityCombiningFactory` | the combining kind |
//! | `TileEntityItemStackChemicalToItemStackFactory` | the compressing, injecting, purifying and infusing kinds |
//!
//! `MekanismBlocks.java:209-213` registers nine kinds at four tiers, tier-major
//! (`for (FactoryTier tier : FactoryTier.VALUES) for (FactoryType type : FactoryType.VALUES)`), as
//! `mekanism:<tier>_<kind>_factory`: each is its own block, block entity type and menu.
//!
//! Java registers one variable-width `mekanism:factory` menu. Sunrise uses the existing block id
//! for each concrete menu so its declared width follows the tier and its results follow the kind.
//!
//! `mekanism_factories::Factory::new` is already the entry point a family calls — it takes the
//! kind, the tier, the upgrades, the error-recheck offset and the recipe table, and builds the
//! machine over its block type — so this file needs no driver in that crate: it is the block id →
//! `(kind, tier)` mapping, the wrapper that makes a factory a [`MachineTile`], and the
//! [`machine_tile!`]-equivalent `TileTick` row. The wrapper exists because `FactoryMachine::save`
//! persists each process's monitor before it writes the counters and therefore takes `&mut self`,
//! while the machine part saves through a shared reference; one lock reconciles the two, and nothing
//! re-enters it.

use crate::ReportError as _;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock};

use super::storage::{MachineItemFace as Face, MachineStorageLayout};
use super::{MachineFamily, MachineMenu, MachineTile, MachineTileOf, recheck_offset};
use mekanism_api::chemical::ChemicalResource;
use mekanism_api::energy::EnergyContainer;
use mekanism_api::fluid::FluidResource;
use mekanism_api::resource::ResourceContainer;
use mekanism_blocks::AttributeSet;
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_blocks::content::blocktype::{FactoryTier, FactoryType, factory_block_id};
use mekanism_capabilities::EnergyHandlerManager;
use mekanism_capabilities::holder::SideConfiguration;
use mekanism_capabilities::holder::single::SingleConfigHolder;
use mekanism_factories::Factory;
use mekanism_factories::menu::{FactoryMenu, layout as screen_layout};
use mekanism_machines::base::{Recipes, Upgrades};
use mekanism_menus::selected_window::{SelectedWindowData, WindowType};
use mekanism_menus::tile::{UPGRADE_OUTPUT_SLOT, UPGRADE_SLOT, factory_offsets};
use mekanism_screens::screen::registry::{ScreenCatalog, ScreenKind};
use mekanism_screens::screen::slot::{SlotArt, SlotSpec};
use mekanism_tile::component::upgrade::{MachineUpgrades, TileComponentUpgrade};
use mekanism_tile::facts::TileFacts;
use mekanism_tile::state::SharedState;

/// Every factory block `MekanismBlocks` registers, in Java's order: four tiers, nine kinds each.
///
/// Built once: a factory's block id is `mekanism:<tier>_<kind>_factory`, and the block type table
/// holds the same string for the life of the process, which is what a family's ids have to be.
static FACTORY_BLOCKS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    let mut ids = Vec::with_capacity(FactoryTier::ALL.len() * FactoryType::ALL.len());
    for tier in FactoryTier::ALL {
        for factory_type in FactoryType::ALL {
            let id = factory_block_id(tier, factory_type);
            let block = block_type(&id).expect("every factory block is a declared block type");
            ids.push(block.id());
        }
    }
    ids
});

/// Every factory block id, in `MekanismBlocks`' registration order.
pub fn factory_blocks() -> &'static [&'static str] {
    &FACTORY_BLOCKS
}

/// The process slots in Java handler coordinates, followed by the shared extra (if present)
/// and the charging slot. Only the upgrade window belongs to the menu itself.
struct FactoryStorage {
    screen_slots: Vec<SlotSpec>,
    mapping: Vec<Option<usize>>,
    inputs: Vec<usize>,
    outputs: Vec<usize>,
    processes: usize,
    faces: std::sync::OnceLock<[Face; 6]>,
}

impl FactoryStorage {
    fn new(tier: FactoryTier, kind: FactoryType) -> Self {
        use mekanism_factories::factory::{
            ENERGY_SLOT, EXTRA_SLOT, INPUT_Y, OUTPUT_Y, SECONDARY_OUTPUT_Y,
        };
        let frame = screen_layout(tier, kind);
        let mut handlers = Vec::new();
        for process in 0..frame.processes() {
            let x = frame.base_x() + process * frame.base_x_mult();
            handlers.push(SlotSpec::new([x, INPUT_Y], SlotArt::Input));
            handlers.push(SlotSpec::new([x, OUTPUT_Y], SlotArt::Output));
            if frame.sawing {
                handlers.push(SlotSpec::new([x, SECONDARY_OUTPUT_Y], SlotArt::Output));
            }
        }
        if frame.secondary_resource_bar || kind == FactoryType::Combining {
            handlers.push(SlotSpec::new(EXTRA_SLOT.into(), SlotArt::Extra));
        }
        handlers.push(
            SlotSpec::new(ENERGY_SLOT.into(), SlotArt::Power)
                .with_overlay(Some(mekanism_inventory::SlotOverlay::Power)),
        );
        // TileEntityFactory.java:149–155 gives EXTRA and energy both roles. The slot
        // predicates decide admission for the individual item and automation type.
        let mut inputs = Vec::new();
        let mut outputs = Vec::new();
        for (index, slot) in handlers.iter().enumerate() {
            if slot.art != Some(SlotArt::Output) {
                inputs.push(index);
            }
            if slot.art != Some(SlotArt::Input) {
                outputs.push(index);
            }
        }
        let window = SelectedWindowData::of(WindowType::Upgrade);
        let mapping = [None, None]
            .into_iter()
            .chain((0..handlers.len()).map(Some))
            .collect();
        let mut screen_slots = vec![
            SlotSpec::in_window(UPGRADE_SLOT, SlotArt::Normal, window),
            SlotSpec::in_window(UPGRADE_OUTPUT_SLOT, SlotArt::Normal, window),
        ];
        screen_slots.extend(handlers);
        Self {
            processes: frame.processes() as usize,
            faces: Default::default(),
            mapping,
            screen_slots,
            inputs,
            outputs,
        }
    }

    fn layout(&'static self) -> MachineStorageLayout {
        let faces = self.faces.get_or_init(|| {
            // Each process supplies one input and one or two outputs. Shared extra and
            // energy slots follow the lanes in both role lists (TileEntityFactory:142–155).
            let (inputs, shared) = self.inputs.split_at(self.processes);
            let (energy, extra) = shared.split_last().expect("factory energy slot");
            let outputs = &self.outputs[..self.outputs.len() - shared.len()];
            let input = Face::input(inputs);
            Face::machine(
                input,
                Face::output(outputs),
                Face::both(std::slice::from_ref(energy)),
                if extra.is_empty() {
                    input
                } else {
                    Face::both(extra)
                },
            )
        });
        MachineStorageLayout::new(&self.mapping, &self.inputs, &self.outputs).with_faces(faces)
    }
}

static STORAGE: LazyLock<Vec<FactoryStorage>> = LazyLock::new(|| {
    FactoryTier::ALL
        .into_iter()
        .flat_map(|tier| {
            FactoryType::ALL
                .into_iter()
                .map(move |kind| FactoryStorage::new(tier, kind))
        })
        .collect()
});

static MENUS: LazyLock<Vec<MachineMenu>> = LazyLock::new(|| {
    factory_blocks()
        .iter()
        .zip(STORAGE.iter())
        .map(|(&block, slots)| MachineMenu {
            block,
            slots: slots.mapping.len(),
            inputs: &slots.inputs,
            outputs: &slots.outputs,
        })
        .collect()
});

fn factory_kind(block: &str) -> Option<(FactoryTier, FactoryType)> {
    let block = block_type(block)?;
    Some((block.factory_tier()?, block.factory_type()?))
}

/// One factory block entity's value: the factory over the installed recipes, and the block type's
/// own facts.
struct FactoryTile {
    /// The factory itself (`TileEntityFactory`'s own fields).
    factory: Mutex<Factory>,
    /// The block type's support flags (`setSupportedTypes`), read once at build.
    facts: TileFacts,
    /// The block type's attributes, for the active state's read and write.
    attributes: &'static AttributeSet,
    /// The upgrade component the block type declares (`TileEntityMekanism.upgradeComponent`), the
    /// one the factory's `Upgrades` reads. `Factory::save` writes the factory's own keys and not
    /// the base machine's, so this tile writes the component's child compound
    /// (`TileComponentUpgrade.serialize`).
    upgrades: Option<Arc<MachineUpgrades>>,
    /// The factory's shared energy buffer, cached for lock-free capability binding.
    energy: Arc<dyn EnergyContainer>,
    /// Last-received-energy game clock shared with [`Self::energy_handler`].
    game_time: Arc<AtomicI64>,
    /// The one sided energy handler manager bound for this resident's lifetime.
    energy_handler: OnceLock<EnergyHandlerManager>,
}

impl FactoryTile {
    /// `TileEntityFactory`'s constructor for the factory block `block_id` names: its kind and tier
    /// come from the block type (`AttributeFactoryType`/`AttributeTier`), and the machine is built
    /// over `recipes` with the block type's upgrade support.
    ///
    /// `None` for a block that is not a factory: a machine, a plain block, or an id no block type
    /// declares.
    fn new(block_id: &str, recheck_offset: i32, recipes: Recipes) -> Option<Self> {
        let block_type = block_type(block_id)?;
        let factory_type: FactoryType = block_type.factory_type()?;
        let tier: FactoryTier = block_type.factory_tier()?;
        // `TileEntityMekanism.java:325-334`: the component comes from the block's
        // `AttributeUpgradeSupport`, which a factory block copies from the machine it makes
        // (`crates/mekanism-blocks/src/content/blocktype/mod.rs:199-201`).
        let upgrades = Upgrades::for_block(block_type);
        let component = upgrades.component().cloned();
        let factory = Factory::new(factory_type, tier, upgrades, recheck_offset, recipes)
            .reported(format_args!("construct {block_id}"))?;
        let facts = factory.machine().facts;
        let energy = factory.machine().energy_container();
        Some(Self {
            facts,
            attributes: block_type.attributes(),
            factory: Mutex::new(factory),
            upgrades: component,
            energy,
            game_time: Arc::new(AtomicI64::new(0)),
            energy_handler: OnceLock::new(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Factory> {
        self.factory
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// The upgrade component (`IUpgradeTile.getComponent`), `None` for a block without
    /// `AttributeUpgradeSupport`.
    fn upgrades(&self) -> Option<TileComponentUpgrade> {
        self.upgrades
            .as_ref()
            .map(|upgrades| (**upgrades.component()).clone())
    }

    /// `TileComponentUpgrade.tickServer`, then `TileEntityFactory.recalculateUpgrades` when it
    /// asks (`crates/mekanism-factories/src/factory.rs:894-911`): step 3 of C3's order installs,
    /// and the factory's ticks, operations per tick and energy rates follow in the same tick,
    /// before step 7's work, as Java's `setUpgrades` → `recalculateUpgrades` does
    /// (`TileComponentUpgrade.java:146-152`).
    fn tick_upgrades(&mut self, host: &mut dyn mod_api::ServerHost) {
        let Some(upgrades) = &self.upgrades else {
            return;
        };
        upgrades.tick_server(host);
        if upgrades.take_recalculated() {
            self.lock().recalculate_upgrades();
        }
    }

    /// `onUpdateServer`: the sort, then one tick per process. `true` asks for an update packet.
    fn tick(&mut self, host: &mut dyn mod_api::ServerHost) -> bool {
        self.lock().tick(host)
    }

    /// `saveAdditional` and `writeSustainedData`: the tile's own state, each cache's `progress`, the
    /// chemical totals and the sustained `sorting`, then the upgrade component's child compound
    /// (`TileEntityMekanism.saveAdditional`'s component walk, which `Factory::save` does not do).
    fn save_with_host(&self, host: &dyn mod_api::LevelHost, tag: &mut mod_api::Compound) {
        self.lock().save(tag);
        if let Some(upgrades) = &self.upgrades {
            upgrades.save_with_host(host, tag);
        }
    }

    /// `loadAdditional` and `readSustainedData`, and the component's child compound.
    /// Upgrades load and recalculate before the energy buffer restores so installed energy
    /// upgrades raise max energy prior to clamping.
    fn load(&mut self, host: &dyn mod_api::Host, tag: &mod_api::Compound) {
        if let Some(upgrades) = &self.upgrades {
            upgrades.load_with_host(host, tag);
            self.lock().recalculate_upgrades();
        }
        self.lock().load_with_host(host, tag);
    }
}

/// E4: the nine factory kinds at four tiers, 36 blocks in all.
pub struct E4;

impl MachineFamily for E4 {
    fn menus(&self) -> &'static [MachineMenu] {
        &MENUS
    }

    fn storage_layout(&self, block: &str) -> Option<MachineStorageLayout> {
        let (tier, kind) = factory_kind(block)?;
        Some(STORAGE[tier.ordinal() * FactoryType::ALL.len() + kind.ordinal()].layout())
    }

    fn tracked_slots(&self, block: &str) -> Option<i32> {
        let (tier, kind) = factory_kind(block)?;
        Some(FactoryMenu::new(tier, kind).width())
    }

    fn declare_containers(&self, registrar: &mut dyn mod_api::Registrar) {
        let mut screens = ScreenCatalog::new();
        for (menu, storage) in self.menus().iter().zip(STORAGE.iter()) {
            super::storage::declare_container(registrar, menu, storage.layout());
            let (tier, kind) = factory_kind(menu.block).expect("registered factory");
            let layout = screen_layout(tier, kind);
            let inventory = factory_offsets(
                layout.secondary_resource_bar,
                layout.sawing,
                layout.is_ultimate(),
            );
            let blueprint = mekanism_machine_screens::frames::factory_frame(&layout)
                .blueprint()
                .with_slots(storage.screen_slots.clone())
                .with_inventory([inventory.x, inventory.y]);
            screens.insert(
                ScreenKind::new(menu.block, blueprint)
                    .with_elements(FactoryMenu::new(tier, kind).elements()),
            );
        }
        if let Err(error) = screens.register(registrar) {
            log::error!("factory menu screens refused: {error}");
        }
    }

    fn machine_value(
        &self,
        host: &mut dyn mod_api::ServerHost,
        block_id: &str,
        pos: [i32; 3],
        saved: Option<&mod_api::Compound>,
    ) -> Option<Box<dyn MachineTile>> {
        let tile = FactoryTile::new(block_id, recheck_offset(pos), Recipes::installed())?;
        let mut tile: Box<dyn MachineTile> = Box::new(MachineTileOf(tile));
        if let Some(tag) = saved {
            tile.load(host, tag);
        }
        Some(tile)
    }
}

// A factory is not one of E1's machines: its value wraps the four recipe families behind one type,
// so the `machine_tile!` row (which reads `self.0.machine.machine`) does not fit. These are the same
// three facts, the same tick and the same two saved halves, over the wrapper's own accessors.
impl MachineTile for MachineTileOf<FactoryTile> {
    fn facts(&self) -> TileFacts {
        self.0.facts
    }

    fn state(&self) -> SharedState {
        self.0.lock().machine().state.clone_handle()
    }

    fn attributes(&self) -> &AttributeSet {
        self.0.attributes
    }

    fn run(&mut self, host: &mut dyn mod_api::ServerHost) -> bool {
        self.0.tick(host)
    }

    fn tick_server(
        &mut self,
        host: &mut dyn mod_api::ServerHost,
        level: mod_api::LevelRef,
        pos: [i32; 3],
        state: mod_api::BlockState,
    ) -> bool {
        mekanism_tile::tick::run(host, self, level, pos, state)
    }

    fn save(&self, tag: &mut mod_api::Compound) {
        self.0.lock().save(tag);
    }

    fn save_with_host(&self, host: &dyn mod_api::LevelHost, tag: &mut mod_api::Compound) {
        self.0.save_with_host(host, tag);
    }

    fn load(&mut self, host: &mut dyn mod_api::ServerHost, tag: &mod_api::Compound) {
        self.0.load(host, tag);
    }

    fn track_container(&self, tracked: &mut mekanism_tile::menu_data::TrackedList) {
        self.0.lock().track_container(tracked);
    }

    fn container_slots(&self) -> Vec<Arc<mekanism_inventory::slot::BasicInventorySlot>> {
        self.0.lock().menu_slots()
    }

    /// The factory's own GUI arms: its auto-sort toggle (`AUTO_SORT_BUTTON`) and, for the infusing
    /// kind, the dump button (`IHasDumpButton`), which run before the base tile's.
    fn gui_arms(&mut self) -> Option<&mut dyn mekanism_tile::gui_interaction::GuiArms> {
        let factory = self
            .0
            .factory
            .get_mut()
            .unwrap_or_else(|poison| poison.into_inner());
        Some(factory)
    }

    /// The factory's upgrade component (`IUpgradeTile.getComponent`), from the block type the
    /// factory block copies (`crates/mekanism-blocks/src/content/blocktype/mod.rs:199-201`).
    fn upgrades(&self) -> Option<TileComponentUpgrade> {
        self.0.upgrades()
    }

    fn factory(&mut self) -> Option<&mut Factory> {
        Some(
            self.0
                .factory
                .get_mut()
                .unwrap_or_else(|poison| poison.into_inner()),
        )
    }

    /// The factory's fluid tanks (`getFluidTanks`): the machine's own slot list, in the order
    /// `tankId` counts them.
    fn fluid_tanks(&self) -> Vec<Arc<dyn ResourceContainer<FluidResource>>> {
        super::fluid_tank_handles(self.0.lock().machine().slots.fluid_tanks())
    }

    /// The factory's chemical tanks (`getChemicalTanks`), the same order.
    fn chemical_tanks(&self) -> Vec<Arc<dyn ResourceContainer<ChemicalResource>>> {
        super::chemical_tank_handles(self.0.lock().machine().slots.chemical_tanks())
    }

    fn energy_container(&self) -> Option<Arc<dyn EnergyContainer>> {
        Some(Arc::clone(&self.0.energy))
    }

    fn bind_energy_handler(
        &self,
        sides: Arc<dyn SideConfiguration>,
    ) -> Option<&EnergyHandlerManager> {
        Some(self.0.energy_handler.get_or_init(|| {
            let holder = SingleConfigHolder::energy(Arc::clone(&self.0.energy), sides);
            let clock = Arc::clone(&self.0.game_time);
            EnergyHandlerManager::new(Arc::new(holder), move || clock.load(Ordering::Relaxed))
        }))
    }

    fn energy_handler(&self) -> Option<&EnergyHandlerManager> {
        self.0.energy_handler.get()
    }

    fn recipe_containers(&self) -> Option<mekanism_tile::menu_data::RecipeContainers> {
        self.0.lock().recipe_containers(0)
    }
}

impl mekanism_tile::tick::TileTick for MachineTileOf<FactoryTile> {
    fn facts(&self) -> TileFacts {
        <Self as MachineTile>::facts(self)
    }

    fn state(&self) -> SharedState {
        <Self as MachineTile>::state(self)
    }

    fn attributes(&self) -> &AttributeSet {
        <Self as MachineTile>::attributes(self)
    }

    fn check_energy_tick(
        &mut self,
        host: &mut dyn mod_api::ServerHost,
        level: mod_api::LevelRef,
        _pos: [i32; 3],
    ) {
        if let Some(time) = level.game_time(host) {
            self.0.game_time.store(time, Ordering::Relaxed);
            if let Some(manager) = self.0.energy_handler.get() {
                manager.last_energy_tracker().check_tick_changed();
            }
        }
    }

    /// `TileComponentUpgrade.tickServer`, then `TileEntityFactory.recalculateUpgrades` when it
    /// asks: the same step-3 moment W50's `machine_tile!` row uses.
    fn tick_upgrades(
        &mut self,
        host: &mut dyn mod_api::ServerHost,
        _level: mod_api::LevelRef,
        _pos: [i32; 3],
    ) {
        self.0.tick_upgrades(host);
    }

    fn on_update_server(
        &mut self,
        host: &mut dyn mod_api::ServerHost,
        _level: mod_api::LevelRef,
        _pos: [i32; 3],
        _state: mod_api::BlockState,
    ) -> bool {
        let updated = <Self as MachineTile>::run(self, host);
        // The experience a containment change put on the ground drops (`xpContainmentChanged`).
        crate::factory_transfer::drop_containment_changes(
            host,
            _level,
            _pos,
            self.0
                .factory
                .get_mut()
                .unwrap_or_else(|poison| poison.into_inner()),
        );
        updated
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::machine_value;
    use mekanism_tile::tick::TileTick;

    /// A host for the build-and-load path: Java's `loadAdditional` reads the level and the registry
    /// through one.
    fn host() -> mod_api::testing::FakeHost {
        mod_api::testing::FakeHost::new()
    }

    /// The table drives every factory block `MekanismBlocks` registers — 36, tier-major — and each
    /// builds the kind and tier its block names.
    ///
    /// Java: `MekanismBlocks.java:209-213` (four `FactoryTier`s × nine `FactoryType`s) and
    /// `FactoryTier`'s process counts of 3, 5, 7 and 9.
    #[test]
    fn every_factory_block_is_driven() {
        assert_eq!(factory_blocks().len(), 36);
        assert_eq!(factory_blocks()[0], "mekanism:basic_smelting_factory");
        assert_eq!(factory_blocks()[1], "mekanism:basic_enriching_factory");
        assert_eq!(factory_blocks()[9], "mekanism:advanced_smelting_factory");
        assert_eq!(
            factory_blocks()[35],
            "mekanism:ultimate_sawing_factory",
            "the last tier's last kind"
        );
        for id in factory_blocks() {
            let tile = FactoryTile::new(id, 0, Recipes::installed())
                .unwrap_or_else(|| panic!("{id} built no factory"));
            let block_type = block_type(id).expect("a declared block type");
            // The block type names the kind and the tier; the factory over it reports both, and one
            // process per `FactoryTier.processes`.
            let (kind, tier, processes) = {
                let factory = tile.lock();
                (factory.factory_type(), factory.tier(), factory.processes())
            };
            assert_eq!(Some(kind), block_type.factory_type(), "{id}'s kind");
            assert_eq!(Some(tier), block_type.factory_tier(), "{id}'s tier");
            assert_eq!(
                processes,
                usize::try_from(tier.processes).expect("a positive process count"),
                "{id}'s processes"
            );
            assert!(
                machine_value(&mut host(), id, [0, 0, 0], None).is_some(),
                "{id} built no machine value"
            );
        }
        for id in [
            "mekanism:enrichment_chamber",
            "mekanism:digital_miner",
            "minecraft:furnace",
        ] {
            assert!(
                FactoryTile::new(id, 0, Recipes::installed()).is_none(),
                "{id}"
            );
        }
    }

    /// MekanismContainerTypes.java:156 and FactoryContainer.java:11–28 share the factory
    /// menu. MekanismTileContainer.java:71–91 adds the upgrade slots first. FactoryTier.java:17–20,
    /// TileEntityItemToItemFactory.java:46–65 and TileEntitySawingFactory.java:92–116 fix each
    /// column and its results. CombiningFactory.java:78–82 and ItemStackChemicalToItemStackFactory
    /// .java:144–149 append their shared slot; TileEntityFactory.java:203–215 appends energy.
    #[test]
    fn concrete_menus_bind_java_slots_and_results() {
        let mut host = host();
        for (kind, columns, tails, results, inputs, outputs) in [
            (
                "basic_enriching",
                &[55, 93, 131][..],
                &[(7, 13)][..],
                &[1, 3, 5, 7][..],
                &[0, 2, 4, 6][..],
                &[1, 3, 5, 6][..],
            ),
            (
                "ultimate_sawing",
                &[27, 46, 65, 84, 103, 122, 141, 160, 179],
                &[(7, 13)],
                &[
                    1, 3, 4, 6, 7, 9, 10, 12, 13, 15, 16, 18, 19, 21, 22, 24, 25, 27, 28,
                ],
                &[0, 3, 6, 9, 12, 15, 18, 21, 24, 27],
                &[
                    1, 2, 4, 5, 7, 8, 10, 11, 13, 14, 16, 17, 19, 20, 22, 23, 25, 26, 27,
                ],
            ),
            (
                "advanced_combining",
                &[35, 61, 87, 113, 139],
                &[(7, 57), (7, 13)],
                &[1, 3, 5, 7, 9, 11],
                &[0, 2, 4, 6, 8, 10, 11],
                &[1, 3, 5, 7, 9, 10, 11],
            ),
            (
                "elite_infusing",
                &[29, 48, 67, 86, 105, 124, 143],
                &[(7, 57), (7, 13)],
                &[1, 3, 5, 7, 9, 11, 13, 15],
                &[0, 2, 4, 6, 8, 10, 12, 14, 15],
                &[1, 3, 5, 7, 9, 11, 13, 14, 15],
            ),
        ] {
            let id = format!("mekanism:{kind}_factory");
            let machine = E4.machine_value(&mut host, &id, [0; 3], None).unwrap();
            let layout = E4.storage_layout(&id).unwrap();
            assert_eq!((layout.inputs, layout.outputs), (inputs, outputs), "{id}");
            let ys: &[i32] = if kind == "ultimate_sawing" {
                &[13, 57, 77]
            } else {
                &[13, 57]
            };
            let expected: Vec<_> = columns
                .iter()
                .flat_map(|&x| ys.iter().map(move |&y| (x, y)))
                .chain(tails.iter().copied())
                .collect();
            let actual: Vec<_> = machine
                .container_slots()
                .iter()
                .map(|s| (s.gui_x(), s.gui_y()))
                .collect();
            assert_eq!(actual, expected, "{id}");
            let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(crate::content::menus::MENU_DATA_DIR)
                .join(format!("{kind}_factory.json"));
            let menu: serde_json::Value =
                serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
            assert_eq!(menu["results"], serde_json::json!(results), "{id}");
            let mapping: Vec<_> = [None, None]
                .into_iter()
                .chain((0..expected.len()).map(Some))
                .collect();
            assert_eq!(menu["block_slots"], serde_json::json!(mapping), "{id}");
            assert_eq!(layout.block_slots, mapping);
            let mut tracked = mekanism_tile::menu_data::TrackedList::new();
            machine.track_container(&mut tracked);
            assert_eq!(menu["data_slots"], tracked.next_slot(), "{id}");
        }
    }

    /// TileEntityFactory.java:203–215, 229–269 and 527–536. Basic sawing has process
    /// inputs at 0, 3 and 6. Its first result and the upgrade output independently use 1
    /// (TileComponentUpgrade.java:257–262, IListContainerType.java:80–108).
    #[test]
    fn sparse_factory_reload_preserves_processes_upgrades_and_sorting() {
        use mod_api::{Compound, Tag};
        let mut host = host();
        let id = "mekanism:basic_sawing_factory";
        let pos = [30, 74, 81];
        host.level.block_entity(pos);
        let entity = mod_api::LevelHost::block_entity(&host, pos).unwrap();
        let mut saved = Compound::from([
            ("sorting".into(), Tag::Byte(1)),
            ("cache2".into(), Tag::compound([("progress", Tag::Int(17))])),
        ]);
        let tile = E4.machine_value(&mut host, id, pos, Some(&saved)).unwrap();
        let upgrade = upgrade_stack(mekanism_api::upgrade::ids::SPEED);
        put(
            tile.upgrades().unwrap().output_slot().base(),
            upgrade.clone(),
        );
        let rows = Tag::List(
            [0, 1, 6]
                .map(|slot| {
                    Tag::compound([
                        ("Slot", Tag::Byte(slot)),
                        ("id", Tag::String("minecraft:stick".into())),
                        ("count", Tag::Int(1)),
                    ])
                })
                .into(),
        );
        saved.insert("Items".into(), rows.clone());
        tile.save_with_host(&host, &mut saved);
        assert_eq!(saved.get(&"Items".into()), Some(&rows));
        let Some(Tag::List(window)) = saved
            .get(&"component_upgrade".into())
            .and_then(|t| t.get("items"))
        else {
            panic!("missing upgrade items")
        };
        assert_eq!(window.len(), 1);
        assert_eq!(window[0].get("container"), Some(&Tag::Byte(1)));

        let loaded = E4.machine_value(&mut host, id, pos, Some(&saved)).unwrap();
        let stack = mod_api::ItemStack::new(upgrade.item(), 1).unwrap();
        // Supply the resident contents at load, as MachinePart does after the engine reads Items.
        let mut contents = vec![None; 10];
        for i in [0, 1, 6] {
            contents[i] = Some(stack.clone());
        }
        let slots = loaded.container_slots();
        assert!(crate::content::storage::register_machine(
            entity,
            E4.storage_layout(id).unwrap(),
            slots.clone(),
            &contents,
            loaded.upgrades()
        ));
        assert_eq!(slots[0].as_item_stack(), Some(stack.clone()));
        assert_eq!(slots[1].as_item_stack(), Some(stack.clone()));
        assert!(slots[3].is_empty());
        assert_eq!(slots[6].as_item_stack(), Some(stack));
        assert_eq!(
            loaded
                .upgrades()
                .unwrap()
                .output_slot()
                .base()
                .as_item_stack(),
            Some(upgrade)
        );
        // The nine base values precede three progress values, fifteen error lamps and lastUsage (long).
        let mut tracked = mekanism_tile::menu_data::TrackedList::new();
        loaded.track_container(&mut tracked);
        let data = tracked.take_all().data;
        for (slot, value) in [(9, 0), (10, 0), (11, 17), (29, 1)] {
            assert_eq!(data.iter().find(|d| d.slot == slot).unwrap().value, value);
        }
        crate::content::storage::remove_machine(entity);
    }

    /// A factory copies the upgrade support of the machine it makes
    /// (`Factory.java:43`: `setFrom(origMachine, …, AttributeUpgradeSupport.class)`), so a
    /// factory's tag is its machine's and not its tier's: the enriching factory is the enrichment
    /// chamber's `DEFAULT_MACHINE_UPGRADES` (`MekanismBlockTypes.java:168`) and the purifying
    /// factory the purification chamber's `DEFAULT_ADVANCED_MACHINE_UPGRADES`
    /// (`MekanismBlockTypes.java:241`), which adds `mekanism:chemical`.
    ///
    /// `ADVANCED` as a factory tier or a `TileEntityAdvancedElectricMachine` is not the advanced
    /// upgrade tag: the compressing factory's machine, `OSMIUM_COMPRESSOR`, declares
    /// `DEFAULT_MACHINE_UPGRADES` (`MekanismBlockTypes.java:208`).
    #[test]
    fn a_factorys_upgrades_are_the_machines_tag() {
        for (tier, kind, tag) in [
            (
                FactoryTier::BASIC,
                FactoryType::Enriching,
                "mekanism:upgrade_support/default_machine",
            ),
            (
                FactoryTier::ADVANCED,
                FactoryType::Purifying,
                "mekanism:upgrade_support/default_advanced_machine",
            ),
            (
                FactoryTier::ADVANCED,
                FactoryType::Compressing,
                "mekanism:upgrade_support/default_machine",
            ),
        ] {
            let id = factory_block_id(tier, kind);
            let tile = FactoryTile::new(&id, 0, Recipes::installed())
                .unwrap_or_else(|| panic!("{id} built no factory"));
            let component = tile
                .upgrades()
                .unwrap_or_else(|| panic!("{id} has no upgrade component"));
            assert_eq!(component.supported_types(), tag, "{id}'s support tag");
        }
    }

    /// An installed upgrade reaches the factory's own recalculate: `TileEntityFactory
    /// .recalculateUpgrades` sets `ticksRequired = UpgradeUtils.getTicks(BASE_TICKS_REQUIRED,
    /// speed, totalInstalled)` (`TileEntityFactory.java:499-505`), and its
    /// `BASE_TICKS_REQUIRED = 10 * SharedConstants.TICKS_PER_SECOND` = 200 (`:100`).
    ///
    /// One speed upgrade out of eight gives `200 * 10^(-1/8)` = 149.97, which `clampToInt`
    /// truncates to 149 (`UpgradeUtils.java:75-86`), and `getOperationsPerTick(200, 1, speed, 1)`
    /// stays at the default 1 because the operation is longer than a tick (`:89-96`).
    #[test]
    fn an_install_reaches_the_factorys_ticks_in_the_same_tick() {
        // The install asks the live `mekanism:upgrade` tags (`TileComponentUpgrade.java:213`);
        // the factory's shipped support tag lists `mekanism:speed`.
        let mut host = mekanism_test_host::TestHost::default();
        let id = factory_block_id(FactoryTier::BASIC, FactoryType::Enriching);
        let mut tile = MachineTileOf(
            FactoryTile::new(&id, 0, Recipes::installed()).expect("the enriching factory"),
        );
        assert_eq!(tile.0.lock().machine().ticks_required(), 200);
        let component = tile.0.upgrades().expect("a factory supports upgrades");
        put(
            component.input_slot().base(),
            upgrade_stack(mekanism_api::upgrade::ids::SPEED),
        );
        host.registry_entry_tags
            .entry(mekanism_api::registries::keys::UPGRADES.to_owned())
            .or_default()
            .entry(mekanism_api::upgrade::ids::SPEED.to_owned())
            .or_default()
            .insert(component.supported_types().to_owned());

        let mut installed_on = None;
        for tick in 1..=21 {
            TileTick::tick_upgrades(&mut tile, &mut host, level(), [0, 0, 0]);
            if component.upgrades_of(mekanism_api::upgrade::ids::SPEED) == 1 {
                installed_on.get_or_insert(tick);
            }
        }
        assert_eq!(installed_on, Some(21), "the install tick");
        let factory = tile.0.lock();
        assert_eq!(factory.machine().ticks_required(), 149);
        assert_eq!(factory.machine().ticks.operations_per_tick(), 1);
    }

    /// The component's child compound is the factory's to write: `Factory::save` writes the
    /// factory's own keys and never calls `Machine::save`, so a save without the tile's half would
    /// lose the installed upgrades (`TileEntityMekanism.saveAdditional` -> `component_upgrade`).
    #[test]
    fn a_factorys_upgrade_component_round_trips() {
        // The install asks the live `mekanism:upgrade` tags (`TileComponentUpgrade.java:213`);
        // the factory's shipped support tag lists `mekanism:speed`.
        let mut host = mekanism_test_host::TestHost::default();
        let id = factory_block_id(FactoryTier::BASIC, FactoryType::Enriching);
        let mut tile = FactoryTile::new(&id, 0, Recipes::installed()).expect("the factory");
        let component = tile.upgrades().expect("a factory supports upgrades");
        put(
            component.input_slot().base(),
            upgrade_stack(mekanism_api::upgrade::ids::SPEED),
        );
        host.registry_entry_tags
            .entry(mekanism_api::registries::keys::UPGRADES.to_owned())
            .or_default()
            .entry(mekanism_api::upgrade::ids::SPEED.to_owned())
            .or_default()
            .insert(component.supported_types().to_owned());
        for _ in 0..21 {
            tile.tick_upgrades(&mut host);
        }
        assert_eq!(component.upgrades_of(mekanism_api::upgrade::ids::SPEED), 1);

        let mut tag = mod_api::Compound::new();
        tile.save_with_host(&host.level_host(), &mut tag);
        let child = match tag.get(&mod_api::JavaString::from("component_upgrade")) {
            Some(mod_api::Tag::Compound(child)) => child,
            other => panic!("the component's child compound is missing: {other:?}"),
        };
        assert!(
            child.get(&mod_api::JavaString::from("upgrades")).is_some(),
            "the installed counts are under the child's `upgrades` key"
        );

        let mut reloaded = FactoryTile::new(&id, 0, Recipes::installed()).expect("the factory");
        reloaded.load(&host, &tag);
        assert_eq!(
            reloaded
                .upgrades()
                .expect("a factory supports upgrades")
                .upgrades_of(mekanism_api::upgrade::ids::SPEED),
            1
        );
    }

    /// A stack of `minecraft:stick` carrying an upgrade type, which is the item an upgrade is
    /// installed as (`IUpgradeHelper.asStack`: an `ItemUpgrade` sets
    /// `MekanismDataComponents.UPGRADE_TYPE`).
    fn upgrade_stack(upgrade: &str) -> mod_api::ItemStack {
        use mod_api::prelude::ItemsHost;
        let id = mod_api::Identifier::parse("minecraft:stick").expect("a valid item id");
        let mut host = host();
        crate::test_items::resolve(&mut host);
        let key = host.item_key(&id).expect("the resolved test item");
        let mut stack = mod_api::ItemStack::new(key, 1).expect("a positive count");
        let mut patch = mod_api::Compound::new();
        patch.insert(
            mod_api::JavaString::from("mekanism:upgrade_type"),
            mod_api::Tag::String(mod_api::JavaString::from(upgrade)),
        );
        stack
            .apply_components(&patch)
            .expect("the upgrade type applies");
        stack
    }

    /// Puts `stack` in `slot` directly, as a player shift-clicking it in would (`setContents`).
    fn put(slot: &mekanism_inventory::slot::BasicInventorySlot, stack: mod_api::ItemStack) {
        let resource = mod_api::ItemResource::of(&stack);
        let contents =
            mekanism_api::resource::LargeResourceStack::of(resource, i64::from(stack.count()))
                .expect("a positive count");
        let _ = slot.set_contents(contents, None);
    }

    /// A level handle for the upgrade tick.
    fn level() -> mod_api::LevelRef {
        mod_api::LevelRef::new(
            mod_api::WorldEpoch::new(1),
            mod_api::DimensionKey::OVERWORLD,
        )
    }

    #[test]
    fn factories_expose_energy_handler_recipe_containers_and_persist_energy_and_chemical_tanks() {
        use mekanism_api::resource::LargeResourceStack;

        let mut host = host();
        let mut tile = E4
            .machine_value(
                &mut host,
                "mekanism:basic_infusing_factory",
                [0, 64, 0],
                None,
            )
            .expect("basic infusing factory");
        let energy = tile
            .energy_container()
            .expect("factory exposes energy container");
        assert!(tile.recipe_containers().is_some());

        let bt = block_type("mekanism:basic_infusing_factory").unwrap();
        let (_, side_config) = crate::content::base_interaction(
            bt,
            tile.facts(),
            tile.state(),
            mod_api::Direction::North,
        );
        crate::content::bind_resident_energy(tile.as_ref(), &side_config);
        assert!(tile.energy_handler().is_some());

        energy.set_energy(12_345, None).expect("seed energy");
        let carbon = ChemicalResource::parse("mekanism:carbon").unwrap();
        let tank = tile
            .chemical_tanks()
            .into_iter()
            .next()
            .expect("infusing factory has chemical tank");
        tank.set_contents(LargeResourceStack::of(carbon, 420).unwrap(), None)
            .expect("seed chemical tank");
        tile.factory().unwrap().set_sorting(true);

        let mut saved = mod_api::Compound::new();
        tile.save(&mut saved);

        let reloaded = E4
            .machine_value(
                &mut host,
                "mekanism:basic_infusing_factory",
                [0, 64, 0],
                Some(&saved),
            )
            .expect("reload basic infusing factory");
        assert_eq!(
            reloaded.energy_container().unwrap().amount_as_long(),
            12_345
        );
        let reloaded_tank = reloaded.chemical_tanks().into_iter().next().unwrap();
        assert_eq!(reloaded_tank.amount_as_long(), 420);
        assert_eq!(
            reloaded_tank.resource().map(|r| r.id().as_str().to_owned()),
            Some("mekanism:carbon".to_owned())
        );
    }
}
