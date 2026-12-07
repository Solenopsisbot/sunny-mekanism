// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

use super::*;
use mekanism_content::{SorterItemStackFilter, SorterModIdFilter, SorterTagFilter};
use mod_api::prelude::ItemsHost;
use mod_api::testing::FakeHost;
use mod_api::{Capability, Compound, Identifier, ItemStack, Tag, TransactionContext};
use std::cell::Cell;

const POS: [i32; 3] = [0, 64, 0];
const BACK: [i32; 3] = [-1, 64, 0];
const FRONT: [i32; 3] = [1, 64, 0];

fn setup() -> (FakeHost, SorterConnections, Sorter, ItemStack) {
    let mut host = FakeHost::new();
    let stone = Identifier::parse("minecraft:stone").unwrap();
    crate::test_items::resolve(&mut host);
    let stack = ItemStack::new(
        host.item_key(&stone)
            .expect("stone is a resolved test item"),
        4,
    )
    .unwrap();
    for at in [BACK, FRONT] {
        host.level.block_entity(at).with_items(2);
        host.level.block_entity(at).items.as_mut().unwrap().limit = 64;
    }
    host.level.block_entity(BACK).items.as_mut().unwrap().slots[0] = Some(stack.clone());
    let connections = SorterConnections::new(host.level.level(), POS, Direction::East);
    (host, connections, Sorter::new(Box::new(|| {})), stack)
}

fn slot(host: &FakeHost, at: [i32; 3], index: usize) -> Option<&ItemStack> {
    host.level.block_entity_at(at)?.items.as_ref()?.slots[index].as_ref()
}

#[test]
fn filtered_single_item_precedes_default_and_runs_every_ten_ticks() {
    // TileEntityLogisticalSorter.java:118-158, SorterFilter.java:95-101.
    let (mut host, mut connections, mut sorter, stone) = setup();
    assert_eq!(connections.back.at().side, Some(Direction::East));
    assert_eq!(connections.front().side, Some(Direction::West));
    let mut patched = stone.clone();
    let mut patch = Compound::new();
    patch.insert("minecraft:damage".into(), Tag::Int(7));
    patched.apply_components(&patch).unwrap();
    // The default scan sees this stack first because it scans from the last slot.
    host.level.block_entity(BACK).items.as_mut().unwrap().slots[1] = Some(patched);
    let filter = SorterItemStackFilter::with(
        SorterFilter::with(true, false, true, 8, 16, None),
        Some(ItemResource::of(&stone)),
        false,
    );
    assert!(
        sorter
            .lock_filters()
            .add_filter(FilterKind::SorterItemStack(filter))
    );
    sorter.single_item = true;
    sorter.auto_eject = true;
    assert!(sorter.advance(true));
    assert_eq!(
        sorter
            .transfer(&mut host, &mut connections, None)
            .unwrap()
            .moved,
        1
    );
    assert_eq!(slot(&host, BACK, 0).unwrap().count(), 3);
    assert_eq!(slot(&host, BACK, 1).unwrap().count(), 4);
    let sent = slot(&host, FRONT, 0).unwrap();
    assert_eq!(sent.count(), 1);
    assert_eq!(ItemResource::of(sent), ItemResource::of(&stone));
    for tick in 1..10 {
        assert!(!sorter.advance(true));
        assert_eq!(sorter.active(), tick < 4);
    }
    assert!(sorter.advance(true));
}

#[test]
fn strict_default_excludes_an_undersized_fuzzy_match() {
    // TileEntityLogisticalSorter.java:69-76,146-151; SorterItemStackFilter.java:test.
    let (mut host, mut connections, mut sorter, mut stone) = setup();
    let mut patch = Compound::new();
    patch.insert("minecraft:damage".into(), Tag::Int(7));
    stone.apply_components(&patch).unwrap();
    let filter = SorterItemStackFilter::with(
        SorterFilter::with(true, false, true, 5, 8, None),
        Some(ItemResource::of(&stone)),
        true,
    );
    assert!(
        sorter
            .lock_filters()
            .add_filter(FilterKind::SorterItemStack(filter))
    );
    sorter.auto_eject = true;
    assert_eq!(
        sorter
            .transfer(&mut host, &mut connections, None)
            .unwrap()
            .moved,
        0
    );
    assert_eq!(slot(&host, BACK, 0).unwrap().count(), 4);
    assert!(slot(&host, FRONT, 0).is_none());
    sorter.lock_filters().update_filter_in_place(0, |kind| {
        if let FilterKind::SorterItemStack(f) = kind {
            f.sorter.allow_default = true;
        }
    });
    assert_eq!(
        sorter
            .transfer(&mut host, &mut connections, None)
            .unwrap()
            .moved,
        4
    );
}

struct ShortExtraction {
    back: Capability<Items>,
    probed: Cell<bool>,
}

impl ResourceHandler<ItemResource> for ShortExtraction {
    fn size(&self, host: &mut dyn ServerHost) -> usize {
        self.back.size(host)
    }
    fn resource(&self, host: &mut dyn ServerHost, i: usize) -> Option<ItemResource> {
        self.back.resource(host, i)
    }
    fn amount(&self, host: &mut dyn ServerHost, i: usize) -> u64 {
        self.back.amount(host, i)
    }
    fn capacity(&self, host: &mut dyn ServerHost, i: usize, r: Option<&ItemResource>) -> u64 {
        self.back.capacity(host, i, r)
    }
    fn insert_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        i: usize,
        r: &ItemResource,
        n: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        self.back.insert_at(host, tx, i, r, n)
    }
    fn extract_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        i: usize,
        r: &ItemResource,
        n: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        let amount = if self.probed.replace(true) {
            n.saturating_sub(1)
        } else {
            n
        };
        self.back.extract_at(host, tx, i, r, amount)
    }
}

#[test]
fn short_extraction_rolls_back_the_real_destination_and_partial_source_debit() {
    // TileEntityLogisticalSorter.java:152-155 commits only if useAll extracts the full response.
    let (mut host, connections, mut sorter, _) = setup();
    let home = connections.back.at();
    let source = ShortExtraction {
        back: home
            .level
            .capability(&mut host, &ITEMS, BACK, home.side)
            .unwrap(),
        probed: Cell::new(false),
    };
    let front = home
        .level
        .capability(&mut host, &ITEMS, FRONT, connections.front().side)
        .unwrap();
    sorter.auto_eject = true;
    assert!(matches!(
        sorter.transfer_between(
            &mut host,
            POS,
            home,
            &source,
            Destination::Inventory(&front)
        ),
        Err(TransactionError::Aborted(SorterError::ExtractionRefused))
    ));
    assert_eq!(slot(&host, BACK, 0).unwrap().count(), 4);
    assert!(slot(&host, FRONT, 0).is_none());
    assert!(!sorter.active());
}

#[test]
fn round_robin_loads_a_sided_target_and_toggle_discards_it() {
    // TileEntityLogisticalSorter.java:163-172,251-265,307-322; SidedBlockPos.java:15-18.
    let (host, _, mut sorter, _) = setup();
    let mut input = Compound::new();
    let mut target = Compound::new();
    // SidedBlockPos.java:15 reads SerializationConstants.POSITION ("position", line 273).
    target.insert("position".into(), Tag::Long(-913));
    target.insert("side".into(), Tag::String("north".into()));
    input.insert("rr_target".into(), Tag::Compound(target));
    input.insert("round_robin".into(), Tag::Byte(1));
    sorter.load(&host, &input);
    assert!(sorter.round_robin());
    assert_eq!(
        sorter.round_robin_target(),
        Some(SidedBlockPos::new(-913, Direction::North))
    );
    let mut saved = Compound::new();
    sorter.save(&host, &mut saved);
    assert_eq!(
        saved.get(&"rr_target".into()),
        input.get(&"rr_target".into())
    );
    sorter.toggle_round_robin();
    sorter.save(&host, &mut saved);
    assert!(saved.get(&"rr_target".into()).is_none());
    assert_eq!(saved.get(&"round_robin".into()), Some(&Tag::Byte(0)));
}

#[test]
fn disabling_auto_mode_stops_the_unfiltered_transfer() {
    // TileEntityLogisticalSorter.java:144-148: the default ejection runs only while `autoEject`
    // is set, and `toggleAutoEject` (`:212-215`) turns it over.
    let (mut host, mut connections, mut sorter, _) = setup();
    sorter.auto_eject = true;
    assert_eq!(
        sorter
            .transfer(&mut host, &mut connections, None)
            .unwrap()
            .moved,
        4
    );
    // A fresh sorter over a full inventory, with its auto mode off.
    let (mut host, mut connections, mut sorter, _) = setup();
    sorter.auto_eject = true;
    sorter.toggle_auto_eject();
    assert!(!sorter.auto_eject);
    assert_eq!(
        sorter
            .transfer(&mut host, &mut connections, None)
            .unwrap()
            .moved,
        0
    );
    assert_eq!(slot(&host, BACK, 0).unwrap().count(), 4);
    assert!(slot(&host, FRONT, 0).is_none());
}

#[test]
fn the_first_filter_in_the_list_decides_which_stack_is_sent() {
    // TileEntityLogisticalSorter.java:133-142 walks the enabled filters in list order and stops
    // at the first that moves anything; `SortableFilterManager.moveToTop(index)` puts a filter
    // in front of the others.
    let (mut host, mut connections, mut sorter, stone) = setup();
    let dirt = Identifier::parse("minecraft:dirt").unwrap();
    let dirt = ItemStack::new(
        host.item_key(&dirt).expect("dirt is a resolved test item"),
        3,
    )
    .unwrap();
    host.level.block_entity(BACK).items.as_mut().unwrap().slots[1] = Some(dirt.clone());
    {
        let mut filters = sorter.lock_filters();
        assert!(
            filters.add_filter(FilterKind::SorterItemStack(SorterItemStackFilter::with(
                SorterFilter::with(true, false, false, 1, 1, None),
                Some(ItemResource::of(&stone)),
                false,
            )))
        );
        assert!(
            filters.add_filter(FilterKind::SorterItemStack(SorterItemStackFilter::with(
                SorterFilter::with(true, false, false, 1, 1, None),
                Some(ItemResource::of(&dirt)),
                false,
            )))
        );
    }
    sorter.single_item = true;
    assert_eq!(
        sorter
            .transfer(&mut host, &mut connections, None)
            .unwrap()
            .moved,
        1
    );
    let sent = slot(&host, FRONT, 0).unwrap();
    assert_eq!(ItemResource::of(sent), ItemResource::of(&stone));
    assert_eq!(slot(&host, BACK, 0).unwrap().count(), 3);
    assert_eq!(slot(&host, BACK, 1).unwrap().count(), 3);
    // The dirt filter goes to the top, so the next single item is dirt.
    sorter.lock_filters().move_to_top(1);
    assert_eq!(
        sorter
            .transfer(&mut host, &mut connections, None)
            .unwrap()
            .moved,
        1
    );
    assert_eq!(slot(&host, BACK, 1).unwrap().count(), 2);
    // The stone is still in the destination's first slot; the dirt went beside it.
    assert_eq!(slot(&host, FRONT, 0).unwrap().count(), 1);
    assert_eq!(slot(&host, FRONT, 1).unwrap().count(), 1);
    assert_eq!(
        ItemResource::of(slot(&host, FRONT, 1).unwrap()),
        ItemResource::of(&dirt)
    );
}

#[test]
fn a_mod_id_filter_reads_each_items_namespace_from_the_host() {
    // SorterModIDFilter.java:55-58 and Finder.modID: the item's mod id (its creator, which for
    // a vanilla item is `minecraft`) against the pattern's wildcards.
    for (pattern, moved) in [("mine*", 4), ("mek*", 0)] {
        let (mut host, mut connections, mut sorter, _) = setup();
        let mut filter = SorterModIdFilter::new();
        filter.set_mod_id(pattern);
        assert!(
            sorter
                .lock_filters()
                .add_filter(FilterKind::SorterModId(filter))
        );
        assert_eq!(
            sorter
                .transfer(&mut host, &mut connections, None)
                .unwrap()
                .moved,
            moved,
            "{pattern}"
        );
    }
}

#[test]
fn a_tag_filter_matches_the_items_tag_names_with_wildcards() {
    // SorterTagFilter.java:52 and Finder.tag: any tag name against the pattern's wildcards.
    let (_, _, _, stone) = setup();
    let item = ItemResource::of(&stone);
    let facts = |tags: &[&str]| Facts {
        item: item.item(),
        namespace: "minecraft".to_owned(),
        tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
    };
    let mut filter = SorterTagFilter::new();
    filter.set_tag_name("c:ingots_*");
    let tag = FilterKind::SorterTag(filter);
    assert!(accepts(&tag, &item, &facts(&["c:ingots", "c:ingots_iron"])));
    assert!(!accepts(
        &tag,
        &item,
        &facts(&["c:ingots", "minecraft:dirt"])
    ));
    // A mod-id pattern is matched against the item's own mod id.
    let mut filter = SorterModIdFilter::new();
    filter.set_mod_id("minecraft");
    let mod_id = FilterKind::SorterModId(filter);
    assert!(accepts(&mod_id, &item, &facts(&[])));
}
