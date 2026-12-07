// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Tests for both machines' own rules, with Mekanism's numbers.
//!
//! The defaults, the box's geometry and the saved keys are `TileEntityDigitalMiner`'s and
//! `TileEntityFormulaicAssemblicator`'s; the upgrade arithmetic is `MekanismUtils`'/`UpgradeUtils`'s
//! (`maxUpgradeMultiplier` is 10, so four of eight speed upgrades divide a machine's ticks by
//! `10^0.5` and eight by 10).

use super::*;
use crate::formula::{CraftingLookup, GRID_SLOTS, RecipeFormula};
use crate::test_support::{NoConversions, item};
use mekanism_api::resource::ResourceContainer;
use mekanism_api::{serialization_constants as keys, upgrade::ids as upgrade_ids};
use mekanism_capabilities::energy::EnergyAttribute;
use mekanism_components::HostComponentCodec;
use mekanism_content::filter::miner::MinerItemStackFilter;
use mekanism_content::filter::{FilterClass, FilterKind, FilterManager};
use mekanism_menus::sync::MenuValue;
use mekanism_tile::component::chunk_loader::pack_chunk;
use mekanism_tile::gui_interaction::{GuiArms, InteractionOutcome, ordinal};
use mekanism_tile::menu_data::{MenuScalar, MenuValues, SlotSource, SyncUpdate, TrackedList};
use mekanism_tile::redstone::RedstoneControl;
use mod_api::testing::FakeHost;
use mod_api::{
    Compound, HostTransaction, ItemResource, ItemStack, JavaString, LevelHost, RecipeMatch, Tag,
};

/// A filter manager with one enabled miner filter that leaves `item` behind.
fn filters_leaving(item: ItemResource) -> FilterManager {
    let mut filter = MinerItemStackFilter::new();
    filter.miner.set_replace_target(Some(item.clone()));
    filter.miner.set_requires_replacement(true);
    filter.item_type = Some(item);
    let mut manager = FilterManager::new(FilterClass::Miner, Box::new(|| {}));
    manager.add_filter(FilterKind::MinerItemStack(filter));
    manager
}

/// `TileEntityDigitalMiner`'s defaults: radius 10, Y 0..60, no inverse, no silk touch, no eject or
/// pull, and the 80-tick mining rate `general.digital_miner.ticksPerMine` declares.
#[test]
fn the_miner_starts_at_mekanisms_defaults() {
    let miner = DigitalMiner::new();
    assert_eq!(miner.radius(), 10);
    assert_eq!(DEFAULT_RADIUS, 10);
    assert_eq!(miner.min_y(), 0);
    assert_eq!(miner.max_y(), 60);
    assert_eq!(DEFAULT_HEIGHT_RANGE, 60);
    assert!(!miner.inverse());
    assert!(!miner.inverse_requires_replacement());
    assert!(miner.inverse_replace_target().is_none());
    assert!(!miner.silk_touch());
    assert!(!miner.do_eject());
    assert!(!miner.do_pull());
    assert!(!miner.is_running());
    assert_eq!(miner.search_state(), crate::SearchState::Idle);
    assert_eq!(miner.diameter(), 21);
    assert_eq!(miner.total_size(), 21 * 21 * 61);
    assert_eq!(miner.ticks_required(), 80);
    assert!(miner.can_display_visuals());
}

/// The box starts at `radius` west and north of the miner and at `minY`; the chunks it wants are
/// its own, plus the one it is mining from when that is inside the box (`getChunkSet`).
#[test]
fn the_miners_box_and_wanted_chunks() {
    let mut miner = DigitalMiner::new();
    let pos = [100, 70, -100];
    assert_eq!(miner.starting_pos(pos), [90, 0, -110]);
    assert_eq!(miner.offset_for_index(pos, 0), [90, 0, -110]);
    // Index 21 is one step along z, not one up in y (`21 / 21 % 21 = 1`, `21 / 21 / 21 = 0`).
    assert_eq!(miner.offset_for_index(pos, 21), [90, 0, -109]);
    // Chunk of (100, -100) is (6, -7).
    assert_eq!(miner.chunk_set(pos), [[6, -7]]);
    // The box spans x 90..=110 (chunks 5 and 6) and z -110..=-90 (chunks -7 and -6), so a target at
    // [5, -7] is inside the box and wanted too.
    miner.set_target_chunk(Some([5, -7]));
    assert_eq!(miner.chunk_set(pos), [[6, -7], [5, -7]]);
    // The miner's own chunk as the target is one entry, not two.
    miner.set_target_chunk(Some([6, -7]));
    assert_eq!(miner.chunk_set(pos), [[6, -7]]);
    // A target outside the box is not wanted at all.
    miner.set_target_chunk(Some([40, -7]));
    assert_eq!(miner.chunk_set(pos), [[6, -7]]);
    assert_eq!(
        miner.packed_chunk_set(pos),
        [pack_chunk([6, -7])],
        "the chunk loader's form is the packed long"
    );
}

/// A replacement target is one of the enabled filters' targets, or inverse mode's own; in inverse
/// mode the filters' targets do not count (`isReplaceTarget`).
#[test]
fn a_replacement_target_is_the_filters_or_the_inverse_one() {
    let mut host = FakeHost::new();
    let stone_item = item(&mut host, "minecraft:stone");
    let filters = filters_leaving(stone_item.clone());
    let miner = DigitalMiner::new();
    assert!(
        miner.is_replace_target(&filters, &stone_item),
        "the filter leaves stone behind"
    );
    let mut inverse = DigitalMiner::new();
    inverse.toggle_inverse();
    assert!(
        !inverse.is_replace_target(&filters, &stone_item),
        "inverse mode only heeds its own target"
    );
    inverse.set_inverse_replace_target(Some(stone_item.clone()));
    assert!(inverse.is_replace_target(&filters, &stone_item));
}

/// TileEntityDigitalMiner.java:219–234,830–837. All main-slot predicates see the same
/// filter edits as the tile, and the charge slot is outside the main slots.
#[test]
fn miner_automation_follows_filter_edits_and_inverse_mode() {
    use mekanism_api::AutomationType::{External, Manual};
    let mut host = FakeHost::new();
    let stone = item(&mut host, "minecraft:stone");
    let coal = item(&mut host, "minecraft:coal");
    let mut tile = miner_tile();
    let slot = tile.slots()[26].clone();
    tile.lock_filters()
        .replace_filters(filters_leaving(stone.clone()).filters().to_vec());
    assert!(slot.is_valid_for_insertion(&host, &stone, External));
    assert!(!slot.may_extract(&stone, External));
    assert!(slot.may_extract(&stone, Manual));
    tile.lock_filters().toggle_state(0);
    assert!(slot.may_extract(&stone, External));
    assert!(!slot.is_valid_for_insertion(&host, &stone, External));
    tile.miner_mut().toggle_inverse();
    tile.miner_mut()
        .set_inverse_replace_target(Some(coal.clone()));
    assert!(slot.is_valid_for_insertion(&host, &coal, External));
    assert!(!slot.may_extract(&coal, External));
}

/// The configuration round-trips under Mekanism's own keys (`writeSustainedData` /
/// `readSustainedData`), and a missing key takes the field's default.
#[test]
fn the_miners_configuration_round_trips() {
    let host = FakeHost::new();
    let mut miner = DigitalMiner::new();
    miner.set_radius(5, false, None);
    miner.set_min_y(-20);
    miner.set_max_y(40);
    miner.toggle_inverse();
    miner.set_silk_touch(true);
    miner.toggle_auto_eject();
    miner.toggle_inverse_requires_replacement();

    let mut tag = Compound::new();
    miner.write_sustained_data(&host, &mut tag);
    assert_eq!(tag.get(&JavaString::from(keys::RADIUS)), Some(&Tag::Int(5)));
    assert_eq!(tag.get(&JavaString::from(keys::MIN)), Some(&Tag::Int(-20)));
    assert_eq!(tag.get(&JavaString::from(keys::MAX)), Some(&Tag::Int(40)));
    assert_eq!(
        tag.get(&JavaString::from(keys::SILK_TOUCH)),
        Some(&Tag::Byte(1))
    );
    assert_eq!(
        tag.get(&JavaString::from(keys::INVERSE)),
        Some(&Tag::Byte(1))
    );

    let mut read = DigitalMiner::new();
    let mut filters = FilterManager::new(FilterClass::Miner, Box::new(|| {}));
    read.read_sustained_data(&host, &tag, None, &mut filters);
    assert_eq!(read.radius(), 5);
    assert_eq!(read.min_y(), -20);
    assert_eq!(read.max_y(), 40);
    assert!(read.silk_touch());
    assert!(read.inverse());
    assert!(read.do_eject());
    assert!(!read.do_pull());
    assert!(read.inverse_requires_replacement());

    // A level's build range clamps the saved box.
    let mut clamped = DigitalMiner::new();
    clamped.read_sustained_data(&host, &tag, Some((-64, 20)), &mut filters);
    assert_eq!(clamped.min_y(), -20);
    assert_eq!(clamped.max_y(), 20);

    // An empty tag is the defaults.
    let mut empty = DigitalMiner::new();
    empty.set_radius(3, false, None);
    empty.read_sustained_data(&host, &Compound::new(), None, &mut filters);
    assert_eq!(empty.radius(), 10);
    assert_eq!(empty.max_y(), 60);
}

/// TileEntityDigitalMiner.java:1013–1062, MinerItemStackFilter.java:18–20 and
/// OverflowAware.java:28–43 distinguish a replacement item id from an exact filter stack.
#[test]
fn miner_saves_live_filter_and_overflow_stacks_before_another_tick() {
    let mut host = FakeHost::new();
    let stone = item(&mut host, "minecraft:stone");
    let coal = item(&mut host, "minecraft:coal");
    let mut named = coal.as_stack().clone();
    named.set_damage(7);
    let target = ItemResource::of(&named);
    let mut tile = miner_tile();
    tile.miner_mut()
        .set_inverse_replace_target(Some(stone.clone()));
    tile.miner_mut().track_overflow(&target, 137);
    let filter = MinerItemStackFilter::with(false, Some(stone.clone()), true, Some(target.clone()));
    tile.lock_filters()
        .add_filter(FilterKind::MinerItemStack(filter));
    let mut saved = Compound::new();
    tile.save_with_host(&host as &dyn LevelHost, &mut saved);
    assert_eq!(
        saved.get(&JavaString::from("replace_target")),
        Some(&Tag::String("minecraft:stone".into()))
    );
    let Some(Tag::List(rows)) = saved.get(&JavaString::from("filters")) else {
        panic!("missing filters")
    };
    let Tag::Compound(row) = &rows[0] else {
        panic!("missing item filter")
    };
    assert_eq!(
        row.get(&JavaString::from("type")),
        Some(&Tag::String("miner_itemstack_filter".into()))
    );
    assert_eq!(row.get(&JavaString::from("enabled")), Some(&Tag::Byte(0)));
    let Some(Tag::Compound(stack)) = row.get(&JavaString::from("target_stack")) else {
        panic!("missing target stack")
    };
    assert_eq!(
        stack.get(&JavaString::from("id")),
        Some(&Tag::String("minecraft:coal".into()))
    );
    assert!(!saved.contains_key(&JavaString::from("Items")));
    let mut restored = miner_tile();
    restored.load(&mut host, &saved);
    assert_eq!(restored.miner().inverse_replace_target(), Some(stone));
    assert_eq!(
        restored.miner().overflow(),
        &[OverflowStack {
            resource: target,
            count: 137
        }]
    );
    assert_eq!(
        tile.lock_filters().filters(),
        restored.lock_filters().filters()
    );
}

/// The search state is saved by name and a save made mid-search restarts it on the next tick
/// (`loadAdditional`: `SEARCHING` becomes `FINISHED`).
#[test]
fn a_search_saved_mid_flight_finishes_on_load() {
    let mut miner = DigitalMiner::new();
    let mut tag = Compound::new();
    tag.insert(
        JavaString::from(keys::STATE),
        Tag::String(JavaString::from("searching")),
    );
    tag.insert(JavaString::from(keys::RUNNING), Tag::Byte(1));
    miner.read_additional(&tag);
    assert_eq!(miner.search_state(), crate::SearchState::Finished);
    assert!(miner.is_running());

    // A finished search stays finished, and an unknown name is IDLE.
    let mut finished = Compound::new();
    finished.insert(
        JavaString::from(keys::STATE),
        Tag::String(JavaString::from("finished")),
    );
    let mut miner = DigitalMiner::new();
    miner.read_additional(&finished);
    assert_eq!(miner.search_state(), crate::SearchState::Finished);

    let mut bogus = Compound::new();
    bogus.insert(
        JavaString::from(keys::STATE),
        Tag::String(JavaString::from("nonsense")),
    );
    let mut miner = DigitalMiner::new();
    miner.read_additional(&bogus);
    assert_eq!(miner.search_state(), crate::SearchState::Idle);
}

/// The client tag carries the box and nothing else (`writeReducedUpdatedTag`).
#[test]
fn the_miners_client_tag_is_the_box() {
    let mut miner = DigitalMiner::new();
    miner.set_radius(7, false, None);
    let mut tag = Compound::new();
    miner.write_update_tag(&mut tag);
    assert_eq!(tag.get(&JavaString::from(keys::RADIUS)), Some(&Tag::Int(7)));
    assert_eq!(tag.get(&JavaString::from(keys::MIN)), Some(&Tag::Int(0)));
    assert_eq!(tag.get(&JavaString::from(keys::MAX)), Some(&Tag::Int(60)));
    assert_eq!(tag.len(), 3);

    let mut read = DigitalMiner::new();
    read.read_update_tag(&tag);
    assert_eq!(read.radius(), 7);
}

/// The overflow map keeps an item's total across two collections, and a full insert does not
/// forget it (`trackOverflow`, `tryAddOverflow`).
#[test]
fn the_overflow_accumulates_and_drains() {
    let mut host = FakeHost::new();
    let stone = item(&mut host, "minecraft:stone");
    let mut miner = DigitalMiner::new();
    assert!(miner.track_overflow(&stone, 3));
    assert!(miner.track_overflow(&stone, 2));
    assert!(miner.has_overflow());
    assert_eq!(miner.overflow().len(), 1);
    assert_eq!(miner.overflow()[0].count, 5);
    // An empty stack is not overflow (`trackOverflow`'s `isEmpty` guard).
    assert!(!miner.track_overflow(&stone, 0));
}

/// The experience counter saturates at `i32::MAX` (`tryMineBlock`'s `roomFor` arithmetic).
#[test]
fn the_miner_keeps_experience_up_to_the_integer_limit() {
    let mut miner = DigitalMiner::new();
    miner.add_stored_experience(5);
    assert_eq!(miner.stored_experience(), 5);
    miner.add_stored_experience(i32::MAX - 5);
    assert_eq!(miner.stored_experience(), i32::MAX);
    miner.add_stored_experience(10);
    assert_eq!(miner.stored_experience(), i32::MAX);
    assert_eq!(miner.take_experience(), i32::MAX);
    assert_eq!(miner.stored_experience(), 0);
}

/// The upgrade sets are the block types' own tags: the miner takes anchor, stone generator and XP
/// containment on top of a simple machine's speed and energy; the assembler only those two.
///
/// Each constant is pinned to `mekanism_api::upgrade::tag_members` of the tag its block type
/// declares, so the tiles' own `supports_upgrade` answers and the compiled-in table
/// (`data/mekanism/tags/mekanism/upgrade/upgrade_support/*.json`) cannot drift apart.
#[test]
fn the_upgrade_sets_are_the_block_types_tags() {
    assert_eq!(
        MINER_UPGRADES,
        [
            upgrade_ids::SPEED,
            upgrade_ids::ENERGY,
            upgrade_ids::ANCHOR,
            upgrade_ids::STONE_GENERATOR,
            upgrade_ids::XP_CONTAINMENT
        ]
    );
    assert_eq!(
        ASSEMBLICATOR_UPGRADES,
        [upgrade_ids::SPEED, upgrade_ids::ENERGY]
    );
    for (block_id, upgrades) in [
        ("mekanism:digital_miner", MINER_UPGRADES.as_slice()),
        (
            "mekanism:formulaic_assemblicator",
            ASSEMBLICATOR_UPGRADES.as_slice(),
        ),
    ] {
        let block_type = mekanism_blocks::content::blocktype::block_type(block_id)
            .unwrap_or_else(|| panic!("{block_id} is declared"));
        let tag = block_type
            .get::<mekanism_blocks::attribute::types::AttributeUpgradeSupport>()
            .unwrap_or_else(|| panic!("{block_id} declares upgrade support"))
            .supported_upgrades;
        let members = mekanism_api::upgrade::tag_members(tag)
            .unwrap_or_else(|| panic!("{tag} is one of the eleven carried tags"));
        let mut expected = members.to_vec();
        expected.sort_unstable();
        let mut actual = upgrades.to_vec();
        actual.sort_unstable();
        assert_eq!(actual, expected, "{block_id} takes its tag's members");
    }
}

/// Speed upgrades divide the mining rate: 80 ticks becomes 25 with four of eight and 8 with all
/// eight (`UpgradeUtils.getTicks` with `maxUpgradeMultiplier = 10`).
#[test]
fn speed_upgrades_shorten_the_mining_rate() {
    let mut miner = DigitalMiner::new();
    miner.recalculate_upgrades(4, 8);
    assert_eq!(miner.ticks_required(), 25);
    miner.recalculate_upgrades(8, 8);
    assert_eq!(miner.ticks_required(), 8);
    miner.recalculate_upgrades(0, 8);
    assert_eq!(miner.ticks_required(), 80);
}

/// The assembler's base rate is two seconds, its speed upgrades shorten it the same way, and it
/// accepts every redstone mode including `PULSE` (`supportsMode`).
#[test]
fn the_assembler_crafts_every_two_seconds_and_takes_every_redstone_mode() {
    let mut assembler = FormulaicAssemblicator::new();
    assert_eq!(assembler.ticks_required(), 40);
    assert_eq!(BASE_TICKS_REQUIRED, 40);
    // `MathUtils.clampToInt` truncates: 40 * 10^-0.5 = 12.649… → 12.
    crate::assemblicator::recalculate_upgrades(&mut assembler, 4, 8);
    assert_eq!(assembler.ticks_required(), 12);
    crate::assemblicator::recalculate_upgrades(&mut assembler, 8, 8);
    assert_eq!(assembler.ticks_required(), 4);
    for mode in RedstoneControl::ALL {
        assert!(
            crate::assemblicator::supports_mode(mode),
            "the assembler allows {mode:?}"
        );
    }
}

/// `buildStockControlMap` gives each ingredient occurrence two input slots, in the formula's
/// first-seen order, and leaves the rest uncontrolled.
#[test]
fn stock_control_maps_each_ingredient_to_two_slots() {
    let mut host = FakeHost::new();
    let planks = item(&mut host, "minecraft:oak_planks");
    let stick = item(&mut host, "minecraft:stick");
    // A grid with three planks and two sticks: two slots per occurrence, so six and four.
    let mut grid = [const { None }; GRID_SLOTS];
    grid[0] = Some(planks.clone());
    grid[1] = Some(planks.clone());
    grid[3] = Some(planks.clone());
    grid[4] = Some(stick.clone());
    grid[7] = Some(stick.clone());
    let formula = RecipeFormula::with_recipe(grid, None);
    let mut assembler = FormulaicAssemblicator::new();
    assembler.set_formula_for_test(formula);
    assembler.build_stock_control_map();
    let map = assembler.stock_control_map();
    assert_eq!(map[0], Some(planks.clone()));
    assert_eq!(map[1], Some(planks.clone()));
    assert_eq!(map[2], Some(planks.clone()));
    assert_eq!(map[3], Some(planks.clone()));
    assert_eq!(map[4], Some(planks.clone()));
    assert_eq!(map[5], Some(planks.clone()));
    assert_eq!(map[6], Some(stick.clone()));
    assert_eq!(map[7], Some(stick.clone()));
    assert_eq!(map[8], Some(stick.clone()));
    assert_eq!(map[9], Some(stick.clone()));
    assert_eq!(map[10], None, "the rest are uncontrolled");
    assert_eq!(map.len(), STOCK_CONTROL_SLOTS);
    let _ = host;
}

/// TileEntityFormulaicAssemblicator.java:603–654 stages every clear in the transaction.
#[test]
fn stock_organization_preserves_distinct_items_and_rolls_back_with_its_parent() {
    let mut host = FakeHost::new();
    let planks = item(&mut host, "minecraft:oak_planks");
    let stick = item(&mut host, "minecraft:stick");
    let coal = item(&mut host, "minecraft:coal");
    let mut tile = assembler_tile();
    let slots = tile.input_slots().to_vec();
    slots[4].set_contents(contents(&coal), None).unwrap();
    slots[5].set_contents(contents(&stick), None).unwrap();
    tile.assembler_mut()
        .set_formula_for_test(formula_over(&[(0, planks)], "minecraft:torch"));
    tile.assembler_mut().build_stock_control_map();
    let aborted = host.transaction(|host, _| {
        tile.assembler_mut().organize_stock(host, &slots);
        assert_eq!(slots[17].resource(), Some(coal.clone()));
        assert_eq!(slots[16].resource(), Some(stick.clone()));
        assert!(slots[4].is_empty() && slots[5].is_empty());
        Err::<(), _>(())
    });
    assert!(aborted.is_err());
    assert!(slots[16].is_empty() && slots[17].is_empty());
    assert_eq!(slots[4].resource(), Some(coal));
    assert_eq!(slots[5].resource(), Some(stick));
}

/// The assembler saves and reads `auto`, `progress`, `pulse` and `stock_control` under Mekanism's
/// keys (`saveAdditional`/`loadAdditional`).
#[test]
fn the_assemblers_saved_keys_round_trip() {
    let mut assembler = FormulaicAssemblicator::new();
    assembler.set_auto_mode_for_test(true);
    assembler.set_operating_ticks_for_test(17);
    assembler.set_pulse_for_test(2);
    assembler.set_stock_control_for_test(true);
    let mut tag = Compound::new();
    crate::assemblicator::write_additional(&assembler, &mut tag);
    assert_eq!(tag.get(&JavaString::from(keys::AUTO)), Some(&Tag::Byte(1)));
    assert_eq!(
        tag.get(&JavaString::from(keys::PROGRESS)),
        Some(&Tag::Int(17))
    );
    assert_eq!(tag.get(&JavaString::from(keys::PULSE)), Some(&Tag::Int(2)));
    assert_eq!(
        tag.get(&JavaString::from(keys::STOCK_CONTROL)),
        Some(&Tag::Byte(1))
    );

    let mut read = FormulaicAssemblicator::new();
    crate::assemblicator::read_additional(&mut read, &tag);
    assert!(read.auto_mode());
    assert_eq!(read.operating_ticks(), 17);
    assert!(read.stock_control());
}

/// A crafting lookup for the assembler's own tests: nothing matches.
struct Nothing;

impl CraftingLookup for Nothing {
    fn match_grid(
        &self,
        _host: &dyn mod_api::Host,
        _slots: &[Option<ItemStack>; GRID_SLOTS],
    ) -> Option<RecipeMatch> {
        None
    }
}

/// The formula lifecycle: no formula slot means no formula, and a grid without a recipe is not a
/// recipe (`checkFormula` / `recalculateRecipe`).
#[test]
fn an_empty_formula_slot_leaves_no_formula() {
    let mut assembler = FormulaicAssemblicator::new();
    let mut host = FakeHost::new();
    let formula_slot = mekanism_inventory::BasicInventorySlot::at(None, 6, 26);
    assembler.check_formula(&mut host, &Nothing, &formula_slot);
    assert!(assembler.formula().is_empty());
    assert!(!assembler.has_valid_formula());
    // A grid the fake lookup never matches is not a recipe either.
    assembler.recalculate_recipe(&host, &Nothing, &[const { None }; GRID_SLOTS]);
    assert!(!assembler.has_recipe());
    assert!(assembler.last_output().is_none());
}

// --- the menus' tracked values (`mekanism_tile::menu_data`, wiring round 7) ---------------------

/// The miner's tile over its declared block type, as `driver`'s tests build it: a plain energy
/// attribute, because the block type's conversion lives in `mekanism-machines`, above this crate.
fn miner_tile() -> MinerTile {
    let block = mekanism_blocks::content::blocktype::block_type("mekanism:digital_miner")
        .expect("the miner's block type");
    MinerTile::new(
        block,
        EnergyAttribute::constant(1000, 10),
        std::sync::Arc::new(crate::test_support::NoConversions),
    )
    .expect("the miner's buffer")
}

/// One broadcast applied to a client's slot vector, which keeps what it had and overwrites only
/// the slots the broadcast carried (`AbstractContainerMenu.setData`).
fn apply_slots(slots: &[i32], update: &SyncUpdate) -> Vec<i32> {
    let mut slots = slots.to_vec();
    for value in &update.data {
        slots[value.slot as usize] = value.value;
    }
    slots
}

/// A client reading `slots`, as `MenuData::get` gives one.
fn slot_source(slots: Vec<i32>) -> SlotSource {
    std::sync::Arc::new(move |slot: usize| slots.get(slot).copied())
}

/// The miner's tile in a shared handle, as the block entity's attachment holds one: a value behind
/// a lock, so a test mutates it between broadcasts without holding the guard while the list reads.
fn shared_tile() -> std::sync::Arc<std::sync::Mutex<MinerTile>> {
    std::sync::Arc::new(std::sync::Mutex::new(miner_tile()))
}

/// The tile, for one edit: the guard is dropped before the list reads it
/// (`docs/briefs/wiring-8.md`, rule 7: the lock is not reentrant).
fn lock(
    tile: &std::sync::Arc<std::sync::Mutex<MinerTile>>,
) -> std::sync::MutexGuard<'_, MinerTile> {
    tile.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// Attaches `tile` as the list's reader, exactly as `MachinePart::store_menu_values` does: a weak
/// handle, so the menu's list does not keep the machine alive. The one reader answers both a
/// scalar and a payload's bytes (`MenuValue`, W45).
fn attach(list: &mut TrackedList, tile: &std::sync::Arc<std::sync::Mutex<MinerTile>>) {
    let weak = std::sync::Arc::downgrade(tile);
    list.attach(std::sync::Arc::new(move |name: &str| {
        let tile = weak.upgrade()?;
        let tile = tile.lock().unwrap_or_else(|poison| poison.into_inner());
        tile.menu_value(name)
            .map(MenuValue::Scalar)
            .or_else(|| tile.menu_payload(name).map(MenuValue::Payload))
    }));
}

/// The miner's menu values are Java's, in Java's order, at the widths this port's data slots have
/// (`docs/gaps/port-w22.md`: an `int` and a `bool` one slot, a `long` and a `double` two).
///
/// `TileEntityMekanism.addContainerTrackers` (`TileEntityMekanism.java:925-968`) is the base list
/// — the redstone set, the energy container (capacity, per-tick rate and amount, the pair because
/// the miner supports upgrades) and `getActive` — and then `TileEntityDigitalMiner`'s own:
/// `addConfigContainerTrackers`' radius, min Y, max Y, inverse and inverse-requires-replacement
/// (`TileEntityDigitalMiner.java:1269-1276`) and the eight after it (`:1252-1267`: eject, pull,
/// running, silk touch, xp containment, the searcher's state, `toMine`, the overflow flag).
/// `data_slots` is the list's width (`TrackedList::next_slot()`).
#[test]
fn the_miners_menu_values_are_javas_in_order() {
    let plan = miner_tile().menu_plan();
    // Redstone: `controlType`, `isPowered`, `wasPowered`.
    assert_eq!(
        plan.redstone.map(|r| (r.mode, r.powered, r.was_powered)),
        Some((0, 1, 2))
    );
    // Energy: `getCapacityAsLong` (a `long`, two slots), `getEnergyPerTick`, `amountAsLong`.
    assert_eq!(
        plan.energy.map(|e| (e.capacity, e.per_tick, e.amount)),
        Some((Some(3), Some(5), 6))
    );
    assert_eq!(plan.active, Some(8), "`getActive` closes the base list");

    let slots: Vec<(&str, i32, usize)> = plan
        .extras
        .iter()
        .map(|extra| (extra.name, extra.slot, extra.width))
        .collect();
    assert_eq!(
        slots,
        [
            ("radius", 9, 1),
            ("min_y", 10, 1),
            ("max_y", 11, 1),
            ("inverse", 12, 1),
            ("inverse_requires_replacement", 13, 1),
            ("auto_eject", 14, 1),
            ("auto_pull", 15, 1),
            ("running", 16, 1),
            ("silk_touch", 17, 1),
            ("xp_containment", 18, 1),
            ("search_state", 19, 1),
            ("to_mine", 20, 1),
            ("overflow", 21, 1),
        ]
    );
    assert_eq!(
        plan.width(),
        22,
        "the miner's menu file declares 22 data slots"
    );
    // `docs/gaps/port-w22.md`'s 24 Java properties, less one per value that does not travel — the
    // security mode, `lastEnergyReceived`, the inverse replacement target and the filter list — and
    // less the missing stack, plus one slot for each `long` the data slots spell out (Java's one
    // property each for the capacity and the amount), plus `getActive`:
    // 24 - 5 + 2 + 1 = 22.
    assert_eq!(3 + 5 + 1 + 5 + 8, plan.width());
}

/// The miner's values survive the trip: the server tracks them, `take_all` spells them out as data
/// slots, and a client decodes the same numbers Java's screen reads.
///
/// The list carries the machine's reader, as `MachinePart::store_menu_values` attaches one
/// (W41's seam): that is what makes the second broadcast — after the miner's own field moved —
/// report the moved value.
#[test]
fn the_miners_values_round_trip_through_the_client_decode() {
    let tile = shared_tile();
    {
        let mut tile = lock(&tile);
        tile.miner_mut().set_radius(5, false, None);
        tile.miner_mut().set_min_y(-20);
        tile.miner_mut().set_max_y(40);
        tile.miner_mut().set_silk_touch(true);
        tile.miner_mut().toggle_auto_eject();
        tile.miner_mut().toggle_inverse();
    }

    let plan = lock(&tile).menu_plan();
    let mut list = TrackedList::new();
    attach(&mut list, &tile);
    lock(&tile).track_container(&mut list);
    assert_eq!(
        list.next_slot(),
        plan.width(),
        "the list the server tracks is the plan's width"
    );

    let zeros = vec![0; plan.width() as usize];
    let slots = apply_slots(&zeros, &list.take_all());
    let values = MenuValues::new(plan.clone(), slot_source(slots));
    // Java's own reads: the box, the flags and the buffer's per-tick cost.
    assert_eq!(values.i32_at("radius"), 5);
    assert_eq!(values.i32_at("min_y"), -20);
    assert_eq!(values.i32_at("max_y"), 40);
    assert!(values.bool_at("silk_touch"));
    assert!(values.bool_at("auto_eject"));
    assert!(!values.bool_at("auto_pull"));
    assert!(values.bool_at("inverse"));
    assert!(!values.bool_at("inverse_requires_replacement"));
    assert!(!values.bool_at("running"));
    assert_eq!(values.i32_at("to_mine"), 0);
    let search = values.i32_at("search_state");
    assert_eq!(SearchState::by_ordinal(search), SearchState::Idle);
    // The base list: `AttributeEnergy`'s 1000 per tick over ten ticks is the buffer's 10,000.
    assert_eq!(values.energy_capacity(), 10_000);
    assert_eq!(values.energy_per_tick(), 1000);
    assert!(!values.active(), "a fresh miner is not running");

    // A value that moves on the server reaches the client in the next broadcast, alone: the
    // tracked getter asks the machine (`SyncableBoolean.create(this::getSilkTouch, …)`).
    lock(&tile).miner_mut().toggle_silk_touch();
    let update = list.take_dirty();
    assert_eq!(
        update.data,
        vec![mekanism_tile::menu_data::DataSlotUpdate {
            slot: plan.extra("silk_touch").expect("silk touch").slot,
            value: 0,
        },],
        "only silk touch moved"
    );
}

/// A client reading `slots` and the payloads a broadcast carried, as `MenuData` and the opening's
/// `MenuPayloads` give one.
fn payload_source(payloads: Vec<(i32, Vec<u8>)>) -> mekanism_tile::menu_data::PayloadSource {
    std::sync::Arc::new(move |property: i32| {
        payloads
            .iter()
            .find(|(index, _)| *index == property)
            .map(|(_, bytes)| bytes.clone())
    })
}

/// The miner's three payload values take property indices after its own twenty entries, in Java's
/// order (`MINER_PAYLOADS`), and take no data slot: a later value appended after them keeps its
/// index.
///
/// `TileEntityDigitalMiner.addContainerTrackers` tracks the inverse replacement target inside
/// `addConfigContainerTrackers` (`TileEntityDigitalMiner.java:1274`), the missing stack after
/// `toMine` (`:1262`) and the filter list after the inverse target (`:1275`); a payload is a
/// property index in the same list as the data slots (`docs/briefs/wiring-8.md`, rule 3).
#[test]
fn the_miners_payloads_take_property_indices_after_its_data_slots() {
    let plan = miner_tile().menu_plan();
    assert_eq!(
        plan.payloads
            .iter()
            .map(|slot| (slot.name, slot.property))
            .collect::<Vec<_>>(),
        [
            (Some("inverse_target"), 20),
            (Some("missing_stack"), 21),
            (Some("filters"), 22),
        ],
        "the payloads follow the base list's seven entries and the miner's thirteen"
    );
    assert_eq!(
        plan.next_property(),
        23,
        "twenty entries, then three payloads: 23 property indices"
    );
    assert_eq!(
        plan.width(),
        22,
        "and 22 data slots, because a payload takes none"
    );

    // Tracked on the list, the payloads sit where the plan says, and nothing else moves.
    let tile = miner_tile();
    let mut list = TrackedList::new();
    tile.track_container(&mut list);
    assert_eq!(
        list.len() as i32,
        plan.next_property(),
        "the list's entries are the plan's property indices"
    );
    assert_eq!(
        list.next_slot(),
        plan.width(),
        "and its slots are its width"
    );
}

/// The three payload values survive the trip: the miner sets two of them, `take_all` sends them as
/// `ByteArray` properties, and a client decodes the same stacks Java's two screens read.
///
/// Java: `SyncableItemStack.create(() -> missingStack, …)` (`TileEntityDigitalMiner.java:1262`),
/// `SyncableRegistryEntry.create(BuiltInRegistries.ITEM, this::getInverseReplaceTarget, …)`
/// (`:1274`) and `filterManager.addContainerTrackers(container)` (`:1275`). The port carries the
/// stacks as a count-1 `Option<ItemStack>`, because an `ItemResource` is not `Wire`
/// (`content/resource.rs`), and the filter list as its wire filters, read from the machine through
/// the list's one reader (W45), so the tile's fields are the only source.
#[test]
fn the_miners_payload_values_round_trip_through_the_client_decode() {
    let mut host = FakeHost::new();
    let stone = item(&mut host, "minecraft:stone");
    let tile = shared_tile();
    {
        let mut guard = lock(&tile);
        guard
            .miner_mut()
            .set_inverse_replace_target(Some(stone.clone()));
        guard
            .miner_mut()
            .set_missing_stack_for_test(Some(stone.clone()));
    }

    let plan = lock(&tile).menu_plan();
    let mut list = TrackedList::new();
    attach(&mut list, &tile);
    // The guard ends before the list reads the machine (rule 7 of round 8: list then machine, and
    // `std::sync::Mutex` is not reentrant).
    lock(&tile).track_container(&mut list);
    let all = list.take_all();
    assert_eq!(
        all.payloads.len(),
        3,
        "the first send carries every payload value (`sendAllDataToRemote`)"
    );
    let zeros = vec![0; plan.width() as usize];
    let slots = apply_slots(&zeros, &all);
    let values = MenuValues::with_payloads(
        plan.clone(),
        slot_source(slots),
        payload_source(all.payloads),
    );

    // `payload::<T>` answers `Option<Option<ItemStack>>`: the outer one is "no bytes arrived".
    assert_eq!(
        values.payload::<Option<ItemStack>>("inverse_target"),
        Some(Some(stone.as_stack().clone())),
        "the inverse replacement target is the item the miner leaves behind"
    );
    assert_eq!(
        values.payload::<Option<ItemStack>>("missing_stack"),
        Some(Some(stone.as_stack().clone())),
        "the missing stack is the replacement the miner could not place"
    );

    // A value that moves alone dirties only its own payload.
    lock(&tile).miner_mut().set_inverse_replace_target(None);
    let dirty = list.take_dirty();
    assert_eq!(dirty.payloads.len(), 1, "only the inverse target moved");
    assert_eq!(
        dirty.payloads[0].0,
        plan.payloads
            .iter()
            .find(|slot| slot.name == Some("inverse_target"))
            .expect("the inverse target's property")
            .property
    );
    assert!(dirty.data.is_empty(), "no data slot moved");
}

/// `MinerTile::menu_payload` answers the value's own `Wire` form, byte for byte: the bytes W42's
/// client decodes as a count-1 `Option<ItemStack>`.
///
/// Java's `SyncableItemStack` sends what its stream codec writes, so the port's payload is the
/// `Writer`-encoded value and nothing else (`docs/briefs/wiring-9.md`, rule 2).
#[test]
fn the_miners_menu_payload_is_the_wire_encoding_of_its_stack() {
    let mut host = FakeHost::new();
    let stone = item(&mut host, "minecraft:stone");
    let mut tile = miner_tile();
    tile.miner_mut()
        .set_missing_stack_for_test(Some(stone.clone()));

    let mut writer = mod_api::wire::Writer::new();
    writer.put(&Some(stone.as_stack().clone()));
    assert_eq!(
        tile.menu_payload("missing_stack"),
        Some(writer.into_bytes()),
        "the stack as the reader's `Wire` form"
    );

    // An empty stack is `None`, and its bytes differ from the filled one's.
    tile.miner_mut().set_missing_stack_for_test(None);
    let mut writer = mod_api::wire::Writer::new();
    writer.put(&None::<ItemStack>);
    let empty = writer.into_bytes();
    assert_eq!(tile.menu_payload("missing_stack"), Some(empty));
    assert_eq!(
        tile.menu_payload("radius"),
        None,
        "a scalar's name is not a payload"
    );
}

/// Java's `start(ServerLevel)` builds the region cache and starts the searcher **only** from
/// `State.IDLE`, and sets `running = true` either way (`TileEntityDigitalMiner.java:778-790`): a
/// second start while the search walks the box keeps everything it found.
#[test]
fn a_second_start_keeps_the_search_it_found() {
    let host = FakeHost::new();
    let level = host.level.level();
    let filters = FilterManager::new(FilterClass::Miner, Box::new(|| {}));
    let upgrades = |_: &str| 0;
    let mut miner = DigitalMiner::new();
    // Inverse mode on, so the search has something to look for and does not finish at once.
    miner.toggle_inverse();

    miner.start(level, [0, 60, 0], &filters, None, &upgrades);
    assert_eq!(miner.search_state(), crate::SearchState::Searching);
    assert!(miner.is_running(), "`running = true`");
    // Four blocks found in one chunk (`oresToMine`).
    let chunk = pack_chunk([0, 3]);
    for index in [5, 6, 7, 8] {
        miner.search_for_test().ores_mut().insert(chunk, index);
    }
    assert_eq!(miner.ores().count(), 4);

    miner.start(level, [0, 60, 0], &filters, None, &upgrades);
    assert_eq!(
        miner.search_state(),
        crate::SearchState::Searching,
        "the walk is still running"
    );
    assert!(miner.is_running());
    assert_eq!(
        miner.ores().count(),
        4,
        "the second start kept the found-ore index"
    );
}

/// The configuration window's five values are read out of the same vector the miner's own menu
/// uses, at the offset the base list ends at: `DigitalMinerConfigContainer` tracks
/// `tile.addConfigContainerTrackers` alone (`DigitalMinerConfigContainer.java:29-33`), and one
/// block entity has one data vector, so the window declares enough slots to reach them.
#[test]
fn the_config_windows_values_sit_after_the_base_list() {
    let mut tile = miner_tile();
    tile.miner_mut().set_radius(7, false, None);
    tile.miner_mut().set_min_y(-20);
    tile.miner_mut().set_max_y(40);
    tile.miner_mut().toggle_inverse();
    tile.miner_mut().toggle_inverse_requires_replacement();

    let plan = tile.menu_plan();
    let mut list = TrackedList::new();
    tile.track_container(&mut list);
    let zeros = vec![0; plan.width() as usize];
    let all = apply_slots(&zeros, &list.take_all());
    // The window's `data_slots` is what the engine sends it: indices `0..data_slots` of the same
    // vector (`crates/sunrise-sim/src/lan/containers.rs`, `sync_container_data`).
    let declared = (plan.extra("radius").expect("radius").slot + CONFIG_VALUES as i32) as usize;
    assert_eq!(declared, 9 + 5, "the base list and then the five");
    let window = all[..declared].to_vec();
    let values = MenuValues::new(plan, slot_source(window));
    assert_eq!(values.i32_at("radius"), 7);
    assert_eq!(values.i32_at("min_y"), -20);
    assert_eq!(values.i32_at("max_y"), 40);
    assert!(values.bool_at("inverse"));
    assert!(values.bool_at("inverse_requires_replacement"));
}

// --- the formulaic assembler's tile (wiring round 8, W43) ---------------------------------------

/// The assembler's tile over its declared block type, with a plain energy attribute (1000 per tick
/// over ten ticks) as `driver`'s tests build the miner's: the block type's conversion lives in
/// `mekanism-machines`, above this crate.
fn assembler_tile() -> AssemblicatorTile {
    let block = mekanism_blocks::content::blocktype::block_type("mekanism:formulaic_assemblicator")
        .expect("the assembler's block type");
    AssemblicatorTile::new(
        block,
        EnergyAttribute::constant(1000, 10),
        std::sync::Arc::new(NoConversions),
    )
    .expect("the assembler's buffer")
}

/// The assembler's tile in a shared handle, as the block entity's attachment holds one.
fn shared_assembler() -> std::sync::Arc<std::sync::Mutex<AssemblicatorTile>> {
    std::sync::Arc::new(std::sync::Mutex::new(assembler_tile()))
}

/// The tile, for one edit: the guard is dropped before the list reads it
/// (`docs/briefs/wiring-8.md`, rule 7).
fn lock_assembler(
    tile: &std::sync::Arc<std::sync::Mutex<AssemblicatorTile>>,
) -> std::sync::MutexGuard<'_, AssemblicatorTile> {
    tile.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// Attaches `tile` as the list's reader, exactly as `MachinePart::store_menu_values` does: a weak
/// handle, so the menu's list does not keep the machine alive. The one reader answers both a
/// scalar and a payload's bytes (`MenuValue`, W45).
fn attach_assembler(
    list: &mut TrackedList,
    tile: &std::sync::Arc<std::sync::Mutex<AssemblicatorTile>>,
) {
    let weak = std::sync::Arc::downgrade(tile);
    list.attach(std::sync::Arc::new(move |name: &str| {
        let tile = weak.upgrade()?;
        let tile = tile.lock().unwrap_or_else(|poison| poison.into_inner());
        tile.menu_value(name)
            .map(MenuValue::Scalar)
            .or_else(|| tile.menu_payload(name).map(MenuValue::Payload))
    }));
}

/// One of `item` as a slot's contents.
fn contents(item: &ItemResource) -> mekanism_api::resource::LargeResourceStack<ItemResource> {
    mekanism_api::resource::LargeResourceStack::of_opt(Some(item.clone()), 1)
        .expect("one item is a stack")
}

/// `item` with `component` written onto it under Mekanism's formula component key, the stack
/// `encodeFormula` leaves in the formula slot (`formulaSlot.setContents(stack.with(FORMULA_HOLDER,
/// …))`).
fn with_formula(
    host: &FakeHost,
    item: &ItemResource,
    component: &mekanism_components::FormulaComponent,
) -> ItemResource {
    let tag = mekanism_components::descriptors::FORMULA_HOLDER
        .encode(host, component)
        .expect("the formula component encodes");
    let mut patched = item.to_stack(1).expect("one formula item");
    let mut patch = Compound::new();
    patch.insert(JavaString::from("mekanism:formula"), tag);
    patched
        .apply_components(&patch)
        .expect("the formula component applies");
    ItemResource::of(&patched)
}

/// A formula over `stacks`, row-major, with the recipe the tests name.
fn formula_over(stacks: &[(usize, ItemResource)], recipe: &str) -> RecipeFormula {
    let mut grid = [const { None }; GRID_SLOTS];
    for (index, item) in stacks {
        grid[*index] = Some(item.clone());
    }
    RecipeFormula::with_recipe(
        grid,
        Some(mod_api::Identifier::parse(recipe).expect("a test recipe id")),
    )
}

/// `TileEntityFormulaicAssemblicator.addContainerTrackers` (`:738-745`) is the base list — the
/// redstone set, the energy container (capacity, per-tick rate and amount, the pair because the
/// block supports upgrades) and `getActive` — and then the assembler's own: auto mode, the
/// operating ticks, the ticks required, has-recipe, stock control and `usedEnergy`, then the port's
/// two flags (`docs/gaps/port-w43.md`), then its 27 payloads.
///
/// The widths are this port's data slots (`docs/gaps/port-w22.md`: an `int` and a `bool` one slot, a
/// `long` and a `double` two) and a payload takes a property index and no data slot, so the file
/// declares 17 and the list has 42 entries.
#[test]
fn the_assemblicators_menu_values_follow_its_base_list() {
    let plan = crate::assemblicator::menu_plan();
    assert_eq!(
        plan.redstone.map(|r| (r.mode, r.powered, r.was_powered)),
        Some((0, 1, 2))
    );
    assert_eq!(
        plan.energy.map(|e| (e.capacity, e.per_tick, e.amount)),
        Some((Some(3), Some(5), 6)),
        "the block supports upgrades, so the capacity and the rate travel"
    );
    assert_eq!(plan.active, Some(8), "`getActive` closes the base list");
    let slots: Vec<(&str, i32)> = plan
        .extras
        .iter()
        .map(|extra| (extra.name, extra.slot))
        .collect();
    assert_eq!(
        slots,
        [
            ("auto_mode", 9),
            ("operating_ticks", 10),
            ("ticks_required", 11),
            ("has_recipe", 12),
            ("stock_control", 13),
            ("used_energy", 14),
            ("has_valid_formula", 15),
            ("formula_blank", 16),
        ]
    );
    assert_eq!(
        plan.width(),
        17,
        "the assembler's menu file declares 17 data slots"
    );

    // The 27 payloads are property indices after the fifteen entries, and take no data slot.
    let payloads: Vec<(Option<&str>, i32)> = plan
        .payloads
        .iter()
        .map(|slot| (slot.name, slot.property))
        .collect();
    assert_eq!(payloads.len(), 9 + 18);
    assert_eq!(payloads[0], (Some("formula_0"), 15));
    assert_eq!(payloads[8], (Some("formula_8"), 23));
    assert_eq!(payloads[9], (Some("stock_control_0"), 24));
    assert_eq!(payloads[26], (Some("stock_control_17"), 41));
    assert_eq!(
        plan.next_property(),
        42,
        "fifteen data-slot entries and 27 payloads"
    );
}

/// The tile's slots are `getInitialInventory`'s, in Java's order and at Java's positions
/// (`TileEntityFormulaicAssemblicator.java:152-202`): the formula slot at (6, 26), the eighteen
/// input slots at (8 + 18·x, 98 + 18·y), the 3×3 grid at (26 + 18·x, 17 + 18·y), the six output
/// slots at (116 + 18·x, 17 + 18·y) and the charging slot at (152, 76).
#[test]
fn the_assemblers_tile_lays_its_slots_out_as_java_does() {
    let tile = assembler_tile();
    let menu = AssemblicatorMenu {
        formula_slot: std::sync::Arc::clone(tile.formula_slot()),
        input_slots: tile.input_slots().to_vec(),
        grid: tile.grid().to_vec(),
        output_slots: tile.output_slots().to_vec(),
        energy_slot: tile.energy_slot().base().clone(),
        upgrade_slots: None,
        players: PlayersUsing::new(),
    };
    let slots = menu.menu_slots();
    assert_eq!(slots.len(), 1 + 18 + 9 + 6 + 1);
    let position = |slot: &std::sync::Arc<mekanism_inventory::BasicInventorySlot>| {
        (slot.gui_x(), slot.gui_y())
    };
    assert_eq!(position(&slots[0]), (6, 26), "the formula slot");
    assert_eq!(position(&slots[1]), (8, 98), "the first input slot");
    assert_eq!(position(&slots[9]), (152, 98), "the ninth input slot");
    assert_eq!(position(&slots[10]), (8, 116), "the second input row");
    assert_eq!(position(&slots[18]), (152, 116), "the last input slot");
    assert_eq!(position(&slots[19]), (26, 17), "the grid's first slot");
    assert_eq!(position(&slots[27]), (62, 53), "the grid's last slot");
    assert_eq!(position(&slots[28]), (116, 17), "the first output slot");
    assert_eq!(position(&slots[33]), (134, 53), "the last output slot");
    assert_eq!(position(&slots[34]), (152, 76), "the charging slot");

    // The menu shows the tile's slots plus the player's inventory: 35 and 36 without the two
    // upgrade slots the container type adds (`MekanismTileContainer.addSlots`).
    let built = menu.build();
    assert_eq!(built.layout().slots().len(), 35 + 36);
}

/// The assembler's own scalars are read through W41's seam: `menu_value` answers the machine's
/// getters by the name the menu tracks them under, `formula_blank` reads the memoised component
/// answer, and nothing answers a payload's name or a name the machine does not track.
#[test]
fn the_assemblers_menu_value_answers_its_own_getters() {
    let mut host = FakeHost::new();
    let planks = item(&mut host, "minecraft:oak_planks");
    let mut tile = assembler_tile();
    tile.assembler_mut().set_auto_mode_for_test(true);
    tile.assembler_mut().set_operating_ticks_for_test(7);
    tile.assembler_mut().set_stock_control_for_test(true);
    tile.assembler_mut()
        .set_formula_for_test(formula_over(&[(4, planks)], "minecraft:torch"));

    assert_eq!(tile.menu_value("auto_mode"), Some(MenuScalar::Bool(true)));
    assert_eq!(tile.menu_value("operating_ticks"), Some(MenuScalar::Int(7)));
    assert_eq!(
        tile.menu_value("ticks_required"),
        Some(MenuScalar::Int(BASE_TICKS_REQUIRED))
    );
    assert_eq!(tile.menu_value("has_recipe"), Some(MenuScalar::Bool(false)));
    assert_eq!(
        tile.menu_value("stock_control"),
        Some(MenuScalar::Bool(true))
    );
    assert_eq!(
        tile.menu_value("used_energy"),
        Some(MenuScalar::Bool(false))
    );
    assert_eq!(
        tile.menu_value("has_valid_formula"),
        Some(MenuScalar::Bool(true))
    );
    // A name the assembler does not track, and the memoised blank read before any refresh.
    assert_eq!(tile.menu_value("nonsense"), None);
    assert_eq!(
        tile.menu_value("formula_blank"),
        Some(MenuScalar::Bool(false)),
        "the formula slot holds no formula item yet"
    );
    assert_eq!(tile.menu_value("formula_0"), None);
    // The layout does not depend on a reader: the plan is still the menu file's 17 slots.
    assert_eq!(tile.menu_plan().width(), 17);
}

/// The assembler's values survive the trip: the server tracks them, `take_all` spells them out as
/// data slots and payloads, and a client decodes the same numbers Java's screen reads.
///
/// The two payload lists are `SyncableItemStack.create(() -> formula.getInputStack(i), …)` and
/// `SyncableResource.createItem(() -> stockControlMap[i], …)`
/// (`TileEntityFormulaicAssemblicator.java:746-754`); a formula stack with a component survives the
/// trip, which is why the payload is an `ItemStack` and not an item id.
#[test]
fn the_assemblers_values_round_trip_through_the_client_decode() {
    let mut host = FakeHost::new();
    let planks = item(&mut host, "minecraft:oak_planks");
    let stick = item(&mut host, "minecraft:stick");
    // A formula stack the payload must carry whole: planks with a component patch.
    let mut planks_with_component = planks.to_stack(1).expect("one plank");
    crate::miner::with_silk_touch(&mut planks_with_component).unwrap();
    let planks_resource = ItemResource::of(&planks_with_component);

    let tile = shared_assembler();
    {
        let mut tile = lock_assembler(&tile);
        tile.assembler_mut().set_formula_for_test(formula_over(
            &[(0, planks_resource.clone()), (4, stick.clone())],
            "minecraft:torch",
        ));
        tile.assembler_mut().set_auto_mode_for_test(true);
        tile.assembler_mut().set_operating_ticks_for_test(7);
        tile.assembler_mut().set_stock_control_for_test(true);
        // `buildStockControlMap`: two input slots per ingredient occurrence.
        tile.assembler_mut().build_stock_control_map();
    }

    let plan = lock_assembler(&tile).menu_plan();
    let mut list = TrackedList::new();
    attach_assembler(&mut list, &tile);
    // The guard ends before the list reads the machine (rule 7 of round 8: list then machine, and
    // `std::sync::Mutex` is not reentrant).
    lock_assembler(&tile).track_container(&mut list);
    assert_eq!(
        list.next_slot(),
        plan.width(),
        "the list the server tracks is the plan's width"
    );
    assert_eq!(
        list.len() as i32,
        plan.next_property(),
        "and its entries are the plan's property indices"
    );

    let zeros = vec![0; plan.width() as usize];
    let all = list.take_all();
    let slots = apply_slots(&zeros, &all);
    let values = MenuValues::with_payloads(
        plan.clone(),
        slot_source(slots),
        payload_source(all.payloads),
    );

    // Java's own reads: the mode, the progress pair, the flags and the buffer.
    assert!(values.bool_at("auto_mode"));
    assert_eq!(values.i32_at("operating_ticks"), 7);
    assert_eq!(values.i32_at("ticks_required"), BASE_TICKS_REQUIRED);
    assert!(!values.bool_at("has_recipe"));
    assert!(values.bool_at("stock_control"));
    assert!(!values.bool_at("used_energy"));
    assert!(values.bool_at("has_valid_formula"));
    assert!(
        !values.bool_at("formula_blank"),
        "no formula item in the slot, so the memoised read is false"
    );
    assert_eq!(values.energy_capacity(), 10_000);
    assert_eq!(values.energy_per_tick(), 1000);
    assert!(
        !values.active(),
        "the assembler never asks for the active state"
    );

    // The nine formula stacks, whole: the component comes back with the stack.
    assert_eq!(
        values.payload::<Option<ItemStack>>("formula_0"),
        Some(Some(planks_with_component.clone()))
    );
    assert_eq!(
        values.payload::<Option<ItemStack>>("formula_4"),
        Some(Some(stick.as_stack().clone()))
    );
    assert_eq!(
        values.payload::<Option<ItemStack>>("formula_1"),
        Some(None),
        "an empty grid slot is an empty stack"
    );
    // The eighteen stock-control entries: two slots per ingredient occurrence.
    assert_eq!(
        values.payload::<Option<ItemStack>>("stock_control_0"),
        Some(Some(planks_resource.as_stack().clone()))
    );
    assert_eq!(
        values.payload::<Option<ItemStack>>("stock_control_1"),
        Some(Some(planks_resource.as_stack().clone()))
    );
    assert_eq!(
        values.payload::<Option<ItemStack>>("stock_control_2"),
        Some(Some(stick.as_stack().clone())),
        "the stick's first of two"
    );
    assert_eq!(
        values.payload::<Option<ItemStack>>("stock_control_17"),
        Some(None),
        "the rest of the map is uncontrolled"
    );

    // The bytes are the value's own `Wire` form (`docs/briefs/wiring-9.md`, rule 2), and a name
    // that is a scalar's is not a payload.
    let mut writer = mod_api::wire::Writer::new();
    writer.put(&Some(planks_with_component.clone()));
    assert_eq!(
        lock_assembler(&tile).menu_payload("formula_0"),
        Some(writer.into_bytes())
    );
    assert_eq!(lock_assembler(&tile).menu_payload("stock_control_18"), None);
    assert_eq!(lock_assembler(&tile).menu_payload("auto_mode"), None);

    // A value that moves alone dirties only its own entry: the scalars and the payloads read the
    // machine through the seam.
    lock_assembler(&tile)
        .assembler_mut()
        .set_operating_ticks_for_test(19);
    let dirty = list.take_dirty();
    assert_eq!(
        dirty.data,
        vec![mekanism_tile::menu_data::DataSlotUpdate {
            slot: plan.extra("operating_ticks").expect("operating ticks").slot,
            value: 19,
        }],
        "only the operating ticks moved"
    );
    assert!(dirty.payloads.is_empty(), "no payload moved");
}

/// A payload that moves alone dirties only itself: the formula grid slot changing is a machine
/// write, and the payload's getter reads the machine every broadcast, so `take_dirty` reports the
/// one payload.
#[test]
fn a_changed_formula_stack_dirties_its_own_payload() {
    let mut host = FakeHost::new();
    let planks = item(&mut host, "minecraft:oak_planks");
    let stick = item(&mut host, "minecraft:stick");
    let tile = shared_assembler();
    lock_assembler(&tile)
        .assembler_mut()
        .set_formula_for_test(formula_over(&[(0, planks)], "minecraft:torch"));

    let plan = lock_assembler(&tile).menu_plan();
    let mut list = TrackedList::new();
    attach_assembler(&mut list, &tile);
    // The guard ends before the list reads the machine (the lock is not reentrant).
    lock_assembler(&tile).track_container(&mut list);
    let _ = list.take_all();

    lock_assembler(&tile)
        .assembler_mut()
        .set_formula_for_test(formula_over(&[(0, stick)], "minecraft:torch"));
    let dirty = list.take_dirty();
    assert_eq!(dirty.payloads.len(), 1, "only the formula slot moved");
    assert_eq!(
        dirty.payloads[0].0,
        plan.payloads
            .iter()
            .find(|slot| slot.name == Some("formula_0"))
            .expect("the first formula stack's property")
            .property
    );
    assert!(dirty.data.is_empty(), "no data slot moved");
}

/// The formula slot takes a crafting formula and nothing else (`FORMULA_SLOT_VALIDATOR`).
#[test]
fn the_formula_slot_takes_only_formula_items() {
    let mut host = FakeHost::new();
    let stone = item(&mut host, "minecraft:stone");
    let formula = item(&mut host, "mekanism:crafting_formula");

    let mut tile = assembler_tile();
    assert!(
        !tile.formula_slot().is_valid_for_insertion(
            &host,
            &stone,
            mekanism_api::AutomationType::Internal
        ),
        "a stone is not a formula"
    );
    assert!(
        tile.formula_slot().is_valid_for_insertion(
            &host,
            &formula,
            mekanism_api::AutomationType::Internal
        ),
        "a blank formula item is"
    );

    // A formula item in the slot: the blank read is the encode button's own.
    tile.formula_slot()
        .set_contents(contents(&formula), None)
        .expect("the formula slot takes a formula item");
    tile.refresh_view(&host);
    assert!(
        tile.menu_value("formula_blank") == Some(MenuScalar::Bool(true)),
        "a formula item with no component is what the encode button waits for"
    );
}

/// `formula_blank` by name: Java's screen asks whether the formula item's component is empty
/// (`GuiFormulaicAssemblicator.java:58-64`: `getOrDefault(FORMULA_HOLDER, FormulaComponent.EMPTY)
/// .isEmpty()`), so a blank item answers `true` and a written one `false` — and moving the flag
/// onto the machine's seam leaves the plan's layout alone.
#[test]
fn the_formula_slot_answers_blank_by_name() {
    let mut host = FakeHost::new();
    let stone = item(&mut host, "minecraft:stone");
    let formula = item(&mut host, "mekanism:crafting_formula");

    let mut tile = assembler_tile();
    // No formula item: Java returns false for an empty slot.
    tile.refresh_view(&host);
    assert_eq!(
        tile.menu_value("formula_blank"),
        Some(MenuScalar::Bool(false))
    );

    tile.formula_slot()
        .set_contents(contents(&formula), None)
        .expect("the formula slot takes a formula item");
    tile.refresh_view(&host);
    assert_eq!(
        tile.menu_value("formula_blank"),
        Some(MenuScalar::Bool(true)),
        "a formula item with no component"
    );

    // A written formula: the component names an ingredient, so it is not empty.
    let mut inventory = [const { None }; GRID_SLOTS];
    inventory[0] = Some(stone.clone());
    let written = mekanism_components::FormulaComponent::new(inventory, false);
    let written_item = with_formula(&host, &formula, &written);
    tile.formula_slot()
        .set_contents(contents(&written_item), None)
        .expect("the formula slot takes a written formula item");
    tile.refresh_view(&host);
    assert_eq!(
        tile.menu_value("formula_blank"),
        Some(MenuScalar::Bool(false)),
        "the component holds the grid's recipe"
    );

    // The tracked value takes the same name, and the layout is still the menu file's: 17 data
    // slots and 42 property indices, as `the_assemblicators_menu_values_follow_its_base_list`
    // asserts.
    let plan = tile.menu_plan();
    assert_eq!(plan.width(), 17);
    assert_eq!(plan.next_property(), 42);
    assert_eq!(plan.extra("formula_blank").expect("formula blank").slot, 16);
}

/// Java's `listenAndRecheckRecipe` (`TileEntityFormulaicAssemblicator.java:160-164`) calls
/// `recalculateRecipe` the moment the formula slot or a grid slot changes. The port's slots are
/// built before the tile exists, so the listener sets a flag and the tick re-matches: a grid write
/// between two ticks is matched by the following tick.
#[test]
fn a_grid_write_rechecks_the_recipe_on_the_next_tick() {
    let mut host = FakeHost::new();
    let level = host.level.level();
    let state = host.block_state([0, 64, 0]).expect("a block state");
    let stick = item(&mut host, "minecraft:stick");
    let mut tile = assembler_tile();
    tile.use_no_recipes_for_test();
    // The first tick matches (the flags start at `FLAG_RECHECK`), so the one below is the grid
    // write's.
    tile.tick(&mut host, level, [0, 64, 0], state);

    // A machine that matched something before (`lastOutputStack`), with nothing else happening:
    // only the grid slot's listener can clear it.
    tile.assembler_mut()
        .set_last_output_for_test(Some(stick.as_stack().clone()));
    tile.grid()[0]
        .set_contents(contents(&stick), None)
        .expect("the grid takes a stick");
    tile.tick(&mut host, level, [0, 64, 0], state);
    assert!(
        tile.assembler().last_output().is_none(),
        "the tick re-matched because the grid slot's listener fired"
    );
    assert!(!tile.assembler().has_recipe());
}

/// Java's `inputSlotChanged` (`TileEntityFormulaicAssemblicator.java:151-158`) sets
/// `needsOrganize = stockControl` and `canTryToMove = true`, so an item that arrives after a tick
/// gave up moving is tried again. The port's slot sets a flag and the tick applies it.
#[test]
fn an_input_slot_write_lets_the_grid_take_an_item_again() {
    let mut host = FakeHost::new();
    let level = host.level.level();
    let state = host.block_state([0, 64, 0]).expect("a block state");
    let planks = item(&mut host, "minecraft:oak_planks");
    let formula = item(&mut host, "mekanism:crafting_formula");

    let mut tile = assembler_tile();
    tile.use_no_recipes_for_test();
    // A blank formula item: the tick reads the slot (`checkFormula`) and finds no formula, then the
    // test puts the formula a real level's match would have built in its place.
    tile.formula_slot()
        .set_contents(contents(&formula), None)
        .expect("the formula slot takes a formula item");
    tile.tick(&mut host, level, [0, 64, 0], state);

    // The formula the grid matched, which a fake host's empty recipe table cannot produce: the
    // slot did not change, so `checkFormula` keeps this formula.
    tile.assembler_mut()
        .set_formula_for_test(formula_over(&[(0, planks.clone())], "minecraft:torch"));
    tile.assembler_mut().set_auto_mode_for_test(true);

    // A tick with nothing in the input slots gives up moving (`canTryToMove = false`).
    tile.tick(&mut host, level, [0, 64, 0], state);
    assert!(tile.grid()[0].is_empty(), "no input to move yet");

    // The input slot's own listener is what lets the grid take an item again.
    tile.input_slots()[0]
        .set_contents(contents(&planks), None)
        .expect("the input slot takes planks");
    tile.tick(&mut host, level, [0, 64, 0], state);
    assert_eq!(
        tile.grid()[0].resource().map(|item| item.item()),
        Some(planks.item()),
        "the input change let `moveItemsToGrid` try again"
    );
}

/// The eight GUI arms are the assembler's own (`PacketGuiInteract`'s `ENCODE_FORMULA` through
/// `FILL_GRID`, and `IHasMode`'s two), and each changes the machine where Java's does: stock
/// control toggles, the mode steps, and `FILL_GRID` stocks the grid from the formula's ingredients.
#[test]
fn the_assemblers_gui_arms_change_their_values() {
    let mut host = FakeHost::new();
    let level = host.level.level();
    let planks = item(&mut host, "minecraft:oak_planks");
    let mut tile = assembler_tile();
    // The arms read the machine's level, which the tile learns from its tick, and match the grid
    // through it: a fake host answers no recipe table yet (`docs/gaps/port-w43.md`,
    // Sunrise #7746 / PR #7764), so the tile asks `NoRecipes`.
    tile.set_place_for_test(level, [0, 64, 0]);
    tile.use_no_recipes_for_test();

    // `STOCK_CONTROL_BUTTON` (`toggleStockControl`): needs a formula, then flips the flag.
    tile.assembler_mut()
        .set_formula_for_test(formula_over(&[(0, planks.clone())], "minecraft:torch"));
    assert_eq!(
        tile.consume(&mut host, ordinal::STOCK_CONTROL_BUTTON, 0),
        InteractionOutcome::Handled
    );
    assert!(tile.assembler().stock_control());

    // `NEXT_MODE`/`PREVIOUS_MODE` (`nextMode`/`previousMode`): two modes, one flip.
    assert!(!tile.assembler().auto_mode());
    assert_eq!(
        tile.consume(&mut host, ordinal::NEXT_MODE, 0),
        InteractionOutcome::Handled
    );
    assert!(tile.assembler().auto_mode(), "auto mode turns on");
    assert_eq!(
        tile.consume(&mut host, ordinal::PREVIOUS_MODE, 0),
        InteractionOutcome::Handled
    );
    assert!(!tile.assembler().auto_mode(), "and off again");

    // `FILL_GRID` (`fillGrid`): a stocked ingredient moves into the grid slot the formula wants.
    tile.input_slots()[0]
        .set_contents(contents(&planks), None)
        .expect("the input slot takes planks");
    assert_eq!(
        tile.consume(&mut host, ordinal::FILL_GRID, 0),
        InteractionOutcome::Handled
    );
    assert_eq!(
        tile.grid()[0].resource().map(|item| item.item()),
        Some(planks.item()),
        "the formula's first ingredient is in the grid"
    );

    // `EMPTY_GRID` (`emptyGrid`): with a formula it does nothing, as Java's does.
    assert_eq!(
        tile.consume(&mut host, ordinal::EMPTY_GRID, 0),
        InteractionOutcome::Handled
    );
    assert!(
        !tile.grid()[0].is_empty(),
        "the formula still wants it there"
    );

    // `ENCODE_FORMULA`, `CRAFT_SINGLE` and `CRAFT_ALL` are handled, and without a recipe table to
    // match against they change nothing (`FakeHost` has none).
    for arm in [
        ordinal::ENCODE_FORMULA,
        ordinal::CRAFT_SINGLE,
        ordinal::CRAFT_ALL,
    ] {
        assert_eq!(
            tile.consume(&mut host, arm, 0),
            InteractionOutcome::Handled,
            "arm {arm}"
        );
    }
    // An arm another machine owns.
    assert_eq!(
        tile.consume(&mut host, ordinal::SET_RADIUS, 0),
        InteractionOutcome::Ignored
    );

    // An arm that arrives before the first tick has no level to read.
    let mut fresh = assembler_tile();
    assert_eq!(
        fresh.consume(&mut host, ordinal::CRAFT_SINGLE, 0),
        InteractionOutcome::Ignored
    );
}

/// A saved assembler keeps its own keys and the tile's (`saveAdditional` + `TileState`): auto mode,
/// the operating ticks, the pulse queue and stock control, under Mekanism's own keys.
#[test]
fn the_assemblers_tile_round_trips_its_saved_keys() {
    let mut host = FakeHost::new();
    let planks = item(&mut host, "minecraft:oak_planks");
    let mut tile = assembler_tile();
    tile.assembler_mut().set_auto_mode_for_test(true);
    tile.assembler_mut().set_operating_ticks_for_test(17);
    tile.assembler_mut().set_pulse_for_test(2);
    tile.assembler_mut().set_stock_control_for_test(true);
    tile.assembler_mut()
        .set_formula_for_test(formula_over(&[(0, planks)], "minecraft:torch"));
    tile.state()
        .lock()
        .set_control_type(tile.facts(), RedstoneControl::High);

    let mut tag = Compound::new();
    tile.save(&mut tag);

    let mut reloaded = assembler_tile();
    reloaded.load(&mut host, &tag);
    assert!(reloaded.assembler().auto_mode());
    assert_eq!(reloaded.assembler().operating_ticks(), 17);
    assert_eq!(
        reloaded.state().lock().redstone.control_type(),
        RedstoneControl::High,
        "`control_type` under Mekanism's own key"
    );
}

// --- the upgrade component (`TileComponentUpgrade`, wiring round 10) -----------------------------

/// An upgrade item carrying `upgrade` in `mekanism:upgrade_type` (`ItemUpgrade`'s one component,
/// `IUpgradeHelper.asStack`), which is what the component's input slot accepts.
fn upgrade_resource(host: &mut FakeHost, upgrade: &str) -> ItemResource {
    let base = item(host, "mekanism:upgrade");
    let mut stack = ItemStack::of(base.item());
    stack
        .set(
            &mekanism_components::registry::descriptors::UPGRADE_TYPE,
            mod_api::Identifier::parse(upgrade).expect("a test upgrade id"),
        )
        .expect("an upgrade stack carries its type");
    ItemResource::of(&stack)
}

/// Scripts `upgrade` under the tile's shipped support tag, so the live `Holder#is` read
/// (`TileComponentUpgrade.java:213`) answers off `TestHost`'s registry fixture.
fn script_support(host: &mut mekanism_test_host::TestHost, tag: &str, upgrade: &str) {
    host.registry_entry_tags
        .entry(mekanism_api::registries::keys::UPGRADES.to_owned())
        .or_default()
        .entry(upgrade.to_owned())
        .or_default()
        .insert(tag.to_owned());
}

/// A speed upgrade installs on the twenty-first tick and the miner's own rate follows in the same
/// tick (`TileEntityDigitalMiner.recalculateUpgrades`: `UpgradeUtils.getTicks(general
/// .minerTicksPerMine, speed, installed)`, `TileEntityDigitalMiner.java:1112-1116`).
#[test]
fn a_speed_upgrade_shortens_the_miners_mining_rate() {
    let mut fake = FakeHost::new();
    let speed = upgrade_resource(&mut fake, upgrade_ids::SPEED);
    // The install asks the live `mekanism:upgrade` tags (`TileComponentUpgrade.java:213`);
    // `digital_miner.json` lists `mekanism:speed`.
    let mut host = mekanism_test_host::TestHost::from(fake);
    script_support(
        &mut host,
        "mekanism:upgrade_support/digital_miner",
        upgrade_ids::SPEED,
    );
    let mut tile = miner_tile();
    let input = std::sync::Arc::clone(
        tile.upgrades_component()
            .expect("the miner supports upgrades")
            .input_slot()
            .base(),
    );
    input
        .set_contents(contents(&speed), None)
        .expect("the window takes the upgrade");

    // `UPGRADE_TICKS_REQUIRED` is one second: twenty ticks of waiting, the install on the
    // twenty-first.
    for _ in 0..20 {
        tile.tick_upgrades(&mut host);
    }
    assert_eq!(tile.upgrades()(upgrade_ids::SPEED), 0, "not yet installed");
    assert_eq!(tile.miner().ticks_required(), 80);
    tile.tick_upgrades(&mut host);
    assert_eq!(tile.upgrades()(upgrade_ids::SPEED), 1);
    // `getTicks(80, speed, 1)` = 80 * 10^(-1/8) = 59.99…, truncated to 59 (`clampToInt`).
    assert_eq!(tile.miner().ticks_required(), 59);
}

/// An XP-containment install reaches the menu value's read: `hasXpContainment` asks the installed
/// upgrades (`TileEntityDigitalMiner.hasXpContainment`), which the tile's `xp_containment` value
/// reads through the component (`MenuPlan::track_machine`).
#[test]
fn an_xp_containment_install_reaches_the_miners_menu_value() {
    let mut fake = FakeHost::new();
    let xp = upgrade_resource(&mut fake, upgrade_ids::XP_CONTAINMENT);
    // `digital_miner.json` lists `mekanism:xp_containment`.
    let mut host = mekanism_test_host::TestHost::from(fake);
    script_support(
        &mut host,
        "mekanism:upgrade_support/digital_miner",
        upgrade_ids::XP_CONTAINMENT,
    );
    let mut tile = miner_tile();
    let input = std::sync::Arc::clone(
        tile.upgrades_component()
            .expect("the miner supports upgrades")
            .input_slot()
            .base(),
    );
    input
        .set_contents(contents(&xp), None)
        .expect("the window takes the upgrade");
    assert_eq!(
        tile.menu_value("xp_containment"),
        Some(MenuScalar::Bool(false))
    );
    for _ in 0..21 {
        tile.tick_upgrades(&mut host);
    }
    assert_eq!(
        tile.menu_value("xp_containment"),
        Some(MenuScalar::Bool(true)),
        "the one XP containment upgrade the datapack allows"
    );
}

/// A saved miner keeps its installed upgrades under Java's child key: the `component_upgrade`
/// compound holds `upgrades`, and the miner's own `radius` sits beside it
/// (`TileComponentUpgrade.serialize`, `:231-238`; `ITileComponent.write`).
#[test]
fn a_miners_upgrades_round_trip_under_the_component_key() {
    let mut fake = FakeHost::new();
    let speed = upgrade_resource(&mut fake, upgrade_ids::SPEED);
    // `digital_miner.json` lists `mekanism:speed`.
    let mut host = mekanism_test_host::TestHost::from(fake);
    script_support(
        &mut host,
        "mekanism:upgrade_support/digital_miner",
        upgrade_ids::SPEED,
    );
    let mut tile = miner_tile();
    let input = std::sync::Arc::clone(
        tile.upgrades_component()
            .expect("the miner supports upgrades")
            .input_slot()
            .base(),
    );
    input
        .set_contents(contents(&speed), None)
        .expect("the window takes the upgrade");
    for _ in 0..21 {
        tile.tick_upgrades(&mut host);
    }

    // TileComponentUpgrade.java:257–262, IListContainerType.java:80–108. The occupied
    // output has component index 1, independent of handler slot 1.
    let output = tile
        .upgrades_component()
        .unwrap()
        .output_slot()
        .base()
        .clone();
    output.set_contents(contents(&speed), None).unwrap();
    let mut tag = Compound::new();
    tile.save_with_host(&host, &mut tag);
    let child = match tag.get(&JavaString::from(keys::COMPONENT_UPGRADE)) {
        Some(Tag::Compound(child)) => child,
        other => panic!("the component's child compound: {other:?}"),
    };
    assert!(
        child.get(&JavaString::from(keys::UPGRADES)).is_some(),
        "the installed counts are under the component's own `upgrades` key"
    );
    assert!(
        tag.get(&JavaString::from(keys::RADIUS)).is_some(),
        "the miner's own keys stay beside the component's"
    );

    let mut reloaded = miner_tile();
    reloaded.load(&mut host, &tag);
    assert_eq!(
        reloaded
            .upgrades_component()
            .unwrap()
            .output_slot()
            .base()
            .resource(),
        Some(speed)
    );
    assert_eq!(
        reloaded.upgrades()(upgrade_ids::SPEED),
        1,
        "`deserialize` reads the counts back"
    );
    // `deserialize` asks for the recalculation; the next tick applies it, as an install's does.
    reloaded.tick_upgrades(&mut host);
    assert_eq!(reloaded.miner().ticks_required(), 59);
}

/// A speed upgrade installs on the twenty-first tick and the assembler's craft time follows
/// (`TileEntityFormulaicAssemblicator.recalculateUpgrades`:
/// `UpgradeUtils.getTicks(BASE_TICKS_REQUIRED, speed, installed)`, `:724-727`).
#[test]
fn a_speed_upgrade_shortens_the_assemblers_craft_time() {
    let mut fake = FakeHost::new();
    let speed = upgrade_resource(&mut fake, upgrade_ids::SPEED);
    // The assembler declares `SIMPLE_MACHINE_UPGRADES`; `simple_machine.json` lists
    // `mekanism:speed`.
    let mut host = mekanism_test_host::TestHost::from(fake);
    script_support(
        &mut host,
        "mekanism:upgrade_support/simple_machine",
        upgrade_ids::SPEED,
    );
    let mut tile = assembler_tile();
    let input = std::sync::Arc::clone(
        tile.upgrades_component()
            .expect("the assembler supports upgrades")
            .input_slot()
            .base(),
    );
    input
        .set_contents(contents(&speed), None)
        .expect("the window takes the upgrade");
    for _ in 0..20 {
        tile.tick_upgrades(&mut host);
    }
    assert_eq!(tile.upgrades()(upgrade_ids::SPEED), 0);
    assert_eq!(
        tile.menu_value("ticks_required"),
        Some(MenuScalar::Int(BASE_TICKS_REQUIRED))
    );
    tile.tick_upgrades(&mut host);
    assert_eq!(tile.upgrades()(upgrade_ids::SPEED), 1);
    // `getTicks(40, speed, 1)` = 40 * 10^(-1/8) = 29.99…, truncated to 29.
    assert_eq!(tile.menu_value("ticks_required"), Some(MenuScalar::Int(29)));
}

/// The assembler's save carries the component's child compound too, and a load starts the machine
/// from the saved count (`TileComponentUpgrade.serialize`/`deserialize`).
#[test]
fn an_assemblers_upgrades_round_trip_under_the_component_key() {
    let mut fake = FakeHost::new();
    let speed = upgrade_resource(&mut fake, upgrade_ids::SPEED);
    // The assembler declares `SIMPLE_MACHINE_UPGRADES`; `simple_machine.json` lists
    // `mekanism:speed`.
    let mut host = mekanism_test_host::TestHost::from(fake);
    script_support(
        &mut host,
        "mekanism:upgrade_support/simple_machine",
        upgrade_ids::SPEED,
    );
    let mut tile = assembler_tile();
    let input = std::sync::Arc::clone(
        tile.upgrades_component()
            .expect("the assembler supports upgrades")
            .input_slot()
            .base(),
    );
    input
        .set_contents(contents(&speed), None)
        .expect("the window takes the upgrade");
    for _ in 0..21 {
        tile.tick_upgrades(&mut host);
    }

    // TileComponentUpgrade.java:257–262, IListContainerType.java:80–108. The occupied
    // output has component index 1, independent of handler slot 1.
    let output = tile
        .upgrades_component()
        .unwrap()
        .output_slot()
        .base()
        .clone();
    output.set_contents(contents(&speed), None).unwrap();
    let mut tag = Compound::new();
    tile.save_with_host(&host, &mut tag);
    assert!(
        tag.get(&JavaString::from(keys::COMPONENT_UPGRADE))
            .is_some(),
        "the component's child compound is written"
    );

    let mut reloaded = assembler_tile();
    reloaded.load(&mut host, &tag);
    assert_eq!(
        reloaded
            .upgrades_component()
            .unwrap()
            .output_slot()
            .base()
            .resource(),
        Some(speed)
    );
    assert_eq!(reloaded.upgrades()(upgrade_ids::SPEED), 1);
    reloaded.tick_upgrades(&mut host);
    assert_eq!(
        reloaded.menu_value("ticks_required"),
        Some(MenuScalar::Int(29))
    );
}

/// TileEntityFormulaicAssemblicator.java:439-453 transfers the entire displaced stack.
#[test]
fn filling_a_grid_returns_every_displaced_item_to_stock() {
    let mut host = FakeHost::new();
    let stick = item(&mut host, "minecraft:stick");
    let coal = item(&mut host, "minecraft:coal");
    let mut assembler = FormulaicAssemblicator::new();
    assembler.set_formula_for_test(formula_over(&[(0, coal)], "minecraft:torch"));
    let grid = [mekanism_inventory::BasicInventorySlot::at(None, 0, 0)];
    let inputs: Vec<_> = (0..4)
        .map(|_| mekanism_inventory::BasicInventorySlot::at(None, 0, 0))
        .collect();
    grid[0].set_contents_parts(Some(stick), 4, None).unwrap();
    assembler.fill_grid(&mut host, &Nothing, &grid, &inputs);
    assert!(grid[0].is_empty());
    assert_eq!(
        inputs.iter().map(|slot| slot.amount_as_int()).sum::<i32>(),
        4
    );
}
