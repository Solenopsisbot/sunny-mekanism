// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The side configuration (`common/tile/component/config` and `TileComponentConfig`).
//!
//! A machine that can be configured per face owns a [`TileComponentConfig`]: one [`ConfigInfo`] per
//! transmission type it carries (`TransmissionType`), each holding six [`DataType`]s (one per
//! [`RelativeSide`]) and one [`SlotInfo`](mekanism_capabilities::holder::SlotInfo) per data type the
//! machine offers. The data types are Mekanism's, with the rotation Java applies: a face is named
//! relative to the block's facing (`RelativeSide::direction`), so a machine turned around keeps its
//! "output on the right".
//!
//! [`DataType`], [`TransmissionType`] and the item-attachment view of a side config
//! ([`PersistentConfigInfo`], `AttachedSideConfig`) are package A9's and live in
//! [`mekanism_components::side_config`]; this module is the live, per-tile half.
//!
//! # What is saved
//!
//! `TileComponentConfig.deserialize` reads a compound per transmission type
//! (`SerializationConstants.EJECT` and a six-int `CONFIG` array of [`DataType`] ordinals), and
//! `serialize` writes the same shape. The reduced client tag writes the array only: the client learns
//! whether a type is ejecting from the menu's tracked value (`getSpecificSyncableData`), not from the
//! tag (Java's own note on `addToUpdateTag`).

use mekanism_api::RelativeSide;
use mekanism_api::chemical::CHEMICALS;
use mekanism_api::heat::HEAT;
use mekanism_api::incremental_enum::IncrementalEnum;
use mekanism_api::inventory::InventorySlot;
use mekanism_api::serialization_constants;
use mekanism_capabilities::holder::container::InventorySlotInfo;
use mekanism_capabilities::holder::{SideConfigComponent, SideConfigInfo, SlotInfo};
use mekanism_components::side_config::{
    DataType, LightConfigInfo, PersistentConfigInfo, TransmissionType,
};
use mod_api::{Compound, Direction, ENERGY, FLUIDS, ITEMS, JavaString, Tag};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use super::TileComponent;
use super::host::ComponentHost;

/// One transmission type's side configuration (`ConfigInfo`).
///
/// Shared behind an `Arc` with the ejector, which reads the same object the menus and the capability
/// holders write: `TileComponentEjector.setOutputData` keeps the tile's own `ConfigInfo`.
pub struct ConfigInfo {
    state: Mutex<ConfigState>,
}

struct ConfigState {
    can_eject: bool,
    ejecting: bool,
    side_config: [DataType; 6],
    disabled_sides: Option<[bool; 6]>,
    /// `slotInfo`, by [`DataType`] ordinal.
    slot_info: [Option<Arc<dyn SlotInfo>>; 10],
    /// `supportedDataTypes`, built on first read.
    supported_data_types: Option<Vec<DataType>>,
}

impl Default for ConfigInfo {
    fn default() -> Self {
        Self::new()
    }
}

impl ConfigInfo {
    /// An empty config: every side [`DataType::None`], nothing ejecting, ejecting allowed.
    pub fn new() -> Self {
        Self {
            state: Mutex::new(ConfigState {
                can_eject: true,
                ejecting: false,
                side_config: [DataType::None; 6],
                disabled_sides: None,
                slot_info: std::array::from_fn(|_| None),
                supported_data_types: None,
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, ConfigState> {
        self.state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// Whether auto-eject may be turned on (`canEject`).
    pub fn can_eject(&self) -> bool {
        self.lock().can_eject
    }

    /// Sets whether auto-eject may be turned on (`setCanEject`).
    pub fn set_can_eject(&self, can_eject: bool) {
        self.lock().can_eject = can_eject;
    }

    /// Whether auto-eject is on (`isEjecting`).
    pub fn is_ejecting(&self) -> bool {
        self.lock().ejecting
    }

    /// Turns auto-eject on or off (`setEjecting`). The caller marks the tile for save, as Java's
    /// `TileComponentConfig` does.
    pub fn set_ejecting(&self, ejecting: bool) {
        self.lock().ejecting = ejecting;
    }

    /// Disables `sides`: they become [`DataType::None`] and refuse a mode (`addDisabledSides`).
    pub fn add_disabled_sides(&self, sides: &[RelativeSide]) {
        let mut state = self.lock();
        if state.disabled_sides.is_none() {
            state.disabled_sides = Some([false; 6]);
        }
        for side in sides {
            if let Some(disabled) = &mut state.disabled_sides {
                disabled[side.ordinal()] = true;
            }
            state.side_config[side.ordinal()] = DataType::None;
        }
    }

    /// Whether `side` accepts a mode (`isSideEnabled`).
    pub fn is_side_enabled(&self, side: RelativeSide) -> bool {
        let state = self.lock();
        state
            .disabled_sides
            .is_none_or(|disabled| !disabled[side.ordinal()])
    }

    /// The mode of `side` (`getDataType`).
    pub fn data_type(&self, side: RelativeSide) -> DataType {
        self.lock().side_config[side.ordinal()]
    }

    /// Every side's mode, by [`RelativeSide`] ordinal (`getSideConfig`).
    pub fn side_config(&self) -> [DataType; 6] {
        self.lock().side_config
    }

    /// Sets `side`'s mode, returning whether it changed (`setDataType`). A disabled side refuses.
    pub fn set_data_type(&self, data_type: DataType, side: RelativeSide) -> bool {
        let mut state = self.lock();
        if state
            .disabled_sides
            .is_some_and(|disabled| disabled[side.ordinal()])
        {
            return false;
        }
        let previous = state.side_config[side.ordinal()];
        state.side_config[side.ordinal()] = data_type;
        previous != data_type
    }

    /// The data types this config can use, [`DataType::None`] first then each configured type in
    /// ordinal order (`getSupportedDataTypes`).
    pub fn supported_data_types(&self) -> Vec<DataType> {
        if let Some(known) = &self.lock().supported_data_types {
            return known.clone();
        }
        let mut supported = vec![DataType::None];
        let state = self.lock();
        for (index, info) in state.slot_info.iter().enumerate() {
            if info.is_some() {
                supported.push(DataType::by_id(index));
            }
        }
        drop(state);
        self.lock().supported_data_types = Some(supported.clone());
        supported
    }

    /// Whether `data_type` may be set (`supports`): [`DataType::None`] always, anything else only
    /// once a slot info is configured for it.
    pub fn supports(&self, data_type: DataType) -> bool {
        data_type == DataType::None || self.lock().slot_info[data_type.ordinal()].is_some()
    }

    /// The slot info `side` resolves to (`getSlotInfo(side)`).
    pub fn slot_info_for_side(&self, side: RelativeSide) -> Option<Arc<dyn SlotInfo>> {
        self.slot_info(self.data_type(side))
    }

    /// The slot info configured for `data_type` (`getSlotInfo(dataType)`).
    pub fn slot_info(&self, data_type: DataType) -> Option<Arc<dyn SlotInfo>> {
        self.lock().slot_info[data_type.ordinal()].clone()
    }

    /// Configures `data_type`'s containers (`addSlotInfo`).
    pub fn add_slot_info(&self, data_type: DataType, info: Arc<dyn SlotInfo>) {
        let mut state = self.lock();
        state.slot_info[data_type.ordinal()] = Some(info);
        if let Some(supported) = &mut state.supported_data_types
            && !supported.contains(&data_type)
        {
            supported.push(data_type);
            supported.sort_by_key(|kind| kind.ordinal());
        }
    }

    /// Steps `side` to the next supported mode (`incrementDataType`), answering the new one.
    pub fn increment_data_type(&self, side: RelativeSide) -> DataType {
        let current = self.data_type(side);
        if !self.is_side_enabled(side) {
            return current;
        }
        let next = current.next_matching(|candidate| self.supports(candidate));
        self.lock().side_config[side.ordinal()] = next;
        next
    }

    /// Steps `side` to the previous supported mode (`decrementDataType`), answering the new one.
    pub fn decrement_data_type(&self, side: RelativeSide) -> DataType {
        let current = self.data_type(side);
        if !self.is_side_enabled(side) {
            return current;
        }
        let previous = current.previous_matching(|candidate| self.supports(candidate));
        self.lock().side_config[side.ordinal()] = previous;
        previous
    }

    /// The six modes as `IPersistentConfigInfo` reads them.
    pub fn light_config(&self) -> LightConfigInfo {
        let state = self.lock();
        LightConfigInfo::from_iter(
            RelativeSide::ALL
                .into_iter()
                .map(|side| (side, state.side_config[side.ordinal()])),
            state.ejecting,
            false,
        )
    }
}

impl PersistentConfigInfo for ConfigInfo {
    fn data_type(&self, side: RelativeSide) -> DataType {
        ConfigInfo::data_type(self, side)
    }

    fn is_ejecting(&self) -> bool {
        ConfigInfo::is_ejecting(self)
    }
}

impl SideConfigInfo for ConfigInfo {
    fn slot_info(&self, side: RelativeSide) -> Option<Arc<dyn SlotInfo>> {
        self.slot_info_for_side(side)
    }
}

/// The capability name a transmission type is offered as (`Capabilities.<TYPE>`); a capability the
/// side config does not carry is not disabled by it.
fn transmission_of_capability(capability_name: &str) -> Option<TransmissionType> {
    if capability_name == ITEMS.name {
        Some(TransmissionType::Item)
    } else if capability_name == CHEMICALS.name {
        Some(TransmissionType::Chemical)
    } else if capability_name == FLUIDS.name {
        Some(TransmissionType::Fluid)
    } else if capability_name == ENERGY.name {
        Some(TransmissionType::Energy)
    } else if capability_name == HEAT.name {
        Some(TransmissionType::Heat)
    } else {
        None
    }
}

/// The listeners one changed face tells (`configChangeListeners`), by transmission type.
type ConfigListeners =
    Arc<Mutex<BTreeMap<TransmissionType, Vec<Arc<dyn Fn(Direction) + Send + Sync>>>>>;

/// A machine's per-face configuration for every transmission type it carries
/// (`TileComponentConfig`).
pub struct TileComponentConfig {
    host: Arc<dyn ComponentHost>,
    config_info: BTreeMap<TransmissionType, Arc<ConfigInfo>>,
    /// `transmissionTypes`: the configured types in `TransmissionType` ordinal order.
    transmissions: Vec<TransmissionType>,
    listeners: ConfigListeners,
}

impl Clone for TileComponentConfig {
    fn clone(&self) -> Self {
        Self {
            host: Arc::clone(&self.host),
            config_info: self.config_info.clone(),
            transmissions: self.transmissions.clone(),
            listeners: Arc::clone(&self.listeners),
        }
    }
}

impl TileComponentConfig {
    /// A config for `types`, in `TransmissionType` ordinal order (`new(tile, types)`).
    pub fn new(host: Arc<dyn ComponentHost>, types: &[TransmissionType]) -> Self {
        let mut ordered: Vec<TransmissionType> = types.to_vec();
        ordered.sort_by_key(|kind| kind.ordinal());
        ordered.dedup();
        let mut config_info = BTreeMap::new();
        for kind in &ordered {
            config_info.insert(*kind, Arc::new(ConfigInfo::new()));
        }
        Self {
            host,
            config_info,
            transmissions: ordered,
            listeners: Arc::new(Mutex::new(BTreeMap::new())),
        }
    }

    /// Registers a listener told which world direction changed (`addConfigChangeListener`).
    ///
    /// Java keeps one per transmission type per tile in practice; the list is there because a
    /// capability holder may add more than one.
    pub fn add_config_change_listener(
        &self,
        kind: TransmissionType,
        listener: Arc<dyn Fn(Direction) + Send + Sync>,
    ) {
        self.listeners
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .entry(kind)
            .or_default()
            .push(listener);
    }

    /// One face of one type changed to `side`'s mode from the GUI: invalidate the type's capability
    /// there, mark the tile for save, tell the listeners and sync the client (`sideChanged`).
    pub fn side_changed(&self, kind: TransmissionType, side: RelativeSide) {
        let direction = side.direction(self.host.facing());
        self.side_changed_basic(kind, direction);
        self.host.send_update_packet();
    }

    /// The effect of a face's mode changing, without the update packet (`sideChangedBasic`).
    pub fn side_changed_basic(&self, kind: TransmissionType, direction: Direction) {
        self.host.invalidate_capability(kind, direction);
        self.host.mark_for_save();
        let listeners = self
            .listeners
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .get(&kind)
            .cloned()
            .unwrap_or_default();
        for listener in listeners {
            listener(direction);
        }
    }

    /// The relative side `direction` names with the tile's current facing (`getSide`).
    pub fn side(&self, direction: Direction) -> RelativeSide {
        RelativeSide::from_directions(self.host.facing(), direction)
    }

    /// The direction the tile faces (`tile.getDirection`), which every [`RelativeSide`] is read
    /// through.
    pub fn facing(&self) -> Direction {
        self.host.facing()
    }

    /// The configured transmission types, in ordinal order (`getTransmissions`).
    pub fn transmissions(&self) -> &[TransmissionType] {
        &self.transmissions
    }

    /// Whether the side config turns `capability_name` off on `side`
    /// (`isCapabilityDisabled`).
    ///
    /// An unsided query (no direction) is the read-only "internal" check Java passes `null` for, and
    /// is never disabled; a type the config does not carry is not disabled either.
    pub fn is_capability_disabled(&self, capability_name: &str, side: Option<Direction>) -> bool {
        let Some(kind) = transmission_of_capability(capability_name) else {
            return false;
        };
        let Some(info) = self.config_for(kind) else {
            return false;
        };
        let Some(direction) = side else {
            return false;
        };
        match info.slot_info_for_side(self.side(direction)) {
            // A data type with no handler (`none`) or a slot that cannot do either way is off.
            Some(slot_info) => !slot_info.is_enabled(),
            None => true,
        }
    }

    /// The config of `kind`, if the tile carries it (`getConfig`).
    pub fn config_for(&self, kind: TransmissionType) -> Option<Arc<ConfigInfo>> {
        self.config_info.get(&kind).cloned()
    }

    /// The config of `kind`, which the machine assures exists (`getConfigNN`).
    ///
    /// # Panics
    /// Panics when the tile does not carry `kind`, as Java's `Objects.requireNonNull` does with the
    /// transmission type's name.
    pub fn config_nn(&self, kind: TransmissionType) -> Arc<ConfigInfo> {
        self.config_for(kind)
            .unwrap_or_else(|| panic!("config of {} is not present", kind.serialized_name()))
    }

    /// Disables `sides` on every type (`addDisabledSides`).
    pub fn add_disabled_sides(&self, sides: &[RelativeSide]) {
        for info in self.config_info.values() {
            info.add_disabled_sides(sides);
        }
    }

    /// The mode `kind` has on `side` (`getDataType`).
    pub fn data_type(&self, kind: TransmissionType, side: RelativeSide) -> Option<DataType> {
        self.config_for(kind).map(|info| info.data_type(side))
    }

    /// The slot info `kind` resolves to for a world direction (`getSlotInfo`).
    pub fn slot_info(
        &self,
        kind: TransmissionType,
        direction: Option<Direction>,
    ) -> Option<Arc<dyn SlotInfo>> {
        let direction = direction?;
        self.config_for(kind)?
            .slot_info_for_side(self.side(direction))
    }

    /// Whether the tile configures `kind` at all (`supports`).
    pub fn supports(&self, kind: TransmissionType) -> bool {
        self.config_info.contains_key(&kind)
    }

    /// A config whose `kind` accepts `container` (`setupInputConfig`).
    pub fn setup_input_config(
        &self,
        kind: TransmissionType,
        container: Arc<dyn SlotInfo>,
    ) -> Arc<ConfigInfo> {
        let config = self.config_nn(kind);
        config.add_slot_info(DataType::Input, container);
        config.set_can_eject(false);
        config
    }

    /// A config whose `kind` outputs `container` (`setupOutputConfig`).
    pub fn setup_output_config(
        &self,
        kind: TransmissionType,
        container: Arc<dyn SlotInfo>,
    ) -> Arc<ConfigInfo> {
        let config = self.config_nn(kind);
        config.add_slot_info(DataType::Output, container);
        config
    }

    /// A config with separate input and output, and one that does both (`setupIOConfig`).
    pub fn setup_io_config(
        &self,
        kind: TransmissionType,
        input: Arc<dyn SlotInfo>,
        output: Arc<dyn SlotInfo>,
        both: Arc<dyn SlotInfo>,
    ) -> Arc<ConfigInfo> {
        let config = self.config_nn(kind);
        config.add_slot_info(DataType::Input, input);
        config.add_slot_info(DataType::Output, output);
        config.add_slot_info(DataType::InputOutput, both);
        config
    }

    /// A config over one container used both ways (`setupIOConfig(type, info)`).
    pub fn setup_io_single(
        &self,
        kind: TransmissionType,
        info: Arc<dyn SlotInfo>,
    ) -> Arc<ConfigInfo> {
        self.setup_io_config(
            kind,
            Arc::clone(&info),
            Arc::clone(&info),
            Arc::clone(&info),
        )
    }

    /// The item config of a machine with an input slot, an output slot and the energy slot
    /// (`setupItemIOConfig(input, output, energySlot)`).
    pub fn setup_item_io_config(
        &self,
        input_slots: Vec<Arc<dyn InventorySlot>>,
        output_slots: Vec<Arc<dyn InventorySlot>>,
        energy_slot: Arc<dyn InventorySlot>,
        always_allow: bool,
    ) -> Arc<ConfigInfo> {
        let config = self.config_nn(TransmissionType::Item);
        config.add_slot_info(
            DataType::Input,
            Arc::new(InventorySlotInfo {
                can_input: true,
                can_output: always_allow,
                slots: input_slots.clone(),
            }),
        );
        config.add_slot_info(
            DataType::Output,
            Arc::new(InventorySlotInfo {
                can_input: always_allow,
                can_output: true,
                slots: output_slots.clone(),
            }),
        );
        let mut both = input_slots;
        both.extend(output_slots);
        config.add_slot_info(
            DataType::InputOutput,
            Arc::new(InventorySlotInfo {
                can_input: true,
                can_output: true,
                slots: both,
            }),
        );
        config.add_slot_info(
            DataType::Energy,
            Arc::new(InventorySlotInfo {
                can_input: true,
                can_output: true,
                slots: vec![energy_slot],
            }),
        );
        config
    }

    /// The item config of a machine with an extra slot beside the input, the output and the energy
    /// slot (`setupItemIOExtraConfig`).
    pub fn setup_item_io_extra_config(
        &self,
        input_slot: Arc<dyn InventorySlot>,
        output_slot: Arc<dyn InventorySlot>,
        extra_slot: Arc<dyn InventorySlot>,
        energy_slot: Arc<dyn InventorySlot>,
    ) -> Arc<ConfigInfo> {
        let config = self.config_nn(TransmissionType::Item);
        config.add_slot_info(
            DataType::Input,
            Arc::new(InventorySlotInfo {
                can_input: true,
                can_output: false,
                slots: vec![input_slot.clone()],
            }),
        );
        config.add_slot_info(
            DataType::Output,
            Arc::new(InventorySlotInfo {
                can_input: false,
                can_output: true,
                slots: vec![output_slot.clone()],
            }),
        );
        config.add_slot_info(
            DataType::InputOutput,
            Arc::new(InventorySlotInfo {
                can_input: true,
                can_output: true,
                slots: vec![input_slot, output_slot],
            }),
        );
        config.add_slot_info(
            DataType::Extra,
            Arc::new(InventorySlotInfo {
                can_input: true,
                can_output: true,
                slots: vec![extra_slot],
            }),
        );
        config.add_slot_info(
            DataType::Energy,
            Arc::new(InventorySlotInfo {
                can_input: true,
                can_output: true,
                slots: vec![energy_slot],
            }),
        );
        config
    }

    /// `deserialize`'s body: every type reads its own child, and a changed side is applied.
    pub fn deserialize(&self, tag: &Compound) {
        read_config(tag, &self.config_info, &mut |kind, side| {
            if self.host.has_level() {
                let direction = side.direction(self.host.facing());
                self.side_changed_basic(kind, direction);
            }
        });
    }

    /// `serialize`'s body, with the ejecting flags.
    pub fn serialize(&self, tag: &mut Compound) {
        write_config(tag, &self.config_info, true);
    }
}

/// `TileComponentConfig.read`: the side modes of every type out of `tag`, reporting each side that
/// changed.
pub fn read_config(
    tag: &Compound,
    config_info: &BTreeMap<TransmissionType, Arc<ConfigInfo>>,
    on_change: &mut dyn FnMut(TransmissionType, RelativeSide),
) {
    for (kind, info) in config_info {
        let Some(Tag::Compound(transmission)) = tag.get(&JavaString::from(kind.serialized_name()))
        else {
            continue;
        };
        if let Some(Tag::Byte(eject)) =
            transmission.get(&JavaString::from(serialization_constants::EJECT))
        {
            info.set_ejecting(*eject != 0);
        }
        let Some(Tag::IntArray(side_data)) =
            transmission.get(&JavaString::from(serialization_constants::CONFIG))
        else {
            continue;
        };
        for (index, raw) in side_data.iter().enumerate().take(RelativeSide::ALL.len()) {
            let side = RelativeSide::ALL[index];
            let data_type = DataType::by_id((*raw).max(0) as usize);
            if info.set_data_type(data_type, side) {
                on_change(*kind, side);
            }
        }
    }
}

/// `TileComponentConfig.write`: every type's side modes, and the ejecting flags when `full`.
pub fn write_config(
    tag: &mut Compound,
    config_info: &BTreeMap<TransmissionType, Arc<ConfigInfo>>,
    full: bool,
) {
    for (kind, info) in config_info {
        let mut transmission = Compound::new();
        if full {
            transmission.insert(
                JavaString::from(serialization_constants::EJECT),
                Tag::Byte(i8::from(info.is_ejecting())),
            );
        }
        let side_config = info.side_config();
        transmission.insert(
            JavaString::from(serialization_constants::CONFIG),
            Tag::IntArray(
                RelativeSide::ALL
                    .iter()
                    .map(|side| side_config[side.ordinal()].ordinal() as i32)
                    .collect(),
            ),
        );
        tag.insert(
            JavaString::from(kind.serialized_name()),
            Tag::Compound(transmission),
        );
    }
}

impl TileComponent for TileComponentConfig {
    fn component_key(&self) -> &str {
        serialization_constants::COMPONENT_CONFIG
    }

    fn save(&self, tag: &mut Compound) {
        self.serialize(tag);
    }

    fn load_tag(&mut self, tag: &Compound) {
        self.deserialize(tag);
    }

    fn save_update_tag(&self, tag: &mut Compound) {
        // The client only needs the side modes; whether a type is ejecting travels in the menu's
        // tracked values (`getSpecificSyncableData`).
        let mut child = Compound::new();
        write_config(&mut child, &self.config_info, false);
        if !child.is_empty() {
            tag.insert(
                JavaString::from(serialization_constants::COMPONENT_CONFIG),
                Tag::Compound(child),
            );
        }
    }

    fn load_update_tag(&mut self, tag: &Compound) {
        if let Some(Tag::Compound(child)) = tag.get(&JavaString::from(self.component_key())) {
            read_config(child, &self.config_info, &mut |_, _| {});
        }
    }

    fn track(&self, tracked: &mut mekanism_menus::sync::TrackedList) {
        for kind in &self.transmissions {
            let Some(info) = self.config_info.get(kind) else {
                continue;
            };
            let read = Arc::clone(info);
            let write = Arc::clone(info);
            tracked.track(mekanism_menus::sync::Syncable::create(
                info.is_ejecting(),
                move || read.is_ejecting(),
                move |ejecting| write.set_ejecting(ejecting),
            ));
        }
    }
}

/// B1's own [`TransmissionType`](mekanism_capabilities::TransmissionType) as A9's: the two enums name
/// the same five kinds in the same order, and only B1's capability holders use the former.
pub const fn from_holder_kind(kind: mekanism_capabilities::TransmissionType) -> TransmissionType {
    match kind {
        mekanism_capabilities::TransmissionType::Energy => TransmissionType::Energy,
        mekanism_capabilities::TransmissionType::Fluid => TransmissionType::Fluid,
        mekanism_capabilities::TransmissionType::Chemical => TransmissionType::Chemical,
        mekanism_capabilities::TransmissionType::Item => TransmissionType::Item,
        mekanism_capabilities::TransmissionType::Heat => TransmissionType::Heat,
    }
}

impl SideConfigComponent for TileComponentConfig {
    fn config(
        &self,
        transmission_type: mekanism_capabilities::TransmissionType,
    ) -> Option<Arc<dyn SideConfigInfo>> {
        self.config_for(from_holder_kind(transmission_type))
            .map(|info| -> Arc<dyn SideConfigInfo> { info })
    }

    fn add_config_change_listener(
        &self,
        transmission_type: mekanism_capabilities::TransmissionType,
        listener: Arc<dyn Fn(Direction) + Send + Sync>,
    ) {
        TileComponentConfig::add_config_change_listener(
            self,
            from_holder_kind(transmission_type),
            listener,
        );
    }

    fn is_capability_disabled(&self, capability_name: &str, side: Option<Direction>) -> bool {
        TileComponentConfig::is_capability_disabled(self, capability_name, side)
    }
}
