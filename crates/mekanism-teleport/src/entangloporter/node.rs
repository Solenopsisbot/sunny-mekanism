// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The per-block selection, security and side configuration. The inventory belongs to the manager.

use super::{
    InventoryFrequency,
    access::{self, can_input},
};
use crate::binding::ManagerBinding;
use mekanism_api::{
    IncrementalEnum,
    energy::EnergyContainer,
    resource::ResourceContainer,
    security::{OwnerObject, SecurityMode, SecurityObject},
    serialization_constants as sc,
};
use mekanism_capabilities::holder::SlotInfo;
use mekanism_components::side_config::{
    AttachedSideConfig, DataType, PersistentConfigInfo, TransmissionType,
};
use mekanism_security::{FrequencyType, frequency::FrequencyIdentity};
use mekanism_tile::{
    component::{
        ComponentHost, ComponentList, TileComponent, TileComponentConfig, TileComponentFrequency,
        Track, security::PlacedSecurity,
    },
    gui_interaction::{GuiInteraction, InteractionOutcome, ordinal},
    redstone::{RedstoneControl, RedstoneState, default_supports_mode},
};
use mod_api::{
    BlockEntityRef, Compound, Direction, GlobalPos, Host, LevelRef, ServerHost, Tag,
    TransactionContext,
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

pub struct Changes {
    facing: Mutex<Direction>,
    dirty: AtomicBool,
}
impl ComponentHost for Changes {
    fn facing(&self) -> Direction {
        *self.facing.lock().unwrap()
    }
    fn mark_for_save(&self) {
        self.dirty.store(true, Ordering::Release);
    }
}

pub struct Node {
    pub frequency: TileComponentFrequency,
    pub security: PlacedSecurity,
    pub config: TileComponentConfig,
    ejector: mekanism_tile::component::TileComponentEjector,
    item_source: Mutex<std::sync::Weak<super::frequency::Buffers>>,
    pub loaded: Arc<AtomicBool>,
    changes: Arc<Changes>,
    coords: GlobalPos,
    redstone: Mutex<RedstoneState>,
}

impl Node {
    pub fn new(
        host: &mut dyn ServerHost,
        level: LevelRef,
        entity: BlockEntityRef,
        coords: GlobalPos,
        facing: Direction,
        saved: &Compound,
    ) -> Self {
        let changes = Arc::new(Changes {
            facing: Mutex::new(facing),
            dirty: AtomicBool::new(false),
        });
        let security = PlacedSecurity::new(changes.clone());
        security.set_place(level, entity);
        let owner = security.component.clone();
        let binding =
            ManagerBinding::<InventoryFrequency>::new(Arc::new(move || owner.owner_uuid()));
        binding.set_place(level, entity);
        let frequency = TileComponentFrequency::new(changes.clone(), binding);
        frequency.track(FrequencyType::Inventory, Track::new(true, true, true));
        let config = TileComponentConfig::new(changes.clone(), &TransmissionType::ALL);
        let defaults = AttachedSideConfig::entangloporter();
        for kind in TransmissionType::ALL {
            let info = config.config_nn(kind);
            let default = defaults
                .config(kind)
                .expect("entangloporter supports each transmission");
            info.set_can_eject(kind != TransmissionType::Heat);
            info.set_ejecting(default.is_ejecting());
            for (side, mode) in default.entries() {
                info.set_data_type(mode, side);
            }
            for mode in [DataType::Input, DataType::Output, DataType::InputOutput] {
                if kind != TransmissionType::Heat || mode == DataType::InputOutput {
                    info.add_slot_info(
                        mode,
                        Arc::new(ProxyInfo {
                            frequency: frequency.clone(),
                            mode,
                            kind,
                        }),
                    );
                }
            }
        }
        let mut redstone = RedstoneState::default();
        if let Some(Tag::String(s)) = saved.get(&sc::CONTROL_TYPE.into())
            && let Some(mode) = RedstoneControl::by_name(&s.to_string_lossy())
        {
            redstone.set_control_type(mode, true, default_supports_mode);
        }
        let ejector = mekanism_tile::component::TileComponentEjector::new(changes.clone())
            .set_output_data(&config, &[TransmissionType::Item]);
        let node = Self {
            ejector,
            item_source: Mutex::default(),
            frequency,
            security,
            config,
            changes,
            coords,
            loaded: Arc::new(AtomicBool::new(true)),
            redstone: Mutex::new(redstone),
        };
        node.read_saved(saved);
        if let Some(selected) = node.identity() {
            // Rejoin the manager even when its frequency was loaded from disk first.
            let owner = node
                .security
                .component
                .owner_uuid()
                .or(selected.owner_uuid());
            node.frequency.set_frequency_from_data(
                host,
                FrequencyType::Inventory,
                &selected,
                owner,
            );
        }
        node
    }
    /// `loadAdditional`'s walk on the node's own components: each reads its child compound
    /// (`TileComponentFrequency.java:313–326` reads `input.child(getComponentKey())`). The
    /// components are read one by one because a clone of a component is a snapshot of it, so
    /// a read through a cloned list would leave this node's copies unchanged.
    fn read_saved(&self, saved: &Compound) {
        fn child<'a>(saved: &'a Compound, key: &str) -> Option<&'a Compound> {
            match saved.get(&mod_api::JavaString::from(key))? {
                Tag::Compound(child) => Some(child),
                _ => None,
            }
        }
        let security = &self.security.component;
        let ejector = &self.ejector;
        if let Some(tag) = child(saved, security.component_key()) {
            security.deserialize(tag);
        }
        if let Some(tag) = child(saved, self.config.component_key()) {
            self.config.deserialize(tag);
        }
        if let Some(tag) = child(saved, ejector.component_key()) {
            ejector.deserialize(tag);
        }
        if let Some(tag) = child(saved, self.frequency.component_key()) {
            self.frequency.deserialize(tag);
        }
    }
    fn components(&self) -> ComponentList {
        let mut list = ComponentList::new();
        list.add(Box::new(self.security.component.clone()));
        list.add(Box::new(self.config.clone()));
        list.add(Box::new(self.ejector.clone()));
        list.add(Box::new(self.frequency.clone()));
        list
    }
    pub fn save(&self, tag: &mut Compound) {
        for key in [sc::COMPONENT_FREQUENCY, sc::COMPONENT_SECURITY] {
            tag.remove(&key.into());
        }
        self.components().write(tag);
        tag.insert(
            sc::CONTROL_TYPE.into(),
            Tag::String(
                self.redstone
                    .lock()
                    .unwrap()
                    .control_type()
                    .serialized_name()
                    .into(),
            ),
        );
    }
    pub fn eject_items(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        id: &FrequencyIdentity,
        storage: &Arc<super::frequency::Buffers>,
    ) {
        if !self.can_eject(TransmissionType::Item) {
            return;
        }
        {
            let mut source = self.item_source.lock().unwrap();
            if !source.ptr_eq(&Arc::downgrade(storage)) {
                let info = self.config.config_nn(TransmissionType::Item);
                for mode in [DataType::Output, DataType::InputOutput] {
                    info.add_slot_info(
                        mode,
                        Arc::new(
                            mekanism_capabilities::holder::container::InventorySlotInfo {
                                can_input: can_input(mode),
                                can_output: true,
                                slots: vec![storage.item.clone()],
                            },
                        ),
                    );
                }
                *source = Arc::downgrade(storage);
            }
        }
        let before = storage.item.amount_as_long();
        self.ejector.tick_server(host, level, pos);
        if before != storage.item.amount_as_long() {
            access::mark_dirty(host, id, storage);
        }
    }
    pub fn identity(&self) -> Option<FrequencyIdentity> {
        self.frequency.identity(FrequencyType::Inventory)
    }
    pub fn tick(&self, host: &mut dyn ServerHost, time: i64, facing: Direction, powered: bool) {
        *self.changes.facing.lock().unwrap() = facing;
        self.redstone.lock().unwrap().update_power(true, powered);
        self.frequency.tick_server(host, time);
        self.security.component.frequency().tick_server(host, time);
    }
    pub fn take_dirty(&self) -> bool {
        self.changes.dirty.swap(false, Ordering::AcqRel)
    }
    pub fn can_eject(&self, kind: TransmissionType) -> bool {
        self.redstone.lock().unwrap().is_redstone_activated(true)
            && self.config.config_nn(kind).is_ejecting()
    }
    pub fn redstone_words(&self) -> [i32; 3] {
        let mut red = self.redstone.lock().unwrap();
        let words = [
            red.control_type().ordinal() as i32,
            red.is_powered(true) as i32,
            red.was_powered(true) as i32,
        ];
        red.end_tick(true);
        words
    }
    pub fn unload(&self) {
        if self.loaded.swap(false, Ordering::AcqRel)
            && let Some(id) = self.identity()
        {
            access::with_frequency(&id, |f| f.remove_block(&self.coords));
        }
    }
}

struct ProxyInfo {
    frequency: TileComponentFrequency,
    kind: TransmissionType,
    mode: DataType,
}
impl SlotInfo for ProxyInfo {
    fn can_input(&self) -> bool {
        can_input(self.mode)
    }
    fn can_output(&self) -> bool {
        self.kind != TransmissionType::Heat && self.mode.can_output()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn is_empty(&self) -> bool {
        self.frequency
            .identity(FrequencyType::Inventory)
            .as_ref()
            .and_then(access::buffers)
            .is_none_or(|b| match self.kind {
                TransmissionType::Item => b.item.is_empty(),
                TransmissionType::Fluid => b.fluid.is_empty(),
                TransmissionType::Chemical => b.chemical.is_empty(),
                TransmissionType::Energy => b.energy.amount_as_long() == 0,
                TransmissionType::Heat => false,
            })
    }
}

impl GuiInteraction for Node {
    fn ejector(&self) -> Option<&mekanism_tile::component::TileComponentEjector> {
        Some(&self.ejector)
    }
    fn side_config(&self) -> Option<&TileComponentConfig> {
        Some(&self.config)
    }
    fn frequency(&self) -> Option<&TileComponentFrequency> {
        Some(&self.frequency)
    }
    fn mark_for_save(&self) {
        self.changes.mark_for_save();
    }
    fn consume(&self, _: &mut dyn ServerHost, interaction: u16, _: i32) -> InteractionOutcome {
        if interaction != ordinal::NEXT_REDSTONE_CONTROL {
            return InteractionOutcome::Ignored;
        }
        let mut red = self.redstone.lock().unwrap();
        let next = red.control_type().next_matching(default_supports_mode);
        red.set_control_type(next, true, default_supports_mode);
        self.changes.mark_for_save();
        InteractionOutcome::Handled
    }
}

#[derive(Clone)]
pub struct Security(pub Arc<Node>);
impl OwnerObject for Security {
    fn owner_uuid(&self, _: &dyn Host) -> Option<u128> {
        self.0.security.component.owner_uuid()
    }
    fn owner_name(&self, _: &dyn Host) -> Option<String> {
        self.0.security.component.owner_name()
    }
    fn set_owner_uuid(
        &self,
        host: &mut dyn ServerHost,
        owner: Option<u128>,
        _: Option<&TransactionContext>,
    ) {
        self.0.security.component.set_owner_uuid(host, owner);
        self.0.changes.mark_for_save();
    }
}
impl SecurityObject for Security {
    fn security_mode(&self, _: &dyn Host) -> SecurityMode {
        self.0.security.component.mode()
    }
    fn set_security_mode(
        &self,
        _: &mut dyn ServerHost,
        mode: SecurityMode,
        _: Option<&TransactionContext>,
    ) {
        self.0.security.component.set_mode(mode);
        self.0.changes.mark_for_save();
    }
}
