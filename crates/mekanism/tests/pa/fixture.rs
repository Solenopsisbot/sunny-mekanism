// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Chamber transfer sentinels. Only the N62 seam supplies registrations and binds its own menu.
use mekanism::content::{self, MachineMenu, MachinePart, storage};
use mod_api::{
    BlockEntityPartState, Hooks, HostBlockStates, HostTransaction, ItemPlace, ItemResource,
    MenuSlotBacking,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

pub const BLOCK: &str = "mekanism:enrichment_chamber";
// TileEntityElectricMachine.java:100–108 and TileComponentUpgrade.java:257–262.
pub const LAYOUT: storage::MachineStorageLayout =
    storage::MachineStorageLayout::new(&[None, None, Some(0), Some(1), Some(2)], &[0, 2], &[1, 2]);

#[derive(Default)]
pub struct Fixture {
    part: OnceLock<MachinePart>,
    pending: Mutex<Option<PendingOpen>>,
    seeded: AtomicBool,
    client_synced: AtomicBool,
}

// pa_storage registers the standalone N62 fixture without starting a game.
fn seam() -> bool {
    std::env::var_os("PA_CASE").is_none_or(|name| name == "n62")
}

impl Fixture {
    fn resident(
        &self,
        host: &dyn mod_api::Host,
        entity: mod_api::BlockEntityRef,
    ) -> content::MachineAttachment {
        if seam() {
            self.part
                .get()
                .unwrap()
                .state(host, entity, Arc::clone)
                .unwrap()
        } else {
            content::machine_of(host, entity).expect("production chamber resident")
        }
    }
}

struct PendingOpen {
    menu: mod_api::MenuRef,
    level: mod_api::LevelRef,
    pos: [i32; 3],
}

#[mod_api::sunrise_mod]
impl Hooks for Fixture {
    fn blocks(&self, _: &mod_api::RegistrationContext, event: &mut mod_api::BlocksEvent<'_>) {
        if !seam() {
            return;
        }
        // The shared machine block part resolves the itemless bounding block at startup.
        let mut bounding = mod_api::Block::new(
            mekanism::base::tag_cache::BOUNDING_BLOCK_ID,
            "minecraft:stone",
        );
        bounding.item = false;
        event.register(bounding).unwrap();
        event
            .register(mod_api::Block::new(BLOCK, "minecraft:stone"))
            .unwrap();
    }

    fn client_setup(
        &self,
        context: &mut dyn mod_api::ClientSetupContext,
        event: &mut mod_api::ClientSetupEvent,
    ) {
        if !seam() {
            return;
        }
        mekanism::Mekanism.client_setup(context, event);
    }

    fn component_types(
        &self,
        context: &mod_api::RegistrationContext,
        event: &mut mod_api::ComponentTypesEvent<'_>,
    ) {
        if !seam() {
            return;
        }
        mekanism::Mekanism.component_types(context, event);
    }

    fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
        if !seam() {
            return;
        }
        mekanism::registration::register_particles(r);
        content::register_screens(r);
        let key = r
            .register_attachment_type(mod_api::AttachmentDescriptor::new(
                content::MACHINE_STATE_ATTACHMENT,
                content::no_machine,
            ))
            .unwrap();
        let data = r
            .register_attachment_type(mod_api::AttachmentDescriptor::new(
                content::MACHINE_MENU_ATTACHMENT,
                content::no_menu_slots,
            ))
            .unwrap();
        let part = MachinePart::new(BLOCK, key, data, Some(LAYOUT));
        self.part.set(part.clone()).unwrap();
        let parts = content::machine_parts(r);
        part.register(r, &parts);
        r.place_provider(
            storage::MACHINE_SLOT_PROVIDER,
            Arc::new(storage::MachineSlotProvider),
        );
        storage::declare_container(
            r,
            &MachineMenu {
                block: BLOCK,
                slots: 5,
                inputs: &[0, 2],
                outputs: &[1, 2],
            },
            LAYOUT,
        );
    }

    fn container_opened(
        &self,
        _: &mut dyn mod_api::ServerHost,
        event: &mut mod_api::ContainerOpenedEvent<'_>,
    ) -> mod_api::Flow {
        eprintln!("N62 server admitting {} at {:?}", event.kind, event.pos);
        mod_api::Flow::Continue
    }

    fn player_container_open(
        &self,
        host: &mut dyn mod_api::ServerHost,
        event: &mut mod_api::PlayerContainerOpenEvent<'_>,
    ) {
        eprintln!(
            "N62 server opened {} at {:?}, handle {:?}",
            event.menu_type, event.pos, event.menu
        );
        if event.menu_type != BLOCK {
            return;
        }
        let menu = event.menu.unwrap();
        let level = host.level(event.dimension).unwrap();
        let entity = host.block_entity(level, event.pos.unwrap()).unwrap();
        let value = self.resident(host, entity);
        let reopen = std::env::var_os("PA_REOPEN").is_some();
        if !reopen {
            assert!(!self.seeded.swap(true, Ordering::Relaxed), "already seeded");
            let item = |id| {
                let key = host
                    .item_key(&mod_api::Identifier::parse(id).unwrap())
                    .unwrap();
                ItemResource::of(&mod_api::ItemStack::new(key, 1).unwrap())
            };
            let stone = item("minecraft:stone");
            let iron = item("minecraft:iron_ingot");
            let (handlers, upgrades) = {
                let machine = content::lock_machine(&value);
                (machine.container_slots(), machine.upgrades().unwrap())
            };
            host.transaction(|host, tx| {
                use mekanism_api::resource::LargeResourceStack;
                for (index, count) in [1, 3, 2].into_iter().enumerate() {
                    handlers[index].set_contents(
                        LargeResourceStack::of(stone.clone(), count).unwrap(),
                        Some((host, tx)),
                    )?;
                }
                for (slot, count) in [(upgrades.input_slot(), 2), (upgrades.output_slot(), 4)] {
                    slot.base().set_contents(
                        LargeResourceStack::of(iron.clone(), count).unwrap(),
                        Some((host, tx)),
                    )?;
                }
                Ok::<_, mod_api::InvalidTransactionContext>(())
            })
            .expect("seed resident handler and upgrade slots");
        }
        if seam() {
            LAYOUT.back_open_menu(host, event);
        }
        for (slot, expected) in [2, if reopen { 3 } else { 4 }].into_iter().enumerate() {
            let backing = menu.slot_backing(host, slot);
            let amount = ItemPlace::MenuSlot { menu, slot }.amount(host);
            eprintln!(
                "N62 open slot {slot}: backing={backing:?}, provider amount={amount}, expected={expected}"
            );
            assert!(matches!(backing, Some(MenuSlotBacking::Place(_))));
            assert_eq!(
                amount, expected,
                "server upgrade provider at menu slot {slot}"
            );
        }
        eprintln!("N62 server verification pending for {level:?}");
        *self.pending.lock().unwrap() = Some(PendingOpen {
            menu,
            level,
            pos: event.pos.unwrap(),
        });
    }

    fn level_tick_post(
        &self,
        side: mod_api::HostSide<'_>,
        event: &mut mod_api::LevelTickPostEvent,
    ) {
        let mod_api::HostSide::Server(host) = side else {
            return;
        };
        let mut pending = self.pending.lock().unwrap();
        let Some(open) = pending.as_ref() else { return };
        let same_level = event.level == open.level;
        eprintln!(
            "N62 server verification: pending=true, tick level={:?}, same_level={same_level}",
            event.level
        );
        if !same_level {
            return;
        }
        // The open callback binds the places. The server sync copies the providers' stacks
        // into the menu after that turn, so a synchronous read during opening sees empty slots.
        let menu = open.menu;
        let stacks = [0, 1].map(|slot| menu.slot(host, slot).flatten().map(|s| s.count()));
        let backings = [0, 1].map(|slot| menu.slot_backing(host, slot));
        let amounts = [0, 1].map(|slot| (ItemPlace::MenuSlot { menu, slot }).amount(host));
        let bound = backings
            .iter()
            .all(|b| matches!(b, Some(MenuSlotBacking::Place(_))));
        eprintln!(
            "N62 server verification: backings={backings:?}, bound={bound}, provider amounts={amounts:?}, displayed={stacks:?}"
        );
        if !bound {
            drop(pending);
            panic!("server lost upgrade slot bindings before verification: {backings:?}");
        }
        if stacks[0].is_none() {
            return;
        }
        let PendingOpen { menu, level, pos } = pending.take().unwrap();
        drop(pending);
        let entity = host.block_entity(level, pos).expect("chamber still loaded");
        let value = self.resident(host, entity);
        let reopen = std::env::var_os("PA_REOPEN").is_some();
        let handler = content::lock_machine(&value).container_slots();
        assert_eq!(handler.len(), 3);
        for (index, handler) in handler.iter().enumerate() {
            handler.refresh_container(host).unwrap();
            assert_eq!(
                menu.slot(host, index + 2).flatten(),
                handler.as_item_stack()
            );
        }
        assert_eq!(handler[0].amount_as_int(), 1);
        assert_eq!(handler[2].amount_as_int(), 2);
        assert_eq!(
            menu.slot(host, 0)
                .flatten()
                .expect("synced upgrade input")
                .count(),
            2
        );
        let result = handler[1].as_item_stack().unwrap();
        let upgrade = menu.slot(host, 1).flatten().expect("synced upgrade output");
        assert_ne!(result.item(), upgrade.item());
        assert_eq!(
            (result.count(), upgrade.count()),
            if reopen { (2, 3) } else { (3, 4) }
        );
        eprintln!("N62 read all five slots; checking rollback and sided extraction");
        let place = ItemPlace::MenuSlot { menu, slot: 1 };
        let upgrade = ItemResource::of(&upgrade);
        let original = result.clone();
        let aborted = host.transaction(|host, tx| {
            handler[1]
                .set_contents(Default::default(), Some((host, tx)))
                .unwrap();
            assert!(entity.item_slot(host, 1).unwrap().is_none());
            assert_eq!(place.extract(host, tx, &upgrade, 1).unwrap(), 1);
            Err::<(), _>(())
        });
        assert!(matches!(
            aborted,
            Err(mod_api::TransactionError::Aborted(()))
        ));
        assert_eq!(handler[1].as_item_stack(), Some(original.clone()));
        assert_eq!(entity.item_slot(host, 1).unwrap(), Some(original.clone()));
        assert_eq!(place.amount(host), if reopen { 3 } else { 4 });
        // In the standalone N62 seam (`faces: None`), Down exposes every handler slot by raw index.
        // In the production chamber (P14 `Face::io`), Down is the energy face (`[2]`) while output
        // (`[1]`) is exposed on `RelativeSide::Right` (`West` for default `North` facing) at
        // face-local slot 0.
        let hopper = if seam() {
            ItemPlace::BlockEntity {
                level,
                pos,
                side: Some(mod_api::Direction::Down),
                slot: 1,
            }
        } else {
            let facing = level
                .block_state(host, pos)
                .and_then(|state| {
                    let states = host.block_states();
                    match state.property(&states, "facing").ok().flatten()? {
                        "north" => Some(mod_api::Direction::North),
                        "south" => Some(mod_api::Direction::South),
                        "west" => Some(mod_api::Direction::West),
                        "east" => Some(mod_api::Direction::East),
                        _ => None,
                    }
                })
                .unwrap_or(mod_api::Direction::North);
            let output_side = mekanism_api::RelativeSide::Right.direction(facing);
            ItemPlace::BlockEntity {
                level,
                pos,
                side: Some(output_side),
                slot: 0,
            }
        };
        host.transaction(|host, tx| {
            assert_eq!(hopper.extract(host, tx, &upgrade, 1).unwrap(), 0);
            if !seam() {
                let down = ItemPlace::BlockEntity {
                    level,
                    pos,
                    side: Some(mod_api::Direction::Down),
                    slot: 0,
                };
                assert_eq!(
                    down.extract(host, tx, &ItemResource::of(&original), 1)
                        .unwrap(),
                    0
                );
            }
            if !reopen {
                assert_eq!(
                    hopper
                        .extract(host, tx, &ItemResource::of(&original), 1)
                        .unwrap(),
                    1
                );
                assert_eq!(place.extract(host, tx, &upgrade, 1).unwrap(), 1);
            }
            Ok::<_, ()>(())
        })
        .unwrap();
        std::fs::write(
            std::env::var_os("PA_RESULT").unwrap(),
            if reopen { "reopen" } else { "first open" },
        )
        .unwrap();
    }

    fn client_tick_post(
        &self,
        host: &mut dyn mod_api::ClientHost,
        _: &mut mod_api::ClientTickPostEvent,
    ) {
        let Some(menu) = host.local_player().and_then(|p| p.container_menu(host)) else {
            return;
        };
        if menu.kind(host).flatten().as_deref() != Some(BLOCK) {
            return;
        }
        if self.client_synced.load(Ordering::Relaxed) {
            return;
        }
        for (index, count) in [2, 3, 1, 2, 2].into_iter().enumerate() {
            let id = if index < 2 {
                "minecraft:iron_ingot"
            } else {
                "minecraft:stone"
            };
            let key = host
                .item_key(&mod_api::Identifier::parse(id).unwrap())
                .unwrap();
            if menu.slot(host, index) != Some(mod_api::ItemStack::new(key, count)) {
                return;
            }
        }
        let marker = std::path::PathBuf::from(std::env::var_os("PA_RESULT").unwrap());
        std::fs::write(marker.with_extension("client"), b"synced").unwrap();
        self.client_synced.store(true, Ordering::Relaxed);
    }
}
