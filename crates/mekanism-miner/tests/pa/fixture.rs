// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! A real level, the E3b production MachinePart, and the vanilla oak_planks recipe.
use mekanism::content::{self, MachineFamily, MachinePart, e3b, storage};
use mod_api::{BlockEntityPartState, Hooks, HostSide, HostTransaction, ItemStack};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, OnceLock};

const BLOCK: &str = e3b::ASSEMBLICATOR_MENU;
const POS: [i32; 3] = [0, 120, 0];

#[derive(Default)]
pub struct Fixture {
    part: OnceLock<MachinePart>,
    step: AtomicU8,
}

#[mod_api::sunrise_mod]
impl Hooks for Fixture {
    fn blocks(&self, _: &mod_api::RegistrationContext, e: &mut mod_api::BlocksEvent<'_>) {
        e.register(mod_api::Block::new(BLOCK, "minecraft:stone"))
            .unwrap();
    }

    fn items(&self, _: &mod_api::RegistrationContext, e: &mut mod_api::ItemsEvent<'_>) {
        e.register(mod_api::Item::new(
            "mekanism:crafting_formula",
            "minecraft:paper",
        ))
        .unwrap();
    }

    fn component_types(
        &self,
        ctx: &mod_api::RegistrationContext,
        e: &mut mod_api::ComponentTypesEvent<'_>,
    ) {
        mekanism::Mekanism.component_types(ctx, e);
    }

    fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
        let state = r
            .register_attachment_type(mod_api::AttachmentDescriptor::new(
                content::MACHINE_STATE_ATTACHMENT,
                content::no_machine,
            ))
            .unwrap();
        let menu = r
            .register_attachment_type(mod_api::AttachmentDescriptor::new(
                content::MACHINE_MENU_ATTACHMENT,
                content::no_menu_slots,
            ))
            .unwrap();
        let layout = e3b::E3b.storage_layout(BLOCK).unwrap();
        let part = MachinePart::new(BLOCK, state, menu, Some(layout));
        self.part.set(part.clone()).unwrap();
        let kind = r
            .block_entity_type(BLOCK)
            .blocks(&[BLOCK])
            .ticker_when(|_, _, side| side == mod_api::LogicalSide::Server)
            .build();
        r.block_entity_part_with_state(&kind, part).unwrap();
        r.place_provider(
            storage::MACHINE_SLOT_PROVIDER,
            Arc::new(storage::MachineSlotProvider),
        );
        storage::declare_container(
            r,
            e3b::MENUS.iter().find(|menu| menu.block == BLOCK).unwrap(),
            layout,
        );
    }

    fn level_tick_post(&self, side: HostSide, e: &mut mod_api::LevelTickPostEvent) {
        let HostSide::Server(host) = side else { return };
        let step = self.step.load(Ordering::Relaxed);
        if step >= 3 {
            return;
        }
        let Some(entity) = host.block_entity(e.level, POS) else {
            return;
        };
        let Some(value) = self
            .part
            .get()
            .unwrap()
            .state(host, entity, Arc::clone)
            .ok()
        else {
            return;
        };
        let mut tile = content::lock_machine(&value);
        if tile.container_slots().len() != 35 {
            return;
        }
        // TileEntityFormulaicAssemblicator.java:167–201. Stage an external grid edit after
        // construction, so the next machine tick must observe it through its resident handler.
        match step {
            0 => {
                host.transaction(|host, tx| {
                    for (i, id) in [(0, "mekanism:crafting_formula"), (19, "minecraft:oak_log")] {
                        let key = host
                            .item_key(&mod_api::Identifier::parse(id).unwrap())
                            .unwrap();
                        entity
                            .set_item_slot(host, tx, i, Some(ItemStack::of(key)))
                            .unwrap();
                    }
                    Ok::<_, ()>(())
                })
                .unwrap();
            }
            1 => {
                assert_eq!(
                    tile.menu_value("has_recipe"),
                    Some(mekanism_tile::menu_data::MenuScalar::Bool(true))
                );
                tile.gui_arms().unwrap().consume(
                    host,
                    mekanism_tile::gui_interaction::ordinal::ENCODE_FORMULA,
                    0,
                );
                let encoded = entity.item_slot(host, 0).unwrap().unwrap();
                assert!(
                    encoded
                        .components()
                        .unwrap()
                        .as_nbt()
                        .contains_key(&mod_api::JavaString::from("mekanism:formula"))
                );
            }
            2 => {
                assert_eq!(
                    tile.menu_value("has_valid_formula"),
                    Some(mekanism_tile::menu_data::MenuScalar::Bool(true))
                );
                tile.gui_arms().unwrap().consume(
                    host,
                    mekanism_tile::gui_interaction::ordinal::CRAFT_SINGLE,
                    0,
                );
                assert!(entity.item_slot(host, 19).unwrap().is_none());
                let out = entity.item_slot(host, 28).unwrap().unwrap();
                assert_eq!(
                    (out.item().id(host), out.count()),
                    (Some("minecraft:oak_planks"), 4)
                );
                std::fs::write(
                    std::env::var_os("N29_RESULT").unwrap(),
                    "encoded oak_log; crafted 4 oak_planks",
                )
                .unwrap();
            }
            _ => unreachable!(),
        }
        self.step.store(step + 1, Ordering::Relaxed);
    }
}
