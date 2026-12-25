// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

use super::*;

#[test]
fn player_body_resolves_to_the_online_entity() {
    let mut host = TestHost::default();
    host.fake.join(7, 70);
    let player = host.player(7).unwrap();
    let entity = host.entity(70).unwrap();
    assert_eq!(player.body(&host).unwrap().entity(), entity);
    assert_eq!(
        host.living_player(host.living(entity).unwrap()),
        Some(player)
    );
    assert_eq!(host.player_is_secondary_use_active(player), Some(false));
    host.sneaking.insert(entity, true);
    assert_eq!(host.player_is_secondary_use_active(player), Some(true));
}

#[test]
fn ticking_requires_a_loaded_chunk_and_in_bounds_position() {
    let mut host = TestHost::default();
    let level = host.fake.level.level();
    let pos = [16, 64, -1];
    assert_eq!(host.level_entity_ticking(level, pos), Some(true));
    host.unloaded_chunks.insert((level, [1, -1]));
    assert_eq!(host.level_should_tick_blocks_at(level, pos), Some(false));
    assert_eq!(host.level_entity_ticking(level, [0, 320, 0]), Some(false));
}

#[test]
fn offline_profile_lookups_return_the_seeded_account() {
    let mut host = TestHost::default();
    let account = AccountProfile {
        uuid: 37,
        name: "Alex".into(),
        properties: vec![],
    };
    host.profiles.push(account.clone());
    let profiles = host.profiles();
    assert_eq!(
        profiles.resolve_id(37),
        ProfileResolution::Done(Some(account.clone()))
    );
    assert_eq!(
        profiles.resolve_name("alex"),
        ProfileResolution::Done(Some(account))
    );
    assert_eq!(profiles.resolve_id(38), ProfileResolution::Done(None));
}

#[test]
fn fluid_placement_distinguishes_refusal_from_an_unavailable_cell() {
    mod_api::testing::with_recipe_types(&[], || {
        let mut host = TestHost::default();
        host.fake
            .registries
            .resolve_fluids(["minecraft:water", "minecraft:lava"])
            .unwrap();
        let water = host.fluid_key("minecraft:water").unwrap();
        let lava = host.fluid_key("minecraft:lava").unwrap();
        let level = host.fake.level.level();
        let pos = [8, 64, 9];
        host.fluid_placement.insert((level, pos, water), true);
        host.fluid_placement.insert((level, pos, lava), false);
        assert_eq!(level.fluid_placeable(&host, pos, water), Some(true));
        assert_eq!(level.fluid_placeable(&host, pos, lava), Some(false));
        assert_eq!(level.fluid_placeable(&host, [8, 65, 9], water), None);
    });
}

/// The scripted item tags answer what was seeded for an item or a tag and nothing for the rest
/// (`Tags::item_tags`, `Tags::items`).
#[test]
fn scripted_item_tags_answer_only_what_was_seeded() {
    use mod_api::prelude::TagsHost;

    mod_api::testing::with_recipe_types(&[], || {
        let mut host = TestHost::default();
        let ingot = Identifier::parse("minecraft:iron_ingot").expect("a valid item id");
        let stick = Identifier::parse("minecraft:stick").expect("a valid item id");
        host.fake
            .registries
            .resolve_items([ingot.clone(), stick.clone()])
            .unwrap();
        let ingot = host.fake.item_key(&ingot).unwrap();
        let stick = host.fake.item_key(&stick).unwrap();
        let tag = Identifier::parse("c:ingots/iron").expect("a valid tag id");
        let key = host.tags().key(&tag).expect("a tag key").typed();
        host.item_tags.insert(ingot, vec![tag.clone()]);
        host.tag_members.insert(key, vec![ingot]);
        assert_eq!(host.tags().item_tags(ingot), Some(vec![tag.clone()]));
        assert_eq!(host.tags().item_tags(stick), None);
        assert_eq!(host.tags().items(key), TagMembers::Members(vec![ingot]));
        let dust = Identifier::parse("c:dusts/iron").expect("a valid tag id");
        let dust = host.tags().key(&dust).expect("a tag key").typed();
        assert_eq!(host.tags().items(dust), TagMembers::Missing);
    });
}

/// A transaction of the fixture is a frame of the fake's journal: a write through the fake
/// (a chest's item capability taking items out) and one to a fixture table (a block's `active`
/// property) both land when it commits, and an abort takes both back.
#[test]
fn a_transaction_reaches_the_fake_and_an_abort_puts_both_sides_back() {
    /// Takes two of `stone` out of the chest and sets the block's `active` property.
    fn write(
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        chest: &dyn ResourceHandler<ItemResource>,
        stone: &ItemResource,
        level: LevelRef,
        block: [i32; 3],
        active: &'static str,
    ) -> Result<u32, TransactionError<Overanswered>> {
        let taken = chest.extract(host, tx, stone, 2)?;
        // The sorter's own `setActive` write (`TileEntityMekanism.java:1411`).
        level
            .set_block_property(host, block, "active", active, BlockUpdateFlags::NONE)
            .expect("the block takes the property");
        Ok(taken)
    }
    fn held(host: &TestHost, chest: [i32; 3]) -> Option<u32> {
        host.fake
            .level
            .block_entity_at(chest)
            .unwrap()
            .items
            .as_ref()
            .unwrap()
            .slots[0]
            .as_ref()
            .map(ItemStack::count)
    }
    mod_api::testing::with_recipe_types(&[], || {
        let mut host = TestHost::default();
        let stone = Identifier::parse("minecraft:stone").expect("a valid item id");
        host.fake.registries.resolve_items([stone.clone()]).unwrap();
        let stone =
            ItemResource::of(&ItemStack::new(host.fake.item_key(&stone).unwrap(), 1).unwrap());
        let chest = [0, 64, 0];
        host.fake.level.set_block(chest, "minecraft:chest");
        let items = host.fake.level.block_entity(chest).with_items(1);
        items.items.as_mut().unwrap().slots[0] = stone.to_stack(3);
        let level = host.fake.level.level();
        let block = [0, 65, 0];
        host.fake.level.set_block(block, "minecraft:chest");
        let off = host.fake.block_state(block).expect("a block state");
        let on = mod_api::__private::block_state_from_ordinal(off.block(), 1);
        host.block_states_at.insert((level, block), off);
        host.state_properties
            .insert(off, [("active".to_owned(), "false".to_owned())].into());
        host.state_properties
            .insert(on, [("active".to_owned(), "true".to_owned())].into());
        let chest = level
            .capability(&mut host, &ITEMS, chest, None)
            .expect("the chest offers its items");
        let taken = host
            .transaction(|host, tx| write(host, tx, &*chest, &stone, level, block, "true"))
            .expect("the transaction commits");
        assert_eq!(taken, 2);
        assert_eq!(held(&host, [0, 64, 0]), Some(1));
        assert_eq!(host.block_states_at[&(level, block)], on);
        /// The test's own refusal: the caller turns the transaction down after its writes.
        #[derive(Debug, PartialEq)]
        struct Refused;
        let refused = host.transaction(|host, tx| -> Result<(), Refused> {
            let taken = write(host, tx, &*chest, &stone, level, block, "false")
                .expect("the writes land before the refusal");
            assert_eq!(taken, 1, "the chest's last stone");
            Err(Refused)
        });
        assert_eq!(refused, Err(TransactionError::Aborted(Refused)));
        assert_eq!(
            held(&host, [0, 64, 0]),
            Some(1),
            "the abort gave the items back"
        );
        assert_eq!(
            host.block_states_at[&(level, block)],
            on,
            "the abort gave the block its state back"
        );
    });
}

#[test]
fn custom_criteria_triggers_award_matching_actor_only_and_refuse_builtins() {
    struct MatchColor(&'static str);
    impl CriterionTest for MatchColor {
        fn test(&mut self, criterion: &dyn CriterionContext) -> Result<bool, CriterionTestError> {
            Ok(criterion.conditions().get("color").and_then(|v| v.as_str()) == Some(self.0))
        }
    }

    let mut host = TestHost::default();
    host.fake.join(1, 10);
    host.fake.join(2, 20);
    let actor = host.player(1).unwrap();
    let bystander = host.player(2).unwrap();
    host.load_advancement_json(
        "test:painted",
        &mod_api::serde_json::json!({
            "criteria": {
                "red": { "trigger": "test:paint", "conditions": { "color": "red" } },
                "blue": { "trigger": "test:paint", "conditions": { "color": "blue" } }
            },
            "requirements": [["red"], ["blue"]]
        }),
    )
    .unwrap();

    let adv = Identifier::parse("test:painted").unwrap();
    let trigger = Identifier::parse("test:paint").unwrap();
    actor
        .trigger_criterion(&mut host, &trigger, &mut MatchColor("red"))
        .unwrap();

    let actor_progress = actor.advancement_progress(&host, &adv).unwrap();
    assert!(!actor_progress.done);
    assert_eq!(actor_progress.completed_requirements, 1);
    assert!(
        actor_progress
            .criteria
            .iter()
            .find(|c| c.name == "red")
            .unwrap()
            .obtained_at
            .is_some()
    );
    assert!(
        actor_progress
            .criteria
            .iter()
            .find(|c| c.name == "blue")
            .unwrap()
            .obtained_at
            .is_none()
    );

    let bystander_progress = bystander.advancement_progress(&host, &adv).unwrap();
    assert_eq!(bystander_progress.completed_requirements, 0);

    // Vanilla built-in triggers such as `minecraft:summoned_entity` are refused.
    let summoned = Identifier::parse("minecraft:summoned_entity").unwrap();
    assert_eq!(
        actor.trigger_criterion(&mut host, &summoned, &mut MatchColor("red")),
        Err(TriggerCriterionError::BuiltinTrigger)
    );
}

#[test]
fn fluid_type_properties_are_served_from_scripted_table() {
    use mod_api::{HostFluidStates, prelude::BlockStatesHost};

    let mut host = TestHost::default();
    host.fake
        .registries
        .resolve_fluids(["minecraft:empty", "minecraft:water"])
        .expect("resolve fluids");
    let key = host.fluid_key("minecraft:water").expect("water key");
    let props = mod_api::FluidTypeProperties {
        description_id: "block.minecraft.water".to_owned(),
        light_level: 0,
        fall_distance_modifier: 0.0,
        can_push_entity: true,
        can_swim: true,
        can_drown: true,
        can_extinguish: true,
        can_hydrate: true,
        supports_boating: true,
        explosion_resistance: 100.0,
        randomly_ticks: false,
        drip_particle: Some("minecraft:dripping_water".to_owned()),
        temperature: 300,
        density: 1000,
        viscosity: 1000,
    };
    assert_eq!(host.fluid_states().type_properties(key), None);
    host.fluid_properties.insert(key, props.clone());
    assert_eq!(host.fluid_states().type_properties(key), Some(props));
}

/// Every mutable fixture table rolls back cleanly on transaction abort and persists on commit.
#[test]
fn aborted_transaction_rolls_back_all_fixture_tables_and_commit_persists_them() {
    use mod_api::prelude::*;
    use mod_api::testing::with_mods;
    use std::sync::{Arc, OnceLock};

    #[derive(Debug, PartialEq)]
    struct Abort;

    let controller_cell: Arc<OnceLock<TicketController>> = Arc::new(OnceLock::new());
    let cell_ref = Arc::clone(&controller_cell);
    struct TicketMod(Arc<OnceLock<TicketController>>);
    #[mod_api::__subscriptions]
    impl Hooks for TicketMod {
        fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
            let _ = self.0.set(r.register_ticket_controller("test", None));
        }
    }

    let mods: mod_api::Mods = vec![ModEntry::new("mekanism", Box::new(TicketMod(cell_ref)))].into();
    mod_api::testing::with_recipe_types(&[], || {
        with_mods(mods, || {
            let mut host = TestHost::default();
            let stone_id = Identifier::parse("minecraft:stone").unwrap();
            let apple_id = Identifier::parse("minecraft:apple").unwrap();
            host.fake
                .registries
                .resolve_items([stone_id.clone(), apple_id.clone()])
                .unwrap();
            let stone = ItemStack::new(host.fake.item_key(&stone_id).unwrap(), 4).unwrap();
            let apple = ItemStack::new(host.fake.item_key(&apple_id).unwrap(), 2).unwrap();

            let level = host.fake.level.level();
            let pos = [3, 64, -5];
            host.fake.level.set_block(pos, "minecraft:chest");
            host.fake.level.block_entity(pos);
            let be = host.block_entity(level, pos).unwrap();
            host.slots.insert((be, 0), Ok(Some(stone.clone())));

            let off = host.fake.block_state(pos).unwrap();
            let on = mod_api::__private::block_state_from_ordinal(off.block(), 1);
            host.block_states_at.insert((level, pos), off);
            host.state_properties
                .insert(off, [("active".to_owned(), "false".to_owned())].into());
            host.state_properties
                .insert(on, [("active".to_owned(), "true".to_owned())].into());

            host.fake.join(7, 70);
            let player = host.player(7).unwrap();
            let menu_kind = host.fake.registries.menu_type("test:panel", 2).unwrap();
            let mut open = ModMenuOpen::new(menu_kind, Text::literal("Panel"));
            open.data = vec![1, 2];
            let mod_menu = player.open_mod_menu(&mut host, open).unwrap().unwrap();
            host.menu_cursors.insert(mod_menu, stone.clone());
            host.menu_block_slots.insert(mod_menu, (be, vec![Some(0)]));
            host.menu_player_slot_base.insert(mod_menu, 1);

            host.resident_chunks.insert((level, [2, 2]));
            host.unloaded_chunks.insert((level, [5, 5]));
            host.placed_feature_results
                .insert((level, "mekanism:ore_osmium_upper".to_owned()), Ok(true));

            let controller = *controller_cell.get().expect("ticket controller registered");
            let chunk_forced = host.chunk(level, [0, 0]).unwrap();
            let owner = TicketOwner::Block(pos);

            let mutate = |h: &mut dyn ServerHost, tx: &TransactionContext| {
                be.set_item_slot(h, tx, 0, Some(apple.clone())).unwrap();
                let mut patch = Compound::new();
                patch.insert(JavaString::from("energy"), Tag::Int(900));
                be.merge_data(h, patch).unwrap();
                be.set_changed(h).unwrap();
                level.notify_tile_change(h, pos).unwrap();
                level
                    .set_block_property(h, pos, "active", "true", BlockUpdateFlags::NONE)
                    .unwrap();
                assert!(chunk_forced.set_mod_forced(h, controller, owner, true, false));
                assert_eq!(level.unload_unneeded_chunks(h).unwrap(), 1);
                level.load_chunk(h, [5, 5]).unwrap();
                mod_menu.set_data_slot(h, 0, 42).unwrap();
                assert!(player.award_stat(h, StatType::Crafted, "minecraft:apple", 3));
                assert_eq!(player.award_recipes(h, &["mekanism:test_recipe"]), Some(1));
                assert_eq!(player.tell(h, Text::literal("hello")), Ok(true));
                assert!(level.set_clock_time(h, 6000));
                assert!(level.set_weather(h, 0, 200, true, false));
                assert_eq!(
                    level.place_placed_feature(
                        h,
                        "mekanism:ore_osmium_upper",
                        pos,
                        PlacedFeaturePlacement::new(None, None),
                    ),
                    Ok(true)
                );
                assert!(mod_menu.close_container(h));
                assert_eq!(player.open_menu(h, be), Ok(true));
            };

            let aborted = host.transaction(|h, tx| -> Result<(), Abort> {
                mutate(h, tx);
                Err(Abort)
            });
            assert_eq!(aborted, Err(TransactionError::Aborted(Abort)));

            assert_eq!(be.item_slot(&host, 0), Ok(Some(stone.clone())));
            assert_eq!(be.data(&host), Some(Compound::new()));
            assert!(!host.dirty_entities.contains(&be));
            assert!(host.notices.is_empty());
            assert_eq!(host.block_states_at[&(level, pos)], off);
            assert!(host.forced.is_empty());
            assert!(host.resident_chunks.contains(&(level, [2, 2])));
            assert!(!host.unloaded_chunks.contains(&(level, [2, 2])));
            assert!(host.unloaded_chunks.contains(&(level, [5, 5])));
            assert!(host.loaded_chunks.is_empty());
            assert!(host.window_writes.is_empty());
            assert_eq!(host.fake.menus.get(mod_menu).unwrap().data, [1, 2]);
            assert_eq!(mod_menu.carried(&host), Some(Some(stone.clone())));
            assert!(host.menu_block_slots.contains_key(&mod_menu));
            assert!(host.menu_player_slot_base.contains_key(&mod_menu));
            assert!(host.opened_block_menus.is_empty());
            assert_eq!(
                player.stat(&host, StatType::Crafted, "minecraft:apple"),
                Some(0)
            );
            assert_eq!(
                player.has_discovered_recipe(&host, "mekanism:test_recipe"),
                Some(false)
            );
            assert!(host.awarded_recipes.is_empty());
            assert!(host.player_messages.is_empty());
            assert!(host.chat_messages.is_empty());
            assert!(host.level_clock_times.is_empty());
            assert!(host.level_weather.is_empty());
            assert!(host.placed_features.is_empty());

            host.transaction(|h, tx| -> Result<(), Abort> {
                mutate(h, tx);
                Ok(())
            })
            .unwrap();

            assert_eq!(be.item_slot(&host, 0), Ok(Some(apple)));
            assert_eq!(
                be.data(&host).unwrap().get(&JavaString::from("energy")),
                Some(&Tag::Int(900))
            );
            assert!(host.dirty_entities.contains(&be));
            assert_eq!(host.notices, [(level, pos)]);
            assert_eq!(host.block_states_at[&(level, pos)], on);
            assert_eq!(host.forced.len(), 1);
            assert!(!host.resident_chunks.contains(&(level, [2, 2])));
            assert!(host.unloaded_chunks.contains(&(level, [2, 2])));
            assert!(!host.unloaded_chunks.contains(&(level, [5, 5])));
            assert_eq!(host.loaded_chunks, [(level, [5, 5])]);
            assert_eq!(host.window_writes, [0]);
            assert_eq!(host.opened_block_menus.len(), 1);
            assert_eq!(
                player.stat(&host, StatType::Crafted, "minecraft:apple"),
                Some(3)
            );
            assert_eq!(
                player.has_discovered_recipe(&host, "mekanism:test_recipe"),
                Some(true)
            );
            assert_eq!(host.player_messages.len(), 1);
            assert_eq!(host.level_clock_times.get(&level), Some(&6000));
            assert_eq!(host.level_weather.get(&level), Some(&(1.0, 0.0)));
            assert_eq!(host.placed_features.len(), 1);
        });
    });
}

/// Nested transactions isolate frames: inner commit + outer abort rolls back both, while inner
/// abort + outer commit preserves only the outer writes.
#[test]
fn nested_transactions_respect_inner_and_outer_commit_and_abort() {
    use mod_api::prelude::*;

    #[derive(Debug, PartialEq)]
    struct Cancel;

    mod_api::testing::with_recipe_types(&[], || {
        let mut host = TestHost::default();
        let stone_id = Identifier::parse("minecraft:stone").unwrap();
        let dirt_id = Identifier::parse("minecraft:dirt").unwrap();
        host.fake
            .registries
            .resolve_items([stone_id.clone(), dirt_id.clone()])
            .unwrap();
        let stone = ItemStack::new(host.fake.item_key(&stone_id).unwrap(), 1).unwrap();
        let dirt = ItemStack::new(host.fake.item_key(&dirt_id).unwrap(), 1).unwrap();

        let level = host.fake.level.level();
        let pos = [1, 64, 1];
        host.fake.level.block_entity(pos);
        let be = host.block_entity(level, pos).unwrap();
        host.slots.insert((be, 0), Ok(None));
        host.slots.insert((be, 1), Ok(None));
        host.fake.join(9, 90);
        let player = host.player(9).unwrap();

        // Case 1: inner commits, outer aborts -> BOTH roll back.
        let res = host.transaction(|outer_host, outer_tx| -> Result<(), Cancel> {
            be.set_item_slot(outer_host, outer_tx, 0, Some(stone.clone()))
                .unwrap();
            level.notify_tile_change(outer_host, pos).unwrap();
            assert!(player.award_stat(outer_host, StatType::Used, "minecraft:stone", 2));

            outer_host
                .transaction(|inner_host, inner_tx| -> Result<(), Cancel> {
                    be.set_item_slot(inner_host, inner_tx, 1, Some(dirt.clone()))
                        .unwrap();
                    level.notify_tile_change(inner_host, [2, 64, 2]).unwrap();
                    assert!(player.award_stat(inner_host, StatType::Used, "minecraft:dirt", 5));
                    Ok(())
                })
                .unwrap();

            assert_eq!(be.item_slot(outer_host, 1), Ok(Some(dirt.clone())));
            Err(Cancel)
        });
        assert_eq!(res, Err(TransactionError::Aborted(Cancel)));
        assert_eq!(be.item_slot(&host, 0), Ok(None));
        assert_eq!(be.item_slot(&host, 1), Ok(None));
        assert!(host.notices.is_empty());
        assert_eq!(
            player.stat(&host, StatType::Used, "minecraft:stone"),
            Some(0)
        );
        assert_eq!(
            player.stat(&host, StatType::Used, "minecraft:dirt"),
            Some(0)
        );

        // Case 2: inner aborts, outer commits -> ONLY outer writes survive.
        host.transaction(|outer_host, outer_tx| -> Result<(), Cancel> {
            be.set_item_slot(outer_host, outer_tx, 0, Some(stone.clone()))
                .unwrap();
            level.notify_tile_change(outer_host, pos).unwrap();
            assert!(player.award_stat(outer_host, StatType::Used, "minecraft:stone", 2));

            let inner = outer_host.transaction(|inner_host, inner_tx| -> Result<(), Cancel> {
                be.set_item_slot(inner_host, inner_tx, 1, Some(dirt.clone()))
                    .unwrap();
                level.notify_tile_change(inner_host, [2, 64, 2]).unwrap();
                assert!(player.award_stat(inner_host, StatType::Used, "minecraft:dirt", 5));
                Err(Cancel)
            });
            assert_eq!(inner, Err(TransactionError::Aborted(Cancel)));
            assert_eq!(be.item_slot(outer_host, 0), Ok(Some(stone.clone())));
            assert_eq!(be.item_slot(outer_host, 1), Ok(None));
            Ok(())
        })
        .unwrap();

        assert_eq!(be.item_slot(&host, 0), Ok(Some(stone)));
        assert_eq!(be.item_slot(&host, 1), Ok(None));
        assert_eq!(host.notices, [(level, pos)]);
        assert_eq!(
            player.stat(&host, StatType::Used, "minecraft:stone"),
            Some(2)
        );
        assert_eq!(
            player.stat(&host, StatType::Used, "minecraft:dirt"),
            Some(0)
        );
    });
}

/// Replacing a block entity at the same `(level, pos)` advances its generation so stale
/// `BlockEntityRef` handles are refused on every read, write, and bound menu check
/// (`TileEntityMekanism.java:778-789`, `MekanismTileContainer.java:65-90`).
#[test]
fn replacing_block_entity_advances_generation_and_refuses_stale_handle_and_menu() {
    use mod_api::prelude::*;

    mod_api::testing::with_recipe_types(&[], || {
        let mut host = TestHost::default();
        let stone_id = Identifier::parse("minecraft:stone").unwrap();
        host.fake
            .registries
            .resolve_items([stone_id.clone()])
            .unwrap();
        let stone = ItemStack::new(host.fake.item_key(&stone_id).unwrap(), 5).unwrap();

        let level = host.fake.level.level();
        let pos = [10, 64, -12];
        host.fake.level.block_entity(pos).with_data(&[11, 22]);
        let v1 = host.block_entity(level, pos).unwrap();
        host.slots.insert((v1, 0), Ok(Some(stone.clone())));
        let mut nbt = Compound::new();
        nbt.insert(JavaString::from("tag"), Tag::Int(1));
        v1.merge_data(&mut host, nbt.clone()).unwrap();

        host.fake.join(1, 10);
        let player = host.player(1).unwrap();
        assert_eq!(player.open_menu(&mut host, v1), Ok(true));
        let menu_v1 = player.container_menu(&host).unwrap();
        host.menu_block_slots.insert(menu_v1, (v1, vec![Some(0)]));

        assert_eq!(v1.position(&host), Some(pos));
        assert_eq!(v1.data(&host), Some(nbt));
        assert_eq!(v1.item_slot(&host, 0), Ok(Some(stone.clone())));
        assert_eq!(v1.set_changed(&mut host), Ok(true));
        assert_eq!(menu_v1.still_valid(&host), Some(true));
        assert!(menu_v1.opening(&host).is_some());
        assert_eq!(menu_v1.slot(&host, 0), Some(Some(stone.clone())));

        // Replace resident at the same `(level, pos)` -> new generation `v2`.
        assert!(host.fake.level.remove_block_entity(pos).is_some());
        host.fake.level.block_entity(pos).with_data(&[33, 44]);
        let v2 = host.block_entity(level, pos).unwrap();
        assert_ne!(v1, v2);
        host.slots.insert((v2, 0), Ok(None));

        // Every stale `v1` call is refused.
        assert_eq!(v1.position(&host), None);
        assert_eq!(v1.kind(&host), None);
        assert_eq!(v1.data(&host), None);
        assert_eq!(v1.data_slots(&host), None);
        assert_eq!(v1.item_slot(&host, 0), Err(BlockEntityItemError::Stale));
        assert_eq!(v1.set_changed(&mut host), Err(BlockEntityError::Stale));
        assert_eq!(
            v1.merge_data(&mut host, Compound::new()),
            Err(BlockEntityError::Stale)
        );
        assert_eq!(
            v1.set_data_slot(&mut host, 0, 99),
            Err(BlockEntityError::Stale)
        );
        assert_eq!(
            v1.set_data_slots(&mut host, vec![99]),
            Err(BlockEntityDataError::Stale)
        );
        assert_eq!(
            player.open_menu(&mut host, v1),
            Err(BlockEntityError::Stale)
        );
        host.transaction(|h, tx| -> Result<(), ()> {
            assert_eq!(
                v1.set_item_slot(h, tx, 0, None),
                Err(BlockEntityItemError::Stale)
            );
            Ok(())
        })
        .unwrap();

        // The menu bound to replaced `v1` is invalidated (`MekanismTileContainer.java:67`).
        assert_eq!(menu_v1.still_valid(&host), Some(false));
        assert_eq!(menu_v1.opening(&host), None);
        assert_eq!(menu_v1.slot(&host, 0), None);

        // Live `v2` works cleanly; unloading its chunk invalidates its menu and reloading restores it.
        assert_eq!(v2.position(&host), Some(pos));
        assert_eq!(v2.item_slot(&host, 0), Ok(None));
        assert_eq!(player.open_menu(&mut host, v2), Ok(true));
        let menu_v2 = player.container_menu(&host).unwrap();
        assert_eq!(menu_v2.still_valid(&host), Some(true));
        assert!(menu_v2.opening(&host).is_some());

        let chunk_pos = [pos[0] >> 4, pos[2] >> 4];
        host.unloaded_chunks.insert((level, chunk_pos));
        assert_eq!(menu_v2.still_valid(&host), Some(false));
        assert_eq!(menu_v2.opening(&host), None);

        level.load_chunk(&mut host, chunk_pos).unwrap();
        assert_eq!(menu_v2.still_valid(&host), Some(true));
        assert!(menu_v2.opening(&host).is_some());
    });
}

/// Entity trackers and chunk watchers deliver payloads strictly to scripted recipients in order,
/// isolate players and levels, and refuse stale or discarded handles.
#[test]
fn trackers_and_chunk_watchers_deliver_payloads_in_order_without_leakage() {
    use mod_api::prelude::*;
    use std::ops::ControlFlow;

    let mut host = TestHost::default();
    let overworld = host.fake.level.level();
    let nether = LevelRef::new(overworld.epoch(), DimensionKey::NETHER);
    let end = LevelRef::new(overworld.epoch(), DimensionKey::END);
    host.extra_levels.push(nether);

    host.fake.join(1, 101);
    host.fake.join(2, 102);
    host.fake.players.join(3, 103, nether);
    let p1 = host.player(1).unwrap();
    let p2 = host.player(2).unwrap();
    let p3 = host.player(3).unwrap();

    host.fake.level.entity(50, "minecraft:pig");
    host.fake.level.entity(51, "minecraft:pig");
    let e_tracked = host.entity(50).unwrap();
    let e_unscripted = host.entity(51).unwrap();
    // Scripted in non-sorted `[p2, p1]` order to verify order preservation.
    host.trackers.insert(e_tracked, vec![p2, p1]);

    let mut seen_trackers = Vec::new();
    let flow = e_tracked
        .visit_trackers(&host, &mut |p| {
            seen_trackers.push(p);
            ControlFlow::Continue(())
        })
        .unwrap();
    assert_eq!(flow, ControlFlow::Continue(()));
    assert_eq!(seen_trackers, [p2, p1]);

    // Early break stops at the first tracker.
    let mut first_only = Vec::new();
    let flow = e_tracked
        .visit_trackers(&host, &mut |p| {
            first_only.push(p);
            ControlFlow::Break(())
        })
        .unwrap();
    assert_eq!(flow, ControlFlow::Break(()));
    assert_eq!(first_only, [p2]);

    // Stale / unscripted entity and discarded entity both return `Stale`.
    assert_eq!(
        e_unscripted.visit_trackers(&host, &mut |_| ControlFlow::Continue(())),
        Err(EntityReadError::Stale)
    );
    assert!(e_tracked.discard(&mut host));
    assert_eq!(
        e_tracked.visit_trackers(&host, &mut |_| ControlFlow::Continue(())),
        Err(EntityReadError::Stale)
    );

    // Chunk watchers isolate levels and refuse closed/stale levels.
    let c_ow = host.chunk(overworld, [2, -3]).unwrap();
    let c_nether = host.chunk(nether, [2, -3]).unwrap();
    let c_end = ChunkRef::new(end, [2, -3]);
    host.chunk_watchers.insert(c_ow, vec![p2, p1]);
    host.chunk_watchers.insert(c_nether, vec![p3]);

    let mut ow_watchers = Vec::new();
    assert_eq!(
        c_ow.visit_watchers(&host, &mut |p| {
            ow_watchers.push(p);
            ControlFlow::Continue(())
        }),
        Ok(ControlFlow::Continue(()))
    );
    assert_eq!(ow_watchers, [p2, p1]);

    let mut nether_watchers = Vec::new();
    assert_eq!(
        c_nether.visit_watchers(&host, &mut |p| {
            nether_watchers.push(p);
            ControlFlow::Continue(())
        }),
        Ok(ControlFlow::Continue(()))
    );
    assert_eq!(nether_watchers, [p3]);
    assert_eq!(
        c_end.visit_watchers(&host, &mut |_| ControlFlow::Continue(())),
        Err(LevelReadError::Stale)
    );

    // Payload forwarding delivers only to the visited recipients and rolls back on abort.
    let payload_id = PayloadId("mekanism:test_sync".to_owned());
    let aborted = host.transaction(|h, _| -> Result<(), ()> {
        let sent = h.players_send_payload(&ow_watchers, &payload_id, PayloadBytes(vec![1, 2, 3]));
        assert_eq!(sent, 2);
        Err(())
    });
    assert!(aborted.is_err());
    assert!(host.fake.payloads.is_empty());

    let sent = host.players_send_payload(&ow_watchers, &payload_id, PayloadBytes(vec![4, 5]));
    assert_eq!(sent, 2);
    let recipients: Vec<u128> = host.fake.payloads.iter().map(|p| p.player.uuid()).collect();
    assert_eq!(recipients, [2, 1]);
}

/// Offline profile lookups are case-insensitive and never fabricate UUIDs for unknown accounts.
#[test]
fn offline_profiles_never_fabricate_uuids_and_isolate_multiple_accounts() {
    let mut host = TestHost::default();
    let alex = AccountProfile {
        uuid: 101,
        name: "Alex".into(),
        properties: vec![],
    };
    let steve = AccountProfile {
        uuid: 202,
        name: "Steve".into(),
        properties: vec![],
    };
    host.profiles.push(alex.clone());
    host.profiles.push(steve.clone());

    let profiles = host.profiles();
    assert_eq!(
        profiles.resolve_name("ALEX"),
        ProfileResolution::Done(Some(alex.clone()))
    );
    assert_eq!(
        profiles.resolve_name("sTeVe"),
        ProfileResolution::Done(Some(steve.clone()))
    );
    assert_eq!(
        profiles.resolve_id(101),
        ProfileResolution::Done(Some(alex))
    );
    assert_eq!(
        profiles.resolve_id(202),
        ProfileResolution::Done(Some(steve))
    );
    assert_eq!(
        profiles.resolve_name("Herobrine"),
        ProfileResolution::Done(None)
    );
    assert_eq!(profiles.resolve_name(""), ProfileResolution::Done(None));
    assert_eq!(profiles.resolve_id(999), ProfileResolution::Done(None));
    assert_eq!(host.profiles.len(), 2);
}

/// Named levels (`extra_levels`) are strictly isolated at matching coordinates and unknown/stale
/// levels return typed refusals.
#[test]
fn isolated_named_levels_and_worldgen_seams_refuse_stale_levels_without_leakage() {
    use mod_api::prelude::*;
    use std::ops::ControlFlow;

    mod_api::testing::with_recipe_types(&[], || {
        let mut host = TestHost::default();
        let stone_id = Identifier::parse("minecraft:stone").unwrap();
        host.fake
            .registries
            .resolve_items([stone_id.clone()])
            .unwrap();
        host.fake
            .registries
            .resolve_fluids(["minecraft:water"])
            .unwrap();
        let water = host.fluid_key("minecraft:water").unwrap();
        let stone_key = host.fake.item_key(&stone_id).unwrap();
        let stone_stack = ItemStack::new(stone_key, 1).unwrap();

        let overworld = host.fake.level.level();
        let nether = LevelRef::new(overworld.epoch(), DimensionKey::NETHER);
        let end = LevelRef::new(overworld.epoch(), DimensionKey::END);
        host.extra_levels.push(nether);
        host.extra_levels.push(nether); // duplicate should be visited only once

        assert_eq!(host.level("minecraft:overworld"), Some(overworld));
        assert_eq!(host.level("minecraft:the_nether"), Some(nether));
        assert_eq!(host.level("minecraft:the_end"), None);

        let mut visited = Vec::new();
        assert_eq!(
            host.levels().visit_levels(&mut |lvl| {
                visited.push(lvl);
                ControlFlow::Continue(())
            }),
            Ok(ControlFlow::Continue(()))
        );
        assert_eq!(visited, [overworld, nether]);

        let pos = [4, 64, -8];
        let chunk_pos = [pos[0] >> 4, pos[2] >> 4];
        host.fake.level.set_block(pos, "minecraft:stone");
        let ow_state = host.fake.block_state(pos).unwrap();
        let nether_state = mod_api::__private::block_state_from_ordinal(ow_state.block(), 1);
        host.block_states_at.insert((overworld, pos), ow_state);

        // Writing Nether at the same coordinate never leaks to Overworld; stale End refuses.
        assert_eq!(
            nether.set_block(&mut host, pos, nether_state, BlockUpdateFlags::NONE),
            Ok(true)
        );
        assert_eq!(
            end.set_block(&mut host, pos, nether_state, BlockUpdateFlags::NONE),
            Err(LevelWriteError::Stale)
        );
        assert_eq!(overworld.block_state(&host, pos), Some(ow_state));
        assert_eq!(nether.block_state(&host, pos), Some(nether_state));
        assert_eq!(end.block_state(&host, pos), None);

        // Signals, fluid placement, and hardcore flags stay isolated per level.
        host.signals.insert((overworld, pos), true);
        host.signals.insert((nether, pos), false);
        assert!(overworld.has_neighbor_signal(&host, pos));
        assert!(!nether.has_neighbor_signal(&host, pos));

        host.fluid_placement.insert((overworld, pos, water), true);
        host.fluid_placement.insert((nether, pos, water), false);
        assert_eq!(overworld.fluid_placeable(&host, pos, water), Some(true));
        assert_eq!(nether.fluid_placeable(&host, pos, water), Some(false));
        assert_eq!(end.fluid_placeable(&host, pos, water), None);

        host.hardcore_levels.insert(nether);
        assert_eq!(overworld.is_hardcore(&host), Some(false));
        assert_eq!(nether.is_hardcore(&host), Some(true));
        assert_eq!(end.is_hardcore(&host), None);

        // Chunk unload/load is isolated per level and refused for stale End.
        host.resident_chunks.insert((overworld, chunk_pos));
        host.resident_chunks.insert((nether, chunk_pos));
        assert_eq!(nether.unload_unneeded_chunks(&mut host), Ok(1));
        assert!(overworld.is_loaded(&host, pos));
        assert!(!nether.is_loaded(&host, pos));
        assert!(host.chunk(overworld, chunk_pos).is_some());
        assert!(host.chunk(nether, chunk_pos).is_none());
        assert_eq!(
            end.unload_unneeded_chunks(&mut host),
            Err(LevelReadError::Stale)
        );
        assert_eq!(nether.load_chunk(&mut host, chunk_pos), Ok(()));
        assert!(nether.is_loaded(&host, pos));
        assert_eq!(
            end.load_chunk(&mut host, chunk_pos),
            Err(ChunkLoadError::Unloaded)
        );

        // Recipe lookup works on open levels and refuses closed End.
        let smelting = Identifier::parse("minecraft:smelting").unwrap();
        let expected_match = RecipeMatch::new(
            Identifier::parse("test:smooth_stone").unwrap(),
            stone_stack.clone(),
            vec![],
            0.1,
            200,
        );
        host.recipe_matches.insert(
            ("minecraft:smelting".to_owned(), stone_key),
            expected_match.clone(),
        );
        let input = RecipeInput::Single(stone_stack);
        assert_eq!(
            nether.recipe_for(&host, &smelting, &input),
            Ok(Some(expected_match))
        );
        assert_eq!(
            end.recipe_for(&host, &smelting, &input),
            Err(RecipeLookupError::UnavailableLevel)
        );

        // Level worldgen seed and placed-feature placement respect isolation and refusals.
        host.level_seeds.insert(overworld, 12345);
        host.level_seeds.insert(nether, -67890);
        assert_eq!(overworld.seed(&host), Some(12345));
        assert_eq!(nether.seed(&host), Some(-67890));
        assert_eq!(end.seed(&host), None);

        host.placed_feature_results.insert(
            (overworld, "mekanism:ore_osmium_upper".to_owned()),
            Ok(true),
        );
        assert_eq!(
            end.place_placed_feature(
                &mut host,
                "mekanism:ore_osmium_upper",
                pos,
                PlacedFeaturePlacement::new(None, None),
            ),
            Err(PlaceFeatureRefusal::Stale)
        );
        host.placed_feature_results.insert(
            (nether, "mekanism:ore_osmium_upper".to_owned()),
            Err(PlaceFeatureRefusal::BiomeFilter),
        );
        assert_eq!(
            nether.place_placed_feature(
                &mut host,
                "mekanism:ore_osmium_upper",
                pos,
                PlacedFeaturePlacement::new(None, None),
            ),
            Err(PlaceFeatureRefusal::BiomeFilter)
        );
        assert_eq!(
            overworld.place_placed_feature(
                &mut host,
                "mekanism:unknown_feature",
                pos,
                PlacedFeaturePlacement::new(None, None),
            ),
            Err(PlaceFeatureRefusal::UnknownFeature)
        );
        host.unloaded_chunks.insert((overworld, chunk_pos));
        assert_eq!(
            overworld.place_placed_feature(
                &mut host,
                "mekanism:ore_osmium_upper",
                pos,
                PlacedFeaturePlacement::new(None, None),
            ),
            Err(PlaceFeatureRefusal::NotLoaded)
        );
        host.unloaded_chunks.remove(&(overworld, chunk_pos));
        assert_eq!(
            overworld.place_placed_feature(
                &mut host,
                "mekanism:ore_osmium_upper",
                pos,
                PlacedFeaturePlacement::new(None, Some("mekanism:ore_osmium_upper")),
            ),
            Ok(true)
        );
        assert_eq!(
            host.placed_features,
            [(
                overworld,
                "mekanism:ore_osmium_upper".to_owned(),
                pos,
                Some("mekanism:ore_osmium_upper".to_owned()),
            )]
        );

        // Level attachments are isolated between named levels and roll back on transaction abort.
        let key = mod_api::testing::install_attachment_fixture(
            "mekanism",
            AttachmentDescriptor::new("mekanism:test_level_value", || 0i64),
        );
        overworld.set_attachment(&mut host, &key, 100).unwrap();
        let aborted = host.transaction(|h, _| -> Result<(), ()> {
            nether.set_attachment(h, &key, 777).unwrap();
            Err(())
        });
        assert!(aborted.is_err());
        assert_eq!(
            nether.get_existing_attachment(&mut host, &key, |v| v.copied()),
            Ok(None)
        );
        nether.set_attachment(&mut host, &key, 200).unwrap();
        assert_eq!(
            overworld.get_existing_attachment(&mut host, &key, |v| v.copied()),
            Ok(Some(100))
        );
        assert_eq!(
            nether.get_existing_attachment(&mut host, &key, |v| v.copied()),
            Ok(Some(200))
        );
    });
}

/// Data maps forward to the embedded fake both outside and inside transactions.
#[test]
fn data_maps_forward_outside_and_inside_transactions() {
    let mut host = TestHost::default();
    host.fake.data_maps.set(
        "minecraft:item",
        "neoforge:furnace_fuels",
        &[("minecraft:coal", Tag::Int(1600))],
    );

    assert_eq!(
        mod_api::data_map_value(
            &host,
            "minecraft:item",
            "minecraft:coal",
            "neoforge:furnace_fuels",
        ),
        Ok(Some(&Tag::Int(1600)))
    );
    assert_eq!(
        mod_api::data_map_value(
            &host,
            "minecraft:item",
            "minecraft:stone",
            "neoforge:furnace_fuels",
        ),
        Ok(None)
    );

    host.transaction(|h, _| -> Result<(), ()> {
        assert_eq!(
            mod_api::data_map_value(
                h,
                "minecraft:item",
                "minecraft:coal",
                "neoforge:furnace_fuels",
            ),
            Ok(Some(&Tag::Int(1600)))
        );
        assert_eq!(
            mod_api::data_map_entries(h, "minecraft:item", "neoforge:furnace_fuels"),
            Ok(&[("minecraft:coal".to_owned(), Tag::Int(1600))][..])
        );
        Ok(())
    })
    .unwrap();
}

/// Combined block/player menu slots, `menu_slot_places`, `menu_cursors` vs `menu_carried`, and
/// `menu_close_container` stay consistent across reads, edits, and transactions.
#[test]
fn menu_slots_and_cursor_maps_stay_consistent_across_reads_writes_and_close() {
    use mod_api::prelude::*;

    mod_api::testing::with_recipe_types(&[], || {
        let mut host = TestHost::default();
        let stone_id = Identifier::parse("minecraft:stone").unwrap();
        let dirt_id = Identifier::parse("minecraft:dirt").unwrap();
        host.fake
            .registries
            .resolve_items([stone_id.clone(), dirt_id.clone()])
            .unwrap();
        let stone_key = host.fake.item_key(&stone_id).unwrap();
        let dirt_key = host.fake.item_key(&dirt_id).unwrap();
        let stone = ItemStack::new(stone_key, 3).unwrap();
        let dirt = ItemStack::new(dirt_key, 5).unwrap();
        let stone_res = ItemResource::of(&stone);

        let level = host.fake.level.level();
        let pos = [0, 64, 0];
        host.fake.level.block_entity(pos);
        let be = host.block_entity(level, pos).unwrap();
        host.slots.insert((be, 0), Ok(Some(stone.clone())));

        host.fake.join(4, 40);
        let player = host.player(4).unwrap();
        host.fake
            .players
            .get_mut(4)
            .unwrap()
            .slots
            .insert(0, dirt.clone());

        // Menu with 1 native/place slot + 1 BE handler slot + 36 appended player inventory slots.
        assert_eq!(player.open_menu(&mut host, be), Ok(true));
        let menu = player.container_menu(&host).unwrap();
        host.menu_block_slots
            .insert(menu, (be, vec![None, Some(0)]));
        host.menu_player_slot_base.insert(menu, 2);

        assert_eq!(menu.slot_count(&host), Some(38));
        assert_eq!(
            menu.slot_backing(&host, 0),
            Some(MenuSlotBacking::Native(0))
        );
        assert_eq!(
            menu.slot_backing(&host, 1),
            Some(MenuSlotBacking::BlockEntity {
                level,
                pos,
                slot: 0,
            })
        );
        assert_eq!(
            menu.slot_backing(&host, 2),
            Some(MenuSlotBacking::Player(0))
        );
        assert_eq!(menu.slot(&host, 1), Some(Some(stone.clone())));
        assert_eq!(menu.slot(&host, 2), Some(Some(dirt)));

        // Cursor consistency: seeding `menu_cursors` is visible to `menu_carried`, `game_stack`,
        // `game_extract`, `game_insert`, and `game_edit_stack`.
        host.menu_cursors.insert(menu, stone.clone());
        assert_eq!(menu.carried(&host), Some(Some(stone.clone())));

        let cursor_place = ItemPlace::PlayerCursor { menu };
        host.transaction(|h, tx| -> Result<(), ()> {
            assert_eq!(cursor_place.extract(h, tx, &stone_res, 1), Ok(1));
            assert_eq!(
                menu.carried(h).unwrap().unwrap().count(),
                2,
                "extract from menu_cursors updates carried view"
            );
            cursor_place
                .edit(h, tx, |ed| {
                    ed.set_damage(3);
                })
                .unwrap();
            Ok(())
        })
        .unwrap();

        let edited = menu.carried(&host).unwrap().unwrap();
        assert_eq!(edited.count(), 2);
        assert_eq!(edited.damage_component(), Some(3));
        assert_eq!(host.menu_cursors.get(&menu), Some(&edited));

        // Closing the container clears all menu state including `menu_cursors`.
        assert!(menu.close_container(&mut host));
        assert!(!host.menu_cursors.contains_key(&menu));
        assert_eq!(menu.carried(&host), None);
        assert_eq!(menu.slot_count(&host), None);
    });
}

/// Deterministic item-type key and stack NBT lookup on `TestHost` matching
/// `QIOGlobalItemLookup.java:114-125`: identical patches map to the same `ItemResource` key,
/// distinct patches stay distinct across NBT encode/decode, and unknown IDs are refused.
#[test]
fn qio_item_resource_key_and_nbt_round_trip_is_deterministic() {
    use mod_api::prelude::*;

    mod_api::testing::with_recipe_types(&[], || {
        let mut host = TestHost::default();
        let ingot_id = Identifier::parse("minecraft:iron_ingot").unwrap();
        host.fake
            .registries
            .resolve_items([ingot_id.clone()])
            .unwrap();
        let ingot_key = host.item_key(&ingot_id).unwrap();
        assert_eq!(ingot_key.id(&host), Some("minecraft:iron_ingot"));

        let mut plain_a = ItemStack::new(ingot_key, 1).unwrap();
        let plain_b = ItemStack::new(ingot_key, 16).unwrap();
        let mut patch_a = Compound::new();
        patch_a.insert(JavaString::from("minecraft:damage"), Tag::Int(3));
        plain_a.set_components(patch_a).unwrap();

        let mut same_patch = ItemStack::new(ingot_key, 4).unwrap();
        let mut patch_b = Compound::new();
        patch_b.insert(JavaString::from("minecraft:damage"), Tag::Int(3));
        same_patch.set_components(patch_b).unwrap();

        let res_patched_a = ItemResource::of(&plain_a);
        let res_patched_b = ItemResource::of(&same_patch);
        let res_plain = ItemResource::of(&plain_b);
        assert_eq!(res_patched_a, res_patched_b);
        assert_ne!(res_patched_a, res_plain);

        let nbt_patched = res_patched_a.as_stack().to_nbt(&host).unwrap();
        let nbt_plain = res_plain.as_stack().to_nbt(&host).unwrap();
        assert_ne!(nbt_patched, nbt_plain);
        assert_eq!(
            ItemResource::of(&ItemStack::from_nbt(&host, &nbt_patched).unwrap()),
            res_patched_a
        );
        assert_eq!(
            ItemResource::of(&ItemStack::from_nbt(&host, &nbt_plain).unwrap()),
            res_plain
        );

        // Unknown item IDs are refused cleanly without substituting air.
        let mut unknown = Compound::new();
        unknown.insert(
            JavaString::from("id"),
            Tag::String(JavaString::from("mekanism:not_registered")),
        );
        unknown.insert(JavaString::from("count"), Tag::Int(1));
        assert_eq!(ItemStack::from_nbt(&host, &unknown), None);
    });
}
