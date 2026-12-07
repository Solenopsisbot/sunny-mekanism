// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! In-place tier upgrade data payloads (`mekanism.common.upgrade`).
//!
//! When a player applies a Tier Installer (or upgrades a transmitter with an alloy), the existing
//! block entity snapshots its live state into one of these structs and hands it to the newly placed
//! higher-tier block entity.
//!
//! Every field is the concrete type Java's payload holds: the slots, tables and buffers are the
//! port's shared handles (`Arc<…>`, because a slot, a tank and a monitor are each one object with
//! several owners in the port where Java passes the object itself), and the small enums are the
//! tile, transmitter and util crates' own (`RedstoneControl`, `Mode`, `DumpMode`, `ContainerEditMode`).
//! No `Arc` is `Debug`, so a payload is `Clone` only: its identity is the object it points at, and
//! two payloads are the same only when [`std::sync::Arc::ptr_eq`] says their handles are.

pub mod machine;
pub mod transmitter;

use mekanism_api::chemical::ChemicalTank;
use mekanism_api::energy::EnergyContainer;
use mekanism_api::fluid::FluidTank;
use mekanism_api::inventory::InventorySlot;
use mekanism_inventory::{
    BinInventorySlot, ChemicalInventorySlot, EnergyInventorySlot, FluidInventorySlot,
    OutputInventorySlot,
};
use mekanism_tile::component::TileComponent;
use mekanism_tile::interfaces::ContainerEditMode;
use mekanism_tile::prefab::progress::ProgressMonitor;
use mekanism_tile::redstone::RedstoneControl;
use mekanism_util::chemical::DumpMode;
use mod_api::{Compound, JavaString, Tag};
use std::sync::Arc;

/// Marker trait for tier-upgrade state snapshots (`mekanism.common.upgrade.IUpgradeData`).
pub trait UpgradeData {}

/// Serialization hook matching `ITileComponent#write(ValueOutput)` used by [`read_components`]
/// (`IUpgradeData.readComponents`): the component's state under its own key, dropped when empty
/// (`ITileComponent.java:20-27`).
pub trait UpgradeComponentWriter {
    /// Writes this component's persisted state into `out`.
    fn write_to_compound(&self, out: &mut Compound);
}

impl UpgradeComponentWriter for dyn TileComponent {
    fn write_to_compound(&self, out: &mut Compound) {
        let mut child = Compound::new();
        self.save(&mut child);
        if !child.is_empty() {
            out.insert(JavaString::from(self.component_key()), Tag::Compound(child));
        }
    }
}

/// Serializes a list of tile components into one [`Compound`] snapshot
/// (`IUpgradeData.readComponents`).
pub fn read_components<C: UpgradeComponentWriter + ?Sized>(components: &[&C]) -> Compound {
    let mut output = Compound::new();
    for component in components {
        component.write_to_compound(&mut output);
    }
    output
}

/// Upgrade payload for a Bin (`mekanism.common.upgrade.BinUpgradeData`).
#[derive(Clone)]
pub struct BinUpgradeData {
    pub redstone: bool,
    pub bin_slot: Arc<BinInventorySlot>,
}

impl BinUpgradeData {
    pub fn new(redstone: bool, bin_slot: Arc<BinInventorySlot>) -> Self {
        Self { redstone, bin_slot }
    }
}

impl UpgradeData for BinUpgradeData {}

/// Upgrade payload for a Chemical Tank (`mekanism.common.upgrade.ChemicalTankUpgradeData`).
#[derive(Clone)]
pub struct ChemicalTankUpgradeData {
    pub redstone: bool,
    pub control_type: RedstoneControl,
    pub drain_slot: Arc<ChemicalInventorySlot>,
    pub fill_slot: Arc<ChemicalInventorySlot>,
    pub dumping: DumpMode,
    pub chemical_tank: Arc<dyn ChemicalTank>,
    pub components: Compound,
}

impl ChemicalTankUpgradeData {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        redstone: bool,
        control_type: RedstoneControl,
        drain_slot: Arc<ChemicalInventorySlot>,
        fill_slot: Arc<ChemicalInventorySlot>,
        dumping: DumpMode,
        chemical_tank: Arc<dyn ChemicalTank>,
        components: &[&dyn UpgradeComponentWriter],
    ) -> Self {
        Self {
            redstone,
            control_type,
            drain_slot,
            fill_slot,
            dumping,
            chemical_tank,
            components: read_components(components),
        }
    }
}

impl UpgradeData for ChemicalTankUpgradeData {}

/// Upgrade payload for an Energy Cube (`mekanism.common.upgrade.EnergyCubeUpgradeData`).
#[derive(Clone)]
pub struct EnergyCubeUpgradeData {
    pub redstone: bool,
    pub control_type: RedstoneControl,
    pub energy_container: Arc<dyn EnergyContainer>,
    pub charge_slot: Arc<EnergyInventorySlot>,
    pub discharge_slot: Arc<EnergyInventorySlot>,
    pub components: Compound,
}

impl EnergyCubeUpgradeData {
    pub fn new(
        redstone: bool,
        control_type: RedstoneControl,
        energy_container: Arc<dyn EnergyContainer>,
        charge_slot: Arc<EnergyInventorySlot>,
        discharge_slot: Arc<EnergyInventorySlot>,
        components: &[&dyn UpgradeComponentWriter],
    ) -> Self {
        Self {
            redstone,
            control_type,
            energy_container,
            charge_slot,
            discharge_slot,
            components: read_components(components),
        }
    }
}

impl UpgradeData for EnergyCubeUpgradeData {}

/// Upgrade payload for a Fluid Tank (`mekanism.common.upgrade.FluidTankUpgradeData`).
#[derive(Clone)]
pub struct FluidTankUpgradeData {
    pub redstone: bool,
    pub input_slot: Arc<FluidInventorySlot>,
    pub output_slot: Arc<OutputInventorySlot>,
    pub edit_mode: ContainerEditMode,
    pub fluid_tank: Arc<dyn FluidTank>,
    pub components: Compound,
}

impl FluidTankUpgradeData {
    pub fn new(
        redstone: bool,
        input_slot: Arc<FluidInventorySlot>,
        output_slot: Arc<OutputInventorySlot>,
        edit_mode: ContainerEditMode,
        fluid_tank: Arc<dyn FluidTank>,
        components: &[&dyn UpgradeComponentWriter],
    ) -> Self {
        Self {
            redstone,
            input_slot,
            output_slot,
            edit_mode,
            fluid_tank,
            components: read_components(components),
        }
    }
}

impl UpgradeData for FluidTankUpgradeData {}

/// Upgrade payload for standard processing machines and factories
/// (`mekanism.common.upgrade.MachineUpgradeData`).
#[derive(Clone)]
pub struct MachineUpgradeData {
    pub redstone: bool,
    pub control_type: RedstoneControl,
    pub energy_container: Arc<dyn EnergyContainer>,
    pub cache_lookup_monitors: Vec<Arc<ProgressMonitor>>,
    pub sorting: bool,
    pub energy_slot: Arc<EnergyInventorySlot>,
    pub input_slots: Vec<Arc<dyn InventorySlot>>,
    pub output_slots: Vec<Arc<dyn InventorySlot>>,
    pub components: Compound,
}

impl MachineUpgradeData {
    /// Single-machine constructor (`sorting = false`, 1 monitor, 1 input slot, 1 output slot).
    #[allow(clippy::too_many_arguments)]
    pub fn new_machine(
        redstone: bool,
        control_type: RedstoneControl,
        energy_container: Arc<dyn EnergyContainer>,
        energy_slot: Arc<EnergyInventorySlot>,
        cache_lookup_monitor: Arc<ProgressMonitor>,
        input_slot: Arc<dyn InventorySlot>,
        output_slot: Arc<dyn InventorySlot>,
        components: &[&dyn UpgradeComponentWriter],
    ) -> Self {
        Self::new_factory(
            redstone,
            control_type,
            energy_container,
            energy_slot,
            vec![cache_lookup_monitor],
            vec![input_slot],
            vec![output_slot],
            false,
            components,
        )
    }

    /// Factory constructor (`MachineUpgradeData` factory overload).
    #[allow(clippy::too_many_arguments)]
    pub fn new_factory(
        redstone: bool,
        control_type: RedstoneControl,
        energy_container: Arc<dyn EnergyContainer>,
        energy_slot: Arc<EnergyInventorySlot>,
        cache_lookup_monitors: Vec<Arc<ProgressMonitor>>,
        input_slots: Vec<Arc<dyn InventorySlot>>,
        output_slots: Vec<Arc<dyn InventorySlot>>,
        sorting: bool,
        components: &[&dyn UpgradeComponentWriter],
    ) -> Self {
        Self {
            redstone,
            control_type,
            energy_container,
            cache_lookup_monitors,
            sorting,
            energy_slot,
            input_slots,
            output_slots,
            components: read_components(components),
        }
    }
}

impl UpgradeData for MachineUpgradeData {}

/// Upgrade payload for chemical-consuming machines/factories such as Purification Chamber and
/// Chemical Injection Chamber (`mekanism.common.upgrade.AdvancedMachineUpgradeData`).
#[derive(Clone)]
pub struct AdvancedMachineUpgradeData {
    pub machine: MachineUpgradeData,
    pub stored: Arc<dyn ChemicalTank>,
    pub chemical_slot: Arc<ChemicalInventorySlot>,
    pub used_so_far: Vec<i32>,
}

impl AdvancedMachineUpgradeData {
    /// Single advanced machine constructor (`used_so_far` wrapped as 1-element slice).
    #[allow(clippy::too_many_arguments)]
    pub fn new_machine(
        redstone: bool,
        control_type: RedstoneControl,
        energy_container: Arc<dyn EnergyContainer>,
        cache_lookup_monitor: Arc<ProgressMonitor>,
        used_so_far: i32,
        stored: Arc<dyn ChemicalTank>,
        chemical_slot: Arc<ChemicalInventorySlot>,
        energy_slot: Arc<EnergyInventorySlot>,
        input_slot: Arc<dyn InventorySlot>,
        output_slot: Arc<dyn InventorySlot>,
        components: &[&dyn UpgradeComponentWriter],
    ) -> Self {
        Self {
            machine: MachineUpgradeData::new_machine(
                redstone,
                control_type,
                energy_container,
                energy_slot,
                cache_lookup_monitor,
                input_slot,
                output_slot,
                components,
            ),
            stored,
            chemical_slot,
            used_so_far: vec![used_so_far],
        }
    }

    /// Advanced machine factory constructor.
    #[allow(clippy::too_many_arguments)]
    pub fn new_factory(
        redstone: bool,
        control_type: RedstoneControl,
        energy_container: Arc<dyn EnergyContainer>,
        cache_lookup_monitors: Vec<Arc<ProgressMonitor>>,
        used_so_far: Vec<i32>,
        stored: Arc<dyn ChemicalTank>,
        chemical_slot: Arc<ChemicalInventorySlot>,
        energy_slot: Arc<EnergyInventorySlot>,
        input_slots: Vec<Arc<dyn InventorySlot>>,
        output_slots: Vec<Arc<dyn InventorySlot>>,
        sorting: bool,
        components: &[&dyn UpgradeComponentWriter],
    ) -> Self {
        Self {
            machine: MachineUpgradeData::new_factory(
                redstone,
                control_type,
                energy_container,
                energy_slot,
                cache_lookup_monitors,
                input_slots,
                output_slots,
                sorting,
                components,
            ),
            stored,
            chemical_slot,
            used_so_far,
        }
    }
}

impl UpgradeData for AdvancedMachineUpgradeData {}

/// Upgrade payload for the Combiner and Combining Factories
/// (`mekanism.common.upgrade.CombinerUpgradeData`).
#[derive(Clone)]
pub struct CombinerUpgradeData {
    pub machine: MachineUpgradeData,
    pub extra_slot: Arc<dyn InventorySlot>,
}

impl CombinerUpgradeData {
    /// Single combiner constructor.
    #[allow(clippy::too_many_arguments)]
    pub fn new_combiner(
        redstone: bool,
        control_type: RedstoneControl,
        energy_container: Arc<dyn EnergyContainer>,
        cache_lookup_monitor: Arc<ProgressMonitor>,
        energy_slot: Arc<EnergyInventorySlot>,
        extra_slot: Arc<dyn InventorySlot>,
        input_slot: Arc<dyn InventorySlot>,
        output_slot: Arc<dyn InventorySlot>,
        components: &[&dyn UpgradeComponentWriter],
    ) -> Self {
        Self {
            machine: MachineUpgradeData::new_machine(
                redstone,
                control_type,
                energy_container,
                energy_slot,
                cache_lookup_monitor,
                input_slot,
                output_slot,
                components,
            ),
            extra_slot,
        }
    }

    /// Combining factory constructor.
    #[allow(clippy::too_many_arguments)]
    pub fn new_factory(
        redstone: bool,
        control_type: RedstoneControl,
        energy_container: Arc<dyn EnergyContainer>,
        energy_slot: Arc<EnergyInventorySlot>,
        cache_lookup_monitors: Vec<Arc<ProgressMonitor>>,
        extra_slot: Arc<dyn InventorySlot>,
        input_slots: Vec<Arc<dyn InventorySlot>>,
        output_slots: Vec<Arc<dyn InventorySlot>>,
        sorting: bool,
        components: &[&dyn UpgradeComponentWriter],
    ) -> Self {
        Self {
            machine: MachineUpgradeData::new_factory(
                redstone,
                control_type,
                energy_container,
                energy_slot,
                cache_lookup_monitors,
                input_slots,
                output_slots,
                sorting,
                components,
            ),
            extra_slot,
        }
    }
}

impl UpgradeData for CombinerUpgradeData {}

/// Upgrade payload for the Precision Sawmill and Sawing Factories
/// (`mekanism.common.upgrade.SawmillUpgradeData`).
#[derive(Clone)]
pub struct SawmillUpgradeData {
    pub machine: MachineUpgradeData,
}

impl SawmillUpgradeData {
    /// Single Precision Sawmill constructor (pairs primary + secondary output slots).
    #[allow(clippy::too_many_arguments)]
    pub fn new_sawmill(
        redstone: bool,
        control_type: RedstoneControl,
        energy_container: Arc<dyn EnergyContainer>,
        cache_lookup_monitor: Arc<ProgressMonitor>,
        energy_slot: Arc<EnergyInventorySlot>,
        input_slot: Arc<dyn InventorySlot>,
        output_slot: Arc<dyn InventorySlot>,
        secondary_output_slot: Arc<dyn InventorySlot>,
        components: &[&dyn UpgradeComponentWriter],
    ) -> Self {
        Self::new_factory(
            redstone,
            control_type,
            energy_container,
            energy_slot,
            vec![cache_lookup_monitor],
            vec![input_slot],
            vec![output_slot, secondary_output_slot],
            false,
            components,
        )
    }

    /// Sawing factory constructor.
    #[allow(clippy::too_many_arguments)]
    pub fn new_factory(
        redstone: bool,
        control_type: RedstoneControl,
        energy_container: Arc<dyn EnergyContainer>,
        energy_slot: Arc<EnergyInventorySlot>,
        cache_lookup_monitors: Vec<Arc<ProgressMonitor>>,
        input_slots: Vec<Arc<dyn InventorySlot>>,
        output_slots: Vec<Arc<dyn InventorySlot>>,
        sorting: bool,
        components: &[&dyn UpgradeComponentWriter],
    ) -> Self {
        Self {
            machine: MachineUpgradeData::new_factory(
                redstone,
                control_type,
                energy_container,
                energy_slot,
                cache_lookup_monitors,
                input_slots,
                output_slots,
                sorting,
                components,
            ),
        }
    }
}

impl UpgradeData for SawmillUpgradeData {}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::AutomationType;
    use mekanism_api::chemical::BasicChemicalTank;
    use mekanism_api::fluid::FluidTank;
    use mekanism_capabilities::energy::BasicEnergyContainer;
    use mekanism_containers::fluid::BasicFluidTank;
    use mekanism_inventory::{
        BasicInventorySlot, EnergyConversion, EnergyConversions, OutputInventorySlot,
    };
    use mekanism_tile::state::SharedState;
    use mod_api::{Host, ItemResource, ItemStack};

    struct TestComp(&'static str, i32);

    impl UpgradeComponentWriter for TestComp {
        fn write_to_compound(&self, out: &mut Compound) {
            out.insert(JavaString::from(self.0), Tag::Int(self.1));
        }
    }

    /// A component that keeps a key and writes its state under it, as `TileComponent`'s contract
    /// asks.
    struct TestTileComponent {
        key: &'static str,
        write: Option<i32>,
    }

    impl TileComponent for TestTileComponent {
        fn component_key(&self) -> &str {
            self.key
        }

        fn save(&self, tag: &mut Compound) {
            if let Some(value) = self.write {
                tag.insert(JavaString::from("value"), Tag::Int(value));
            }
        }
    }

    /// No item is a power source in these tests (`EnergyInventorySlot`'s conversion half).
    struct NoEnergyConversions;

    impl EnergyConversions for NoEnergyConversions {
        fn find(&self, _host: &dyn Host, _stack: &ItemStack) -> Option<EnergyConversion> {
            None
        }
    }

    /// An empty tank: the payload only carries the handle, so nothing in these tests reads it.
    fn fluid_tank() -> Arc<dyn FluidTank> {
        Arc::new(BasicFluidTank::create(8_000, None).expect("a non-negative capacity"))
    }

    fn energy(capacity: i64) -> Arc<dyn EnergyContainer> {
        Arc::new(
            BasicEnergyContainer::create(capacity, |_| true, |_| true, None)
                .expect("a non-negative capacity"),
        )
    }

    fn energy_slot(energy: Arc<dyn EnergyContainer>) -> Arc<EnergyInventorySlot> {
        EnergyInventorySlot::fill_or_convert(energy, Arc::new(NoEnergyConversions), None, 0, 0)
    }

    fn item_slot() -> Arc<dyn InventorySlot> {
        BasicInventorySlot::create(
            64,
            |_: &ItemResource, _: AutomationType| true,
            |_: &ItemResource, _: AutomationType| true,
            |_: &dyn Host, _: &ItemResource| true,
            None,
            None,
            None,
            0,
            0,
        )
    }

    fn monitor() -> Arc<ProgressMonitor> {
        Arc::new(ProgressMonitor::new(SharedState::empty()))
    }

    #[test]
    fn read_components_merges_all_writers_into_compound() {
        let a = TestComp("component_config", 1);
        let b = TestComp("component_upgrade", 8);
        let writers: [&dyn UpgradeComponentWriter; 2] = [&a, &b];
        let tag = read_components(&writers);
        assert_eq!(tag.len(), 2);
        assert_eq!(
            tag.get(&JavaString::from("component_config")),
            Some(&Tag::Int(1))
        );
        assert_eq!(
            tag.get(&JavaString::from("component_upgrade")),
            Some(&Tag::Int(8))
        );
    }

    #[test]
    fn a_tile_component_writes_under_its_own_key_only_when_it_has_state() {
        let saving = TestTileComponent {
            key: "upgrades",
            write: Some(3),
        };
        let empty = TestTileComponent {
            key: "security",
            write: None,
        };
        let components: [&dyn TileComponent; 2] = [&saving, &empty];
        let tag = read_components(&components);
        // `ITileComponent.write` keeps the child only when the component wrote something.
        assert_eq!(tag.len(), 1);
        let child = match tag.get(&JavaString::from("upgrades")) {
            Some(Tag::Compound(child)) => child,
            other => panic!("expected the component's compound, got {other:?}"),
        };
        assert_eq!(child.get(&JavaString::from("value")), Some(&Tag::Int(3)));
        assert!(tag.get(&JavaString::from("security")).is_none());
    }

    #[test]
    fn machine_advanced_combiner_and_sawmill_constructors_place_the_handles() {
        let comp = TestComp("component_security", 2);
        let writers: [&dyn UpgradeComponentWriter; 1] = [&comp];

        let input = item_slot();
        let output = item_slot();
        let cache = monitor();
        let sawmill = SawmillUpgradeData::new_sawmill(
            true,
            RedstoneControl::High,
            energy(10_000),
            Arc::clone(&cache),
            energy_slot(energy(10_000)),
            Arc::clone(&input),
            Arc::clone(&output),
            item_slot(),
            &writers,
        );
        assert!(sawmill.machine.redstone);
        assert_eq!(sawmill.machine.control_type, RedstoneControl::High);
        assert!(!sawmill.machine.sorting);
        assert!(Arc::ptr_eq(
            &sawmill.machine.cache_lookup_monitors[0],
            &cache
        ));
        assert!(Arc::ptr_eq(&sawmill.machine.input_slots[0], &input));
        assert_eq!(sawmill.machine.output_slots.len(), 2);
        assert!(Arc::ptr_eq(&sawmill.machine.output_slots[0], &output));
        assert_eq!(
            sawmill
                .machine
                .components
                .get(&JavaString::from("component_security")),
            Some(&Tag::Int(2))
        );

        let stored: Arc<dyn ChemicalTank> =
            Arc::new(BasicChemicalTank::create(64_000, None).expect("a non-negative capacity"));
        let chemical_slot = ChemicalInventorySlot::fill(Arc::clone(&stored), None, 0, 0);
        let adv = AdvancedMachineUpgradeData::new_machine(
            false,
            RedstoneControl::Disabled,
            energy(5_000),
            monitor(),
            42,
            Arc::clone(&stored),
            Arc::clone(&chemical_slot),
            energy_slot(energy(5_000)),
            item_slot(),
            item_slot(),
            &writers,
        );
        assert_eq!(adv.used_so_far, vec![42]);
        assert!(Arc::ptr_eq(&adv.stored, &stored));
        assert!(Arc::ptr_eq(&adv.chemical_slot, &chemical_slot));
        assert_eq!(adv.machine.control_type, RedstoneControl::Disabled);

        let extra = item_slot();
        let combiner = CombinerUpgradeData::new_combiner(
            false,
            RedstoneControl::Low,
            energy(7_500),
            monitor(),
            energy_slot(energy(7_500)),
            Arc::clone(&extra),
            item_slot(),
            item_slot(),
            &writers,
        );
        assert!(Arc::ptr_eq(&combiner.extra_slot, &extra));

        let bin_slot = BinInventorySlot::create(None, 4_096, false, |_| true);
        let bin = BinUpgradeData::new(true, Arc::clone(&bin_slot));
        assert!(bin.redstone);
        assert!(Arc::ptr_eq(&bin.bin_slot, &bin_slot));
    }

    #[test]
    fn tank_and_cube_payloads_carry_their_slots_and_modes() {
        let comp = TestComp("component_ejector", 5);
        let writers: [&dyn UpgradeComponentWriter; 1] = [&comp];

        let tank_buffer: Arc<dyn ChemicalTank> =
            Arc::new(BasicChemicalTank::create(8_000, None).expect("a non-negative capacity"));
        let drain = ChemicalInventorySlot::drain(Arc::clone(&tank_buffer), None, 0, 0);
        let fill = ChemicalInventorySlot::fill(Arc::clone(&tank_buffer), None, 1, 0);
        let tank = ChemicalTankUpgradeData::new(
            true,
            RedstoneControl::Pulse,
            Arc::clone(&drain),
            Arc::clone(&fill),
            DumpMode::Dumping,
            Arc::clone(&tank_buffer),
            &writers,
        );
        assert!(tank.redstone);
        assert_eq!(tank.control_type, RedstoneControl::Pulse);
        assert_eq!(tank.dumping, DumpMode::Dumping);
        assert!(Arc::ptr_eq(&tank.drain_slot, &drain));
        assert!(Arc::ptr_eq(&tank.chemical_tank, &tank_buffer));

        let cube_buffer = energy(75_000);
        let charge = energy_slot(Arc::clone(&cube_buffer));
        let discharge = energy_slot(Arc::clone(&cube_buffer));
        let cube = EnergyCubeUpgradeData::new(
            false,
            RedstoneControl::High,
            Arc::clone(&cube_buffer),
            Arc::clone(&charge),
            Arc::clone(&discharge),
            &writers,
        );
        assert!(!cube.redstone);
        assert!(Arc::ptr_eq(&cube.energy_container, &cube_buffer));
        assert!(Arc::ptr_eq(&cube.charge_slot, &charge));
        assert_eq!(cube.components.len(), 1);

        let fluid_buffer = fluid_tank();
        let fluid_input = FluidInventorySlot::input(Arc::clone(&fluid_buffer), None, 0, 0);
        let fluid_output = OutputInventorySlot::at(None, 1, 0);
        let fluid = FluidTankUpgradeData::new(
            true,
            Arc::clone(&fluid_input),
            Arc::clone(&fluid_output),
            ContainerEditMode::Fill,
            Arc::clone(&fluid_buffer),
            &writers,
        );
        assert_eq!(fluid.edit_mode, ContainerEditMode::Fill);
        assert!(Arc::ptr_eq(&fluid.input_slot, &fluid_input));
        assert!(Arc::ptr_eq(&fluid.output_slot, &fluid_output));
        assert!(Arc::ptr_eq(&fluid.fluid_tank, &fluid_buffer));
    }
}
