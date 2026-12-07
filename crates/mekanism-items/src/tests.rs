// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Unit tests for the items' logic.
//!
//! Expected values come from Mekanism's own code, not from the code under test:
//! `IJetpackItem.handleJetpackMotion` and `getPlayerJetpackMode`, `IFreeRunnerItem.FreeRunnerMode`'s
//! two flags, `ItemConfigurator.ConfiguratorMode`'s names and abilities, `ContainerType.ENERGY`'s bar
//! width (13 pixels at full, 7 at half), `ItemNutritionalPasteBucket.use`'s gate,
//! `FullCanteenItemPredicate.matches`, `ItemTierInstaller.useOn`'s tier check and
//! `ItemRobit.inventoryTick`'s holiday rule.

use crate::interfaces::{
    DisplayChange, FreeRunnerMode, JetpackMode, JetpackMotion, get_player_jetpack_mode,
    handle_jetpack_motion, vertical_coefficient,
};
use crate::item::configuration_card::ItemConfigurationCard;
use crate::item::configurator::ConfiguratorMode;
use crate::item::containers::{BUCKET_VOLUME, ItemGaugeDropper, ItemNutritionalPasteBucket};
use crate::item::energized::ItemEnergized;
use crate::item::readers::{TagKind, compile_list, network_lines, tag_lines};
use crate::item::robit::{BASE_SKIN, ItemRobit};
use crate::item::tier_installer::ItemTierInstaller;
use crate::predicate::FullCanteenItemPredicate;
use mekanism_api::IncrementalEnum;
use mekanism_api::text::EnumColor;
use mekanism_api::tier::BaseTier;
use mod_api::testing::FakeHost;
use mod_api::{Identifier, ItemPlace, Tag, Text, Vec3};

fn motion(x: f64, y: f64, z: f64) -> JetpackMotion {
    JetpackMotion {
        motion: Vec3::new(x, y, z),
        look: Vec3::new(0.0, 0.0, 1.0),
        up: Vec3::new(0.0, 1.0, 0.0),
        fall_flying: false,
        shift: false,
        ascending: false,
        descending: false,
        on_ground_or_sleeping: true,
    }
}

#[test]
fn vertical_coefficient_damps_rising_thrust_and_never_exceeds_one() {
    // IJetpackItem.getVerticalCoefficient: Math.min(1, Math.exp(-y)), with Java's exp.
    let exp = mod_api::java_math::exp;
    assert_eq!(vertical_coefficient(0.0), 1.0);
    // A falling or level item is not damped: exp(+1) is above one and the min clamps it.
    assert_eq!(vertical_coefficient(-1.0), 1.0);
    assert!(exp(1.0) > 1.0);
    // A rising one is: exp(-1) and exp(-2), exactly.
    assert_eq!(vertical_coefficient(1.0), exp(-1.0));
    assert_eq!(vertical_coefficient(2.0), exp(-2.0));
}

#[test]
fn normal_jetpack_keeps_eight_percent_horizontal_and_adds_thrust_vertically() {
    // 0.08 * motion on x and z, thrust * coefficient on y, added to the motion.
    let result = handle_jetpack_motion(JetpackMode::Normal, 0.2, motion(1.0, 0.0, 1.0));
    assert_eq!(result.motion, Vec3::new(1.08, 0.2, 1.08));
    assert!(result.reset_fall_distance);

    // The delta is added to the motion, so a rising stack keeps its 1.0 and gains the damping.
    let rising = handle_jetpack_motion(JetpackMode::Normal, 0.2, motion(0.0, 1.0, 0.0));
    assert_eq!(rising.motion.x, 0.0);
    assert_eq!(rising.motion.y, 1.0 + 0.2 * mod_api::java_math::exp(-1.0));
}

#[test]
fn vector_jetpack_thrusts_along_the_up_vector_and_shift_turns_it_normal() {
    let vector = handle_jetpack_motion(JetpackMode::Vector, 0.5, motion(1.0, 0.0, 1.0));
    assert_eq!(vector.motion, Vec3::new(1.0, 0.5, 1.0));

    // A shift-held vector jetpack flies like a normal one.
    let mut shifted = motion(1.0, 0.0, 1.0);
    shifted.shift = true;
    let normal = handle_jetpack_motion(JetpackMode::Vector, 0.5, shifted);
    assert_eq!(normal.motion, Vec3::new(1.08, 0.5, 1.08));
}

#[test]
fn elytra_flight_adds_forward_thrust_and_keeps_the_fall_distance() {
    let mut flying = motion(0.0, 0.0, 0.5);
    flying.fall_flying = true;
    let result = handle_jetpack_motion(JetpackMode::Normal, 0.1, flying);
    // drag = (look * 1.5 - motion) * 0.5 = 0.5; delta = look * 0.1 + 0.5 = 0.6.
    assert_eq!(result.motion, Vec3::new(0.0, 0.0, 1.1));
    assert!(!result.reset_fall_distance);
}

#[test]
fn hover_holds_altitude_and_clamps_to_twice_the_thrust() {
    // Ascending from rest: min(0 + thrust, 2 * thrust).
    let mut up = motion(0.0, 0.0, 0.0);
    up.on_ground_or_sleeping = false;
    up.ascending = true;
    assert_eq!(
        handle_jetpack_motion(JetpackMode::Hover, 0.2, up).motion.y,
        0.2
    );

    // Falling while descending in the air: max(y - thrust, -2 * thrust).
    let mut dawn = motion(0.0, 0.1, 0.0);
    dawn.on_ground_or_sleeping = false;
    dawn.descending = true;
    assert_eq!(
        handle_jetpack_motion(JetpackMode::Hover, 0.2, dawn)
            .motion
            .y,
        -0.1
    );

    // Rising with no input: max(y - thrust, 0).
    let mut drifting = motion(0.0, 0.1, 0.0);
    drifting.on_ground_or_sleeping = false;
    assert_eq!(
        handle_jetpack_motion(JetpackMode::Hover, 0.2, drifting)
            .motion
            .y,
        0.0
    );

    // Standing on the ground with no input: nothing happens.
    let grounded = motion(0.0, -0.5, 0.0);
    assert_eq!(
        handle_jetpack_motion(JetpackMode::Hover, 0.2, grounded)
            .motion
            .y,
        -0.5
    );
}

#[test]
fn disabled_jetpack_leaves_the_motion_alone() {
    let result = handle_jetpack_motion(JetpackMode::Disabled, 1.0, motion(1.0, 2.0, 3.0));
    assert_eq!(result.motion, Vec3::new(1.0, 2.0, 3.0));
    assert!(result.reset_fall_distance);
}

#[test]
fn jetpack_mode_requires_input_unless_hovering_off_the_ground() {
    // IJetpackItem.getPlayerJetpackMode: a spectator never flies, and a hover jetpack on the ground
    // with no input is disabled; a normal jetpack needs the ascending key.
    assert_eq!(
        get_player_jetpack_mode(JetpackMode::Normal, false, true, false, true),
        JetpackMode::Normal
    );
    assert_eq!(
        get_player_jetpack_mode(JetpackMode::Normal, false, false, false, false),
        JetpackMode::Disabled
    );
    assert_eq!(
        get_player_jetpack_mode(JetpackMode::Normal, true, true, false, false),
        JetpackMode::Disabled
    );
    assert_eq!(
        get_player_jetpack_mode(JetpackMode::Hover, false, false, false, false),
        JetpackMode::Hover
    );
    assert_eq!(
        get_player_jetpack_mode(JetpackMode::Hover, false, true, true, true),
        JetpackMode::Disabled
    );
    assert_eq!(
        get_player_jetpack_mode(JetpackMode::Disabled, false, true, false, false),
        JetpackMode::Disabled
    );
}

#[test]
fn jetpack_and_free_runner_modes_keep_mekanism_names_and_icons() {
    let jetpacks = JetpackMode::ALL.map(|mode| mode.serialized_name());
    assert_eq!(jetpacks, ["normal", "hover", "vector", "disabled"]);
    assert_eq!(
        JetpackMode::Normal.hud_icon(),
        "mekanism:hud/jetpack_normal"
    );
    assert_eq!(
        JetpackMode::Disabled.mode_icon(),
        "mekanism:mode/jetpack_off"
    );
    assert_eq!(JetpackMode::Disabled.adjust(1), JetpackMode::Normal);

    let free_runners = FreeRunnerMode::ALL.map(|mode| mode.serialized_name());
    assert_eq!(free_runners, ["normal", "safety", "disabled"]);
    assert!(FreeRunnerMode::Normal.prevents_fall_damage());
    assert!(FreeRunnerMode::Normal.provides_step_boost());
    assert!(FreeRunnerMode::Safety.prevents_fall_damage());
    assert!(!FreeRunnerMode::Safety.provides_step_boost());
    assert!(!FreeRunnerMode::Disabled.prevents_fall_damage());
}

#[test]
fn display_change_only_sends_overlay_text_for_other_slots() {
    let message = Text::literal("Wrench");
    assert_eq!(
        DisplayChange::MainHand.overlay_message(message.clone()),
        None
    );
    assert!(DisplayChange::MainHand.shows_mode_overlay());
    assert_eq!(
        DisplayChange::Other.overlay_message(message.clone()),
        Some(message)
    );
    assert!(!DisplayChange::Other.shows_mode_overlay());
    assert_eq!(
        DisplayChange::None.overlay_message(Text::literal("x")),
        None
    );
}

#[test]
fn configurator_modes_name_their_transmission_and_answer_only_their_own_ability() {
    // ConfiguratorMode's eight constants, in order.
    let names = ConfiguratorMode::ALL.map(|mode| mode.serialized_name());
    assert_eq!(
        names,
        [
            "configurate_items",
            "configurate_fluids",
            "configurate_chemicals",
            "configurate_energy",
            "configurate_heat",
            "empty",
            "rotate",
            "wrench",
        ]
    );

    // Five configure a transmission; Empty, Rotate and Wrench do not.
    let configuring = ConfiguratorMode::ALL.map(|mode| mode.is_configurating());
    assert_eq!(
        configuring,
        [true, true, true, true, true, false, false, false]
    );

    // wrench_configure is answered by every configuring mode; the others need their exact mode.
    for mode in ConfiguratorMode::ALL {
        assert_eq!(
            mode.answers_ability(mekanism_api::item_abilities::WRENCH_CONFIGURE),
            Some(mode.is_configurating())
        );
    }
    assert_eq!(
        ConfiguratorMode::Wrench.answers_ability(mekanism_api::item_abilities::WRENCH_DISMANTLE),
        Some(true)
    );
    assert_eq!(
        ConfiguratorMode::ConfigurateItems
            .answers_ability(mekanism_api::item_abilities::WRENCH_DISMANTLE),
        Some(false)
    );
    assert_eq!(
        ConfiguratorMode::Empty.answers_ability("shears_carve"),
        None
    );

    // The default mode is CONFIGURATE_ITEMS, and an out-of-range index clamps to it.
    assert_eq!(
        ConfiguratorMode::DEFAULT,
        ConfiguratorMode::ConfigurateItems
    );
    assert_eq!(
        ConfiguratorMode::by_index(99),
        ConfiguratorMode::ConfigurateItems
    );
}

#[test]
fn configurator_mode_text_is_coloured_and_names_the_transmission() {
    // `getTextComponent`: the configure key with the transmission's own name, in bright green.
    use crate::item::colored;
    assert_eq!(
        ConfiguratorMode::ConfigurateChemicals.text(),
        colored(
            Text::translate(
                "configurator.mekanism.configurate",
                vec![Text::translate(
                    "transmission.mekanism.chemicals",
                    Vec::new()
                )]
            ),
            EnumColor::BrightGreen
        )
    );
    assert_eq!(
        ConfiguratorMode::Wrench.text(),
        colored(
            Text::translate("configurator.mekanism.wrench", Vec::new()),
            EnumColor::Pink
        )
    );
    assert!(ConfiguratorMode::Empty.text().style.color.is_some());
}

#[test]
fn configurator_mode_cycles_in_declaration_order() {
    assert_eq!(
        ConfiguratorMode::Wrench.adjust(1),
        ConfiguratorMode::ConfigurateItems
    );
    assert_eq!(
        ConfiguratorMode::ConfigurateItems.adjust(-1),
        ConfiguratorMode::Wrench
    );
    assert!(ConfiguratorMode::Wrench.bypasses_sneak_use());
    assert!(!ConfiguratorMode::Rotate.bypasses_sneak_use());
}

#[test]
fn energized_bar_shows_the_charge_at_vanilla_width() {
    // ContainerType.ENERGY: 13 pixels at full, 7 at half, nothing at empty.
    assert_eq!(ItemEnergized::bar_width(1_000, 1_000), 13);
    assert_eq!(ItemEnergized::bar_width(500, 1_000), 7);
    assert_eq!(ItemEnergized::bar_width(0, 1_000), 0);
    assert_eq!(ItemEnergized::bar_width(5_000, 1_000), 13);
    assert_eq!(ItemEnergized::bar_width(0, 0), 0);
    assert!(!ItemEnergized::bar_visible(0));
    assert!(ItemEnergized::bar_visible(1));
}

#[test]
fn energized_bar_hides_an_empty_item_and_paints_an_opaque_colour() {
    assert_eq!(ItemEnergized::bar(0, 1_000), None);
    let (width, color) = ItemEnergized::bar(500, 1_000).expect("half full");
    assert_eq!(width, 7);
    // `client.energyColor`'s default 0x3CFE9A, made opaque for the hook's packed ARGB.
    assert_eq!(color, 0xFF3C_FE9A);
    // A bar can never be an opaque black pixel: the alpha is set by the item, not the config.
    let (_, custom) = ItemEnergized::bar(1, 1_000).expect("any charge");
    assert_eq!(custom >> 24, 0xFF);
}

#[test]
fn gauge_dropper_shows_the_fuller_of_its_two_tanks() {
    assert_eq!(ItemGaugeDropper::bar_width((1_000, 2_000), (0, 16_000)), 7);
    assert_eq!(ItemGaugeDropper::bar_width((0, 16_000), (1_000, 2_000)), 7);
    assert!(!ItemGaugeDropper::bar_visible(false, false));
    assert!(ItemGaugeDropper::bar_visible(true, false));
    assert!(ItemGaugeDropper::bar_visible(false, true));
    // The fluid's tint wins; the chemical's is the fallback.
    assert_eq!(
        ItemGaugeDropper::bar_color(Some(0xFF_00_00), 0x00_FF_00),
        0xFF_00_00
    );
    assert_eq!(ItemGaugeDropper::bar_color(None, 0x00_FF_00), 0x00_FF_00);
}

#[test]
fn nutritional_paste_drinks_unless_it_pours() {
    // ItemNutritionalPasteBucket.use: canEat, one bucket feeds at least once, and playing mode or no
    // sneak.
    assert_eq!(BUCKET_VOLUME, 1_000);
    assert!(ItemNutritionalPasteBucket::drinks(true, 100, true, true));
    assert!(ItemNutritionalPasteBucket::drinks(true, 100, false, false));
    assert!(!ItemNutritionalPasteBucket::drinks(true, 100, false, true));
    assert!(!ItemNutritionalPasteBucket::drinks(false, 100, true, false));
    // 1000 / 2000 truncates to 0, so the bucket would feed nobody.
    assert!(!ItemNutritionalPasteBucket::drinks(
        true, 2_000, true, false
    ));
    assert!(!ItemNutritionalPasteBucket::drinks(true, 0, true, false));
}

#[test]
fn dictionary_lines_head_with_the_kind_and_list_each_tag() {
    let empty: [Identifier; 0] = [];
    assert_eq!(tag_lines(TagKind::Block, &empty), None);

    let tags = [Identifier::parse("minecraft:logs").unwrap()];
    let lines = tag_lines(TagKind::Fluid, &tags).expect("one tag");
    // The heading, then one dark-green line per tag (`DICTIONARY_KEY` with the tag's id).
    assert_eq!(
        lines,
        vec![
            Text::translate("dictionary.mekanism.tags_found.fluid", Vec::new()),
            crate::item::colored(
                Text::translate(
                    "dictionary.mekanism.key",
                    vec![Text::literal("minecraft:logs")]
                ),
                EnumColor::DarkGreen
            ),
        ]
    );
}

#[test]
fn network_reader_lists_fold_left_with_commas_and_brackets() {
    let square = |inner: Text| Text::translate("generic.mekanism.square_bracket", vec![inner]);
    // An empty set renders as `[]`.
    assert_eq!(compile_list(&[]), square(Text::literal("")));
    // One element is bracketed on its own; two fold left with the comma key.
    assert_eq!(compile_list(&["energy"]), square(Text::literal("energy")));
    assert_eq!(
        compile_list(&["energy", "fluids"]),
        square(Text::translate(
            "generic.mekanism.with_comma",
            vec![Text::literal("energy"), Text::literal("fluids")]
        ))
    );
}

#[test]
fn canteen_matches_only_when_every_tank_is_full_of_paste() {
    const PASTE: &str = "mekanism:nutritional_paste";
    // No tanks at all does not match, as Java requires a non-empty list.
    assert!(!FullCanteenItemPredicate::matches_tanks([], 64));
    assert!(FullCanteenItemPredicate::matches_tanks(
        [(Some(PASTE), 64), (Some(PASTE), 64)],
        64
    ));
    // One tank short of full, or one tank of another fluid, fails.
    assert!(!FullCanteenItemPredicate::matches_tanks(
        [(Some(PASTE), 64), (Some(PASTE), 63)],
        64
    ));
    assert!(!FullCanteenItemPredicate::matches_tanks(
        [(Some(PASTE), 64), (Some("minecraft:water"), 64)],
        64
    ));
    // An empty tank in the list fails too.
    assert!(!FullCanteenItemPredicate::matches_tanks(
        [(Some(PASTE), 64), (None, 64)],
        64
    ));
}

#[test]
fn configuration_card_round_trips_a_payload() {
    let mut config = mod_api::Compound::new();
    config.insert(
        mod_api::JavaString::from("ejector"),
        Tag::String(mod_api::JavaString::from("up")),
    );
    let data = ItemConfigurationCard::copy(
        "block.mekanism.enrichment_chamber",
        "mekanism:enrichment_chamber",
        Some(Tag::Compound(config)),
    );
    assert_eq!(
        ItemConfigurationCard::stored_block_type(&data).as_deref(),
        Some("mekanism:enrichment_chamber")
    );
    assert!(ItemConfigurationCard::stored_config(&data).is_some());
    assert_eq!(
        data.data_name_key().as_deref(),
        Some("block.mekanism.enrichment_chamber")
    );

    // An empty configuration is dropped from the payload, so two empty cards are identical.
    let bare = ItemConfigurationCard::copy(
        "name",
        "mekanism:bin",
        Some(Tag::Compound(Default::default())),
    );
    assert!(ItemConfigurationCard::stored_config(&bare).is_none());
    assert!(!bare.is_empty());
    assert!(ItemConfigurationCard::cleared().is_empty());
}

#[test]
fn tier_installer_only_upgrades_its_own_tier() {
    let basic = ItemTierInstaller::new(Some(BaseTier::Basic), BaseTier::Advanced);
    assert!(basic.upgrades(BaseTier::Basic));
    assert!(!basic.upgrades(BaseTier::Advanced));
    assert!(!basic.upgrades(BaseTier::Elite));

    // An installer with no source tier never upgrades anything.
    let none = ItemTierInstaller::new(None, BaseTier::Basic);
    assert!(!none.upgrades(BaseTier::Basic));
    assert_eq!(basic.from_tier(), Some(BaseTier::Basic));
    assert_eq!(basic.to_tier(), BaseTier::Advanced);
}

#[test]
fn robit_randomizes_only_an_unclaimed_base_skin_on_a_holiday() {
    let base = Identifier::parse(BASE_SKIN).unwrap();
    let holiday = Identifier::parse("mekanism:holiday/santa").unwrap();
    let pick = || Some(holiday.clone());

    // Off the base skin, or manually chosen, nothing changes.
    assert_eq!(
        ItemRobit::holiday_skin(
            true,
            false,
            Some(&Identifier::parse("mekanism:robit/santa").unwrap()),
            pick
        ),
        None
    );
    assert_eq!(ItemRobit::holiday_skin(true, true, Some(&base), pick), None);
    // No holiday today, nothing changes.
    assert_eq!(
        ItemRobit::holiday_skin(false, false, Some(&base), pick),
        None
    );
    // A base or missing skin on a holiday takes the pick.
    assert_eq!(
        ItemRobit::holiday_skin(true, false, Some(&base), pick),
        Some(holiday.clone())
    );
    assert_eq!(
        ItemRobit::holiday_skin(true, false, None, pick),
        Some(holiday)
    );
    // Nothing to pick leaves it alone.
    assert_eq!(
        ItemRobit::holiday_skin(true, false, Some(&base), || None),
        None
    );
}

#[test]
fn network_lines_report_counts_and_only_the_known_parts() {
    struct Info;
    impl crate::item::readers::NetworkInfo for Info {
        fn transmitters(&self) -> usize {
            4
        }
        fn acceptors(&self) -> usize {
            2
        }
        fn needed_info(&self, _: bool) -> Option<Text> {
            None
        }
        fn stored_info(&self, _: bool) -> Option<Text> {
            Some(Text::literal("500 mB"))
        }
        fn flow_info(&self, _: bool) -> Option<Text> {
            None
        }
        fn capacity(&self) -> Option<Text> {
            Some(Text::literal("8,000 mB"))
        }
    }

    // Transmitters, acceptors, buffer and capacity; needed and throughput are absent.
    let count = |key: &str, value: &str| {
        crate::item::colored(
            Text::translate(key, vec![Text::literal(value)]),
            EnumColor::Gray,
        )
    };
    assert_eq!(
        network_lines(&Info, false),
        vec![
            count("network_reader.mekanism.transmitters", "4"),
            count("network_reader.mekanism.acceptors", "2"),
            crate::item::colored(
                Text::translate(
                    "network_reader.mekanism.buffer",
                    vec![Text::literal("500 mB")]
                ),
                EnumColor::Gray
            ),
            crate::item::colored(
                Text::translate(
                    "network_reader.mekanism.capacity",
                    vec![Text::literal("8,000 mB")]
                ),
                EnumColor::Gray
            ),
        ]
    );
}

#[test]
fn reader_items_hold_their_components() {
    use crate::item::containers::ItemNutritionalPasteBucket as Bucket;
    use crate::item::{
        ItemCraftingFormula, ItemDictionary, ItemPortableQIODashboard, ItemRobit as RobitItem,
        ItemSeismicReader,
    };

    // ItemCraftingFormula.java:20 and FormulaComponent.java:30–35: nine empty slots, invalid omitted.
    let formula = ItemCraftingFormula.declaration("mekanism:crafting_formula");
    assert_eq!(
        formula.components,
        [(
            "mekanism:formula".into(),
            Some(Tag::compound([(
                "items",
                Tag::List(vec![Tag::Compound(mod_api::Compound::new()); 9])
            )]))
        )]
    );
    // A crafting formula stacks like any plain item (`ItemCraftingFormula` sets no stack size).
    assert_eq!(formula.max_stack_size, None);

    let dictionary = ItemDictionary.declaration("mekanism:dictionary");
    assert_eq!(dictionary.components[0].0, "mekanism:description");

    let reader = ItemSeismicReader.declaration("mekanism:seismic_reader");
    assert_eq!(reader.max_stack_size, Some(1));

    let dashboard = ItemPortableQIODashboard.declaration("mekanism:portable_qio_dashboard");
    assert!(
        dashboard
            .components
            .iter()
            .any(|(id, _)| id == "mekanism:insert_into_frequency")
    );

    let robit = RobitItem.declaration("mekanism:robit");
    assert_eq!(robit.components.len(), 4);

    let bucket = Bucket.declaration("mekanism:nutritional_paste_bucket");
    assert!(
        bucket
            .components
            .iter()
            .any(|(id, _)| id == "minecraft:consumable")
    );
    assert!(
        bucket
            .components
            .iter()
            .any(|(id, _)| id == "minecraft:use_remainder")
    );
}

#[test]
fn mode_components_hold_the_serialized_name() {
    use crate::item::configurator::CONFIGURATOR_MODE;
    use mod_api::Component;

    // `MekanismDataComponents.CONFIGURATOR_MODE` stores `StringRepresentable`'s name.
    assert_eq!(
        CONFIGURATOR_MODE.encode(ConfiguratorMode::ConfigurateChemicals),
        Tag::String(mod_api::JavaString::from("configurate_chemicals"))
    );
    assert_eq!(
        CONFIGURATOR_MODE.decode(&Tag::String(mod_api::JavaString::from("rotate"))),
        Some(ConfiguratorMode::Rotate)
    );
    // An unknown name decodes to nothing, so a stale component falls back to the default mode.
    assert_eq!(
        CONFIGURATOR_MODE.decode(&Tag::String(mod_api::JavaString::from("bogus"))),
        None
    );
    assert_eq!(ConfiguratorMode::Wrench.serialized_name(), "wrench");
}

#[test]
fn colors_are_distinct_per_mode() {
    assert_eq!(ConfiguratorMode::Empty.color(), EnumColor::DarkRed);
    assert_eq!(ConfiguratorMode::Rotate.color(), EnumColor::Yellow);
    assert_eq!(ConfiguratorMode::Wrench.color(), EnumColor::Pink);
    assert_eq!(
        ConfiguratorMode::ConfigurateEnergy.color(),
        EnumColor::BrightGreen
    );
}

/// `ItemGaugeDropper.MERGED_TANK_CREATOR` (`ItemGaugeDropper.java:28-35`): one fluid and one
/// chemical tank, each at `gear.gaugeDropperCapacity` (16 buckets by default) and moving
/// `gear.gaugeDroppedTransferRate` (250 mB) a tick (`GearConfig.java:188-191`).
#[test]
fn the_gauge_droppers_tanks_are_sixteen_buckets_moving_250_a_tick() {
    use crate::item::containers::GaugeDropperTanks;
    use mod_api::ResourceHandler;

    let tanks = GaugeDropperTanks::from_config();
    assert_eq!(tanks.capacity, 16 * i64::from(BUCKET_VOLUME));
    assert_eq!(tanks.transfer_rate, 250);

    // The item-side containers Java builds from those two numbers:
    // `ComponentBackedFluidTank`/`ComponentBackedChemicalTank` at slot 0 with both rate limits.
    let mut host = FakeHost::new();
    let place = held_dropper(&mut host, 7, 36);
    let water = water(&mut host);
    let fluid = ItemGaugeDropper::fluid_handler(place.clone());
    assert_eq!(fluid.size(&mut host), 1);
    assert_eq!(fluid.capacity(&mut host, 0, Some(&water)), 16_000);
    let chemical = ItemGaugeDropper::chemical_handler(place);
    assert_eq!(chemical.size(&mut host), 1);
    assert_eq!(chemical.capacity(&mut host, 0, Some(&hydrogen())), 16_000);
}

/// A chemical written through the gauge dropper's handler lands in the item's
/// `mekanism:chemicals` component: the container is `ComponentBackedResourceContainer`, whose write
/// is the component (`ComponentBackedResourceContainer.java:60-71`, the gauge dropper's
/// `attachedAccess`).
///
/// The 750 mB goes in one call although the tank moves 250 mB a tick: the item container's rate
/// limit is `createManualBypassRateLimit` (`ComponentBackedResourceContainer.java:38-40`), and a
/// capability query's manual insert is not limited.
#[test]
fn a_chemical_written_through_the_droppers_handler_lands_in_its_component() {
    use mekanism_components::containers::container_type::ContainerTypes;
    use mod_api::{HostTransaction, ResourceHandler};

    let mut host = FakeHost::new();
    let place = held_dropper(&mut host, 7, 36);
    let hydrogen = hydrogen();
    let handler = ItemGaugeDropper::chemical_handler(place.clone());
    let inserted = host
        .transaction(|host, tx| handler.insert(host, tx, &hydrogen, 750))
        .expect("the insert runs in its transaction");
    assert_eq!(inserted, 750);

    // Read back through the component, the way the datapack component stores it.
    let held = place
        .resource(&mut host)
        .expect("the dropper is still held");
    let attached = ContainerTypes::new()
        .chemical
        .get_attached(&host, &held)
        .expect("the chemical component was written");
    let tank = attached.containers().first().expect("its one tank");
    assert_eq!(tank.resource(), Some(&hydrogen));
    assert_eq!(tank.amount(), 750);
}

/// ItemGaugeDropper.java:28-35 and MergedTank.java:24-27 expose two views of one tank.
/// PacketDropperUse.java:116-133 fills and drains it through the item handler.
#[test]
fn a_dropper_switches_resource_kind_only_after_its_fluid_component_is_drained() {
    use mekanism_components::containers::container_type::ContainerTypes;
    use mod_api::{HostTransaction, ResourceHandler};

    let mut host = FakeHost::new();
    let place = held_dropper(&mut host, 7, 36);
    let fluid = ItemGaugeDropper::fluid_handler(place.clone());
    let chemical = ItemGaugeDropper::chemical_handler(place.clone());
    let water = water(&mut host);
    let hydrogen = hydrogen();
    let types = ContainerTypes::new();
    for (insert, amount, remaining) in [(true, 1_000, 1_000), (false, 999, 1), (false, 1, 0)] {
        let moved = host
            .transaction(|host, tx| {
                if insert {
                    fluid.insert(host, tx, &water, amount)
                } else {
                    fluid.extract(host, tx, &water, amount)
                }
            })
            .unwrap();
        assert_eq!(moved, amount);
        let held = place.resource(&mut host).unwrap();
        let fluids = types.fluid.get_attached(&host, &held).unwrap();
        let tank = &fluids.containers()[0];
        assert_eq!(tank.amount(), remaining);
        assert_eq!(tank.resource(), (remaining > 0).then_some(&water));
        let accepted = host
            .transaction(|host, tx| chemical.insert(host, tx, &hydrogen, 1))
            .unwrap();
        assert_eq!(accepted, u32::from(remaining == 0));
    }
    assert_eq!(
        host.transaction(|host, tx| fluid.insert(host, tx, &water, 1))
            .unwrap(),
        0
    );
}

/// PacketDropperUse.java:143-155 discards the simulated extraction when the target is full.
#[test]
fn a_full_fluid_dropper_leaves_the_source_component_intact() {
    use mod_api::{HostTransaction, ResourceHandler, resource_util::move_resources};

    let mut host = FakeHost::new();
    let source_place = held_dropper(&mut host, 7, 35);
    let target_place = held_dropper(&mut host, 7, 36);
    let source = ItemGaugeDropper::fluid_handler(source_place.clone());
    let target = ItemGaugeDropper::fluid_handler(target_place.clone());
    let water = water(&mut host);
    for (handler, amount) in [(&source, 1_000), (&target, 16_000)] {
        assert_eq!(
            host.transaction(|host, tx| handler.insert(host, tx, &water, amount))
                .unwrap(),
            amount
        );
    }
    let before = source_place.resource(&mut host).unwrap();
    let full = target_place.resource(&mut host).unwrap();
    let moved = move_resources(
        &mut host,
        &source as &dyn ResourceHandler<_>,
        &target as &dyn ResourceHandler<_>,
        |_, _| true,
        1_000,
        None,
    )
    .unwrap();
    assert_eq!(moved, 0);
    assert_eq!(source_place.resource(&mut host), Some(before));
    assert_eq!(target_place.resource(&mut host), Some(full));
}

pub(crate) fn held_item_key(host: &mut FakeHost, id: &str) -> mod_api::ItemKey {
    use mod_api::prelude::ItemsHost;
    let ids = [
        "mekanism:gauge_dropper",
        "mekanism:portable_teleporter",
        "mekanism:portable_qio_dashboard",
    ];
    host.registries
        .resolve_items(ids.map(|id| Identifier::parse(id).unwrap()))
        .unwrap();
    host.item_key(&Identifier::parse(id).unwrap()).unwrap()
}

/// A player holding one gauge dropper in `slot`: the item place every handler test reads.
fn held_dropper(host: &mut FakeHost, uuid: u128, slot: i32) -> ItemPlace {
    use mod_api::{DimensionKey, ItemStack, LevelRef, WorldEpoch};

    host.players.join(
        uuid,
        1,
        LevelRef::new(WorldEpoch::new(1), DimensionKey::OVERWORLD),
    );
    let key = held_item_key(host, "mekanism:gauge_dropper");
    host.players
        .get_mut(uuid)
        .expect("the player joined")
        .slots
        .insert(slot, ItemStack::new(key, 1).expect("one dropper"));
    ItemPlace::PlayerSlot { player: uuid, slot }
}

/// `minecraft:water` as a fluid resource.
fn water(host: &mut FakeHost) -> mod_api::FluidResource {
    use mod_api::prelude::BlockStatesHost;

    host.registries
        .resolve_fluids(["minecraft:water"])
        .expect("the fluid resolves");
    mod_api::FluidResource::of(&mod_api::FluidStack::new(
        host.fluid_key("minecraft:water").expect("the fluid key"),
        1,
    ))
}

/// A chemical resource, for the chemical tank's capacity.
fn hydrogen() -> mekanism_api::chemical::ChemicalResource {
    mekanism_api::chemical::ChemicalResource::of(
        Identifier::parse("mekanism:hydrogen").expect("a valid id"),
    )
    .expect("hydrogen is a chemical")
}
