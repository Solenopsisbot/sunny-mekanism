// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

use super::*;
use mekanism_menus::live;
use mekanism_test_host::TestHost;
use mod_api::prelude::{BlockEntitiesHost, PlayersHost};
use mod_api::testing::FakeHost;
use mod_api::{BlockEntityRef, PlayerRef};

const CHAMBER: &str = "mekanism:enrichment_chamber";

type RegisteredMachine = (MachinePart, live::MenuAttachments);

struct Fixture {
    id: &'static str,
    result: Arc<Mutex<Option<RegisteredMachine>>>,
    payloads: bool,
}

#[mod_api::__subscriptions]
impl mod_api::Hooks for Fixture {
    fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
        let key = r
            .register_attachment_type(mod_api::AttachmentDescriptor::new(
                MACHINE_STATE_ATTACHMENT,
                no_machine,
            ))
            .unwrap();
        let data = r
            .register_attachment_type(mod_api::AttachmentDescriptor::new(
                MACHINE_MENU_ATTACHMENT,
                no_menu_slots,
            ))
            .unwrap();
        let part = MachinePart::new(self.id, key, data, None);
        let block = mekanism_blocks::block_type(self.id).unwrap();
        mekanism_registration::BlockEntityRegister::for_block(r, block.entry())
            .server_ticker_only()
            .part_with_state(part.clone())
            .build()
            .unwrap();
        *self.result.lock().unwrap() = Some((part, live::register(r).unwrap()));
        if self.payloads {
            mekanism_network::to_client::tile::register(&mut r.payload_handlers().registrar("1"));
        }
    }
}

fn with_part(id: &'static str, run: impl FnOnce(MachinePart, live::MenuAttachments)) {
    let result = Arc::new(Mutex::new(None));
    let entries = |payloads| {
        vec![mod_api::ModEntry::new(
            "mekanism",
            Box::new(Fixture {
                id,
                result: result.clone(),
                payloads,
            }),
        )]
    };
    // Register the sender only in the installed load. The preliminary registration probe
    // in with_mods has a different epoch and the channel keeps the first token it receives.
    mod_api::testing::with_mods(entries(false).into(), || {
        mod_api::__private::part_tests::install_parts_fixture(&entries(id == e3b::MINER_MENU))
            .unwrap();
        let (part, openings) = result.lock().unwrap().take().unwrap();
        run(part, openings);
    });
}

fn resident(host: &mut FakeHost, id: &str, pos: [i32; 3]) -> BlockEntityRef {
    host.level.block_entity(pos).of_type(id);
    host.block_entity(host.level.level(), pos).unwrap()
}

#[test]
fn enrichment_load_sizes_the_vector_and_only_dirty_slots_are_written() {
    // MekanismTileContainer.java:35–36 delegates to the tile. In Sunrise words:
    // TileEntityMekanism.java:932–935,954–973 gives 3 redstone + 7 energy (three longs and one int).
    // TileEntityElectricMachine.java:52–57 and TileEntityRecipeMachine.java:174–177 add four
    // warnings and XP containment. TileEntityProgressMachine.java:80–83 puts progress at 15
    // and its maximum at 16. Sunrise's active flag occupies the final word, for 18 in all.
    const PROGRESS: usize = 15;
    with_part(CHAMBER, |part, _| {
        let mut host = FakeHost::new();
        let level = host.level.level();
        let pos = [321, 65, -432];
        let entity = resident(&mut host, CHAMBER, pos);
        let mut saved = mod_api::Compound::new();
        saved.insert("progress".into(), mod_api::Tag::Int(31));
        let machine = machine_value(&mut host, CHAMBER, pos, Some(&saved)).unwrap();
        let state = machine.state();
        let value = Arc::new(Mutex::new(machine));
        let slots = part.initial_menu_values(&mut host, entity, &value).unwrap();
        let mut expected = entity.data_slots(&host).unwrap();
        assert_eq!(expected.len(), 18);
        assert_eq!(&expected[PROGRESS..PROGRESS + 2], &[31, 200]);
        // Overwrite every slot so that even a redundant write of an unchanged value is visible.
        expected.fill(-999);
        assert_eq!(entity.set_data_slots(&mut host, expected.clone()), Ok(true));
        state.lock().progress = 32;
        part.write_menu_values(&mut host, entity, level, pos, &slots);
        expected[PROGRESS] = 32;
        assert_eq!(entity.data_slots(&host).unwrap(), expected);
        assert_eq!(
            entity.set_data_slot(&mut host, PROGRESS as u32, -999),
            Ok(true)
        );
        expected[PROGRESS] = -999;
        part.write_menu_values(&mut host, entity, level, pos, &slots);
        assert_eq!(entity.data_slots(&host).unwrap(), expected);
    });
}

#[test]
fn replacement_retires_the_old_gui_handler_and_unload_retires_its_successor() {
    struct Handler;
    impl GuiInteraction for Handler {}
    // The terminal callback has only level access. No block lookup is valid for the old handle.
    struct Departed;
    impl mod_api::LevelHost for Departed {
        fn block_entity_data(&self, _: BlockEntityRef) -> Option<mod_api::Compound> {
            None
        }
    }
    impl mod_api::LevelRandomHost for Departed {}

    with_part(CHAMBER, |_, _| {
        let mut host = FakeHost::new();
        let pos = [323, 65, -432];
        let old = resident(&mut host, CHAMBER, pos);
        let kind = old.kind(&host).unwrap();
        install_interaction(old, Arc::new(Handler));
        host.level.remove_block_entity(pos).unwrap();
        let fresh = resident(&mut host, CHAMBER, pos);
        assert_ne!(fresh, old);
        install_interaction(fresh, Arc::new(Handler));
        assert!(gui_interaction::handler(old).is_some());
        mod_api::dispatch_set_removed(
            &mut Departed,
            kind,
            mod_api::BlockPos::new(pos[0], pos[1], pos[2]),
            old,
        );
        assert!(gui_interaction::handler(old).is_none());
        assert!(gui_interaction::handler(fresh).is_some());
        let saved = mod_api::Compound::new();
        // Removal routes by the supplied kind. Unload routes by the saved data's type name,
        // which the game resolves after content loading.
        mod_api::__private::resolve_block_entity_types([CHAMBER], |id| {
            (id == CHAMBER).then_some(())
        })
        .unwrap();
        host.level.remove_block_entity(pos).unwrap();
        let detached = mod_api::DetachedBlockEntityData::new(CHAMBER, &saved);
        assert_eq!(detached.view().kind(), Some(kind));
        mod_api::dispatch_on_chunk_unloaded(
            mod_api::HostSide::Server(&mut host),
            pos,
            fresh,
            detached.view(),
        );
        assert!(gui_interaction::handler(fresh).is_none());
    });
}

/// MekanismContainer.java:647–690 sends a full set to the opening's player, then just
/// the dirty properties. Compare the actual application bytes after decoding the envelope.
fn check_packet(host: &TestHost, index: usize, player: PlayerRef, expected: &[(i16, Vec<u8>)]) {
    use mekanism_network::property::PropertyData;
    use mekanism_network::to_client::container::UpdateContainer;
    let record = &host.fake.payloads[index];
    assert_eq!(record.player, player);
    assert_eq!(record.id.0, "mekanism:update_container");
    let packet = mod_api::wire::Reader::decode::<UpdateContainer>(&record.bytes).unwrap();
    let opened = host.fake.menus.for_player(player).unwrap();
    assert_eq!(Some(packet.menu), opened.menu.opening(host));
    let data: Vec<_> = packet
        .data
        .into_iter()
        .map(|property| {
            let PropertyData::ByteArray { property, value } = property else {
                panic!("expected a tracked byte-array property");
            };
            (property, value)
        })
        .collect();
    assert_eq!(data, expected);
}

#[test]
fn digital_miner_button_opens_a_bounded_window_and_sends_its_player_the_changed_payload() {
    // The production channel holds the first registered sender in a process-wide OnceLock.
    // Give it one actual load independent of tests that probe the full mod's registration.
    const CHILD: &str = "MEKANISM_N32_MINER_WINDOW_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                std::thread::current().name().unwrap(),
                "--nocapture",
            ])
            .env(CHILD, "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    with_part(e3b::MINER_MENU, miner_window);
}

fn miner_window(part: MachinePart, openings: live::MenuAttachments) {
    use mekanism_api::{lang::MekanismLang, text::LangEntry};
    use mekanism_machines::{
        base::{Recipes, energy_attribute},
        conversions::EnergyConversionTable,
    };
    use mekanism_network::to_server::{
        button::ClickedTileButton, gui::GuiInteractionItem, misc::ServerActions,
    };
    use mekanism_tile::gui_interaction::{InteractionOutcome, ordinal};

    let mut fake = FakeHost::new();
    let pos = [-322, 72, 435];
    let level = fake.level.level();
    let tile = resident(&mut fake, e3b::MINER_MENU, pos);
    let stone = crate::gear_test_target(&mut fake);
    fake.join(7232, 31);
    fake.join(7233, 32);
    let player = fake.player(7232).unwrap();
    let kind = fake
        .registries
        .menu_type("mekanism:digital_miner_config", 14)
        .unwrap();
    let block = mekanism_blocks::block_type(e3b::MINER_MENU).unwrap();
    let mut miner = mekanism_miner::MinerTile::new(
        block,
        energy_attribute(block),
        Arc::new(EnergyConversionTable::new(Recipes::installed())),
    )
    .unwrap();
    miner.miner_mut().update_from_search(47);
    let value: MachineAttachment = Arc::new(Mutex::new(Box::new(MachineTileOf(miner))));
    let slots = part.initial_menu_values(&mut fake, tile, &value).unwrap();
    let initial = tile.data_slots(&fake).unwrap();
    assert_eq!(initial.len(), 22);
    assert_eq!(&initial[9..14], &[10, 0, 60, 0, 0]);
    assert_eq!(initial[20], 47);

    let mut host = TestHost::from(fake);
    // PacketTileButtonPress.java:55–61, DigitalMinerConfigContainer.java:24–32.
    assert!(
        crate::actions::Actions
            .tile_button(
                &mut host,
                player,
                tile,
                ClickedTileButton::DigitalMinerConfig
            )
            .unwrap()
    );
    let opened = host.fake.menus.for_player(player).unwrap();
    assert_eq!(opened.kind, kind);
    assert_eq!(opened.title, MekanismLang::MinerConfig.translate());
    assert_eq!(opened.pos, Some(pos));
    assert_eq!(opened.data, initial[..14]);
    let menu = opened.menu;
    let mut expected = opened.data.clone();
    openings
        .opened(
            &mut host.fake,
            menu,
            player.uuid(),
            Some("minecraft:overworld"),
            Some(pos),
            Some(e3b::MINER_CONFIG_MENU),
        )
        .unwrap();
    openings.declared(&host.fake, menu, 14).unwrap();

    part.write_menu_values(&mut host, tile, level, pos, &slots);
    assert_eq!(host.fake.payloads.len(), 1);
    // TileEntityDigitalMiner.java:1262,1274–1275. Two absent stacks and an empty filter list.
    check_packet(
        &host,
        0,
        player,
        &[(20, vec![0]), (21, vec![0]), (22, vec![0; 4])],
    );

    {
        let mut machine = lock_machine(&value);
        let arms = machine.gui_arms().unwrap();
        assert_eq!(
            arms.consume(&mut host.fake, ordinal::SET_RADIUS, 7),
            InteractionOutcome::Handled
        );
        assert_eq!(
            arms.consume(&mut host.fake, ordinal::RESET_BUTTON, 0),
            InteractionOutcome::Handled
        );
        assert_eq!(
            arms.consume_item(
                &mut host.fake,
                GuiInteractionItem::DigitalMinerInverseReplaceItem.tag() as u16,
                Some(&stone)
            ),
            InteractionOutcome::Handled
        );
    }
    part.write_menu_values(&mut host, tile, level, pos, &slots);
    let data = tile.data_slots(&host.fake).unwrap();
    assert_eq!((data[9], data[20]), (7, 0));
    assert_eq!(host.window_writes, [9]);
    expected[9] = 7;
    assert_eq!(host.fake.menus.get(menu).unwrap().data, expected);
    let mut encoded = mod_api::wire::Writer::new();
    encoded.put(&Some(stone));
    assert_eq!(host.fake.payloads.len(), 2);
    check_packet(&host, 1, player, &[(20, encoded.into_bytes())]);
    part.write_menu_values(&mut host, tile, level, pos, &slots);
    assert_eq!(host.fake.payloads.len(), 2);
    openings.closed(&mut host.fake, menu).unwrap();
}
