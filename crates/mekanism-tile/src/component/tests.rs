// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Package C4's tests: the components' own rules, with expected values from Mekanism's code.
//!
//! Every test drives a component through a recording [`ComponentHost`] and, where a component touches
//! the world, a [`FakeHost`]. The expected numbers are Mekanism's: the twenty-tick install
//! (`SharedConstants.TICKS_PER_SECOND`), the eight-tick item delay
//! (`MekanismUtils.TICKS_PER_HALF_SECOND`), the data type ordinals, the save keys.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use mekanism_api::RelativeSide;
use mekanism_api::resource::{LargeResourceStack, ResourceContainer};
use mekanism_api::security::SecurityMode;
use mekanism_api::serialization_constants;
use mekanism_components::side_config::{DataType, TransmissionType};
use mekanism_config::MekanismConfig;
use mekanism_inventory::slot::UpgradesLookup;
use mekanism_menus::sync::TrackedList;
use mod_api::testing::FakeHost;
use mod_api::{Compound, Direction, Host, Identifier, ItemResource, ItemStack, JavaString, Tag};

use super::host::{ComponentHost, DetachedHost};
use super::upgrade::{BuiltinUpgrades, MachineUpgrades};
use super::{
    ConfigInfo, TileComponent, TileComponentConfig, TileComponentEjector, TileComponentSecurity,
    TileComponentUpgrade, Track, UpgradeTable,
};
use mekanism_api::inventory::InventorySlot;
use mekanism_capabilities::holder::container::InventorySlotInfo;

/// Every item this module's tests build, in one list: the fake item table is process-wide and
/// first-wins, so every test resolves the same ids through [`ensure_items`].
const TEST_ITEMS: [&str; 3] = ["minecraft:stone", "minecraft:cobblestone", "minecraft:dirt"];

/// Resolves [`TEST_ITEMS`] once per process.
fn ensure_items() {
    let mut host = FakeHost::new();
    let ids = TEST_ITEMS
        .iter()
        .map(|id| Identifier::parse(id).expect("a valid test item id"));
    let _ = host.registries.resolve_items(ids);
}

/// The item `id` from [`TEST_ITEMS`].
fn item_key(id: &str) -> mod_api::ItemKey {
    use mod_api::prelude::ItemsHost;
    ensure_items();
    let id = Identifier::parse(id).expect("a valid item id");
    FakeHost::new()
        .item_key(&id)
        .expect("the item is in the resolved test table")
}

/// A resource of `count` of `id`.
fn resource(id: &str, count: u32) -> ItemResource {
    ItemResource::of(&ItemStack::new(item_key(id), count).expect("a positive count"))
}

/// A slot holding `count` of `id`, which automation may take from.
fn slot_with(id: &str, count: u32) -> Arc<dyn InventorySlot> {
    let slot = mekanism_inventory::BasicInventorySlot::create(
        64,
        |_, _| true,
        |_, _| true,
        |_, _| true,
        None,
        None,
        None,
        0,
        0,
    );
    slot.set_contents(
        LargeResourceStack::of(resource(id, count), i64::from(count)).expect("a positive count"),
        None,
    )
    .expect("the slot takes its contents");
    slot
}

/// An empty slot.
fn empty_slot() -> Arc<dyn InventorySlot> {
    mekanism_inventory::BasicInventorySlot::create(
        64,
        |_, _| true,
        |_, _| true,
        |_, _| true,
        None,
        None,
        None,
        0,
        0,
    )
}

/// A tile standing in for the machine a component belongs to, recording what it was told.
struct RecordingHost {
    base: DetachedHost,
    saved: AtomicU32,
    packets: AtomicU32,
    invalidated: Mutex<Vec<(TransmissionType, Direction)>>,
    recalculated: Mutex<Vec<(String, u32)>>,
    security: Mutex<Vec<(SecurityMode, SecurityMode)>>,
    upgrades: Mutex<BTreeMap<String, u32>>,
    supported: Mutex<Vec<String>>,
    chunks: Mutex<Vec<[i32; 2]>>,
}

impl Default for RecordingHost {
    fn default() -> Self {
        Self {
            base: DetachedHost::facing(Direction::North),
            saved: AtomicU32::new(0),
            packets: AtomicU32::new(0),
            invalidated: Mutex::new(Vec::new()),
            recalculated: Mutex::new(Vec::new()),
            security: Mutex::new(Vec::new()),
            upgrades: Mutex::new(BTreeMap::new()),
            supported: Mutex::new(Vec::new()),
            chunks: Mutex::new(Vec::new()),
        }
    }
}

impl RecordingHost {
    fn saved(&self) -> u32 {
        self.saved.load(Ordering::Relaxed)
    }

    fn recalculated(&self) -> Vec<(String, u32)> {
        self.recalculated.lock().unwrap().clone()
    }
}

impl ComponentHost for RecordingHost {
    fn facing(&self) -> Direction {
        self.base.facing()
    }

    fn mark_for_save(&self) {
        self.saved.fetch_add(1, Ordering::Relaxed);
    }

    fn send_update_packet(&self) {
        self.packets.fetch_add(1, Ordering::Relaxed);
    }

    fn invalidate_capability(&self, kind: TransmissionType, side: Direction) {
        self.invalidated.lock().unwrap().push((kind, side));
    }

    fn recalculate_upgrades(&self, upgrade: &str, amount: u32) {
        self.recalculated
            .lock()
            .unwrap()
            .push((upgrade.to_owned(), amount));
    }

    fn on_security_changed(&self, old: SecurityMode, new: SecurityMode) {
        self.security.lock().unwrap().push((old, new));
    }

    fn installed_upgrades(&self, upgrade: &str) -> u32 {
        self.upgrades
            .lock()
            .unwrap()
            .get(upgrade)
            .copied()
            .unwrap_or(0)
    }

    fn supports_upgrade(&self, upgrade: &str) -> bool {
        self.supported
            .lock()
            .unwrap()
            .iter()
            .any(|id| id == upgrade)
    }

    fn chunk_set(&self) -> Vec<[i32; 2]> {
        self.chunks.lock().unwrap().clone()
    }
}

/// A host shared with the components a test builds.
fn host() -> Arc<RecordingHost> {
    Arc::new(RecordingHost::default())
}

// ---------------------------------------------------------------- configuration

/// `ConfigInfo`'s constructor: every side `none`, only `none` supported, ejecting allowed.
#[test]
fn a_config_starts_all_none_and_only_none_is_supported() {
    let info = ConfigInfo::new();
    for side in RelativeSide::ALL {
        assert_eq!(info.data_type(side), DataType::None);
    }
    assert_eq!(info.supported_data_types(), vec![DataType::None]);
    assert!(info.supports(DataType::None));
    assert!(!info.supports(DataType::Output));
    assert!(info.can_eject());
    assert!(!info.is_ejecting());
}

/// `setupItemIOConfig`: `none`, `input`, `output`, `input_output` and `energy`, in enum order, and
/// the input type turns auto-eject off (`setupInputConfig`'s `setCanEject(false)`).
#[test]
fn the_item_io_config_offers_mekanisms_data_types_in_order() {
    let host = host();
    let config = TileComponentConfig::new(host.clone(), &[TransmissionType::Item]);
    let input = empty_slot();
    let output = empty_slot();
    let energy = empty_slot();
    let info = config.setup_item_io_config(vec![input], vec![output], energy, false);
    assert_eq!(
        info.supported_data_types(),
        vec![
            DataType::None,
            DataType::Input,
            DataType::Output,
            DataType::InputOutput,
            DataType::Energy,
        ]
    );
    // The output data type offers only extraction, the input only insertion.
    let output_info = info.slot_info(DataType::Output).unwrap();
    assert!(!output_info.can_input());
    assert!(output_info.can_output());
    let input_info = info.slot_info(DataType::Input).unwrap();
    assert!(input_info.can_input());
    assert!(!input_info.can_output());
    // `setupInputConfig` is the only setup that turns ejecting off, and this one is not it.
    assert!(info.can_eject());
    let single = TileComponentConfig::new(host.clone(), &[TransmissionType::Item]);
    let restricted = single.setup_input_config(
        TransmissionType::Item,
        info.slot_info(DataType::Input).unwrap(),
    );
    assert!(!restricted.can_eject());
}

/// `incrementDataType`/`decrementDataType` step through the supported types only, wrapping around.
#[test]
fn a_side_mode_walks_the_supported_types_both_ways() {
    let host = host();
    let config = TileComponentConfig::new(host.clone(), &[TransmissionType::Item]);
    let info =
        config.setup_item_io_config(vec![empty_slot()], vec![empty_slot()], empty_slot(), false);
    let side = RelativeSide::Left;
    assert_eq!(info.data_type(side), DataType::None);
    // none -> input -> output -> input_output -> energy -> none
    assert_eq!(info.increment_data_type(side), DataType::Input);
    assert_eq!(info.increment_data_type(side), DataType::Output);
    assert_eq!(info.increment_data_type(side), DataType::InputOutput);
    assert_eq!(info.increment_data_type(side), DataType::Energy);
    assert_eq!(info.increment_data_type(side), DataType::None);
    // and back down, over the same list.
    assert_eq!(info.decrement_data_type(side), DataType::Energy);
    assert_eq!(info.decrement_data_type(side), DataType::InputOutput);
    assert_eq!(info.decrement_data_type(side), DataType::Output);
    assert_eq!(info.decrement_data_type(side), DataType::Input);
    assert_eq!(info.decrement_data_type(side), DataType::None);
}

/// Saving and loading: six ordinals per transmission type under its name, plus the ejecting flag
/// only in the full form; a short array applies only the sides it names.
#[test]
fn the_config_saves_six_ordinals_and_the_eject_flag() {
    let host = host();
    let config = TileComponentConfig::new(
        host.clone(),
        &[TransmissionType::Item, TransmissionType::Energy],
    );
    let item = config.config_for(TransmissionType::Item).unwrap();
    item.add_slot_info(
        DataType::Output,
        Arc::new(InventorySlotInfo {
            can_input: false,
            can_output: true,
            slots: vec![empty_slot()],
        }),
    );
    item.set_data_type(DataType::Output, RelativeSide::Front);
    item.set_data_type(DataType::None, RelativeSide::Back);
    item.set_ejecting(true);

    let mut tag = Compound::new();
    config.serialize(&mut tag);
    let Some(Tag::Compound(saved)) =
        tag.get(&JavaString::from(TransmissionType::Item.serialized_name()))
    else {
        panic!("the item config is saved under `items`");
    };
    assert_eq!(
        saved.get(&JavaString::from(serialization_constants::EJECT)),
        Some(&Tag::Byte(1)),
        "an ejecting config saves `eject: 1b`"
    );
    // Six ints, one per side, in `RelativeSide` order: front is the first.
    assert_eq!(
        saved.get(&JavaString::from(serialization_constants::CONFIG)),
        Some(&Tag::IntArray(vec![
            DataType::Output.ordinal() as i32,
            DataType::None.ordinal() as i32,
            DataType::None.ordinal() as i32,
            DataType::None.ordinal() as i32,
            DataType::None.ordinal() as i32,
            DataType::None.ordinal() as i32,
        ]))
    );

    // A fresh config reads it back, and a short array only sets the sides it carries.
    let fresh = TileComponentConfig::new(host.clone(), &[TransmissionType::Item]);
    let fresh_item = fresh.config_for(TransmissionType::Item).unwrap();
    fresh_item.add_slot_info(
        DataType::Output,
        Arc::new(InventorySlotInfo {
            can_input: false,
            can_output: true,
            slots: vec![empty_slot()],
        }),
    );
    fresh_item.set_data_type(DataType::Input, RelativeSide::Back);
    let mut short = Compound::new();
    let mut child = Compound::new();
    child.insert(
        JavaString::from(serialization_constants::CONFIG),
        Tag::IntArray(vec![DataType::Output.ordinal() as i32]),
    );
    short.insert(
        JavaString::from(TransmissionType::Item.serialized_name()),
        Tag::Compound(child),
    );
    fresh.deserialize(&short);
    assert_eq!(fresh_item.data_type(RelativeSide::Front), DataType::Output);
    assert_eq!(
        fresh_item.data_type(RelativeSide::Back),
        DataType::Input,
        "a side the array does not name keeps its mode"
    );
    assert!(
        !fresh_item.is_ejecting(),
        "a missing `eject` keeps the flag"
    );
}

/// The reduced client tag carries the side modes but never the ejecting flag: the menu syncs that.
#[test]
fn the_update_tag_carries_the_modes_but_not_the_eject_flag() {
    let host = host();
    let config = TileComponentConfig::new(host.clone(), &[TransmissionType::Item]);
    let item = config.config_for(TransmissionType::Item).unwrap();
    item.set_ejecting(true);
    let mut tag = Compound::new();
    config.save_update_tag(&mut tag);
    let Some(Tag::Compound(saved)) =
        tag.get(&JavaString::from(serialization_constants::COMPONENT_CONFIG))
    else {
        panic!("the update tag sits under the component's key");
    };
    let Some(Tag::Compound(items)) =
        saved.get(&JavaString::from(TransmissionType::Item.serialized_name()))
    else {
        panic!("the item config is in the update tag");
    };
    assert!(
        items
            .get(&JavaString::from(serialization_constants::EJECT))
            .is_none()
    );

    let mut client = TileComponentConfig::new(host.clone(), &[TransmissionType::Item]);
    client.load_update_tag(&tag);
    assert_eq!(
        client
            .config_for(TransmissionType::Item)
            .unwrap()
            .data_type(RelativeSide::Front),
        DataType::None
    );
}

/// A face is named relative to the facing: with the tile facing east, its front is east and its left
/// is north (`RelativeSide.fromDirections`).
#[test]
fn a_relative_side_follows_the_facing() {
    let host = Arc::new(RecordingHost {
        base: DetachedHost::facing(Direction::East),
        ..RecordingHost::default()
    });
    let config = TileComponentConfig::new(host.clone(), &[TransmissionType::Item]);
    assert_eq!(config.side(Direction::East), RelativeSide::Front);
    assert_eq!(config.side(Direction::West), RelativeSide::Back);
    assert_eq!(
        config.side(Direction::South),
        RelativeSide::Left,
        "vanilla's clockwise of east is south"
    );
    assert_eq!(config.side(Direction::North), RelativeSide::Right);
    assert_eq!(config.side(Direction::Up), RelativeSide::Top);
}

/// A capability is disabled where the side offers no enabled data type; an unsided query (the
/// internal read) is never disabled, and a type the config does not carry is not disabled either.
#[test]
fn a_capability_is_off_where_the_side_offers_nothing() {
    let host = host();
    let config = TileComponentConfig::new(
        host.clone(),
        &[TransmissionType::Item, TransmissionType::Chemical],
    );
    let item = config.config_for(TransmissionType::Item).unwrap();
    item.add_slot_info(
        DataType::Output,
        Arc::new(InventorySlotInfo {
            can_input: false,
            can_output: true,
            slots: vec![empty_slot()],
        }),
    );
    item.set_data_type(DataType::Output, RelativeSide::Front);
    // `TileComponentConfig.isCapabilityDisabled` matches the capability object; the port matches its
    // name, and Sunrise's item, chemical and energy keys are `sunrise:items`, `mekanism:chemicals`
    // and `sunrise:energy`.
    let items = mod_api::ITEMS.name;
    let chemicals = mekanism_api::chemical::CHEMICALS.name;
    let energy = mod_api::ENERGY.name;
    assert!(!config.is_capability_disabled(items, Some(Direction::North)));
    assert!(config.is_capability_disabled(items, Some(Direction::South)));
    assert!(!config.is_capability_disabled(items, None));
    // The chemical config has no slot info, so every side is disabled for it.
    assert!(config.is_capability_disabled(chemicals, Some(Direction::North)));
    // A capability the config does not carry is not its business.
    assert!(!config.is_capability_disabled(energy, Some(Direction::North)));
}

/// A side change invalidates the type's capability on that face, saves the tile and tells the
/// listeners once (`sideChangedBasic`); the GUI path also sends an update packet.
#[test]
fn a_side_change_invalidates_and_saves() {
    let host = host();
    let config = TileComponentConfig::new(host.clone(), &[TransmissionType::Item]);
    let told = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&told);
    config.add_config_change_listener(
        TransmissionType::Item,
        Arc::new(move |direction| sink.lock().unwrap().push(direction)),
    );
    config.side_changed(TransmissionType::Item, RelativeSide::Front);
    assert_eq!(
        host.invalidated.lock().unwrap().as_slice(),
        &[(TransmissionType::Item, Direction::North)]
    );
    assert_eq!(host.saved(), 1);
    assert_eq!(told.lock().unwrap().as_slice(), &[Direction::North]);
    assert_eq!(host.packets.load(Ordering::Relaxed), 1);
}

/// The menu tracks one ejecting flag per configured type, in ordinal order.
#[test]
fn the_menu_tracks_an_eject_flag_per_type() {
    let host = host();
    let config = TileComponentConfig::new(
        host.clone(),
        &[TransmissionType::Item, TransmissionType::Energy],
    );
    let mut tracked = TrackedList::new();
    config.track(&mut tracked);
    assert_eq!(tracked.len(), 2);
}

// ---------------------------------------------------------------- security

/// A machine starts public with no owner; only a non-public mode and an owner are saved.
#[test]
fn the_security_component_saves_only_what_it_must() {
    let host = host();
    let frequency = Arc::new(crate::component::TileComponentFrequency::new(
        host.clone(),
        Arc::new(NullBinding),
    ));
    let security = TileComponentSecurity::new(host.clone(), frequency);
    assert_eq!(security.mode(), SecurityMode::Public);
    assert_eq!(security.owner_uuid(), None);
    let mut tag = Compound::new();
    security.save(&mut tag);
    assert!(tag.is_empty(), "a public, ownerless machine saves nothing");

    security.set_mode(SecurityMode::Private);
    {
        let mut state = tag.clone();
        state.clear();
        security.serialize(&mut state);
        assert_eq!(
            state.get(&JavaString::from(serialization_constants::SECURITY_MODE)),
            Some(&Tag::String(JavaString::from("private")))
        );
    }
    assert_eq!(
        *host.security.lock().unwrap().last().unwrap(),
        (SecurityMode::Public, SecurityMode::Private)
    );

    // The client tag adds the owner's name and nothing else beyond the mode.
    let mut update = Compound::new();
    security.add_to_update_tag(&mut update);
    assert_eq!(
        update.get(&JavaString::from(serialization_constants::SECURITY_MODE)),
        Some(&Tag::String(JavaString::from("private")))
    );
    // Reading a public mode back resets it, as `readFromUpdateTag`'s `orElse(PUBLIC)` does.
    let mut public = Compound::new();
    public.insert(
        JavaString::from(serialization_constants::SECURITY_MODE),
        Tag::String(JavaString::from("public")),
    );
    security.read_from_update_tag(&public);
    assert_eq!(security.mode(), SecurityMode::Public);
}

/// A frequency binding that does nothing, for components whose frequency half is not under test.
struct NullBinding;

impl super::frequency::FrequencyBinding for NullBinding {
    fn select(
        &self,
        _host: &mut dyn mod_api::ServerHost,
        _kind: mekanism_security::FrequencyType,
        identity: &mekanism_security::FrequencyIdentity,
        _player: Option<u128>,
    ) -> Option<mekanism_security::FrequencyIdentity> {
        Some(identity.clone())
    }

    fn refresh(
        &self,
        _host: &mut dyn mod_api::ServerHost,
        _kind: mekanism_security::FrequencyType,
        identity: &mekanism_security::FrequencyIdentity,
    ) -> Option<mekanism_security::FrequencyIdentity> {
        Some(identity.clone())
    }

    fn deactivate(
        &self,
        _host: &mut dyn mod_api::ServerHost,
        _kind: mekanism_security::FrequencyType,
        _identity: &mekanism_security::FrequencyIdentity,
    ) {
    }

    fn remove(
        &self,
        _host: &mut dyn mod_api::ServerHost,
        _kind: mekanism_security::FrequencyType,
        _identity: &mekanism_security::FrequencyIdentity,
        _player: Option<u128>,
    ) -> bool {
        false
    }
}

/// The frequency component tracks a type with its flags and saves the selected identity under the
/// type's own name (`SerializationConstants.COMPONENT_FREQUENCY`'s children).
#[test]
fn a_tracked_frequency_saves_its_identity_under_the_types_name() {
    let host = host();
    let mut frequency =
        crate::component::TileComponentFrequency::new(host.clone(), Arc::new(NullBinding));
    frequency.track(
        mekanism_security::FrequencyType::Teleporter,
        Track::new(true, true, false),
    );
    assert!(frequency.has_custom_frequencies());
    assert_eq!(
        frequency.custom_frequencies(),
        vec![mekanism_security::FrequencyType::Teleporter]
    );
    let mut tag = Compound::new();
    frequency.save(&mut tag);
    assert!(tag.is_empty(), "nothing is selected yet");
    // A saved identity is read back under `teleporter`.
    let mut saved = Compound::new();
    saved.insert(
        JavaString::from("teleporter"),
        mekanism_security::FrequencyIdentity::named(
            "home",
            mekanism_components::data::SecurityModeName::Public,
            None,
        )
        .unwrap()
        .to_tag(),
    );
    frequency.load_tag(&saved);
    assert_eq!(
        frequency.identity(mekanism_security::FrequencyType::Teleporter),
        mekanism_security::FrequencyIdentity::named(
            "home",
            mekanism_components::data::SecurityModeName::Public,
            None
        )
    );
    let mut written = Compound::new();
    frequency.save(&mut written);
    assert!(written.get(&JavaString::from("teleporter")).is_some());
}

// ---------------------------------------------------------------- upgrades

/// Maps `minecraft:stone` to the speed upgrade, and resolves a table of maxima and items.
struct TestUpgrades {
    item: ItemResource,
}

impl UpgradesLookup for TestUpgrades {
    fn upgrade_of(&self, _host: &dyn Host, resource: &ItemResource) -> Option<Identifier> {
        if resource == &self.item {
            Identifier::parse("mekanism:speed").ok()
        } else {
            None
        }
    }

    fn upgrade_in_tag(&self, _host: &dyn Host, _upgrade: &Identifier, tag: &str) -> bool {
        tag == "mekanism:upgrade_support/default_machine"
    }
}

struct TestTable {
    item: ItemResource,
}

impl UpgradeTable for TestTable {
    fn max(&self, upgrade: &Identifier) -> u32 {
        <super::upgrade::BuiltinUpgrades as UpgradeTable>::max(
            &super::upgrade::BuiltinUpgrades,
            upgrade,
        )
    }

    fn item_of(&self, _upgrade: &Identifier) -> Option<ItemResource> {
        Some(self.item.clone())
    }
}

fn upgrade_component(host: &Arc<RecordingHost>) -> (TileComponentUpgrade, ItemResource) {
    let item = resource("minecraft:stone", 1);
    let component = TileComponentUpgrade::new(
        host.clone(),
        Arc::new(TestUpgrades { item: item.clone() }),
        Arc::new(TestTable { item: item.clone() }),
        "mekanism:upgrade_support/default_machine",
    );
    (component, item)
}

/// `UPGRADE_TICKS_REQUIRED` is one second, and an upgrade takes twenty-one ticks to install: twenty
/// ticks of waiting, then the install on the twenty-first (`tickServer`'s `upgradeTicks == REQUIRED`).
#[test]
fn an_upgrade_takes_twenty_ticks_to_install() {
    let host = host();
    let (component, item) = upgrade_component(&host);
    host.supported
        .lock()
        .unwrap()
        .push("mekanism:speed".to_owned());
    let slot = Arc::clone(component.input_slot().base());
    slot.set_contents(LargeResourceStack::of(item, 3).unwrap(), None)
        .unwrap();
    let mut server = FakeHost::new();
    for _ in 0..20 {
        component.tick_server(&mut server);
    }
    assert_eq!(component.scaled_upgrade_progress(), 1.0);
    assert_eq!(
        component.upgrades_of("mekanism:speed"),
        0,
        "not yet installed"
    );
    component.tick_server(&mut server);
    // `TileComponentUpgrade.tickServer` installs `getUpgradesToAdd(upgrade, installed,
    // upgradeSlot.amountAsInt())` in the one completed tick (`TileComponentUpgrade.java:91-93`,
    // `:159-165`): the whole stack, up to the datapack maximum.
    assert_eq!(component.upgrades_of("mekanism:speed"), 3);
    assert_eq!(slot.amount_as_int(), 0, "the three upgrades left the slot");
    assert_eq!(
        host.recalculated().last(),
        Some(&("mekanism:speed".to_owned(), 3))
    );
}

/// A stack installs one per second until the datapack maximum (8 for speed), and the rest stays.
#[test]
fn an_upgrade_stops_at_the_datapack_maximum() {
    let host = host();
    let (component, item) = upgrade_component(&host);
    host.supported
        .lock()
        .unwrap()
        .push("mekanism:speed".to_owned());
    let slot = Arc::clone(component.input_slot().base());
    slot.set_contents(LargeResourceStack::of(item, 10).unwrap(), None)
        .unwrap();
    let mut server = FakeHost::new();
    for _ in 0..(21 * 10) {
        component.tick_server(&mut server);
    }
    assert_eq!(component.upgrades_of("mekanism:speed"), 8);
    assert_eq!(slot.amount_as_int(), 2, "the two past the maximum stay");
    assert_eq!(
        <super::upgrade::BuiltinUpgrades as UpgradeTable>::max(
            &super::upgrade::BuiltinUpgrades,
            &Identifier::parse("mekanism:speed").unwrap()
        ),
        8
    );
}

/// Each built-in upgrade's maximum is its datapack file's `"max"`
/// (`src/datagen/generated/mekanism/data/mekanism/mekanism/upgrade/<id>.json`), which the component
/// installs up to (`TileComponentUpgrade.java:159-165`: `upgrade.value().max()`).
#[test]
fn an_upgrades_maximum_is_its_datapacks() {
    // `"max": 1` in `muffling.json`, `filter.json`, `stone_generator.json` and
    // `xp_containment.json`.
    for (id, file) in [
        ("mekanism:muffling", "muffling"),
        ("mekanism:filter", "filter"),
        ("mekanism:stone_generator", "stone_generator"),
        ("mekanism:xp_containment", "xp_containment"),
    ] {
        assert_eq!(
            BuiltinUpgrades::max_of(id),
            1,
            "{id}: {file}.json declares \"max\": 1"
        );
    }
    // `"max": 8` in `speed.json`, `energy.json` and `chemical.json`; `"max": 1` in
    // `anchor.json`.
    for id in ["mekanism:speed", "mekanism:energy", "mekanism:chemical"] {
        assert_eq!(BuiltinUpgrades::max_of(id), 8, "{id}: \"max\": 8");
    }
    assert_eq!(BuiltinUpgrades::max_of("mekanism:anchor"), 1, "\"max\": 1");
    // An upgrade a pack defines without a maximum is the codec's default of one
    // (`Upgrade.CODEC`'s `max` field, `TileComponentUpgrade.getUpgradesToAdd`).
    assert_eq!(BuiltinUpgrades::max_of("example:not_an_upgrade"), 1);
}

/// Removing an upgrade puts it in the output slot and recalculates the machine.
#[test]
fn an_upgrade_can_be_removed_into_the_output_slot() {
    let host = host();
    let (component, _item) = upgrade_component(&host);
    let speed = Identifier::parse("mekanism:speed").unwrap();
    component.add_upgrades(&speed, 2);
    assert_eq!(component.upgrades(&speed), 2);
    let mut server = FakeHost::new();
    component.remove_upgrade(&mut server, &speed, false);
    assert_eq!(component.upgrades(&speed), 1);
    assert_eq!(component.output_slot().base().amount_as_int(), 1);
    assert_eq!(
        host.recalculated().last(),
        Some(&("mekanism:speed".to_owned(), 1))
    );
}

/// The reduced client tag carries the muffling count and nothing else (`addToUpdateTag`).
///
/// One muffling upgrade is all a machine can take: `muffling.json` declares `"max": 1`, and
/// `addUpgrades` stops at the datapack maximum (`TileComponentUpgrade.java:159-165`).
#[test]
fn the_update_tag_carries_the_muffling_count() {
    let host = host();
    let (mut component, _item) = upgrade_component(&host);
    let muffling = Identifier::parse("mekanism:muffling").unwrap();
    assert_eq!(
        component.add_upgrades(&muffling, 3),
        1,
        "muffling's maximum"
    );
    let mut tag = Compound::new();
    component.save_update_tag(&mut tag);
    assert_eq!(
        tag.get(&JavaString::from(serialization_constants::MUFFLING_COUNT)),
        Some(&Tag::Int(1))
    );
    // A client reads it back, and zero clears the upgrade.
    let mut zero = Compound::new();
    zero.insert(
        JavaString::from(serialization_constants::MUFFLING_COUNT),
        Tag::Int(0),
    );
    component.load_update_tag(&zero);
    assert_eq!(component.upgrades(&muffling), 0);
}

// ---------------------------------------------------------------- the machine's own component

/// A block's declared type, for [`MachineUpgrades::new`].
fn block_type(id: &str) -> &'static mekanism_blocks::content::blocktype::BlockType {
    mekanism_blocks::content::blocktype::block_type(id).expect("a declared block type")
}

/// An upgrade stack of `minecraft:stone` carrying `upgrade` in `mekanism:upgrade_type`
/// (`IUpgradeHelper.asStack`).
fn upgrade_resource(upgrade: &str) -> ItemResource {
    let mut stack = ItemStack::of(item_key("minecraft:stone"));
    stack
        .set(
            &mekanism_components::registry::descriptors::UPGRADE_TYPE,
            Identifier::parse(upgrade).expect("a valid upgrade id"),
        )
        .expect("the upgrade type applies");
    ItemResource::of(&stack)
}

/// Java builds the component only for a block that declares `AttributeUpgradeSupport`
/// (`TileEntityMekanism.java:325-327`, `:334`), and its support tag is the attribute's.
#[test]
fn a_block_declares_whether_it_owns_an_upgrade_component() {
    let applied = MachineUpgrades::new(block_type("mekanism:enrichment_chamber"))
        .expect("the enrichment chamber supports upgrades");
    // `MekanismBlockTypes.ENRICHMENT_CHAMBER`'s `DEFAULT_MACHINE_UPGRADES`.
    assert_eq!(
        applied.supported_tag(),
        "mekanism:upgrade_support/default_machine"
    );
    assert_eq!((applied.query())("mekanism:speed"), 0);

    // The seismic vibrator's type declares no `AttributeUpgradeSupport`.
    assert!(MachineUpgrades::new(block_type("mekanism:seismic_vibrator")).is_none());
}

/// The machine's component installs through the real lookup and the real maxima, and its child
/// compound is Java's `component_upgrade`.
///
/// Java: an upgrade installs on the twenty-first tick (`TileComponentUpgrade.java:87-96`), and
/// `serialize` writes the counts under `upgrades` before the slots
/// (`TileComponentUpgrade.java:231-238`, `SerializationConstants.COMPONENT_UPGRADE`).
#[test]
fn the_machines_component_installs_and_saves_its_child_compound() {
    let applied = MachineUpgrades::new(block_type("mekanism:enrichment_chamber"))
        .expect("the enrichment chamber supports upgrades");
    let slot = Arc::clone(applied.component().input_slot().base());
    slot.set_contents(
        LargeResourceStack::of(upgrade_resource("mekanism:speed"), 1).expect("a positive count"),
        None,
    )
    .expect("the upgrade slot takes a speed upgrade");

    // The install asks the live `mekanism:upgrade` tags (`TileComponentUpgrade.java:213`); the
    // chamber's shipped `default_machine.json` lists `mekanism:speed`.
    let mut server = mekanism_test_host::TestHost::default();
    server
        .registry_entry_tags
        .entry(mekanism_api::registries::keys::UPGRADES.to_owned())
        .or_default()
        .entry("mekanism:speed".to_owned())
        .or_default()
        .insert(applied.supported_tag().to_owned());
    for _ in 0..21 {
        applied.tick_server(&mut server);
    }
    assert_eq!((applied.query())("mekanism:speed"), 1);
    assert!(
        applied.take_recalculated(),
        "the install asked the machine to recalculate"
    );
    assert!(
        !applied.take_recalculated(),
        "the flag is a swap, not a level"
    );

    let mut tag = Compound::new();
    applied.save(None, &mut tag);
    let child = match tag.get(&JavaString::from(
        serialization_constants::COMPONENT_UPGRADE,
    )) {
        Some(Tag::Compound(child)) => child.clone(),
        other => panic!("no component_upgrade child: {other:?}"),
    };
    assert!(
        child
            .get(&JavaString::from(serialization_constants::UPGRADES))
            .is_some(),
        "the installed counts are under the child's upgrades key"
    );

    // A second machine's component reads the counts back, and asks for the recalculate.
    let loaded = MachineUpgrades::new(block_type("mekanism:enrichment_chamber"))
        .expect("the enrichment chamber supports upgrades");
    loaded.load(None, &tag);
    assert_eq!((loaded.query())("mekanism:speed"), 1);
    assert!(loaded.take_recalculated());

    // Nothing installed and nothing saved: the child compound is left out, as `ITileComponent.write`
    // discards an empty one.
    let empty = MachineUpgrades::new(block_type("mekanism:enrichment_chamber"))
        .expect("the enrichment chamber supports upgrades");
    let mut empty_tag = Compound::new();
    empty.save(None, &mut empty_tag);
    assert!(empty_tag.is_empty());
}

/// TileComponentUpgrade.java:231–262 and IListContainerType.java:80–108 save only occupied
/// slots, in getSlots() order. IResourceContainer.java:237–245 and LargeResourceStack.java:169–172
/// put the item type and its long amount inside each row's stored compound.
#[test]
fn level_save_round_trips_the_sparse_upgrade_window() {
    let machine = || MachineUpgrades::new(block_type("mekanism:enrichment_chamber")).unwrap();
    let applied = machine();
    let speed = Identifier::parse("mekanism:speed").unwrap();
    applied.component().add_upgrades(&speed, 2);
    let item = upgrade_resource("mekanism:speed");
    let output = LargeResourceStack::of(item, 4).unwrap();
    applied
        .component()
        .output_slot()
        .base()
        .set_contents(output.clone(), None)
        .unwrap();

    let host = FakeHost::new();
    let level: &dyn mod_api::LevelHost = &host;
    let mut tag = Compound::new();
    let engine_items = Tag::List(vec![Tag::compound([("Slot", Tag::Byte(0))])]);
    tag.insert("Items".into(), engine_items.clone());
    applied.save_with_host(level, &mut tag);

    let row = Tag::compound([
        ("container", Tag::Byte(1)),
        (
            "stored",
            Tag::compound([
                (
                    "type",
                    Tag::compound([
                        ("id", Tag::String("minecraft:stone".into())),
                        ("count", Tag::Int(1)),
                        (
                            "components",
                            Tag::compound([(
                                "mekanism:upgrade_type",
                                Tag::String("mekanism:speed".into()),
                            )]),
                        ),
                    ]),
                ),
                ("amount", Tag::Long(4)),
            ]),
        ),
    ]);
    let child = Tag::compound([
        ("upgrades", Tag::compound([("mekanism:speed", Tag::Int(2))])),
        ("items", Tag::List(vec![row])),
    ]);
    assert_eq!(tag.get(&"component_upgrade".into()), Some(&child));

    let restored = machine();
    restored.load_with_host(&host, &tag);
    assert_eq!(restored.component().upgrades(&speed), 2);
    assert!(restored.component().input_slot().base().is_empty());
    assert_eq!(restored.component().output_slot().base().as_stack(), output);

    // ITileComponent.write discards an empty child, including on a reused save payload.
    machine().save_with_host(level, &mut tag);
    assert_eq!(tag.len(), 1);
    assert_eq!(tag.get(&"Items".into()), Some(&engine_items));
}

/// IListContainerType.java:99–107 skips absent and out-of-range indices.
/// IResourceContainer.java:242–245 and LargeResourceStack.java:154–155 clear only the addressed
/// slot when its stored value cannot be decoded.
#[test]
fn malformed_upgrade_rows_only_affect_the_addressed_slot() {
    let machine = MachineUpgrades::new(block_type("mekanism:enrichment_chamber")).unwrap();
    let contents = LargeResourceStack::of(upgrade_resource("mekanism:speed"), 3).unwrap();
    for slot in machine.component().slot_containers() {
        slot.set_contents(contents.clone(), None).unwrap();
    }
    let rows = vec![
        Tag::Compound(Compound::new()),
        Tag::compound([("container", Tag::Byte(-1))]),
        Tag::compound([("container", Tag::Byte(2))]),
        Tag::compound([("container", Tag::String("0".into()))]),
        Tag::compound([("container", Tag::Byte(1)), ("stored", Tag::Int(5))]),
    ];
    let child = Tag::compound([("items", Tag::List(rows))]);
    let tag = [("component_upgrade".into(), child)].into();
    machine.load_with_host(&FakeHost::new(), &tag);
    assert_eq!(machine.component().input_slot().base().as_stack(), contents);
    assert!(machine.component().output_slot().base().is_empty());
}

// ---------------------------------------------------------------- ejector

/// Items leave the machine's output slot into the block on the configured side, and the ejector then
/// waits `TICKS_PER_HALF_SECOND` (ten) ticks before trying again.
#[test]
fn items_eject_into_the_neighbour_and_then_wait() {
    let mut server = FakeHost::new();
    let host = host();
    let config = TileComponentConfig::new(host.clone(), &[TransmissionType::Item]);
    let item_config = config.config_for(TransmissionType::Item).unwrap();
    let slot = slot_with("minecraft:stone", 5);
    item_config.add_slot_info(
        DataType::Output,
        Arc::new(InventorySlotInfo {
            can_input: false,
            can_output: true,
            slots: vec![Arc::clone(&slot)],
        }),
    );
    item_config.set_data_type(DataType::Output, RelativeSide::Front);
    item_config.set_ejecting(true);
    let ejector =
        TileComponentEjector::new(host.clone()).set_output_data(&config, &[TransmissionType::Item]);

    let level = server.level.level();
    server.level.block_entity([0, 64, 0]);
    server.level.block_entity([0, 64, -1]).with_items(2);
    ejector.tick_server(&mut server, level, [0, 64, 0]);
    assert_eq!(slot.amount_as_int(), 0, "the output slot emptied");
    assert_eq!(
        server
            .level
            .block_entity([0, 64, -1])
            .items
            .as_ref()
            .unwrap()
            .count("minecraft:stone"),
        5
    );
    // The next ticks are the delay: nothing moves even with contents to move.
    slot.set_contents(
        LargeResourceStack::of(resource("minecraft:stone", 2), 2).unwrap(),
        None,
    )
    .unwrap();
    for _ in 0..10 {
        ejector.tick_server(&mut server, level, [0, 64, 0]);
    }
    assert_eq!(
        slot.amount_as_int(),
        2,
        "ten ticks of delay after an ejecting tick"
    );
    ejector.tick_server(&mut server, level, [0, 64, 0]);
    assert_eq!(slot.amount_as_int(), 0, "the eleventh tick ejects again");
}

/// A type whose `canEject` predicate refuses it never moves anything.
#[test]
fn a_vetoed_type_does_not_eject() {
    let mut server = FakeHost::new();
    let host = host();
    let config = TileComponentConfig::new(host.clone(), &[TransmissionType::Item]);
    let item_config = config.config_for(TransmissionType::Item).unwrap();
    let slot = slot_with("minecraft:stone", 5);
    item_config.add_slot_info(
        DataType::Output,
        Arc::new(InventorySlotInfo {
            can_input: false,
            can_output: true,
            slots: vec![Arc::clone(&slot)],
        }),
    );
    item_config.set_data_type(DataType::Output, RelativeSide::Front);
    item_config.set_ejecting(true);
    let ejector = TileComponentEjector::new(host.clone())
        .set_output_data(&config, &[TransmissionType::Item])
        .set_can_eject(Arc::new(|kind| kind != TransmissionType::Item));
    let level = server.level.level();
    server.level.block_entity([0, 64, 0]);
    server.level.block_entity([0, 64, -1]).with_items(2);
    ejector.tick_server(&mut server, level, [0, 64, 0]);
    assert_eq!(slot.amount_as_int(), 5);
}

/// The colours are saved as indexes, `-1` for none, and only when a side has one.
#[test]
fn the_ejector_saves_its_colours_as_indexes() {
    let host = host();
    let ejector = TileComponentEjector::new(host.clone());
    assert_eq!(super::ejector::color_index(None), -1);
    assert_eq!(
        super::ejector::color_index(Some(mekanism_api::text::EnumColor::White)),
        15,
        "white is ordinal 15"
    );
    assert_eq!(super::ejector::read_color(-1), None);
    assert_eq!(
        super::ejector::read_color(15),
        Some(mekanism_api::text::EnumColor::White)
    );
    ejector.set_output_color(Some(mekanism_api::text::EnumColor::White));
    ejector.set_input_color(
        RelativeSide::Left,
        Some(mekanism_api::text::EnumColor::Indigo),
    );
    let mut tag = Compound::new();
    ejector.save(&mut tag);
    assert_eq!(
        tag.get(&JavaString::from(serialization_constants::COLOR)),
        Some(&Tag::String(JavaString::from("white")))
    );
    assert_eq!(
        tag.get(&JavaString::from(serialization_constants::INPUT_COLOR)),
        Some(&Tag::IntArray(vec![-1, 9, -1, -1, -1, -1])),
        "indigo is ordinal 9, on the left side"
    );
    let mut fresh = TileComponentEjector::new(host.clone());
    fresh.load_tag(&tag);
    assert_eq!(
        fresh.output_color(),
        Some(mekanism_api::text::EnumColor::White)
    );
    assert_eq!(
        fresh.input_color(RelativeSide::Left),
        Some(mekanism_api::text::EnumColor::Indigo)
    );
    assert_eq!(fresh.input_color(RelativeSide::Right), None);
}

/// The configured rates are Mekanism's `general.auto_eject` values.
#[test]
fn the_default_rates_are_the_configured_ones() {
    assert_eq!(
        MekanismConfig::general().fluid_auto_eject_rate.get(),
        MekanismConfig::general()
            .fluid_auto_eject_rate
            .default_value()
    );
    assert_eq!(
        MekanismConfig::general().chemical_auto_eject_rate.get(),
        1024
    );
    assert_eq!(MekanismConfig::general().fluid_auto_eject_rate.get(), 1024);
}

// ---------------------------------------------------------------- chunk loading

/// One controller's saved tickets, as the loading validator sees them
/// (`LoadingValidationCallback`'s `TicketValidation`).
#[derive(Default)]
struct FakeTickets {
    blocks: BTreeMap<[i32; 3], mod_api::TicketSet>,
    removed_chunks: Vec<([i32; 3], [i32; 2], bool)>,
    cleared: Vec<[i32; 3]>,
}

impl mod_api::TicketValidation for FakeTickets {
    fn block_tickets(&self) -> &BTreeMap<[i32; 3], mod_api::TicketSet> {
        &self.blocks
    }

    fn entity_tickets(&self) -> &BTreeMap<u128, mod_api::TicketSet> {
        static EMPTY: std::sync::LazyLock<BTreeMap<u128, mod_api::TicketSet>> =
            std::sync::LazyLock::new(BTreeMap::new);
        &EMPTY
    }

    fn remove_block_tickets(&mut self, pos: [i32; 3]) -> usize {
        self.cleared.push(pos);
        self.blocks.remove(&pos).map_or(0, |set| {
            set.non_natural_spawning.len() + set.natural_spawning.len()
        })
    }

    fn remove_entity_tickets(&mut self, _uuid: u128) -> usize {
        0
    }

    fn remove_block_ticket(
        &mut self,
        pos: [i32; 3],
        chunk: [i32; 2],
        natural_spawning: bool,
    ) -> bool {
        self.removed_chunks.push((pos, chunk, natural_spawning));
        true
    }

    fn remove_entity_ticket(&mut self, _uuid: u128, _chunk: [i32; 2], _natural: bool) -> bool {
        false
    }
}

/// The loading validator drops a position with no loader, drops a loader that cannot operate, and
/// keeps only the chunks a working loader still wants (`ChunkValidationCallback.validateTickets`).
#[test]
fn the_loading_validator_reconciles_saved_tickets() {
    let mut tickets = FakeTickets::default();
    let set = |plain: &[[i32; 2]]| mod_api::TicketSet {
        non_natural_spawning: plain.to_vec(),
        natural_spawning: Vec::new(),
    };
    // No loader at [0, 0, 0]; a loader that can operate at [1, 0, 0] wanting one of its two chunks;
    // a loader that cannot operate at [2, 0, 0].
    tickets.blocks.insert([0, 0, 0], set(&[[0, 0]]));
    tickets.blocks.insert([1, 0, 0], set(&[[0, 0], [1, 0]]));
    tickets.blocks.insert([2, 0, 0], set(&[[4, 0]]));
    let state = Arc::new(Mutex::new(super::chunk_loader::ChunkLoaderState::default()));
    let working = super::chunk_loader::LoaderAt {
        state: Arc::clone(&state),
        can_operate: true,
        force_natural_spawning: false,
        wanted: vec![[0, 0]],
        mark_dirty: Arc::new(|| {}),
    };
    let idle = super::chunk_loader::LoaderAt {
        state: Arc::new(Mutex::new(super::chunk_loader::ChunkLoaderState::default())),
        can_operate: false,
        force_natural_spawning: false,
        wanted: vec![[4, 0]],
        mark_dirty: Arc::new(|| {}),
    };
    let lookup = Arc::new(
        move |_host: &mut dyn mod_api::ServerHost,
              _level: mod_api::LevelRef,
              pos: [i32; 3]|
              -> Option<super::chunk_loader::LoaderAt> {
            match pos {
                [1, 0, 0] => Some(working.clone()),
                [2, 0, 0] => Some(idle.clone()),
                _ => None,
            }
        },
    );
    let callback = super::chunk_loader::validate_callback(lookup);
    let mut server = FakeHost::new();
    let level = server.level.level();
    callback(&mut server, level, &mut tickets);

    assert!(
        tickets.cleared.contains(&[0, 0, 0]),
        "a position with no loader drops its tickets"
    );
    assert!(
        tickets.removed_chunks.contains(&([1, 0, 0], [1, 0], false)),
        "a chunk the loader no longer wants is removed"
    );
    assert!(
        !tickets.removed_chunks.contains(&([1, 0, 0], [0, 0], false)),
        "a chunk the loader still wants stays"
    );
    assert!(
        tickets.cleared.contains(&[2, 0, 0]),
        "a loader that cannot operate drops every ticket"
    );
    assert_eq!(
        state.lock().unwrap().chunk_set(),
        vec![[0, 0]],
        "the loader's own set follows the survivors"
    );
}

/// Energy ejects into every output side, split evenly: 1000 J over two neighbours is 500 each
/// (`EnergyUtils.emit` → `EmitUtils.sendToAcceptors`' `SplitInfo`).
#[test]
fn energy_is_split_evenly_between_the_output_sides() {
    use mekanism_api::energy::EnergyContainer;
    use mekanism_capabilities::BasicEnergyContainer;
    use mekanism_capabilities::holder::single::EnergySlotInfo;

    let mut server = FakeHost::new();
    let host = host();
    let budget = BasicEnergyContainer::create(1_000, |_| true, |_| true, None)
        .expect("a non-negative capacity");
    budget.set_energy(1_000, None).expect("the budget takes it");
    let config = TileComponentConfig::new(host.clone(), &[TransmissionType::Energy]);
    let energy = config.config_for(TransmissionType::Energy).unwrap();
    energy.add_slot_info(
        DataType::Output,
        Arc::new(EnergySlotInfo {
            can_input: false,
            can_output: true,
            container: Some(Arc::new(budget.clone())),
        }),
    );
    // Both the front (north) and the back (south) carry the output data type.
    energy.set_data_type(DataType::Output, RelativeSide::Front);
    energy.set_data_type(DataType::Output, RelativeSide::Back);
    energy.set_ejecting(true);
    let ejector = TileComponentEjector::energy(host, Arc::new(|| 1_000))
        .set_output_data(&config, &[TransmissionType::Energy]);

    let level = server.level.level();
    server.level.block_entity([0, 64, 0]);
    server.level.block_entity([0, 64, -1]).energy =
        Some(mod_api::testing::FakeBattery::new(0, 10_000));
    server.level.block_entity([0, 64, 1]).energy =
        Some(mod_api::testing::FakeBattery::new(0, 10_000));
    ejector.tick_server(&mut server, level, [0, 64, 0]);

    assert_eq!(budget.amount_as_long(), 0, "the whole budget left");
    let north = level
        .capability(
            &mut server,
            &mod_api::ENERGY,
            [0, 64, -1],
            Some(Direction::South),
        )
        .expect("the north neighbour takes energy");
    let north = north.amount(&mut server);
    let south = level
        .capability(
            &mut server,
            &mod_api::ENERGY,
            [0, 64, 1],
            Some(Direction::North),
        )
        .expect("the south neighbour takes energy");
    let south = south.amount(&mut server);
    assert_eq!((north, south), (500, 500), "an even split");
}
