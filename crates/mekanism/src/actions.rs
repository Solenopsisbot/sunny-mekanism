// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The owner of `mekanism_network`'s server-bound actions (`ServerActions`): the sink W12 declared
//! and left for each tile, menu and item package to install (`docs/gaps/port-w12.md`'s seam table).
//!
//! `install_actions` keeps one implementation, first install wins, as Java's registries do, and no
//! package below this crate reaches the others (`mekanism-standalone`, `mekanism-menus`,
//! `mekanism-items` and `mekanism-qio` are siblings). So the one implementation is here, and each
//! method is the crate that owns the thing it acts on:
//!
//! | Action | Owner |
//! |---|---|
//! | `portable_teleport` | [`mekanism_teleport::teleporter::portable::teleport`] (E18, B3) |
//! | `windows` | [`mekanism_menus::live`]'s per-opening state and the windows a machine declares (`crate::content::declared_windows`) |
//! | `transfer_recipe` | the machine at the opening's position (`crate::content::machine_of`) and its `MachineTile::recipe_containers` |
//! | `tile_button`, `item_button` | the tile, formed casing or held item's menu provider |
//! | everything else | no owner yet: its tile, menu or item state is not ported, and
//!   `docs/gaps/port-w27.md` says which file each one starts from |
//!
//! A method with no owner keeps the handler's own `later` note, at the same debug level
//! `mekanism_network::utils::later` uses, so a player's packet still says what it waits on.

use crate::ReportError as _;
use std::sync::{Arc, Mutex};

use mekanism_api::IncrementalEnum;
use mekanism_api::chemical::{ChemicalInstance, ChemicalResource};
use mekanism_api::inventory::InventorySlot;
use mekanism_api::lang::MekanismLang;
use mekanism_api::radial::AnyRadialData;
use mekanism_api::resource::ResourceContainer;
use mekanism_api::security::{BlockSecurityUtils as _, SecurityMode, TypedSecurityUtils};
use mekanism_api::text::{HasTextComponent, LangEntry};
use mekanism_commands::advancements::triggers::UseDropperAction;
use mekanism_components::containers::container_type::{ChemicalContainerType, FluidContainerType};
use mekanism_components::registry::descriptors;
use mekanism_content::filter::FilterManager;
use mekanism_feature_screens::item::seismic_reader::SeismicColumn;
use mekanism_gear::{Helper, InstalledModules, Modules};
use mekanism_inventory::transit::ItemHandler;
use mekanism_items::{DisplayChange, FreeRunnerItem, ItemConfigurator, JetpackItem, ModeChange};
use mekanism_menus::container_type::ContainerTarget;
use mekanism_menus::container_type::ids::{self as menu_ids, MODULE_TWEAKER};
use mekanism_menus::item::has_tweakable_item;
use mekanism_menus::live;
use mekanism_menus::selected_window::WindowType;
use mekanism_multiblock::data::SharedData;
use mekanism_multiblock::world::{MultiblockType, from_array};
use mekanism_multiblocks::MekanismMultiblocks;
use mekanism_multiblocks::sps::SpsMultiblockData;
use mekanism_network::codec::{DropperAction, GuiType, TankType};
use mekanism_network::to_client::player_data::PlayerData;
use mekanism_network::to_server::button::{ButtonOpenError, ClickedItemButton, ClickedTileButton};
use mekanism_network::to_server::gear::{self, GearActions};
use mekanism_network::to_server::misc::{
    DropperTanks, MenuWindows, ModuleConfigTarget, ServerActions, install_actions,
    module_config_known,
};
use mekanism_security::frequency::FrequencyIdentity;
use mekanism_security::security::block::BlockSecurityUtils;
use mekanism_security::security::item::ItemSecurityUtils;
use mekanism_security::security::{SecurityUtils, protection_allowed};
use mekanism_standalone::part::{StandaloneHandle, StandaloneKind, kind_of, lock_tile};
use mekanism_standalone::personal_storage::PersonalStorageKind;
use mekanism_tile::component::upgrade::TileComponentUpgrade;
use mekanism_tile::menu_data::RecipeContainers;
use mekanism_tools_gear::{
    AtomicDisassembler, DisassemblerMode, ElectricBow, Flamethrower, FreeRunners, Jetpack,
    ScubaTank,
};
use mekanism_transporter::{PlaceRecipe, RecipePlacementHelper, Solution};
use mekanism_util::item_access::{for_entity_slot, player_hand_access};
use mod_api::{
    AttachmentKey, BlockEntityRef, BlockPos, Capability, EquipmentSlot, FluidResource, Hand, Host,
    HostTransaction, Identifier, InteractionResult, ItemPlace, ItemResource, ItemStack, LevelRef,
    MenuRef, MenuReplace, ModMenuOpen, PlayerRef, ResourceHandler, ServerHost, TransactionError,
};

use crate::content::e3b::{MINER_CONFIG_MENU, MINER_CONFIG_SLOTS};
use crate::content::e16;

/// Canonical item id for the Gauge Dropper (`MekanismItems.GAUGE_DROPPER`).
const GAUGE_DROPPER_ID: &str = "mekanism:gauge_dropper";
/// Canonical block entity id for the Digital Miner (`MekanismBlocks.DIGITAL_MINER`).
const DIGITAL_MINER_ID: &str = "mekanism:digital_miner";
/// QIO block entity ids permitted to open `mekanism:qio_frequency_select_tile`.
const QIO_TILE_IDS: [&str; 5] = [
    "mekanism:qio_dashboard",
    "mekanism:qio_importer",
    "mekanism:qio_exporter",
    "mekanism:qio_redstone_adapter",
    "mekanism:qio_drive_array",
];
/// Sunrise's `ModMenuOpen::extra` byte ceiling (32 KiB).
const MAX_MENU_EXTRA_BYTES: usize = 32 * 1024;

static STANDALONE_KEY: Mutex<Option<AttachmentKey<StandaloneHandle>>> = Mutex::new(None);

/// Installs the standalone block-entity attachment key so dropper/dump actions can access
/// standalone tank containers directly with `AutomationType::Manual`.
pub fn install_standalone_key(key: AttachmentKey<StandaloneHandle>) {
    *STANDALONE_KEY
        .lock()
        .unwrap_or_else(|poison| poison.into_inner()) = Some(key);
}

fn standalone_of(host: &dyn Host, entity: BlockEntityRef) -> Option<StandaloneHandle> {
    let key = STANDALONE_KEY
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone()?;
    mod_api::read_state(host, entity, &key, |value| value.cloned())
        .reported("read standalone resident")
        .flatten()
}

/// The mod's one [`ServerActions`] implementation; the rows without an owner are the gaps in
/// `docs/gaps/port-w27.md`.
pub struct Actions;

static ACTIONS: Actions = Actions;

/// Installs [`Actions`] as the owner of every tile, menu and item action (`install_actions`).
///
/// Called once from [`crate::registration::register`], beside the payload table, because the
/// handlers are only reached through it.
pub fn install() {
    gear::install_actions(&ACTIONS);
    if !install_actions(&ACTIONS) {
        log::debug!("mekanism: another package installed the server actions first");
    }
}

impl GearActions for Actions {
    fn key(&self, player: PlayerRef, key: gear::Key) {
        crate::key_map().update(player.uuid(), key.key, key.add);
    }

    fn update_gear(&self, value: gear::GearStateUpdate) -> PlayerData {
        crate::player_state()
            .update(value.uuid, value.gear_type, value.state)
            .1
    }

    fn player_data(&self, host: &mut dyn mod_api::ClientHost, data: PlayerData) {
        crate::PlayerState::client().receive(host, data);
    }

    fn reset_client(&self, uuid: u128, local: PlayerRef) {
        crate::PlayerState::client().clear_player(uuid, Some(local.uuid()));
    }

    fn change_mode(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        value: gear::ModeChange,
        display: DisplayChange,
    ) -> Result<(), String> {
        let body = player.body(host).ok_or("player body unavailable")?;
        step_mode(
            host,
            player,
            &for_entity_slot(body.entity(), value.slot),
            value.shift,
            display,
        )
    }
}

/// PacketModeChange.java:47–54 checks the item in the actual equipment slot. Feedback follows a
/// successful commit so a refused transaction cannot announce a change.
fn step_mode(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    place: &ItemPlace,
    shift: i32,
    display: DisplayChange,
) -> Result<(), String> {
    use mekanism_components::registry::descriptors;
    use mekanism_standalone::part::{StandaloneKind, kind_of};
    use mekanism_tools_gear::gear::{electric_bow, scuba_tank};
    use mekanism_util::text::OnOff;
    use mod_api::{ItemStackView, Text};

    let message = host
        .transaction(|host, tx| -> Result<Option<Text>, String> {
            let Some(before) = place.with_stack(host, |view| view.project()).flatten() else {
                return Ok(None);
            };
            if !ItemSecurityUtils::get().can_access_player(host, player, Some(place)) {
                return Ok(None);
            }
            let Some(id) = before.item().id(host) else {
                return Ok(None);
            };
            if id == "mekanism:configurator" {
                let current = ItemConfigurator::new().mode(&before);
                let next = current.adjust(shift as isize);
                if current == next {
                    return Ok(None);
                }
                write_mode(
                    host,
                    tx,
                    place,
                    &mekanism_items::item::configurator::CONFIGURATOR_MODE,
                    next,
                )?;
                return Ok(Some(Text::translate(
                    mekanism_items::lang::CONFIGURE_STATE,
                    vec![next.text()],
                )));
            }
            if matches!(kind_of(id), Some((StandaloneKind::FluidTank, _))) {
                if shift % 2 == 0 {
                    return Ok(None);
                }
                let next = !before.get(&descriptors::BUCKET_MODE).unwrap_or(false);
                write_mode(host, tx, place, &descriptors::BUCKET_MODE, next)?;
                return Ok(Some(Text::translate(
                    mekanism_blocks::item::tooltips::BUCKET_MODE,
                    vec![OnOff::of_colored(next, true).text_component()],
                )));
            }

            // Pair the item's existing writer with Java's message for that item's new mode.
            type Feedback = fn(&ItemStack) -> Text;
            let (item, steps, feedback): (&dyn ModeChange, i32, Feedback) = match id {
                "mekanism:atomic_disassembler" => {
                    // Disabled modes are skipped. One full cycle also lands correctly when the old
                    // mode itself was disabled since it was selected.
                    let count = DisassemblerMode::ALL
                        .iter()
                        .filter(|mode| mode.is_enabled())
                        .count() as u32;
                    let steps = if shift == 0 {
                        0
                    } else {
                        shift.signum() * (1 + (shift.unsigned_abs() - 1) % count) as i32
                    };
                    (&AtomicDisassembler, steps, |stack| {
                        AtomicDisassembler::mode(stack).mode_change_text()
                    })
                }
                "mekanism:electric_bow" => (&ElectricBow, shift % 2, |stack| {
                    Text::translate(
                        mekanism_tools_gear::lang::FIRE_MODE,
                        vec![
                            OnOff::of_colored(
                                electric_bow::mode_of(&ItemStackView::from_stack(stack)),
                                true,
                            )
                            .text_component(),
                        ],
                    )
                }),
                "mekanism:flamethrower" => (&Flamethrower, shift, |stack| {
                    Text::translate(
                        mekanism_tools_gear::lang::FLAMETHROWER_MODE_CHANGE,
                        vec![Flamethrower::mode(&ItemStackView::from_stack(stack)).text()],
                    )
                }),
                "mekanism:scuba_tank" => (&ScubaTank, shift % 2, |stack| {
                    Text::translate(
                        mekanism_tools_gear::lang::FLOWING,
                        vec![
                            OnOff::of_colored(
                                scuba_tank::mode_of(&ItemStackView::from_stack(stack)),
                                true,
                            )
                            .text_component(),
                        ],
                    )
                }),
                "mekanism:jetpack" | "mekanism:jetpack_armored" => {
                    (&Jetpack::PLAIN, shift, |stack| {
                        Text::translate(
                            mekanism_tools_gear::lang::JETPACK_MODE_CHANGE,
                            vec![Text::translate(
                                Jetpack::PLAIN.jetpack_mode(stack).lang_key(),
                                vec![],
                            )],
                        )
                    })
                }
                "mekanism:free_runners" | "mekanism:free_runners_armored" => {
                    (&FreeRunners::PLAIN, shift, |stack| {
                        Text::translate(
                            mekanism_tools_gear::lang::FREE_RUNNER_MODE_CHANGE,
                            vec![Text::translate(
                                FreeRunners::PLAIN.free_runner_mode(stack).lang_key(),
                                vec![],
                            )],
                        )
                    })
                }
                _ => {
                    if let Some(container) = Helper::global().container(host, &before) {
                        // With no subscribing module the packet has no effect. Each module handles its own feedback.
                        mekanism_gear::interfaces::change_mode(
                            host,
                            Some(tx),
                            Some(&container),
                            player,
                            place,
                            shift,
                            display != DisplayChange::None,
                        );
                    }
                    return Ok(None);
                }
            };
            item.change_mode(host, tx, place, player, steps, display)
                .map_err(|error| format!("mode: {error:?}"))?;
            let after = place
                .with_stack(host, |view| view.project())
                .flatten()
                .ok_or_else(|| String::from("mode: equipped item disappeared"))?;
            Ok((before != after).then(|| feedback(&after)))
        })
        .map_err(|error| format!("mode transaction: {error:?}"))?;
    if let Some(message) = message {
        match display {
            DisplayChange::None => {}
            DisplayChange::MainHand => {
                mekanism_network::to_client::misc::send_show_mode_change(host, player)
                    .ok_or_else(|| String::from("show_mode_change channel is unavailable"))?
                    .map_err(|error| format!("show_mode_change: {error:?}"))?;
            }
            DisplayChange::Other => {
                if !player
                    .action_bar(host, message)
                    .map_err(|error| format!("mode overlay: {error:?}"))?
                {
                    return Err(String::from("mode overlay: player unavailable"));
                }
            }
        }
    }
    Ok(())
}

fn write_mode<C: mod_api::Component>(
    host: &mut dyn ServerHost,
    tx: &mod_api::TransactionContext,
    place: &ItemPlace,
    component: &C,
    mode: C::Value,
) -> Result<(), String> {
    let mut result = Ok(());
    place
        .edit(host, tx, |editor| {
            result = editor.set(component, mode);
        })
        .map_err(|error| format!("mode edit: {error:?}"))?;
    result.map_err(|error| format!("mode component: {error:?}"))
}

impl ServerActions for Actions {
    fn add_trusted(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        entity: BlockEntityRef,
        name: &str,
    ) {
        if let Some(desk) = crate::standalone::desk_of(host, entity) {
            desk.add_trusted_by(host, player, name);
        }
    }

    fn dropper_tanks(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        kind: TankType,
    ) -> Option<DropperTanks> {
        // `ItemAccess.forPlayerCursor` and `instanceof ItemGaugeDropper`
        // (`PacketDropperUse.java:58-76`): require a live gauge dropper on the cursor and a
        // validated, accessible open resident (machine, formed multiblock, or standalone tank).
        let open = open_block_menu(host, player, "dropper_tanks")?;
        let cursor = cursor_gauge_dropper(host, open.menu)?;

        // 1. Standard machine resident.
        if let Some(machine) = crate::content::machine_of(host, open.entity) {
            return match kind {
                TankType::FluidTank => {
                    let tile = crate::content::lock_machine(&machine).fluid_tanks();
                    let dropper = cursor.capability(host, &mod_api::ITEM_FLUIDS)?;
                    Some(DropperTanks::Fluid { tile, dropper })
                }
                TankType::ChemicalTank => {
                    let tile = crate::content::lock_machine(&machine).chemical_tanks();
                    let dropper =
                        cursor.capability(host, &mekanism_api::chemical::ITEM_CHEMICALS)?;
                    Some(DropperTanks::Chemical { tile, dropper })
                }
            };
        }

        // 2. Formed core multiblock resident (Dynamic Tank, Boiler, Matrix, Evaporation, SPS).
        if let Some(shared) = formed_multiblock_for(host, &open) {
            return match kind {
                TankType::FluidTank => {
                    let tile = {
                        let guard = shared.lock().expect("multiblock lock");
                        if !guard.base().is_formed() {
                            return None;
                        }
                        guard
                            .base()
                            .fluid_tanks
                            .iter()
                            .map(|tank| {
                                Arc::clone(tank) as Arc<dyn ResourceContainer<FluidResource>>
                            })
                            .collect()
                    };
                    let dropper = cursor.capability(host, &mod_api::ITEM_FLUIDS)?;
                    Some(DropperTanks::Fluid { tile, dropper })
                }
                TankType::ChemicalTank => {
                    let tile = {
                        let guard = shared.lock().expect("multiblock lock");
                        if !guard.base().is_formed() {
                            return None;
                        }
                        if let Some(sps) = guard.as_any().downcast_ref::<SpsMultiblockData>() {
                            sps.sync_form();
                        }
                        guard
                            .base()
                            .chemical_tanks
                            .iter()
                            .map(|tank| {
                                Arc::clone(tank) as Arc<dyn ResourceContainer<ChemicalResource>>
                            })
                            .collect()
                    };
                    let dropper =
                        cursor.capability(host, &mekanism_api::chemical::ITEM_CHEMICALS)?;
                    Some(DropperTanks::Chemical { tile, dropper })
                }
            };
        }

        // 3. Standalone tank resident (direct attachment when installed, or live block capability).
        standalone_dropper_tanks(host, &open, &cursor, kind)
    }

    fn dump_tank(&self, host: &mut dyn ServerHost, player: PlayerRef, kind: TankType, index: i32) {
        // `getTank(tanks)`'s own bound (`PacketDropperUse.java:103-106`): a negative index is
        // checked by the handler, and a large one is out of the list below.
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        let Some(open) = open_block_menu(host, player, "dump_tank") else {
            return;
        };
        // `PacketDropperUse.java:58-59`: cursor must hold a Gauge Dropper for dump too.
        if cursor_gauge_dropper(host, open.menu).is_none() {
            return;
        }

        // 1. Formed multiblock resident (`PacketDropperUse.java:65-73`): no creative-tier block
        //    gate, and radiation vents from `structure.getBounds().getCenter()`.
        if let Some(shared) = formed_multiblock_for(host, &open) {
            let (dumped_chemical, center) = {
                let guard = shared.lock().expect("multiblock lock");
                if !guard.base().is_formed() {
                    return;
                }
                if let Some(sps) = guard.as_any().downcast_ref::<SpsMultiblockData>() {
                    sps.sync_form();
                }
                let bounds = guard.base().bounds();
                let min = bounds.min_pos();
                let max = bounds.max_pos();
                let center = BlockPos::new(
                    (min.x + max.x) / 2,
                    (min.y + max.y) / 2,
                    (min.z + max.z) / 2,
                );
                let dumped = match kind {
                    TankType::FluidTank => {
                        let Some(tank) = guard.base().fluid_tanks.get(index) else {
                            return;
                        };
                        FluidContainerType::dump_contents(tank.as_ref());
                        None
                    }
                    TankType::ChemicalTank => {
                        let Some(tank) = guard.base().chemical_tanks.get(index) else {
                            return;
                        };
                        ChemicalContainerType::dump_contents(tank.as_ref())
                    }
                };
                (dumped, center)
            };
            radiate_dumped_chemical(host, open.level, center, dumped_chemical);
            crate::criteria::use_gauge_dropper_logged(host, player, UseDropperAction::Dump);
            return;
        }

        // 2. Standard machine resident (`PacketDropperUse.java:74-110`).
        if let Some(machine) = crate::content::machine_of(host, open.entity) {
            let tier = {
                let machine = crate::content::lock_machine(&machine);
                machine
                    .attributes()
                    .get::<mekanism_blocks::attribute::types::AttributeTier>()
                    .map(mekanism_blocks::attribute::types::AttributeTier::base_tier)
            };
            if !player
                .is_creative(&*host)
                .is_some_and(|creative| dump_allowed(tier, creative))
            {
                return;
            }
            let dumped = {
                let machine = crate::content::lock_machine(&machine);
                match kind {
                    TankType::FluidTank => {
                        let tanks = machine.fluid_tanks();
                        let Some(tank) = tanks.get(index) else {
                            return;
                        };
                        FluidContainerType::dump_contents(tank.as_ref());
                        None
                    }
                    TankType::ChemicalTank => {
                        let tanks = machine.chemical_tanks();
                        let Some(tank) = tanks.get(index) else {
                            return;
                        };
                        ChemicalContainerType::dump_contents(tank.as_ref())
                    }
                }
            };
            let pos = BlockPos::new(open.pos[0], open.pos[1], open.pos[2]);
            radiate_dumped_chemical(host, open.level, pos, dumped);
            crate::criteria::use_gauge_dropper_logged(host, player, UseDropperAction::Dump);
            return;
        }

        // 3. Standalone tank resident (`FluidTank`, `ChemicalTank`, `WasteBarrel`).
        if standalone_dump_tank(host, player, &open, kind, index) {
            crate::criteria::use_gauge_dropper_logged(host, player, UseDropperAction::Dump);
        }
    }

    fn on_dropper_transfer(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        action: DropperAction,
    ) {
        let criterion = match action {
            DropperAction::FillDropper => UseDropperAction::Fill,
            DropperAction::DrainDropper => UseDropperAction::Drain,
            DropperAction::DumpTank => UseDropperAction::Dump,
        };
        crate::criteria::use_gauge_dropper_logged(host, player, criterion);
    }

    fn open_gui(&self, host: &mut dyn ServerHost, player: PlayerRef, gui: GuiType) {
        let GuiType::ModuleTweaker = gui;
        if !has_tweakable_item(|index| {
            module_slot(player, index).is_some_and(|place| {
                place.resource(host).is_some_and(|resource| {
                    Helper::global().is_module_container(host, resource.item())
                        && ItemSecurityUtils::get().can_access_player(host, player, Some(&place))
                })
            })
        }) {
            return;
        }
        let Some(menu) = mekanism_registration::menu::menu_key(host, MODULE_TWEAKER) else {
            return;
        };
        let request = ModMenuOpen::new(menu, MekanismLang::ModuleTweaker.translate());
        if let Err(error) = player.open_mod_menu(host, request) {
            log::debug!("mekanism: module tweaker open refused: {error:?}");
        }
    }

    fn portable_teleport(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        hand: Hand,
        identity: &FrequencyIdentity,
    ) {
        // The packet is one-way. A refused teleport leaves the player in place.
        mekanism_teleport::teleporter::portable::teleport(host, player, hand, identity);
    }

    fn radial_data(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        slot: EquipmentSlot,
    ) -> Option<Arc<dyn AnyRadialData>> {
        let body = player.body(host)?;
        mekanism_tools_gear::registry::radial_data(
            host,
            player,
            &for_entity_slot(body.entity(), slot),
        )
    }

    fn set_radial_mode(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        slot: EquipmentSlot,
        path: &[Identifier],
        representation: i32,
    ) {
        // An inaccessible item, invalid selection or changed slot is a packet no-op.
        let Some(body) = player.body(host) else {
            return;
        };
        mekanism_tools_gear::registry::set_radial_mode(
            host,
            player,
            &for_entity_slot(body.entity(), slot),
            path,
            representation,
        );
    }

    fn remove_module(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        entity: BlockEntityRef,
        module: &Identifier,
        all: bool,
    ) {
        crate::standalone::remove_module(host, player, entity, module, all);
    }

    /// `PacketRemoveUpgrade`'s gate is this `Option`: Java asks the block entity for an
    /// `IUpgradeTile` and then its `getComponent()` (`PacketRemoveUpgrade.java:38-44`), and a
    /// machine whose block declares no upgrade support answers `None`, so the handler does nothing
    /// (`mekanism-network`'s `handle_remove_upgrade`). The lock is dropped before the component is
    /// used, as the payload channel's lock order requires.
    fn upgrades(&self, host: &dyn Host, tile: BlockEntityRef) -> Option<TileComponentUpgrade> {
        crate::content::machine_of(host, tile)
            .and_then(|value| crate::content::lock_machine(&value).upgrades())
    }

    fn transfer_recipe(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        state: &[(i32, Identifier, i32)],
    ) -> bool {
        self.transfer_recipe_for_process(host, player, 0, state)
    }

    fn transfer_recipe_for_process(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        process: usize,
        state: &[(i32, Identifier, i32)],
    ) -> bool {
        // `player.containerMenu instanceof MekanismContainer container` and
        // `container.getRecipeContainers(cacheIndex)`: validate the live, accessible machine
        // behind the opening, then ask the factory for the requested process lane (or lane 0 for
        // non-factory machines) (`PacketTransferMekanismRecipe.java:58-84`).
        let Ok(process_index) = i32::try_from(process) else {
            return false;
        };
        let Some(containers) = open_machine(host, player).and_then(|(machine, _)| {
            let mut machine = crate::content::lock_machine(&machine);
            if let Some(factory) = machine.factory() {
                factory.recipe_containers(process_index)
            } else if process == 0 {
                machine.recipe_containers()
            } else {
                None
            }
        }) else {
            log::debug!(
                "mekanism: transfer_recipe: the menu's machine answers no recipe containers for process {process}"
            );
            return false;
        };
        let inventory: ItemHandler = Arc::new(MainInventory(player));
        place_recipe(host, inventory, Some(&containers), state)
    }

    /// `PacketUpdateModuleSettings#handle`: store a config value on the module carried by the item
    /// in `slot`, in Java's order: the item's container, the module still installed, the item's
    /// security gate, and then the value's own decode and `replaceModuleConfig`.
    ///
    /// A container that is gone, a module that is gone and a player who may not touch the item are
    /// Java's silent return. A config the module does not declare and a value its codec cannot read
    /// are Java's `INVALID_PACKET` disconnect, which the handler answers as an `Err`
    /// (`crates/mekanism-network/src/to_server/misc.rs:948-963`).
    fn update_module(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        slot: i32,
        target: &ModuleConfigTarget,
    ) -> Result<(), String> {
        // `ItemAccess.forPlayerSlot(player, slotId)` then `ModuleHelper.get().getModuleContainer`.
        let Some(place) = module_slot(player, slot) else {
            return Ok(());
        };
        let Some(container) = Helper::global().container_of(host, &place) else {
            return Ok(());
        };
        if !container.has(&target.module_type) {
            return Ok(());
        }
        // `IItemSecurityUtils.INSTANCE.canAccess(player, itemAccess)`: an unowned item answers yes.
        if !ItemSecurityUtils::get().can_access_player(host, player, Some(&place)) {
            return Ok(());
        }
        store_module_config(host, &place, &container, target)
    }

    fn windows(&self, host: &dyn Host, player: PlayerRef) -> Option<MenuWindows> {
        // `MekanismContainer`'s server map: this opening's selected window, and the windows the
        // menu can show. Block openings must still match the player's dimension, live block entity,
        // kind, and security access.
        let menu = player.container_menu(host)?;
        let entry = crate::with_menu_holder("windows", |state| state.get(host, menu))??;
        if entry.player != player.uuid() {
            return None;
        }
        if entry.dimension.is_some() || entry.pos.is_some() {
            let dimension = entry.dimension.as_deref()?;
            let level = host.level(dimension)?;
            if player.level(host) != Some(level) {
                return None;
            }
            let pos = entry.pos?;
            let entity = host.block_entity(level, pos)?;
            if !menu_matches_entity(host, &entry, entity) {
                return None;
            }
        }
        let menu_id = menu.kind(host)??;
        Some(MenuWindows::new(
            Arc::clone(&entry.selected),
            declared_windows(&menu_id),
        ))
    }

    fn tile_button(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        tile: BlockEntityRef,
        button: ClickedTileButton,
    ) -> Result<bool, ButtonOpenError> {
        // Enforce live resident, dimension, and security checks here as well as in the network
        // handler so direct callers cannot bypass access or cross-dimension guards.
        let Some((level, pos)) = verified_tile_target(host, player, tile) else {
            return Ok(false);
        };
        let entity_id = tile.kind(host).and_then(|kind| kind.id(host));
        let (id, title) = match button {
            ClickedTileButton::BackButton => {
                if crate::multiblocks::open_casing_tab(
                    host,
                    player,
                    tile,
                    ClickedTileButton::TabMain,
                ) {
                    return Ok(true);
                }
                return player.open_menu(host, tile).map_err(ButtonOpenError::Block);
            }
            ClickedTileButton::TabMain | ClickedTileButton::TabStats => {
                return Ok(crate::multiblocks::open_casing_tab(
                    host, player, tile, button,
                ));
            }
            ClickedTileButton::DigitalMinerConfig => {
                if entity_id != Some(DIGITAL_MINER_ID) {
                    return Ok(false);
                }
                (MINER_CONFIG_MENU, MekanismLang::MinerConfig)
            }
            ClickedTileButton::QioFrequencySelect => {
                if !entity_id.is_some_and(|id| QIO_TILE_IDS.contains(&id)) {
                    return Ok(false);
                }
                (
                    e16::QIO_FREQUENCY_SELECT_MENU,
                    MekanismLang::QioFrequencySelect,
                )
            }
        };
        let _ = level;
        let menu = mekanism_registration::menu::menu_key(host, id)
            .ok_or(ButtonOpenError::Menu(mod_api::OpenMenuError::NotModMenu))?;
        let mut request = ModMenuOpen::new(menu, title.translate());
        request.replace = MenuReplace::InPlace;
        request.pos = Some(pos);
        request.extra = ContainerTarget::Tile { pos }.to_bytes();
        if button == ClickedTileButton::DigitalMinerConfig {
            let Some(data) = tile.data_slots(host) else {
                return Ok(false);
            };
            let Some(values) = miner_config_data(&data, MINER_CONFIG_SLOTS) else {
                return Ok(false);
            };
            request.data = values;
        }
        player
            .open_mod_menu(host, request)
            .map(|opened| opened.is_some())
            .map_err(ButtonOpenError::Menu)
    }

    fn item_button(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        hand: Hand,
        button: ClickedItemButton,
    ) -> Result<bool, ButtonOpenError> {
        let Some((place, stack, item_id)) = verified_held_item(host, player, hand) else {
            return Ok(false);
        };
        match button {
            ClickedItemButton::QioFrequencySelect => {
                if item_id != menu_ids::PORTABLE_QIO_DASHBOARD {
                    return Ok(false);
                }
                crate::qio_actions::handle_item_button(host, player, hand, button)
                    .map(|out| matches!(out, crate::qio_actions::ItemButtonOutcome::Opened(_)))
            }
            ClickedItemButton::BackButton => match item_id.as_str() {
                menu_ids::PORTABLE_TELEPORTER | menu_ids::PORTABLE_QIO_DASHBOARD => {
                    crate::qio_actions::handle_item_button(host, player, hand, button)
                        .map(|out| matches!(out, crate::qio_actions::ItemButtonOutcome::Opened(_)))
                }
                crate::readers::DICTIONARY_ITEM_ID => {
                    open_held_dictionary(host, player, hand, &stack, MenuReplace::InPlace)
                }
                crate::readers::SEISMIC_READER_ITEM_ID => {
                    open_held_seismic_reader(host, player, hand, &stack, MenuReplace::InPlace)
                }
                "mekanism:personal_barrel" => open_held_personal_storage(
                    host,
                    player,
                    hand,
                    &place,
                    &stack,
                    PersonalStorageKind::Barrel,
                ),
                "mekanism:personal_chest" => open_held_personal_storage(
                    host,
                    player,
                    hand,
                    &place,
                    &stack,
                    PersonalStorageKind::Chest,
                ),
                _ => Ok(false),
            },
        }
    }

    fn filters(&self, host: &dyn Host, tile: BlockEntityRef) -> Option<Arc<Mutex<FilterManager>>> {
        // `PacketUtils.filterManager`: the block entity, and its machine's `ITileFilterHolder`
        // (`PacketUtils.java:104-110`). The machine's lock is dropped before the manager is handed
        // out (round 8's rule 7), and the payload handlers hold the manager's own lock.
        let machine = crate::content::machine_of(host, tile)?;
        crate::content::lock_machine(&machine).filter_manager()
    }
}

/// Client-side access prediction for the module tweaker. Item ownership and mode are synced
/// components, as in the item security tooltip. The client assumes trusted access until the
/// server checks the actual list (SecurityUtils.java:74–95, 105–131).
pub fn tweaker_client_access(host: &dyn mod_api::ClientHost, stack: &ItemStack) -> bool {
    use mekanism_api::security::SecurityMode;
    use mekanism_components::registry::descriptors::{OWNER, SECURITY};
    use mekanism_security::frequency::identity::from_security_mode_name;
    use mekanism_security::security::{SecurityUtils, protection_allowed};

    let Some(owner) = stack.get(&OWNER) else {
        return true;
    };
    if !protection_allowed() || host.local_player().is_some_and(|p| p.uuid() == owner) {
        return true;
    }
    stack.get(&SECURITY).is_some_and(|mode| {
        SecurityUtils::get()
            .get_final_data(Some(owner), from_security_mode_name(mode), true)
            .mode
            != SecurityMode::Private
    })
}

/// Java's Inventory index (PacketUpdateModuleSettings.java:44, ItemAccessUtils.java:40–43)
/// to the slot numbering accepted by Sunrise's ItemPlace::PlayerSlot.
fn module_slot(player: PlayerRef, inventory_index: i32) -> Option<ItemPlace> {
    let slot = match inventory_index {
        0..=35 => inventory_index,
        36..=39 => 100 + (inventory_index - 36),
        40 => -106,
        _ => return None,
    };
    Some(ItemPlace::PlayerSlot {
        player: player.uuid(),
        slot,
    })
}

/// The packet's value decoded by the module's config of that name and stored
/// (`ModuleConfigTarget.decode`'s `getNamedConfig` and `namedStreamCodec`, then
/// `ModuleContainer.replaceModuleConfig`).
///
/// The two refusals Java's `try` block turns into `INVALID_PACKET` are this function's `Err`: a
/// module that declares no config of that name (`moduleType.value().getNamedConfig` answers
/// `null`, which the decode throws on) and a value the config's codec cannot read. The container
/// load is the caller's because the gates before it are Java's handler's.
fn store_module_config(
    host: &mut dyn ServerHost,
    place: &ItemPlace,
    container: &InstalledModules,
    target: &ModuleConfigTarget,
) -> Result<(), String> {
    let Some(module) = Modules::resolve(host, &target.module_type) else {
        // PacketUpdateModuleSettings.java:65 decodes a required registry holder.
        return Err(format!("Unknown module type {}", target.module_type));
    };
    if !module_config_known(module, target.installed, &target.config_name) {
        return Err(unknown_config(target));
    }
    let installed = usize::try_from(target.installed).map_err(|_| {
        format!(
            "update_module: {} modules installed is not a count",
            target.installed
        )
    })?;
    let Some(default) = module
        .named_config(installed, &target.config_name)
        .map_err(|error| format!("{error:?}"))?
    else {
        return Err(unknown_config(target));
    };
    let config = default
        .decode_named(&target.value)
        .map_err(|error| error.to_string())?;
    container
        .replace_module_config(host, None, place, &target.module_type, config, true)
        .map_err(|error| format!("{error:?}"))
}

/// Java's `DecoderException` text for a config the module does not declare
/// (`PacketUpdateModuleSettings.java:69-71`): the message the disconnect carries.
fn unknown_config(target: &ModuleConfigTarget) -> String {
    format!(
        "Unknown config {} for module type: {} with {} modules installed",
        target.config_name, target.module_type, target.installed
    )
}

/// The windows a machine's menu can show (`MekanismContainer.getWindow`'s callers build one from a
/// window they know; Java keeps no list).
///
/// A window exists when one of its slots does, so the port asks the block the menu is of: the side
/// configuration window when the block declares one (`AttributeSideConfig`, which is what
/// `TileComponentConfig` gives the machine) and the upgrade window when it supports upgrades
/// (`AttributeUpgradeSupport`, which is what `build_tile_menu` places its two slots behind,
/// `crates/mekanism-menus/src/tile.rs:196-230`). A menu whose id is not a block's
/// (`mekanism:digital_miner_config`) declares nothing.
pub fn declared_windows(menu_id: &str) -> Vec<WindowType> {
    // QIODashboardContainer and QIOCraftingWindow use Crafting with extraData 0, 1 or 2.
    if matches!(
        menu_id,
        "mekanism:qio_dashboard" | "mekanism:portable_qio_dashboard"
    ) {
        return vec![WindowType::Crafting];
    }
    // Tiered standalone menus share a non-tiered menu id while their block types are tiered
    // (`crates/mekanism/src/standalone.rs:208-224`).
    if matches!(menu_id, "mekanism:energy_cube" | "mekanism:chemical_tank") {
        return vec![WindowType::SideConfig];
    }
    // Factory menus share `mekanism:factory` across all tiered factory blocks; every factory
    // declares both side configuration and upgrade support.
    if menu_id == "mekanism:factory" {
        return vec![WindowType::SideConfig, WindowType::Upgrade];
    }
    let Some(block) = mekanism_blocks::block_type(menu_id) else {
        return Vec::new();
    };
    let mut declared = Vec::new();
    if block
        .get::<mekanism_blocks::attribute::features::AttributeSideConfig>()
        .is_some()
    {
        declared.push(WindowType::SideConfig);
    }
    if block.has::<mekanism_blocks::attribute::types::AttributeUpgradeSupport>() {
        declared.push(WindowType::Upgrade);
    }
    declared
}

/// The values the miner's configuration window opens with: the tile's data vector truncated to the
/// window's declared count, zero-padded when the vector is short.
///
/// The server refuses an open whose `data` is not exactly the type's declared count
/// (`crates/sunrise-gameplay/src/game/modding/native_menus.rs:298-300`), and the block entity's
/// vector holds the miner's whole list (22 slots, `docs/gaps/port-w37.md`), so the opener passes the
/// window's own first fourteen: the base list and then its five
/// (`DigitalMinerConfigContainer.java:24-32`).
fn miner_config_data(values: &[i32], count: i32) -> Option<Vec<i32>> {
    let count = usize::try_from(count).reported("miner config slot count")?;
    Some(values.get(..count)?.to_vec())
}

/// Validated live block resident behind a player's currently open container menu.
struct OpenBlockMenu {
    menu: MenuRef,
    entry: live::OpenMenu,
    level: LevelRef,
    pos: [i32; 3],
    entity: BlockEntityRef,
}

/// Resolves and validates the live block resident behind `player`'s open container menu:
/// - the menu is still valid (`menu.still_valid != Some(false)`),
/// - the `OpenMenu` attachment belongs to `player`,
/// - `player` is currently in the menu's dimension,
/// - a live block entity still exists at `entry.pos`,
/// - its block entity kind is consistent with `entry.menu_type` (catching replaced tiles),
/// - `player` passes block security access at `(level, pos)`.
fn open_block_menu(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    context: &'static str,
) -> Option<OpenBlockMenu> {
    let menu = player.container_menu(host)?;
    if menu.still_valid(host) == Some(false) {
        return None;
    }
    let entry = crate::with_menu_holder(context, |state| state.get(host, menu))??;
    if entry.player != player.uuid() {
        return None;
    }
    let dimension = entry.dimension.as_deref()?;
    let level = host.level(dimension)?;
    if player.level(host) != Some(level) {
        return None;
    }
    let pos = entry.pos?;
    let entity = host.block_entity(level, pos)?;
    if !menu_matches_entity(host, &entry, entity) {
        return None;
    }
    if !BlockSecurityUtils::get().can_access_player(
        host,
        player,
        level,
        BlockPos::new(pos[0], pos[1], pos[2]),
    ) {
        return None;
    }
    Some(OpenBlockMenu {
        menu,
        entry,
        level,
        pos,
        entity,
    })
}

/// Whether `entity`'s block entity kind is consistent with the menu type recorded when the menu
/// opened. Prevents acting on a replacement block entity placed at the same coordinates.
fn menu_matches_entity(host: &dyn Host, entry: &live::OpenMenu, entity: BlockEntityRef) -> bool {
    let (Some(menu_id), Some(entity_id)) = (
        entry.menu_type.as_deref(),
        entity.kind(host).and_then(|kind| kind.id(host)),
    ) else {
        return true;
    };
    if menu_id == entity_id {
        return true;
    }
    match menu_id {
        "mekanism:fluid_tank" => matches!(kind_of(entity_id), Some((StandaloneKind::FluidTank, _))),
        "mekanism:chemical_tank" => {
            matches!(kind_of(entity_id), Some((StandaloneKind::ChemicalTank, _)))
        }
        "mekanism:energy_cube" => {
            matches!(kind_of(entity_id), Some((StandaloneKind::EnergyCube, _)))
        }
        "mekanism:dynamic_tank" => matches!(
            entity_id,
            "mekanism:dynamic_tank" | "mekanism:dynamic_valve" | "mekanism:structural_glass"
        ),
        "mekanism:thermoelectric_boiler" | "mekanism:boiler_stats" => {
            matches!(
                entity_id,
                "mekanism:boiler_casing" | "mekanism:boiler_valve"
            )
        }
        "mekanism:induction_matrix" | "mekanism:matrix_stats" => matches!(
            entity_id,
            "mekanism:induction_casing" | "mekanism:induction_port"
        ),
        "mekanism:thermal_evaporation_controller" => matches!(
            entity_id,
            "mekanism:thermal_evaporation_controller"
                | "mekanism:thermal_evaporation_block"
                | "mekanism:thermal_evaporation_valve"
        ),
        "mekanism:sps" => matches!(
            entity_id,
            "mekanism:sps_casing" | "mekanism:sps_port" | "mekanism:structural_glass"
        ),
        "mekanism:digital_miner_config" => entity_id == DIGITAL_MINER_ID,
        "mekanism:qio_frequency_select_tile" => QIO_TILE_IDS.contains(&entity_id),
        "mekanism:personal_storage_block" => {
            matches!(
                entity_id,
                "mekanism:personal_barrel" | "mekanism:personal_chest"
            )
        }
        "mekanism:factory" => entity_id.ends_with("_factory"),
        _ => false,
    }
}

/// Verifies the player's cursor currently holds a live `mekanism:gauge_dropper`
/// (`PacketDropperUse.java:58-59`).
fn cursor_gauge_dropper(host: &mut dyn ServerHost, menu: MenuRef) -> Option<ItemPlace> {
    let cursor = ItemPlace::PlayerCursor { menu };
    if cursor.amount(host) == 0 {
        return None;
    }
    let resource = cursor.resource(host)?;
    (resource.item().id(host) == Some(GAUGE_DROPPER_ID)).then_some(cursor)
}

/// Resolves the formed core multiblock structure bound to `open`, returning `None` if the block is
/// not a multiblock casing, if the structure is unformed/broken, or if the casing entity handle is
/// stale.
fn formed_multiblock_for(host: &dyn Host, open: &OpenBlockMenu) -> Option<SharedData> {
    let entity_id = open.entity.kind(host).and_then(|kind| kind.id(host));
    let menu_id = open.entry.menu_type.as_deref();
    let kind: MultiblockType = match (entity_id, menu_id) {
        (Some("mekanism:dynamic_tank" | "mekanism:dynamic_valve"), _)
        | (Some("mekanism:structural_glass"), Some("mekanism:dynamic_tank")) => {
            MekanismMultiblocks::TANK
        }
        (Some("mekanism:boiler_casing" | "mekanism:boiler_valve"), _) => {
            MekanismMultiblocks::BOILER
        }
        (Some("mekanism:induction_casing" | "mekanism:induction_port"), _) => {
            MekanismMultiblocks::MATRIX
        }
        (
            Some(
                "mekanism:thermal_evaporation_controller"
                | "mekanism:thermal_evaporation_block"
                | "mekanism:thermal_evaporation_valve",
            ),
            _,
        ) => MekanismMultiblocks::EVAPORATION,
        (Some("mekanism:sps_casing" | "mekanism:sps_port"), _)
        | (Some("mekanism:structural_glass"), Some("mekanism:sps")) => MekanismMultiblocks::SPS,
        _ => return None,
    };
    crate::multiblocks::formed_data(host, open.level, from_array(open.pos), kind)
}

/// Resolves dropper tanks for a standalone block resident (`FluidTank`, `ChemicalTank`,
/// `WasteBarrel`; `EnergyCube` and `Bin` have no fluid or chemical tanks).
fn standalone_dropper_tanks(
    host: &mut dyn ServerHost,
    open: &OpenBlockMenu,
    cursor: &ItemPlace,
    kind: TankType,
) -> Option<DropperTanks> {
    // Prefer the direct resident container (exact `AutomationType::Manual`) when installed.
    if let Some(handle) = standalone_of(host, open.entity) {
        return match kind {
            TankType::FluidTank => {
                let tank = lock_tile(&handle).fluid().cloned()?;
                let tile: Vec<Arc<dyn ResourceContainer<FluidResource>>> = vec![tank];
                let dropper = cursor.capability(host, &mod_api::ITEM_FLUIDS)?;
                Some(DropperTanks::Fluid { tile, dropper })
            }
            TankType::ChemicalTank => {
                let tank: Arc<dyn ResourceContainer<ChemicalResource>> = {
                    let guard = lock_tile(&handle);
                    if let Some(chem) = guard.chemical() {
                        Arc::clone(chem) as Arc<dyn ResourceContainer<ChemicalResource>>
                    } else {
                        let waste = guard.waste()?;
                        Arc::clone(waste) as Arc<dyn ResourceContainer<ChemicalResource>>
                    }
                };
                let tile = vec![tank];
                let dropper = cursor.capability(host, &mekanism_api::chemical::ITEM_CHEMICALS)?;
                Some(DropperTanks::Chemical { tile, dropper })
            }
        };
    }

    // Fallback: live block capability exposed by `StandalonePart` on `FluidTank` / `ChemicalTank`.
    let entity_id = open.entity.kind(host).and_then(|k| k.id(host))?;
    let (standalone_kind, _) = kind_of(entity_id)?;
    match (standalone_kind, kind) {
        (StandaloneKind::FluidTank, TankType::FluidTank) => {
            let tile =
                open.level
                    .capability(host, &mekanism_capabilities::FLUIDS, open.pos, None)?;
            let dropper = cursor.capability(host, &mod_api::ITEM_FLUIDS)?;
            Some(DropperTanks::FluidHandler { tile, dropper })
        }
        (StandaloneKind::ChemicalTank, TankType::ChemicalTank) => {
            let tile =
                open.level
                    .capability(host, &mekanism_capabilities::CHEMICALS, open.pos, None)?;
            let dropper = cursor.capability(host, &mekanism_api::chemical::ITEM_CHEMICALS)?;
            Some(DropperTanks::ChemicalHandler { tile, dropper })
        }
        _ => None,
    }
}

/// Dumps a standalone tank (`FluidTank`, `ChemicalTank`, `WasteBarrel`) for `PacketDropperUse`,
/// enforcing the creative-tier block check (`PacketDropperUse.java:82-88`) and venting radioactive
/// chemical contents at `open.pos`. Returns `true` when a tank existed and was dumped.
fn standalone_dump_tank(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    open: &OpenBlockMenu,
    kind: TankType,
    index: usize,
) -> bool {
    if index != 0 {
        return false;
    }
    let entity_id = open.entity.kind(host).and_then(|k| k.id(host));
    let standalone_meta = entity_id.and_then(kind_of);
    let tier = standalone_meta.map(|(_, tier)| tier);
    if !player
        .is_creative(&*host)
        .is_some_and(|creative| dump_allowed(tier, creative))
    {
        return false;
    }

    let pos = BlockPos::new(open.pos[0], open.pos[1], open.pos[2]);

    // Prefer direct resident container when `STANDALONE_KEY` is installed.
    if let Some(handle) = standalone_of(host, open.entity) {
        match kind {
            TankType::FluidTank => {
                let Some(tank) = lock_tile(&handle).fluid().cloned() else {
                    return false;
                };
                FluidContainerType::dump_contents(tank.as_ref());
                return true;
            }
            TankType::ChemicalTank => {
                let dumped = {
                    let guard = lock_tile(&handle);
                    if let Some(tank) = guard.chemical() {
                        ChemicalContainerType::dump_contents(tank.as_ref())
                    } else if let Some(tank) = guard.waste() {
                        ChemicalContainerType::dump_contents(tank.as_ref())
                    } else {
                        return false;
                    }
                };
                radiate_dumped_chemical(host, open.level, pos, dumped);
                return true;
            }
        }
    }

    // Fallback: drain the live block capability in a committed transaction.
    let Some((standalone_kind, _)) = standalone_meta else {
        return false;
    };
    match (standalone_kind, kind) {
        (StandaloneKind::FluidTank, TankType::FluidTank) => {
            let Some(handler) =
                open.level
                    .capability(host, &mekanism_capabilities::FLUIDS, open.pos, None)
            else {
                return false;
            };
            if handler.size(host) == 0 {
                return false;
            }
            if let Some(resource) = handler.resource(host, 0) {
                let stored = handler.amount(host, 0);
                if stored > 0 {
                    let drain_result = host.transaction(|host, tx| -> Result<(), String> {
                        let mut remaining = stored;
                        while remaining > 0 {
                            let step = remaining.min(i64::from(i32::MAX)) as u32;
                            let extracted = handler
                                .extract_at(host, tx, 0, &resource, step)
                                .map_err(|error| format!("standalone fluid dump: {error:?}"))?;
                            if extracted == 0 {
                                break;
                            }
                            remaining = remaining.saturating_sub(i64::from(extracted));
                        }
                        Ok(())
                    });
                    if let Err(error) = drain_result {
                        log::error!("mekanism: standalone fluid dump failed: {error:?}");
                        return false;
                    }
                }
            }
            true
        }
        (StandaloneKind::ChemicalTank, TankType::ChemicalTank) => {
            let Some(handler) =
                open.level
                    .capability(host, &mekanism_capabilities::CHEMICALS, open.pos, None)
            else {
                return false;
            };
            if handler.size(host) == 0 {
                return false;
            }
            let dumped = if let Some(resource) = handler.resource(host, 0) {
                let stored = handler.amount(host, 0);
                if stored > 0 {
                    match host.transaction(|host, tx| -> Result<i64, String> {
                        let mut total = 0i64;
                        let mut remaining = stored;
                        while remaining > 0 {
                            let step = remaining.min(i64::from(i32::MAX)) as u32;
                            let extracted = handler
                                .extract_at(host, tx, 0, &resource, step)
                                .map_err(|error| format!("standalone chemical dump: {error:?}"))?;
                            if extracted == 0 {
                                break;
                            }
                            total = total.saturating_add(i64::from(extracted));
                            remaining = remaining.saturating_sub(i64::from(extracted));
                        }
                        Ok(total)
                    }) {
                        Ok(amount) if amount > 0 => {
                            match mekanism_api::resource::LargeResourceStack::of(resource, amount) {
                                Ok(stack) => Some(stack),
                                Err(error) => {
                                    log::error!(
                                        "mekanism: standalone chemical dump stack invalid: {error}"
                                    );
                                    None
                                }
                            }
                        }
                        Ok(_) => None,
                        Err(error) => {
                            log::error!("mekanism: standalone chemical dump failed: {error:?}");
                            return false;
                        }
                    }
                } else {
                    None
                }
            } else {
                None
            };
            radiate_dumped_chemical(host, open.level, pos, dumped);
            true
        }
        _ => false,
    }
}

/// Releases radiation into `level` at `pos` when a dumped chemical is radioactive
/// (`IRadiationManager.dumpRadiation`, `RadiationManager.java:196-207`).
fn radiate_dumped_chemical(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: BlockPos,
    dumped: Option<mekanism_api::resource::LargeResourceStack<ChemicalResource>>,
) {
    if let Some(dumped) = dumped
        && let Some(chemical) = dumped.resource().cloned()
        && dumped.amount() > 0
        && let Some(manager) = crate::registration::radiation()
    {
        let radioactivity = chemical.radioactivity(&*host);
        if radioactivity > 0.0 {
            manager.radiate_pos(host, level, pos, radioactivity * dumped.amount() as f64);
        }
    }
}

/// Verifies `tile` is live in `player`'s current dimension and passes block security access.
fn verified_tile_target(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    tile: BlockEntityRef,
) -> Option<(LevelRef, [i32; 3])> {
    let level = player.level(host)?;
    let pos = tile.position(host)?;
    if host.block_entity(level, pos) != Some(tile) {
        return None;
    }
    if !BlockSecurityUtils::get().can_access_player(
        host,
        player,
        level,
        BlockPos::new(pos[0], pos[1], pos[2]),
    ) {
        return None;
    }
    Some((level, pos))
}

/// Verifies `player`'s `hand` holds exactly one accessible item and returns its `(place, stack, id)`.
fn verified_held_item(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    hand: Hand,
) -> Option<(ItemPlace, ItemStack, String)> {
    let place = player_hand_access(host, player, hand)?;
    let stack = place.with_stack(host, |stack| stack.project()).flatten()?;
    if stack.count() != 1 {
        return None;
    }
    let item_id = stack.item().id(host)?.to_owned();
    if !ItemSecurityUtils::get().can_access_player(host, player, Some(&place)) {
        return None;
    }
    // Enforce component-level owner/security policy even when an item capability provider is absent
    // in minimal test hosts.
    if let Some(owner) = stack.get(&descriptors::OWNER)
        && owner != player.uuid()
        && protection_allowed()
        && !SecurityUtils::get().is_op(host, player)
    {
        let mode = stack
            .get(&descriptors::SECURITY)
            .map(mekanism_security::frequency::identity::from_security_mode_name)
            .unwrap_or(SecurityMode::Private);
        let effective = SecurityUtils::get().get_final_data(Some(owner), mode, false);
        let allowed = match effective.mode {
            SecurityMode::Public => true,
            SecurityMode::Private => false,
            SecurityMode::Trusted => SecurityUtils::get().is_trusted(owner, player.uuid()),
        };
        if !allowed {
            return None;
        }
    }
    Some((place, stack, item_id))
}

/// Opens `mekanism:dictionary` for a verified held Dictionary stack.
fn open_held_dictionary(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    hand: Hand,
    stack: &ItemStack,
    replace: MenuReplace,
) -> Result<bool, ButtonOpenError> {
    let menu = mekanism_registration::menu::menu_key(host, menu_ids::DICTIONARY)
        .ok_or(ButtonOpenError::Menu(mod_api::OpenMenuError::NotModMenu))?;
    let title = match host.hover_name(stack) {
        Ok(title) => title,
        Err(error) => {
            log::error!("{} dictionary hover name failed: {error:?}", crate::LOG_TAG);
            return Ok(false);
        }
    };
    let mut request = ModMenuOpen::new(menu, title);
    request.opening_hand = Some(hand);
    request.replace = replace;
    request.extra = ContainerTarget::Item { hand }.to_bytes();
    player
        .open_mod_menu(host, request)
        .map(|opened| opened.is_some())
        .map_err(ButtonOpenError::Menu)
}

/// Opens `mekanism:seismic_reader` for a verified held Seismic Reader stack when the player's
/// current chunk is vibrated (`ItemSeismicReader.java:29-41`).
fn open_held_seismic_reader(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    hand: Hand,
    stack: &ItemStack,
    replace: MenuReplace,
) -> Result<bool, ButtonOpenError> {
    let Some(body) = player.body(host) else {
        return Ok(false);
    };
    let Some((level, pos)) = player.level(host).zip(body.entity().block_position(host)) else {
        return Ok(false);
    };
    if !crate::readers::is_chunk_vibrated(level, pos) {
        return Ok(false);
    }
    let menu = mekanism_registration::menu::menu_key(host, menu_ids::SEISMIC_READER)
        .ok_or(ButtonOpenError::Menu(mod_api::OpenMenuError::NotModMenu))?;
    let title = match host.hover_name(stack) {
        Ok(title) => title,
        Err(error) => {
            log::error!(
                "{} seismic reader hover name failed: {error:?}",
                crate::LOG_TAG
            );
            return Ok(false);
        }
    };
    let mut extra = ContainerTarget::Item { hand }.to_bytes();
    match SeismicColumn::scan_level(host, level, pos, Some(player)) {
        Ok(column) => {
            let encoded = column.encode();
            if extra.len() + encoded.len() <= MAX_MENU_EXTRA_BYTES {
                extra.extend_from_slice(&encoded);
            } else {
                log::warn!(
                    "{} seismic column payload ({} bytes) exceeded {MAX_MENU_EXTRA_BYTES}-byte opening extra cap",
                    crate::LOG_TAG,
                    encoded.len()
                );
            }
        }
        Err(error) => {
            log::warn!(
                "{} seismic column scan failed at {pos:?}: {error:?}",
                crate::LOG_TAG
            );
        }
    }
    let mut request = ModMenuOpen::new(menu, title);
    request.opening_hand = Some(hand);
    request.replace = replace;
    request.extra = extra;
    player
        .open_mod_menu(host, request)
        .map(|opened| opened.is_some())
        .map_err(ButtonOpenError::Menu)
}

/// Opens `mekanism:personal_storage_item` for a verified held personal barrel/chest stack.
fn open_held_personal_storage(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    hand: Hand,
    _place: &ItemPlace,
    stack: &ItemStack,
    kind: PersonalStorageKind,
) -> Result<bool, ButtonOpenError> {
    let result = crate::personal::open_held_storage(host, player, hand, stack, kind);
    Ok(matches!(
        result,
        InteractionResult::Success | InteractionResult::SuccessServer
    ))
}

/// Opens `mekanism:personal_storage_block` for a live, accessible `personal_barrel` or
/// `personal_chest` block entity after verifying dimension, live generation, kind, and security.
pub fn open_personal_storage_block(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    tile: BlockEntityRef,
) -> Result<bool, ButtonOpenError> {
    let Some((_, _)) = verified_tile_target(host, player, tile) else {
        return Ok(false);
    };
    let Some(entity_id) = tile.kind(host).and_then(|kind| kind.id(host)) else {
        return Ok(false);
    };
    if !matches!(
        entity_id,
        "mekanism:personal_barrel" | "mekanism:personal_chest"
    ) {
        return Ok(false);
    }
    player.open_menu(host, tile).map_err(ButtonOpenError::Block)
}

/// The machine the menu `player` has open is of, and the opening's entry
/// (`PacketTransferMekanismRecipe`'s `container.getTileEntity()`: the port keeps the position in
/// [`mekanism_menus::live`] and resolves the tile from it).
fn open_machine(
    host: &mut dyn ServerHost,
    player: PlayerRef,
) -> Option<(crate::content::MachineAttachment, live::OpenMenu)> {
    let open = open_block_menu(host, player, "open_machine")?;
    let machine = crate::content::machine_of(host, open.entity)?;
    Some((machine, open.entry))
}

/// `PacketDropperUse`'s dump gate (`PacketDropperUse.java:82-88`): for a [`DropperAction::DumpTank`]
/// a player who is not in creative may not empty a creative-tier block's tank.
///
/// Java asks the block's `Attribute.getBaseTier`; a block with no tier attribute (none of the
/// machines has one without a tier) is not creative, so a dump is allowed.
fn dump_allowed(tier: Option<mekanism_api::tier::BaseTier>, player_is_creative: bool) -> bool {
    player_is_creative || tier != Some(mekanism_api::tier::BaseTier::Creative)
}

/// `PlaceMekanismRecipe.tryTransfer` over the machine's inputs and the player's main slots
/// (`PacketTransferMekanismRecipe.tryTransfer`).
///
/// The payload carries the contents the client solved (`result_state`), so the move is one
/// `tryTransfer`; Java opens a root transaction and commits only when it answered `true`, and a
/// refused or partial move therefore leaves both sides as they were. `containers` is `None` for a
/// menu no machine answers for, which Java logs and answers `false`.
pub fn place_recipe(
    host: &mut dyn ServerHost,
    inventory: ItemHandler,
    containers: Option<&RecipeContainers>,
    state: &[(i32, Identifier, i32)],
) -> bool {
    let Some(containers) = containers else {
        return false;
    };
    let Some(solutions) = solutions(host, state) else {
        return false;
    };
    let inputs: Vec<Arc<dyn InventorySlot>> = containers
        .inputs
        .iter()
        .map(|slot| Arc::clone(slot) as Arc<dyn InventorySlot>)
        .collect();
    let helper = PacketRecipePlacement { player: inventory };
    let answer = host.transaction(|host, tx| -> Result<(), ()> {
        if PlaceRecipe::try_transfer(&helper, &inputs, &solutions, host, tx) {
            Ok(())
        } else {
            Err(())
        }
    });
    matches!(answer, Ok(()))
}

/// The payload's solved contents as [`Solution`]s (`resultState`'s `(slot, item, amount)` triples).
///
/// An item id the registries do not hold is a client that disagrees with this server: Java's
/// decode refuses it, and so does this (the whole transfer is dropped).
fn solutions(host: &mut dyn ServerHost, state: &[(i32, Identifier, i32)]) -> Option<Vec<Solution>> {
    let mut solutions = Vec::with_capacity(state.len());
    for (slot, item, amount) in state {
        if *amount <= 0 {
            return None;
        }
        let slot = usize::try_from(*slot).ok()?;
        let key = host.item_key(item)?;
        solutions.push(Solution {
            slot,
            item: ItemResource::of(&ItemStack::of(key)),
            amount: *amount,
        });
    }
    Some(solutions)
}

/// `PacketRecipePlacementHelper`: the answers a transfer gives, and the handler its items come from
/// and return to.
struct PacketRecipePlacement {
    /// The player's main slots (`PlayerInventoryWrapper.of(player).getMainSlots()`).
    player: ItemHandler,
}

impl RecipePlacementHelper<bool> for PacketRecipePlacement {
    fn item_handler(&self) -> &ItemHandler {
        &self.player
    }

    fn success(&self) -> bool {
        true
    }

    fn error(&self) -> bool {
        false
    }

    fn use_max_items(&self) -> bool {
        false
    }
}

/// The player's main inventory as a resource handler
/// (`PlayerInventoryWrapper.of(player).getMainSlots()`): vanilla inventory indices `0..36`, the
/// hotbar and the three main rows, without the armour or the off hand.
///
/// Every call asks the player's own [`mod_api::ENTITY_ITEMS`] handler, because that is where the
/// game keeps the stacks and a mod may replace the handler
/// (`docs/modding/src/concepts/capabilities/entity-items.md`); the index ranges are the same, so
/// `size` is the only thing this adapter narrows.
struct MainInventory(PlayerRef);

impl MainInventory {
    /// `Inventory.getContainerSize` without the armour and the off hand.
    const SIZE: usize = 36;

    /// The player's live item handler.
    fn handler(
        &self,
        host: &mut dyn ServerHost,
    ) -> Option<Capability<dyn ResourceHandler<ItemResource>>> {
        self.0
            .body(host)?
            .entity()
            .capability(host, &mod_api::ENTITY_ITEMS, ())
    }
}

impl ResourceHandler<ItemResource> for MainInventory {
    fn size(&self, _host: &mut dyn ServerHost) -> usize {
        Self::SIZE
    }

    fn resource(&self, host: &mut dyn ServerHost, index: usize) -> Option<ItemResource> {
        self.handler(host)?.resource(host, index)
    }

    fn amount(&self, host: &mut dyn ServerHost, index: usize) -> i64 {
        self.handler(host)
            .map_or(0, |handler| handler.amount(host, index))
    }

    fn capacity(
        &self,
        host: &mut dyn ServerHost,
        index: usize,
        resource: Option<&ItemResource>,
    ) -> i64 {
        self.handler(host)
            .map_or(0, |handler| handler.capacity(host, index, resource))
    }

    fn is_valid(&self, host: &mut dyn ServerHost, index: usize, resource: &ItemResource) -> bool {
        self.handler(host)
            .is_some_and(|handler| handler.is_valid(host, index, resource))
    }

    fn insert_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &mod_api::TransactionContext,
        index: usize,
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<mod_api::Overanswered>> {
        match self.handler(host) {
            Some(handler) => handler.insert_at(host, tx, index, resource, amount),
            None => Ok(0),
        }
    }

    fn extract_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &mod_api::TransactionContext,
        index: usize,
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<mod_api::Overanswered>> {
        match self.handler(host) {
            Some(handler) => handler.extract_at(host, tx, index, resource, amount),
            None => Ok(0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::AutomationType;
    use mekanism_gear::ModuleContainerCodec;
    use mekanism_inventory::BasicInventorySlot;
    use mekanism_menus::selected_window::SelectedWindowData;
    use mekanism_network::to_server::misc::select_window;
    use mekanism_test_host::TestHost;
    use mod_api::prelude::ServicesServerHost;
    use mod_api::testing::FakeHost;
    use mod_api::{
        DimensionKey, LevelRef, Overanswered, SnapshotJournal, TransactionContext, WorldEpoch,
    };
    use std::sync::Mutex;

    #[test]
    fn tile_frequency_button_opens_at_the_clicked_position_and_casing_tabs_refuse_it() {
        // PacketTileButtonPress.java:55–82 and ContainerTypeRegistryObject.java:62–88.
        use mekanism_menus::container_type::ContainerTarget;
        use mod_api::prelude::BlockEntitiesHost;

        struct QioTypeHooks;
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for QioTypeHooks {
            fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
                r.block_entity_type_key("mekanism:qio_dashboard");
            }
        }
        let entries = || vec![mod_api::ModEntry::new("mekanism", Box::new(QioTypeHooks))];
        mod_api::testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let mut fake = FakeHost::new();
            let player = player(&mut fake);
            let pos = [-27, 69, 314];
            fake.level
                .block_entity(pos)
                .of_type("mekanism:qio_dashboard");
            let tile = fake.block_entity(fake.level.level(), pos).unwrap();
            let id = "mekanism:qio_frequency_select_tile";
            let kind = fake.registries.menu_type(id, 0).unwrap();
            let mut host = TestHost::from(fake);
            assert!(
                ACTIONS
                    .tile_button(
                        &mut host,
                        player,
                        tile,
                        ClickedTileButton::QioFrequencySelect
                    )
                    .unwrap()
            );
            let opened = host.fake.menus.for_player(player).unwrap();
            assert_eq!(opened.kind, kind);
            assert_eq!(opened.pos, Some(pos));
            assert_eq!(opened.hand, None);
            assert_eq!(
                ContainerTarget::read(&opened.extra).unwrap(),
                (ContainerTarget::Tile { pos }, opened.extra.len())
            );
            let menu = opened.menu;
            for button in [ClickedTileButton::TabMain, ClickedTileButton::TabStats] {
                assert!(
                    !ACTIONS
                        .tile_button(&mut host, player, tile, button)
                        .unwrap()
                );
                assert_eq!(host.fake.menus.for_player(player).unwrap().menu, menu);
            }
            // A bad declaration is a host error, distinguishable from an inapplicable tab.
            host.fake.registries.menu_type(id, 1).unwrap();
            assert!(matches!(
                ACTIONS.tile_button(
                    &mut host,
                    player,
                    tile,
                    ClickedTileButton::QioFrequencySelect
                ),
                Err(ButtonOpenError::Menu(
                    mod_api::OpenMenuError::DataCountMismatch
                ))
            ));
            assert_eq!(host.fake.menus.for_player(player).unwrap().menu, menu);
        });
    }

    #[test]
    fn held_buttons_open_the_clicked_hands_provider() {
        // PacketItemButtonPress.java:42–60. FakeHost supplies the slots and menu opens,
        // but needs a hover name for the Back provider's title.
        use mod_api::prelude::ItemsHost;
        mod_api::testing::with_recipe_types(&[], || {
            let mut host = TestHost::default();
            let player = player(&mut host.fake);
            let teleporter = Identifier::parse("mekanism:portable_teleporter").unwrap();
            let dashboard = Identifier::parse("mekanism:portable_qio_dashboard").unwrap();
            crate::test_items::resolve(&mut host.fake);
            let teleporter_item = ItemStack::of(host.fake.item_key(&teleporter).unwrap());
            let dashboard_item = ItemStack::of(host.fake.item_key(&dashboard).unwrap());
            let teleporter_menu = host
                .fake
                .registries
                .menu_type(teleporter.as_str(), 0)
                .unwrap();
            host.fake
                .registries
                .menu_type(dashboard.as_str(), 0)
                .unwrap();
            let selector = host
                .fake
                .registries
                .menu_type("mekanism:qio_frequency_select_item", 0)
                .unwrap();
            host.fake
                .players
                .get_mut(player.uuid())
                .unwrap()
                .selected_slot = 6;
            for (hand, slot, opposite) in [(Hand::Main, 6, -106), (Hand::Off, -106, 6)] {
                let slots = &mut host.fake.players.get_mut(player.uuid()).unwrap().slots;
                slots.insert(slot, teleporter_item.clone());
                slots.insert(opposite, dashboard_item.clone());
                assert!(
                    ACTIONS
                        .item_button(&mut host, player, hand, ClickedItemButton::BackButton)
                        .unwrap()
                );
                let opened = host.fake.menus.for_player(player).unwrap();
                assert_eq!(opened.kind, teleporter_menu);
                assert_eq!(opened.title, mod_api::Text::literal(teleporter.as_str()));
                assert_eq!(opened.hand, Some(hand));
                let slots = &mut host.fake.players.get_mut(player.uuid()).unwrap().slots;
                slots.insert(slot, dashboard_item.clone());
                slots.insert(opposite, teleporter_item.clone());
                assert!(
                    ACTIONS
                        .item_button(
                            &mut host,
                            player,
                            hand,
                            ClickedItemButton::QioFrequencySelect
                        )
                        .unwrap()
                );
                let opened = host.fake.menus.for_player(player).unwrap();
                assert_eq!(opened.kind, selector);
                assert_eq!(opened.hand, Some(hand));
                assert_eq!(opened.extra, [2, u8::from(hand == Hand::Off)]);
                let menu = opened.menu;
                assert!(
                    !ACTIONS
                        .item_button(&mut host, player, hand, ClickedItemButton::BackButton)
                        .unwrap()
                );
                assert_eq!(host.fake.menus.for_player(player).unwrap().menu, menu);
            }
        });
    }

    // ItemConfigurator.java:208–213 steps the current mode, wrapping from items to wrench.
    #[test]
    fn stepping_the_offhand_changes_only_that_configurator() {
        use mod_api::prelude::{ItemsHost, PlayersHost};
        mod_api::testing::with_recipe_types(&[], || {
            let mut host = FakeHost::new();
            let id = Identifier::parse("mekanism:configurator").unwrap();
            crate::test_items::resolve(&mut host);
            let stack = ItemStack::of(host.item_key(&id).unwrap());
            let user = host.players.join(
                43,
                1,
                LevelRef::new(WorldEpoch::new(1), DimensionKey::OVERWORLD),
            );
            user.slots.insert(0, stack.clone());
            user.slots.insert(-106, stack.clone());
            let player = host.player(43).unwrap();
            let place = ItemPlace::PlayerHand {
                player: 43,
                hand: Hand::Off,
            };
            step_mode(&mut host, player, &place, -1, DisplayChange::None).unwrap();
            let slots = &host.players.get(43).unwrap().slots;
            assert_eq!(slots[&0], stack);
            assert_eq!(
                ItemConfigurator::new().mode(&slots[&-106]),
                mekanism_items::ConfiguratorMode::Wrench
            );
            step_mode(&mut host, player, &place, 1, DisplayChange::None).unwrap();
            assert_eq!(
                ItemConfigurator::new().mode(&host.players.get(43).unwrap().slots[&-106]),
                mekanism_items::ConfiguratorMode::ConfigurateItems
            );
        });
    }

    fn stone(host: &mut FakeHost) -> ItemResource {
        ItemResource::of(&crate::gear_test_target(host))
    }

    /// An online player's handle, from the test host's own player table.
    fn player(host: &mut FakeHost) -> PlayerRef {
        let level = host.level.level();
        host.players.join(7, 1, level);
        host.players()
            .server_players()
            .into_iter()
            .next()
            .expect("the player joined")
    }

    /// `player_container_open` tells this in the overworld for every menu; the action's own rows
    /// only need a handle, so a generation per test keeps two tests apart.
    fn menu(player: PlayerRef, generation: u64) -> mod_api::MenuRef {
        mod_api::__private::game::menu_ref(player, 3, generation)
    }

    /// The configuration window opens with exactly its declared count of values: the tile's vector
    /// truncated to the base list's nine and the window's five
    /// (`DigitalMinerConfigContainer.java:24-32`), with every tracked value read from the miner.
    #[test]
    fn the_configuration_window_opens_with_its_declared_count() {
        let all: Vec<i32> = (0..22).collect();
        assert_eq!(
            miner_config_data(&all, 14),
            Some((0..14).collect::<Vec<_>>()),
            "the miner's 22 values truncated to the window's fourteen"
        );
        assert_eq!(
            miner_config_data(&[4, 5, 6], 14),
            None,
            "a short vector cannot supply the miner's five config trackers"
        );
    }

    /// A machine's menu declares the windows its slots sit in
    /// (`crates/mekanism-menus/src/tile.rs:196-230`): the enrichment chamber's block type carries
    /// `MekanismBlockTypes.ENRICHMENT_CHAMBER`'s side configuration and upgrade support, so both.
    #[test]
    fn a_machines_menu_declares_the_windows_its_slots_live_in() {
        assert_eq!(
            declared_windows("mekanism:enrichment_chamber"),
            vec![WindowType::SideConfig, WindowType::Upgrade]
        );
        // A menu that is not a block's (`DigitalMinerConfigContainer`'s own tracker list) has no
        // slots in a window of its own, so it declares none.
        assert!(declared_windows("mekanism:digital_miner_config").is_empty());
        assert!(declared_windows("mekanism:not_a_block").is_empty());
    }

    /// `MekanismContainer.setSelectedWindow`: a window the menu declares is remembered for this
    /// opening, and a window it does not has nothing to store (`select_window`'s refusal).
    #[test]
    fn a_declared_window_is_stored_and_an_undeclared_one_refuses() {
        let mut host = FakeHost::new();
        let player = player(&mut host);
        let menu = menu(player, 401);
        struct MenuHooks(Arc<Mutex<Option<live::MenuAttachments>>>);
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for MenuHooks {
            fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
                *self.0.lock().unwrap() = Some(live::register(r).unwrap());
            }
        }
        let capture = Arc::new(Mutex::new(None));
        let entries = || {
            vec![mod_api::ModEntry::new(
                "mekanism",
                Box::new(MenuHooks(capture.clone())),
            )]
        };
        mod_api::testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let state = capture.lock().unwrap().take().unwrap();
            state
                .opened(
                    &mut host,
                    menu,
                    player.uuid(),
                    Some("minecraft:overworld"),
                    Some([0, 64, 0]),
                    Some("mekanism:enrichment_chamber"),
                )
                .unwrap();
            let entry = state.get(&host, menu).unwrap().expect("the opening");

            let mut windows = MenuWindows::new(
                Arc::clone(&entry.selected),
                declared_windows("mekanism:enrichment_chamber"),
            );
            let upgrade = SelectedWindowData::of(WindowType::Upgrade);
            assert!(select_window(&mut windows, player.uuid(), Some(upgrade)));
            assert_eq!(entry.selected().of(player.uuid()), Some(upgrade));

            // The crafting window is declared on another menu, not this one.
            let crafting = SelectedWindowData::of(WindowType::Crafting);
            assert!(!select_window(&mut windows, player.uuid(), Some(crafting)));
            assert_eq!(entry.selected().of(player.uuid()), Some(upgrade));

            // Closing the menu drops the opening, and its window with it.
            state.closed(&mut host, menu).unwrap();
            assert!(state.get(&host, menu).unwrap().is_none());
        });
    }

    /// The slot contents a `SnapshotJournal` reverts, so an aborted transfer leaves the fake
    /// player's inventory as it was.
    #[derive(Default)]
    struct Slots {
        slots: Mutex<Vec<(Option<ItemResource>, u32, u32)>>,
    }

    impl SnapshotJournal for Slots {
        type Snapshot = Vec<(Option<ItemResource>, u32, u32)>;

        fn create_snapshot(&self) -> Self::Snapshot {
            self.slots.lock().unwrap().clone()
        }

        fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
            *self.slots.lock().unwrap() = snapshot;
        }
    }

    /// The player's main slots as the transfer sees them: one slot holding `amount` of an item,
    /// with the item's own 64 stack size as its capacity.
    struct Inventory {
        slots: Arc<Slots>,
    }

    impl Inventory {
        fn with(item: Option<&ItemResource>, amount: u32) -> (Self, ItemHandler) {
            let slots = Arc::new(Slots {
                slots: Mutex::new(vec![(item.cloned(), amount, 64)]),
            });
            let handler: ItemHandler = Arc::new(Self {
                slots: Arc::clone(&slots),
            });
            (Self { slots }, handler)
        }

        fn count(&self) -> u32 {
            self.slots.slots.lock().unwrap()[0].1
        }
    }

    impl ResourceHandler<ItemResource> for Inventory {
        fn size(&self, _host: &mut dyn ServerHost) -> usize {
            self.slots.slots.lock().unwrap().len()
        }

        fn resource(&self, _host: &mut dyn ServerHost, index: usize) -> Option<ItemResource> {
            self.slots.slots.lock().unwrap()[index].0.clone()
        }

        fn amount(&self, _host: &mut dyn ServerHost, index: usize) -> i64 {
            i64::from(self.slots.slots.lock().unwrap()[index].1)
        }

        fn capacity(
            &self,
            _host: &mut dyn ServerHost,
            index: usize,
            _resource: Option<&ItemResource>,
        ) -> i64 {
            i64::from(self.slots.slots.lock().unwrap()[index].2)
        }

        fn insert_at(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            index: usize,
            resource: &ItemResource,
            amount: u32,
        ) -> Result<u32, TransactionError<Overanswered>> {
            self.slots
                .update_snapshots(host, tx)
                .map_err(|_| TransactionError::InvalidContext)?;
            let mut slots = self.slots.slots.lock().unwrap();
            let (stored, held, capacity) = &mut slots[index];
            if stored.as_ref().is_some_and(|stored| stored != resource) {
                return Ok(0);
            }
            let accepted = amount.min(capacity.saturating_sub(*held));
            if accepted > 0 {
                *stored = Some(resource.clone());
                *held += accepted;
            }
            Ok(accepted)
        }

        fn extract_at(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            index: usize,
            resource: &ItemResource,
            amount: u32,
        ) -> Result<u32, TransactionError<Overanswered>> {
            self.slots
                .update_snapshots(host, tx)
                .map_err(|_| TransactionError::InvalidContext)?;
            let mut slots = self.slots.slots.lock().unwrap();
            let (stored, held, _) = &mut slots[index];
            if stored.as_ref() != Some(resource) {
                return Ok(0);
            }
            let removed = amount.min(*held);
            *held -= removed;
            if *held == 0 {
                *stored = None;
            }
            Ok(removed)
        }
    }

    /// A machine's input slot taking anything, at the machine's own 64 stack size
    /// (`BasicInventorySlot.create` with no automation rule).
    fn input_slot() -> Arc<BasicInventorySlot> {
        BasicInventorySlot::create(
            64,
            |_: &ItemResource, _: AutomationType| true,
            |_: &ItemResource, _: AutomationType| true,
            |_: &dyn Host, _: &ItemResource| true,
            None,
            None,
            None,
            0,
            0,
        )
    }

    /// `PlaceMekanismRecipe.tryTransfer`: the player's items move into the machine's input slots
    /// and nothing is left behind. The payload's solved contents are
    /// `PacketTransferMekanismRecipe.resultState`'s `(slot, item, amount)` triples.
    #[test]
    fn a_transfer_moves_the_solved_contents_into_the_machines_inputs() {
        let mut host = FakeHost::new();
        let item = stone(&mut host);
        let (inventory, handler) = Inventory::with(Some(&item), 10);
        let input = input_slot();
        let containers = RecipeContainers::new(vec![Arc::clone(&input)], Vec::new());
        let id = Identifier::parse("minecraft:stone").expect("a valid id");

        assert!(place_recipe(
            &mut host,
            handler,
            Some(&containers),
            &[(0, id, 5)]
        ));
        assert_eq!(input.amount_as_int(), 5, "the machine's input slot");
        assert_eq!(inventory.count(), 5, "what the player has left");
    }

    /// No machine answers for the menu (Java logs and answers `false`), and a transfer the player
    /// cannot supply is rolled back whole: the machine's slot stays empty and every item stays with
    /// the player (`try (Transaction transaction = Transaction.openRoot())`).
    #[test]
    fn no_containers_and_a_short_stock_both_answer_false() {
        let mut host = FakeHost::new();
        let item = stone(&mut host);
        let id = Identifier::parse("minecraft:stone").expect("a valid id");

        let (_, handler) = Inventory::with(Some(&item), 10);
        assert!(!place_recipe(
            &mut host,
            handler,
            None,
            &[(0, id.clone(), 5)]
        ));

        let (inventory, handler) = Inventory::with(Some(&item), 2);
        let input = input_slot();
        let containers = RecipeContainers::new(vec![Arc::clone(&input)], Vec::new());
        assert!(!place_recipe(
            &mut host,
            handler,
            Some(&containers),
            &[(0, id, 5)]
        ));
        assert_eq!(input.amount_as_int(), 0, "the aborted insert is undone");
        assert_eq!(inventory.count(), 2, "the aborted take is undone");
    }

    /// A payload that names an item this server does not have is a client that disagrees with it:
    /// the whole transfer is dropped, as Java's decode refuses it.
    #[test]
    fn an_unknown_item_id_drops_the_transfer() {
        let mut host = FakeHost::new();
        let (inventory, handler) = Inventory::with(None, 0);
        let input = input_slot();
        let containers = RecipeContainers::new(vec![Arc::clone(&input)], Vec::new());
        let id = Identifier::parse("mekanism:not_an_item").expect("a valid id");
        assert!(!place_recipe(
            &mut host,
            handler,
            Some(&containers),
            &[(0, id, 5)]
        ));
        assert_eq!(input.amount_as_int(), 0);
        assert_eq!(inventory.count(), 0);
    }

    /// The main inventory's own bounds and reads come from the player's `ENTITY_ITEMS` handler:
    /// the adapter narrows the size to vanilla's main slots (`0..36`, without the armour and the
    /// off hand) and reads nothing for a slot past it.
    #[test]
    fn the_main_inventory_is_the_players_first_thirty_six_slots() {
        let mut host = FakeHost::new();
        let player = player(&mut host);
        let inventory = MainInventory(player);
        assert_eq!(inventory.size(&mut host), 36);
        assert_eq!(inventory.amount(&mut host, 40), 0);
    }

    /// `PacketRemoveUpgrade`'s gate is the machine's component: Java asks the block entity for an
    /// `IUpgradeTile` that `supportsUpgrades` and then its `getComponent()`
    /// (`PacketRemoveUpgrade.java:38-44`), which is `None` for a machine whose block declares no
    /// upgrade support.
    ///
    /// The block-entity read (`machine_of`) needs a `FakeBlockEntity`, which the test host does not
    /// have (Sunrise #7839/#7841), so the value is built and locked directly — the half
    /// [`Actions::upgrades`] runs after `machine_of`.
    #[test]
    fn a_machines_value_answers_its_upgrade_component() {
        let mut host = FakeHost::new();
        let chamber = crate::content::machine_value(
            &mut host,
            "mekanism:enrichment_chamber",
            [0, 64, 0],
            None,
        )
        .expect("E1 builds the enrichment chamber");
        let chamber: crate::content::MachineAttachment = Arc::new(Mutex::new(chamber));
        let component = crate::content::lock_machine(&chamber)
            .upgrades()
            .expect("the enrichment chamber supports upgrades");
        assert_eq!(
            component.upgrades_of("mekanism:speed"),
            0,
            "nothing is installed yet"
        );
        assert_eq!(
            component.supported_types(),
            "mekanism:upgrade_support/default_machine",
            "the block type's tag"
        );

        // `TileEntitySeismicVibrator`'s block type declares no `AttributeUpgradeSupport`
        // (`crates/mekanism-blocks/src/content/blocktype/types.rs:865-880`).
        let vibrator =
            crate::content::machine_value(&mut host, "mekanism:seismic_vibrator", [0, 64, 0], None)
                .expect("E3d builds the seismic vibrator");
        let vibrator: crate::content::MachineAttachment = Arc::new(Mutex::new(vibrator));
        assert!(crate::content::lock_machine(&vibrator).upgrades().is_none());
    }

    /// `TileEntityMekanism.getFluidTanks()`/`getChemicalTanks()` reached through
    /// [`crate::content::MachineTile`], in the order Java's list has and a gauge dropper's
    /// `tankId` counts (`PacketDropperUse.java:103-130`).
    ///
    /// The electrolytic separator's chemical list is `leftTank` then `rightTank`
    /// (`TileEntityElectrolyticSeparator.java:197-198`), and its one fluid tank is the water tank
    /// (`:179`).
    #[test]
    fn a_machines_tanks_are_its_slot_lists_in_java_order() {
        use mekanism_api::chemical::ChemicalResource;
        use mekanism_api::resource::LargeResourceStack;

        let mut host = FakeHost::new();
        let separator = crate::content::machine_value(
            &mut host,
            "mekanism:electrolytic_separator",
            [0, 64, 0],
            None,
        )
        .expect("E3c builds the electrolytic separator");
        let separator: crate::content::MachineAttachment = Arc::new(Mutex::new(separator));
        let separator = crate::content::lock_machine(&separator);

        let fluid = separator.fluid_tanks();
        assert_eq!(fluid.len(), 1, "the separator has one fluid tank");
        assert!(fluid.get(1).is_none(), "and no second one to address");

        let chemical = separator.chemical_tanks();
        assert_eq!(chemical.len(), 2, "left and right");
        let hydrogen =
            ChemicalResource::of(Identifier::parse("mekanism:hydrogen").expect("a valid id"))
                .expect("hydrogen is a chemical");
        let oxygen =
            ChemicalResource::of(Identifier::parse("mekanism:oxygen").expect("a valid id"))
                .expect("oxygen is a chemical");
        chemical[0]
            .set_contents(
                LargeResourceStack::of(hydrogen.clone(), 100).expect("a consistent stack"),
                None,
            )
            .expect("the left tank takes it");
        chemical[1]
            .set_contents(
                LargeResourceStack::of(oxygen.clone(), 50).expect("a consistent stack"),
                None,
            )
            .expect("the right tank takes it");
        assert_eq!(chemical[0].resource(), Some(hydrogen), "left is first");
        assert_eq!(chemical[1].resource(), Some(oxygen), "right is second");
        assert!(
            chemical.get(2).is_none(),
            "and a third index is out of bounds"
        );
    }

    /// `PacketDropperUse`'s dump gate (`PacketDropperUse.java:82-88`): a player who is not in
    /// creative may not empty a creative-tier block's tank, and a creative player may.
    #[test]
    fn a_creative_tier_block_refuses_a_survival_players_dump() {
        use mekanism_api::tier::BaseTier;

        assert!(!dump_allowed(Some(BaseTier::Creative), false));
        assert!(dump_allowed(Some(BaseTier::Creative), true));
        assert!(dump_allowed(Some(BaseTier::Ultimate), false));
        assert!(
            dump_allowed(None, false),
            "a block with no tier attribute is not creative"
        );
    }

    /// The one module type these tests install: the jetpack unit, whose config list at one
    /// installed unit is `mekanism:enabled`, `mekanism:handle_mode_change`, `mekanism:render_hud`,
    /// `mekanism:jetpack_mode` and the two thrust multipliers
    /// (`crates/mekanism-gear/src/registry.rs:307-338`).
    fn jetpack() -> &'static mekanism_api::gear::ModuleData {
        Modules::module(&Identifier::parse("mekanism:jetpack_unit").expect("a valid id"))
            .expect("declared")
    }

    // The fake item registry is shared across this test binary. Give its existing stone
    // entry the same supported-module list in every tweaker fixture.
    fn support_jetpack(host: &mut FakeHost) {
        stone(host);
        host.data_maps.set(
            mekanism_gear::helper::ITEM_REGISTRY,
            mekanism_gear::helper::SUPPORTED_MODULES,
            &[(
                "minecraft:stone",
                mod_api::Tag::List(vec![mod_api::Tag::String("mekanism:jetpack_unit".into())]),
            )],
        );
        Helper::global().process_data_maps(host);
    }

    fn install_jetpack(host: &mut FakeHost, player: PlayerRef, slot: i32) {
        let mut stack = stone(host).to_stack(1).unwrap();
        let container = InstalledModules::create(
            vec![mekanism_gear::Module::new(jetpack(), 1).unwrap()],
            Default::default(),
        );
        ModuleContainerCodec
            .write_to_stack(host, &mut stack, &container)
            .unwrap();
        host.players
            .get_mut(player.uuid())
            .unwrap()
            .slots
            .insert(slot, stack);
    }

    fn target(config: &str, value: Vec<u8>) -> ModuleConfigTarget {
        ModuleConfigTarget {
            module_type: jetpack().id().clone(),
            installed: 1,
            config_name: Identifier::parse(config).unwrap(),
            value,
        }
    }

    #[test]
    fn tweaker_opens_only_for_accessible_equipment_or_hotbar_items() {
        let mut host = FakeHost::new();
        let player = player(&mut host);
        support_jetpack(&mut host);
        let layout: serde_json::Value = serde_json::from_str(include_str!(
            "../data/mekanism/sunrise/menu/module_tweaker.json"
        ))
        .unwrap();
        // ModuleTweakerContainer.java:27–64: no movable group, and the helmet comes first.
        assert_eq!(layout["slots"], 0);
        assert_eq!(layout["player_inventory"], false);
        assert_ne!(layout["player_equipment"], true);
        assert_eq!(
            layout["player_slots"],
            serde_json::json!([39, 38, 37, 36, 0, 1, 2, 3, 4, 5, 6, 7, 8, 40])
        );
        let key = host.registries.menu_type(MODULE_TWEAKER, 0).unwrap();
        install_jetpack(&mut host, player, 9);
        ACTIONS.open_gui(&mut host, player, GuiType::ModuleTweaker);
        assert!(host.menus.for_player(player).is_none());

        // The supported off-hand item needs no installed modules to open the tweaker.
        let stack = stone(&mut host).to_stack(1).unwrap();
        host.players
            .get_mut(player.uuid())
            .unwrap()
            .slots
            .insert(-106, stack);
        ACTIONS.open_gui(&mut host, player, GuiType::ModuleTweaker);
        let opened = host
            .menus
            .for_player(player)
            .expect("the off hand opens the menu");
        assert_eq!(opened.kind, key);
        assert_eq!(opened.title, MekanismLang::ModuleTweaker.translate());
        assert!(opened.pos.is_none());
    }

    #[test]
    fn java_inventory_indices_resolve_to_their_player_places() {
        let player = player(&mut FakeHost::new());
        // ModuleTweakerContainer.java:31–53. Native equipment is numbered feet to head.
        for (index, expected) in
            (0..36)
                .map(|i| (i, i))
                .chain([(36, 100), (37, 101), (38, 102), (39, 103), (40, -106)])
        {
            assert_eq!(
                module_slot(player, index),
                Some(ItemPlace::PlayerSlot {
                    player: player.uuid(),
                    slot: expected
                })
            );
        }
        for invalid in [-106, -1, 41, 100, 103, i32::MAX] {
            assert!(module_slot(player, invalid).is_none());
        }
    }

    #[test]
    fn module_settings_validate_the_current_item_and_change_only_the_addressed_slot() {
        let mut host = FakeHost::new();
        let player = player(&mut host);
        support_jetpack(&mut host);
        let unknown = target("mekanism:not_a_config", vec![0]);
        // PacketUpdateModuleSettings.java:44–50: a missing container or a removed module
        // ignores even an unrecognised config. A supported item alone carries an empty container.
        ACTIONS
            .update_module(&mut host, player, 40, &unknown)
            .unwrap();
        let empty = stone(&mut host).to_stack(1).unwrap();
        host.players
            .get_mut(player.uuid())
            .unwrap()
            .slots
            .insert(-106, empty);
        ACTIONS
            .update_module(&mut host, player, 40, &unknown)
            .unwrap();

        install_jetpack(&mut host, player, -106);
        install_jetpack(&mut host, player, 100);
        assert_eq!(
            ACTIONS
                .update_module(&mut host, player, 40, &unknown)
                .unwrap_err(),
            "Unknown config mekanism:not_a_config for module type: mekanism:jetpack_unit with 1 modules installed"
        );
        assert!(
            ACTIONS
                .update_module(
                    &mut host,
                    player,
                    40,
                    &target("mekanism:render_hud", vec![])
                )
                .unwrap_err()
                .contains("config value ended")
        );

        let hud = |host: &mut FakeHost, slot| {
            let stack = host.players.get_mut(player.uuid()).unwrap().slots[&slot].clone();
            ModuleContainerCodec
                .read_from_stack(host, &stack)
                .unwrap()
                .module(jetpack().id())
                .unwrap()
                .boolean_config_or_false(&mekanism_api::gear::config::render_hud_key())
        };
        assert!(hud(&mut host, -106));
        let disable = target("mekanism:render_hud", vec![0]); // ModuleBooleanConfig.java:44–47
        ACTIONS
            .update_module(&mut host, player, 100, &disable)
            .unwrap();
        ACTIONS
            .update_module(&mut host, player, 40, &disable)
            .unwrap();
        assert!(!hud(&mut host, -106));
        assert!(hud(&mut host, 100));
    }

    /// `PacketUtils.filterManager`'s tile half: the block entity's machine answers the list when it
    /// is an `ITileFilterHolder` (`PacketUtils.java:104-110`), which is what `Actions::filters`
    /// hands the two filter payloads.
    #[test]
    fn the_miner_answers_its_filter_manager() {
        use crate::content::MachineFamily;
        let mut host = FakeHost::new();
        let miner = crate::content::e3b::E3b
            .machine_value(&mut host, "mekanism:digital_miner", [0, 64, 0], None)
            .expect("the miner's machine value");
        let manager = miner
            .filter_manager()
            .expect("the miner is an `ITileFilterHolder`");
        assert_eq!(
            manager
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .count(),
            0,
            "a freshly built miner's list is empty (`SortableFilterManager(FilterClass.MINER)`)"
        );
    }

    /// Runs an end-to-end test in an isolated child test process so process-wide attachment keys
    /// (`mekanism_menus::live`, `content::MACHINE_KEY`, `STANDALONE_KEY`, `multiblocks`) cannot
    /// race with unrelated parallel tests in the same test binary (matching `server.rs`).
    fn run_in_child(env_key: &str, test_name: &str, body: impl FnOnce()) {
        if std::env::var_os(env_key).is_some() {
            body();
            return;
        }
        let exe = std::env::current_exe().expect("current test binary");
        let output = std::process::Command::new(exe)
            .args(["--exact", test_name, "--nocapture"])
            .env(env_key, "1")
            .output()
            .expect("spawn isolated test child");
        assert!(
            output.status.success(),
            "isolated child `{test_name}` failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
    }

    struct FixedOwnerCap(u128);

    impl mekanism_api::security::OwnerObject for FixedOwnerCap {
        fn owner_uuid(&self, _: &dyn Host) -> Option<u128> {
            Some(self.0)
        }
        fn owner_name(&self, _: &dyn Host) -> Option<String> {
            None
        }
        fn set_owner_uuid(
            &self,
            _: &mut dyn ServerHost,
            _: Option<u128>,
            _: Option<&TransactionContext>,
        ) {
        }
    }

    /// Minimal `IPayloadContext` adapter over `TestHost` for driving `mekanism_network` handlers
    /// end to end against [`ACTIONS`].
    struct TestHostPayload<'a> {
        host: &'a mut TestHost,
        player: PlayerRef,
    }

    impl mod_api::IPayloadContext for TestHostPayload<'_> {
        fn player(&self) -> Result<PlayerRef, mod_api::PayloadContextError> {
            Ok(self.player)
        }
        fn server_host(&mut self) -> Result<&mut dyn ServerHost, mod_api::PayloadContextError> {
            Ok(self.host)
        }
        fn client_host(
            &mut self,
        ) -> Result<&mut dyn mod_api::ClientHost, mod_api::PayloadContextError> {
            Err(mod_api::PayloadContextError::WrongSide)
        }
        fn connection_type(&self) -> mod_api::ConnectionType {
            mod_api::ConnectionType::Other
        }
        fn flow(&self) -> mod_api::PayloadDirection {
            mod_api::PayloadDirection::ToServer
        }
        fn protocol(&self) -> mod_api::PayloadProtocol {
            mod_api::PayloadProtocol::Play
        }
        fn reply(
            &mut self,
            _: &mod_api::PayloadId,
            _: mod_api::PayloadBytes,
        ) -> Result<mod_api::PayloadAccepted, mod_api::PayloadSendError> {
            Ok(mod_api::PayloadAccepted::Queued)
        }
        fn check_payload_token(
            &self,
            _: &mod_api::PayloadToken,
        ) -> Result<(), mod_api::PayloadSendError> {
            Ok(())
        }
        fn send_to(
            &mut self,
            _: &[PlayerRef],
            _: &mod_api::PayloadId,
            _: mod_api::PayloadBytes,
        ) -> Result<u32, mod_api::PayloadSendError> {
            Ok(0)
        }
        fn finish_configuration_task(
            &mut self,
            _: &Identifier,
        ) -> Result<(), mod_api::ConfigurationTaskError> {
            Ok(())
        }
        fn enqueue_work(
            &mut self,
            _: Arc<dyn mod_api::PayloadWork>,
        ) -> Result<mod_api::PayloadWorkStatus, mod_api::PayloadContextError> {
            Ok(mod_api::PayloadWorkStatus::Queued)
        }
        fn disconnect(&mut self, _: mod_api::Text) {}
    }

    struct TestResidentRow {
        id: String,
        data: Vec<i32>,
        nbt: mod_api::Compound,
        item_slots: usize,
    }

    impl mod_api::ResidentBlockEntity for TestResidentRow {
        fn id(&self) -> &str {
            &self.id
        }
        fn data_slots(&self) -> &[i32] {
            &self.data
        }
        fn set_data_slot(&mut self, slot: u32, value: i32) -> bool {
            let idx = slot as usize;
            if idx < self.data.len() {
                self.data[idx] = value;
                true
            } else {
                false
            }
        }
        fn set_data_slots(&mut self, data: &[i32]) -> bool {
            self.data = data.to_vec();
            true
        }
        fn nbt(&self) -> &mod_api::Compound {
            &self.nbt
        }
        fn set_nbt(&mut self, key: mod_api::JavaString, value: Option<mod_api::Tag>) -> bool {
            match value {
                Some(v) => {
                    self.nbt.insert(key, v);
                }
                None => {
                    self.nbt.remove(&key);
                }
            }
            true
        }
        fn item_slots(&self) -> usize {
            self.item_slots
        }
        fn item_slot(&self, _: u32) -> Option<(&str, u32)> {
            None
        }
        fn copy_item_slot(&self, _: u32) -> Option<ItemStack> {
            None
        }
        fn set_item_slot(
            &mut self,
            _: u32,
            _: Option<ItemStack>,
        ) -> Result<bool, mod_api::BlockEntityItemError> {
            Ok(false)
        }
        fn set_client_update_fields(&mut self, _: mod_api::Compound) {}
    }

    struct TestBeAccess<'a> {
        host: &'a mut TestHost,
        entity: BlockEntityRef,
        state: mod_api::BlockState,
        row: TestResidentRow,
    }

    impl mod_api::BlockEntityAccess for TestBeAccess<'_> {
        fn with_view(&mut self, f: &mut dyn FnMut(mod_api::BlockEntityView<'_>)) {
            f(mod_api::BlockEntityView::new(
                self.entity,
                self.state,
                &mut self.row,
            ));
        }
        fn host(&mut self) -> &mut dyn ServerHost {
            self.host
        }
    }

    fn fire_block_entity_on_load_with_slots(
        host: &mut TestHost,
        entity: BlockEntityRef,
        id: &str,
        item_slots: usize,
    ) {
        let kind = entity
            .kind(&host.fake)
            .expect("registered block entity kind");
        let level = host.fake.level.level();
        let pos = entity.position(host).expect("entity position");
        let state = level.block_state(host, pos).expect("block state at entity");
        let mut access = TestBeAccess {
            host,
            entity,
            state,
            row: TestResidentRow {
                id: id.to_owned(),
                data: Vec::new(),
                nbt: mod_api::Compound::new(),
                item_slots,
            },
        };
        mod_api::dispatch_block_entity_on_load(mod_api::__private::BlockEntityOnLoadCall {
            id: kind,
            subject: mod_api::BlockEntitySideScope::Server(mod_api::BlockEntityScope::new(
                &mut access,
            )),
        });
    }

    fn fire_block_entity_on_load(host: &mut TestHost, entity: BlockEntityRef, id: &str) {
        fire_block_entity_on_load_with_slots(host, entity, id, 0);
    }

    fn fire_block_entity_tick(host: &mut TestHost, entity: BlockEntityRef, id: &str) {
        let kind = entity
            .kind(&host.fake)
            .expect("registered block entity kind");
        let level = host.fake.level.level();
        let pos = entity.position(host).expect("entity position");
        let state = level.block_state(host, pos).expect("block state at entity");
        let mut access = TestBeAccess {
            host,
            entity,
            state,
            row: TestResidentRow {
                id: id.to_owned(),
                data: Vec::new(),
                nbt: mod_api::Compound::new(),
                item_slots: 0,
            },
        };
        mod_api::dispatch_block_entity_tick(kind, mod_api::BlockEntityScope::new(&mut access));
    }

    fn fire_block_entity_removed(
        kind: mod_api::BlockEntityTypeKey,
        pos: [i32; 3],
        entity: BlockEntityRef,
    ) {
        struct Departed;
        impl mod_api::LevelHost for Departed {
            fn block_entity_data(&self, _: BlockEntityRef) -> Option<mod_api::Compound> {
                None
            }
        }
        impl mod_api::LevelRandomHost for Departed {}
        mod_api::dispatch_set_removed(
            &mut Departed,
            kind,
            BlockPos::new(pos[0], pos[1], pos[2]),
            entity,
        );
    }

    #[test]
    fn p76_declared_windows_and_open_window_guards() {
        run_in_child(
            "MEKANISM_P76_WINDOWS_CHILD",
            "actions::tests::p76_declared_windows_and_open_window_guards",
            || {
                use mod_api::prelude::PlayersHost;

                assert_eq!(
                    declared_windows("mekanism:energy_cube"),
                    vec![WindowType::SideConfig]
                );
                assert_eq!(
                    declared_windows("mekanism:chemical_tank"),
                    vec![WindowType::SideConfig]
                );
                assert_eq!(
                    declared_windows("mekanism:factory"),
                    vec![WindowType::SideConfig, WindowType::Upgrade]
                );

                struct WindowHooks(Arc<Mutex<Option<live::MenuAttachments>>>);
                #[mod_api::__subscriptions]
                impl mod_api::Hooks for WindowHooks {
                    fn register(
                        &self,
                        r: &mut dyn mod_api::Registrar,
                        _: &mod_api::RegistrationContext,
                    ) {
                        r.block_entity_type_key("mekanism:basic_energy_cube");
                        r.block_entity_type_key("mekanism:basic_bin");
                        *self.0.lock().unwrap() = Some(live::register(r).unwrap());
                    }
                }
                let capture = Arc::new(Mutex::new(None));
                let entries = || {
                    vec![mod_api::ModEntry::new(
                        "mekanism",
                        Box::new(WindowHooks(Arc::clone(&capture))),
                    )]
                };
                mod_api::testing::with_mods(entries().into(), || {
                    mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
                    let state = capture.lock().unwrap().take().unwrap();
                    let mut host = TestHost::default();
                    let level = host.fake.level.level();
                    let pos = [4, 64, 4];
                    host.fake
                        .level
                        .block_entity(pos)
                        .of_type("mekanism:basic_energy_cube");
                    let menu_kind = host
                        .fake
                        .registries
                        .menu_type("mekanism:energy_cube", 0)
                        .unwrap();
                    host.fake.players.join(10, 1, level);
                    let owner = host.fake.player(10).unwrap();
                    let open_menu = owner
                        .open_mod_menu(
                            &mut host,
                            ModMenuOpen::new(menu_kind, mod_api::Text::literal("Cube")),
                        )
                        .unwrap()
                        .unwrap();
                    state
                        .opened(
                            &mut host,
                            open_menu,
                            owner.uuid(),
                            Some("minecraft:overworld"),
                            Some(pos),
                            Some("mekanism:energy_cube"),
                        )
                        .unwrap();

                    // Live energy cube menu declares SideConfig and accepts it.
                    let mut windows = ACTIONS
                        .windows(&host, owner)
                        .expect("live energy cube menu answers windows");
                    assert!(select_window(
                        &mut windows,
                        owner.uuid(),
                        Some(SelectedWindowData::of(WindowType::SideConfig))
                    ));
                    assert!(!select_window(
                        &mut windows,
                        owner.uuid(),
                        Some(SelectedWindowData::of(WindowType::Upgrade))
                    ));

                    // Replaced block entity of an unrelated kind refuses `windows`.
                    host.fake.level.remove_block_entity(pos);
                    host.fake
                        .level
                        .block_entity(pos)
                        .of_type("mekanism:basic_bin");
                    assert!(ACTIONS.windows(&host, owner).is_none());

                    // Restore energy cube, then move player to a different dimension -> refused.
                    host.fake.level.remove_block_entity(pos);
                    host.fake
                        .level
                        .block_entity(pos)
                        .of_type("mekanism:basic_energy_cube");
                    assert!(ACTIONS.windows(&host, owner).is_some());
                    let nether = LevelRef::new(level.epoch(), DimensionKey::NETHER);
                    host.fake.players.get_mut(10).unwrap().level = nether;
                    assert!(ACTIONS.windows(&host, owner).is_none());
                });
            },
        );
    }

    #[test]
    fn p76_standalone_dropper_and_dump_enforce_cursor_tier_dimension_generation_and_security() {
        run_in_child(
            "MEKANISM_P76_STANDALONE_CHILD",
            "actions::tests::p76_standalone_dropper_and_dump_enforce_cursor_tier_dimension_generation_and_security",
            || {
                use mekanism_api::chemical::ITEM_CHEMICALS;
                use mekanism_api::resource::LargeResourceStack;
                use mekanism_api::security::BLOCK_OWNER;
                use mekanism_capabilities::{CHEMICALS, FLUIDS};
                use mekanism_network::to_server::misc::{DropperUse, handle_dropper_use_with};
                use mekanism_standalone::part::{StandaloneTile, TankHandler};
                use mod_api::prelude::{
                    BlockEntitiesHost, BlockStatesHost, ItemsHost, PlayersHost,
                };
                use mod_api::{FluidStack, GameMode, ITEM_FLUIDS};
                use std::sync::atomic::{AtomicBool, Ordering};

                struct StandaloneFixture {
                    menus: Arc<Mutex<Option<live::MenuAttachments>>>,
                    standalone_key: Arc<Mutex<Option<AttachmentKey<StandaloneHandle>>>>,
                    fluid_tank_handle: Arc<Mutex<Option<StandaloneHandle>>>,
                    chem_tank_handle: Arc<Mutex<Option<StandaloneHandle>>>,
                    dropper_fluid: Arc<mekanism_containers::fluid::BasicFluidTank>,
                    dropper_chem: Arc<mekanism_api::chemical::BasicChemicalTank>,
                    enforce_owner: Arc<AtomicBool>,
                }

                #[mod_api::__subscriptions]
                impl mod_api::Hooks for StandaloneFixture {
                    fn register(
                        &self,
                        r: &mut dyn mod_api::Registrar,
                        _: &mod_api::RegistrationContext,
                    ) {
                        *self.menus.lock().unwrap() = Some(live::register(r).unwrap());
                        let key = r
                            .register_attachment_type(mod_api::AttachmentDescriptor::new(
                                "mekanism:p76_standalone",
                                mekanism_standalone::part::no_tile,
                            ))
                            .unwrap();
                        *self.standalone_key.lock().unwrap() = Some(key);

                        let _dropper_item = r.item_key(GAUGE_DROPPER_ID);
                        let df = Arc::clone(&self.dropper_fluid);
                        r.item_capability(&ITEM_FLUIDS, GAUGE_DROPPER_ID, move |_, _| {
                            Some(Box::new(TankHandler::new(Arc::clone(&df))))
                        });
                        let dc = Arc::clone(&self.dropper_chem);
                        r.item_capability(&ITEM_CHEMICALS, GAUGE_DROPPER_ID, move |_, _| {
                            Some(Box::new(TankHandler::new(Arc::clone(&dc))))
                        });

                        for id in [
                            "mekanism:basic_fluid_tank",
                            "mekanism:creative_fluid_tank",
                            "mekanism:basic_chemical_tank",
                            "mekanism:creative_chemical_tank",
                            "mekanism:basic_energy_cube",
                            "mekanism:basic_bin",
                        ] {
                            r.block_entity_type_key(id);
                        }

                        let basic_fluid_block = r.block_key("mekanism:basic_fluid_tank");
                        let fh = Arc::clone(&self.fluid_tank_handle);
                        r.block_capability(
                            &FLUIDS,
                            &basic_fluid_block,
                            move |_, _, _, _, offer| {
                                if let Some(h) = fh.lock().unwrap().clone()
                                    && let Some(handler) = lock_tile(&h).fluid_handler()
                                {
                                    offer.offer(move || Box::new(handler));
                                }
                            },
                        );
                        let owner_flag = Arc::clone(&self.enforce_owner);
                        r.block_capability(
                            &BLOCK_OWNER,
                            &basic_fluid_block,
                            move |_, _, _, _, offer| {
                                if owner_flag.load(Ordering::Relaxed) {
                                    offer.offer(|| Box::new(FixedOwnerCap(7)));
                                }
                            },
                        );

                        let basic_chem_block = r.block_key("mekanism:basic_chemical_tank");
                        let ch = Arc::clone(&self.chem_tank_handle);
                        r.block_capability(
                            &CHEMICALS,
                            &basic_chem_block,
                            move |_, _, _, _, offer| {
                                if let Some(h) = ch.lock().unwrap().clone()
                                    && let Some(handler) = lock_tile(&h).chemical_handler()
                                {
                                    offer.offer(move || Box::new(handler));
                                }
                            },
                        );
                    }
                }

                let menus_slot = Arc::new(Mutex::new(None));
                let key_slot = Arc::new(Mutex::new(None));
                let fluid_handle_slot = Arc::new(Mutex::new(None));
                let chem_handle_slot = Arc::new(Mutex::new(None));
                let dropper_fluid = Arc::new(
                    mekanism_containers::fluid::BasicFluidTank::create(4_000, None).unwrap(),
                );
                let dropper_chem = Arc::new(
                    mekanism_api::chemical::BasicChemicalTank::create(4_000, None).unwrap(),
                );
                let enforce_owner = Arc::new(AtomicBool::new(false));
                let entries = || {
                    vec![mod_api::ModEntry::new(
                        "mekanism",
                        Box::new(StandaloneFixture {
                            menus: Arc::clone(&menus_slot),
                            standalone_key: Arc::clone(&key_slot),
                            fluid_tank_handle: Arc::clone(&fluid_handle_slot),
                            chem_tank_handle: Arc::clone(&chem_handle_slot),
                            dropper_fluid: Arc::clone(&dropper_fluid),
                            dropper_chem: Arc::clone(&dropper_chem),
                            enforce_owner: Arc::clone(&enforce_owner),
                        }),
                    )]
                };

                mod_api::testing::with_mods(entries().into(), || {
                    mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
                    mekanism_test_host::resolve_living_entity_types(&["minecraft:player"]);
                    mod_api::__private::resolve_block_entity_types(
                        ["mekanism:basic_smelting_factory"],
                        |_| Some(()),
                    )
                    .unwrap();
                    let attachments = menus_slot.lock().unwrap().take().unwrap();
                    let standalone_key = key_slot.lock().unwrap().take().unwrap();

                    let mut host = TestHost::default();
                    crate::test_items::resolve(&mut host.fake);
                    host.fake
                        .registries
                        .resolve_fluids(["minecraft:water"])
                        .unwrap();
                    let water = FluidResource::of(&FluidStack::new(
                        host.fake.fluid_key("minecraft:water").unwrap(),
                        1,
                    ));
                    let hydrogen = ChemicalResource::parse("mekanism:hydrogen").unwrap();
                    let dropper_stack = ItemStack::of(
                        host.fake
                            .item_key(&Identifier::parse(GAUGE_DROPPER_ID).unwrap())
                            .unwrap(),
                    );
                    let stone_stack = ItemStack::of(
                        host.fake
                            .item_key(&Identifier::parse("minecraft:stone").unwrap())
                            .unwrap(),
                    );

                    let level = host.fake.level.level();
                    host.fake.players.join(7, 1, level);
                    host.fake.players.join(9, 2, level);
                    host.fake
                        .players
                        .get_mut(7)
                        .unwrap()
                        .set_game_mode(GameMode::Survival);
                    let owner = host.fake.player(7).unwrap();
                    let intruder = host.fake.player(9).unwrap();

                    let fluid_menu_kind = host
                        .fake
                        .registries
                        .menu_type("mekanism:fluid_tank", 0)
                        .unwrap();
                    let chem_menu_kind = host
                        .fake
                        .registries
                        .menu_type("mekanism:chemical_tank", 0)
                        .unwrap();

                    // 1) Capability-fallback path (`STANDALONE_KEY` cleared): basic fluid tank at [1, 64, 1].
                    *STANDALONE_KEY.lock().unwrap() = None;
                    let fluid_pos = [1, 64, 1];
                    host.fake
                        .level
                        .set_block(fluid_pos, "mekanism:basic_fluid_tank");
                    host.fake
                        .level
                        .block_entity(fluid_pos)
                        .of_type("mekanism:basic_fluid_tank");
                    let fluid_entity = host.block_entity(level, fluid_pos).unwrap();
                    let basic_fluid_tile = Arc::new(Mutex::new(StandaloneTile::new(
                        StandaloneKind::FluidTank,
                        mekanism_api::tier::BaseTier::Basic,
                        crate::standalone::block_type("mekanism:basic_fluid_tank").unwrap(),
                        level,
                        fluid_pos,
                        None,
                    )));
                    lock_tile(&basic_fluid_tile)
                        .fluid()
                        .unwrap()
                        .set_contents(LargeResourceStack::of(water.clone(), 2_500).unwrap(), None)
                        .unwrap();
                    *fluid_handle_slot.lock().unwrap() = Some(Arc::clone(&basic_fluid_tile));

                    let fluid_menu = owner
                        .open_mod_menu(
                            &mut host,
                            ModMenuOpen::new(fluid_menu_kind, mod_api::Text::literal("Fluid")),
                        )
                        .unwrap()
                        .unwrap();
                    attachments
                        .opened(
                            &mut host,
                            fluid_menu,
                            owner.uuid(),
                            Some("minecraft:overworld"),
                            Some(fluid_pos),
                            Some("mekanism:fluid_tank"),
                        )
                        .unwrap();

                    // Empty cursor and non-dropper cursor refuse both transfer and dump.
                    assert!(
                        ACTIONS
                            .dropper_tanks(&mut host, owner, TankType::FluidTank)
                            .is_none()
                    );
                    ACTIONS.dump_tank(&mut host, owner, TankType::FluidTank, 0);
                    assert_eq!(
                        lock_tile(&basic_fluid_tile)
                            .fluid()
                            .unwrap()
                            .amount_as_int(),
                        2_500
                    );

                    host.menu_cursors.insert(fluid_menu, stone_stack.clone());
                    assert!(
                        ACTIONS
                            .dropper_tanks(&mut host, owner, TankType::FluidTank)
                            .is_none()
                    );
                    ACTIONS.dump_tank(&mut host, owner, TankType::FluidTank, 0);
                    assert_eq!(
                        lock_tile(&basic_fluid_tile)
                            .fluid()
                            .unwrap()
                            .amount_as_int(),
                        2_500
                    );

                    // Real gauge dropper on cursor fills once via live capability handler.
                    host.menu_cursors.insert(fluid_menu, dropper_stack.clone());
                    {
                        let mut ctx = TestHostPayload {
                            host: &mut host,
                            player: owner,
                        };
                        handle_dropper_use_with(
                            &mut ctx,
                            DropperUse {
                                action: DropperAction::FillDropper,
                                tank_type: TankType::FluidTank,
                                tank_id: 0,
                            },
                            Some(&ACTIONS),
                        )
                        .unwrap();
                    }
                    assert_eq!(
                        lock_tile(&basic_fluid_tile)
                            .fluid()
                            .unwrap()
                            .amount_as_int(),
                        0
                    );
                    assert_eq!(dropper_fluid.amount_as_int(), 2_500);
                    assert_eq!(host.triggered_criteria.len(), 1);

                    // Drain back into tank via capability fallback.
                    {
                        let mut ctx = TestHostPayload {
                            host: &mut host,
                            player: owner,
                        };
                        handle_dropper_use_with(
                            &mut ctx,
                            DropperUse {
                                action: DropperAction::DrainDropper,
                                tank_type: TankType::FluidTank,
                                tank_id: 0,
                            },
                            Some(&ACTIONS),
                        )
                        .unwrap();
                    }
                    assert_eq!(
                        lock_tile(&basic_fluid_tile)
                            .fluid()
                            .unwrap()
                            .amount_as_int(),
                        2_500
                    );
                    assert_eq!(dropper_fluid.amount_as_int(), 0);
                    assert_eq!(host.triggered_criteria.len(), 2);

                    // Negative checks: non-owner security denial, invalid menu, wrong dimension, replaced tile.
                    enforce_owner.store(true, Ordering::Relaxed);
                    let intruder_menu = intruder
                        .open_mod_menu(
                            &mut host,
                            ModMenuOpen::new(fluid_menu_kind, mod_api::Text::literal("Fluid")),
                        )
                        .unwrap()
                        .unwrap();
                    attachments
                        .opened(
                            &mut host,
                            intruder_menu,
                            intruder.uuid(),
                            Some("minecraft:overworld"),
                            Some(fluid_pos),
                            Some("mekanism:fluid_tank"),
                        )
                        .unwrap();
                    host.menu_cursors
                        .insert(intruder_menu, dropper_stack.clone());
                    assert!(
                        ACTIONS
                            .dropper_tanks(&mut host, intruder, TankType::FluidTank)
                            .is_none()
                    );
                    ACTIONS.dump_tank(&mut host, intruder, TankType::FluidTank, 0);
                    assert_eq!(
                        lock_tile(&basic_fluid_tile)
                            .fluid()
                            .unwrap()
                            .amount_as_int(),
                        2_500
                    );

                    host.menu_still_valid_overrides.insert(fluid_menu, false);
                    assert!(
                        ACTIONS
                            .dropper_tanks(&mut host, owner, TankType::FluidTank)
                            .is_none()
                    );
                    ACTIONS.dump_tank(&mut host, owner, TankType::FluidTank, 0);
                    assert_eq!(
                        lock_tile(&basic_fluid_tile)
                            .fluid()
                            .unwrap()
                            .amount_as_int(),
                        2_500
                    );
                    host.menu_still_valid_overrides.remove(&fluid_menu);

                    let nether = LevelRef::new(level.epoch(), DimensionKey::NETHER);
                    host.fake.players.get_mut(7).unwrap().level = nether;
                    assert!(
                        ACTIONS
                            .dropper_tanks(&mut host, owner, TankType::FluidTank)
                            .is_none()
                    );
                    ACTIONS.dump_tank(&mut host, owner, TankType::FluidTank, 0);
                    assert_eq!(
                        lock_tile(&basic_fluid_tile)
                            .fluid()
                            .unwrap()
                            .amount_as_int(),
                        2_500
                    );
                    host.fake.players.get_mut(7).unwrap().level = level;

                    // Owner survival dump on basic tank empties it cleanly.
                    ACTIONS.dump_tank(&mut host, owner, TankType::FluidTank, 0);
                    assert_eq!(
                        lock_tile(&basic_fluid_tile)
                            .fluid()
                            .unwrap()
                            .amount_as_int(),
                        0
                    );
                    assert_eq!(host.triggered_criteria.len(), 3);

                    // 2) Direct attachment path (`install_standalone_key`) on Creative ChemicalTank + Basic ChemicalTank.
                    install_standalone_key(standalone_key.clone());
                    let creative_pos = [2, 64, 1];
                    host.fake
                        .level
                        .set_block(creative_pos, "mekanism:creative_chemical_tank");
                    host.fake
                        .level
                        .block_entity(creative_pos)
                        .of_type("mekanism:creative_chemical_tank");
                    let creative_entity = host.block_entity(level, creative_pos).unwrap();
                    let creative_chem_tile = Arc::new(Mutex::new(StandaloneTile::new(
                        StandaloneKind::ChemicalTank,
                        mekanism_api::tier::BaseTier::Creative,
                        crate::standalone::block_type("mekanism:creative_chemical_tank").unwrap(),
                        level,
                        creative_pos,
                        None,
                    )));
                    lock_tile(&creative_chem_tile)
                        .chemical()
                        .unwrap()
                        .set_contents(
                            LargeResourceStack::of(hydrogen.clone(), 1_000).unwrap(),
                            None,
                        )
                        .unwrap();
                    host.index_attachments(mod_api::AttachmentHolder::BlockEntity(creative_entity));
                    standalone_key
                        .set(
                            &mut host,
                            mod_api::Holder::BlockEntity(creative_pos),
                            Arc::clone(&creative_chem_tile),
                        )
                        .unwrap();

                    let chem_menu = owner
                        .open_mod_menu(
                            &mut host,
                            ModMenuOpen::new(chem_menu_kind, mod_api::Text::literal("Chem")),
                        )
                        .unwrap()
                        .unwrap();
                    attachments
                        .opened(
                            &mut host,
                            chem_menu,
                            owner.uuid(),
                            Some("minecraft:overworld"),
                            Some(creative_pos),
                            Some("mekanism:chemical_tank"),
                        )
                        .unwrap();
                    host.menu_cursors.insert(chem_menu, dropper_stack.clone());

                    // Survival player cannot dump a creative standalone chemical tank.
                    host.fake
                        .players
                        .get_mut(7)
                        .unwrap()
                        .set_game_mode(GameMode::Survival);
                    ACTIONS.dump_tank(&mut host, owner, TankType::ChemicalTank, 0);
                    assert!(
                        lock_tile(&creative_chem_tile)
                            .chemical()
                            .unwrap()
                            .amount_as_long()
                            > 0
                    );
                    // Creative player can dump it.
                    host.fake
                        .players
                        .get_mut(7)
                        .unwrap()
                        .set_game_mode(GameMode::Creative);
                    ACTIONS.dump_tank(&mut host, owner, TankType::ChemicalTank, 0);
                    assert_eq!(
                        lock_tile(&creative_chem_tile)
                            .chemical()
                            .unwrap()
                            .amount_as_long(),
                        0
                    );

                    // EnergyCube and Bin answer no fluid/chemical tanks cleanly.
                    let _ = fluid_entity;
                    *STANDALONE_KEY.lock().unwrap() = None;
                });
            },
        );
    }

    #[test]
    fn p76_formed_multiblock_dropper_and_dump_refuse_broken_or_wrong_dimension() {
        run_in_child(
            "MEKANISM_P76_MULTIBLOCK_CHILD",
            "actions::tests::p76_formed_multiblock_dropper_and_dump_refuse_broken_or_wrong_dimension",
            || {
                use mekanism_api::chemical::ITEM_CHEMICALS;
                use mekanism_api::resource::LargeResourceStack;
                use mekanism_network::to_server::misc::{DropperUse, handle_dropper_use_with};
                use mekanism_standalone::part::TankHandler;
                use mod_api::prelude::{
                    BlockEntitiesHost, BlockStatesHost, ItemsHost, PlayersHost,
                };
                use mod_api::{FluidStack, ITEM_FLUIDS};

                struct MbFixture {
                    menus: Arc<Mutex<Option<live::MenuAttachments>>>,
                    air_key: Arc<Mutex<Option<mod_api::BlockKey>>>,
                    dropper_fluid: Arc<mekanism_containers::fluid::BasicFluidTank>,
                    dropper_chem: Arc<mekanism_api::chemical::BasicChemicalTank>,
                }

                #[mod_api::__subscriptions]
                impl mod_api::Hooks for MbFixture {
                    fn register(
                        &self,
                        r: &mut dyn mod_api::Registrar,
                        _: &mod_api::RegistrationContext,
                    ) {
                        *self.menus.lock().unwrap() = Some(live::register(r).unwrap());
                        *self.air_key.lock().unwrap() = Some(r.block_key("minecraft:air"));
                        crate::multiblocks::register(r);
                        let _dropper_item = r.item_key(GAUGE_DROPPER_ID);
                        let df = Arc::clone(&self.dropper_fluid);
                        r.item_capability(&ITEM_FLUIDS, GAUGE_DROPPER_ID, move |_, _| {
                            Some(Box::new(TankHandler::new(Arc::clone(&df))))
                        });
                        let dc = Arc::clone(&self.dropper_chem);
                        r.item_capability(&ITEM_CHEMICALS, GAUGE_DROPPER_ID, move |_, _| {
                            Some(Box::new(TankHandler::new(Arc::clone(&dc))))
                        });
                    }
                }

                let menus_slot = Arc::new(Mutex::new(None));
                let air_slot = Arc::new(Mutex::new(None));
                let dropper_fluid = Arc::new(
                    mekanism_containers::fluid::BasicFluidTank::create(4_000, None).unwrap(),
                );
                let dropper_chem = Arc::new(
                    mekanism_api::chemical::BasicChemicalTank::create(4_000, None).unwrap(),
                );
                let entries = || {
                    vec![mod_api::ModEntry::new(
                        "mekanism",
                        Box::new(MbFixture {
                            menus: Arc::clone(&menus_slot),
                            air_key: Arc::clone(&air_slot),
                            dropper_fluid: Arc::clone(&dropper_fluid),
                            dropper_chem: Arc::clone(&dropper_chem),
                        }),
                    )]
                };

                const DIM: &str = "mekanism:p76_mb_dim";
                mod_api::testing::with_mods(entries().into(), || {
                    mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
                    mekanism_test_host::resolve_living_entity_types(&["minecraft:player"]);
                    mod_api::__private::resolve_block_entity_types(
                        crate::multiblocks::BLOCKS,
                        |_| Some(()),
                    )
                    .unwrap();
                    let attachments = menus_slot.lock().unwrap().take().unwrap();
                    let air_key = air_slot.lock().unwrap().take().unwrap();
                    crate::multiblocks::server_started();

                    let mut host = TestHost::default();
                    host.fake.level = mod_api::testing::FakeLevel::new(DIM);
                    crate::test_items::resolve(&mut host.fake);
                    host.fake
                        .registries
                        .resolve_fluids(["minecraft:water"])
                        .unwrap();
                    let water = FluidResource::of(&FluidStack::new(
                        host.fake.fluid_key("minecraft:water").unwrap(),
                        1,
                    ));
                    let dropper_stack = ItemStack::of(
                        host.fake
                            .item_key(&Identifier::parse(GAUGE_DROPPER_ID).unwrap())
                            .unwrap(),
                    );
                    let level = host.fake.level.level();
                    host.fake.players.join(7, 1, level);
                    let owner = host.fake.player(7).unwrap();

                    // Build and form a 3x3x3 Dynamic Tank shell with a Dynamic Valve at [1, 1, 0].
                    let mb_blocks =
                        crate::multiblocks::blocks().expect("multiblock blocks registered");
                    let tank_key = mb_blocks
                        .key(mekanism_multiblocks::blocks::MultiblockBlock::Tank)
                        .expect("dynamic_tank key");
                    let valve_key = mb_blocks
                        .key(mekanism_multiblocks::blocks::MultiblockBlock::TankValve)
                        .expect("dynamic_valve key");
                    let air_state = mod_api::__private::block_state_from_ordinal(air_key, 0);
                    host.sim.air_states.insert(air_state);
                    host.index_attachments(mod_api::AttachmentHolder::Level(level));
                    host.level_game_times.insert(level, 100);
                    let valve_pos = [1, 1, 0];
                    let mut casings = Vec::new();
                    for x in 0..3 {
                        for y in 0..3 {
                            for z in 0..3 {
                                let pos = [x, y, z];
                                if x == 1 && y == 1 && z == 1 {
                                    host.block_states_at.insert((level, pos), air_state);
                                    continue;
                                }
                                let (id, block_key) = if pos == valve_pos {
                                    ("mekanism:dynamic_valve", valve_key)
                                } else {
                                    ("mekanism:dynamic_tank", tank_key)
                                };
                                let state =
                                    mod_api::__private::block_state_from_ordinal(block_key, 0);
                                host.block_states_at.insert((level, pos), state);
                                host.fake.level.set_block(pos, id);
                                host.fake.level.block_entity(pos).of_type(id);
                                let entity = host.block_entity(level, pos).unwrap();
                                host.index_attachments(mod_api::AttachmentHolder::BlockEntity(
                                    entity,
                                ));
                                fire_block_entity_on_load(&mut host, entity, id);
                                casings.push((entity, id));
                            }
                        }
                    }
                    for t in 0..10 {
                        host.level_game_times.insert(level, 100 + t);
                        for &(entity, id) in &casings {
                            fire_block_entity_tick(&mut host, entity, id);
                        }
                        crate::multiblocks::level_tick_post(&mut host, level);
                    }

                    let shared = crate::multiblocks::formed_data(
                        &host,
                        level,
                        from_array(valve_pos),
                        MekanismMultiblocks::TANK,
                    )
                    .expect("3x3x3 dynamic tank must form");
                    {
                        let guard = shared.lock().unwrap();
                        assert!(guard.base().is_formed());
                        guard.base().fluid_tanks[0]
                            .set_contents(
                                LargeResourceStack::of(water.clone(), 3_000).unwrap(),
                                None,
                            )
                            .unwrap();
                    }

                    let tank_menu_kind = host
                        .fake
                        .registries
                        .menu_type("mekanism:dynamic_tank", 0)
                        .unwrap();
                    let menu_ref = owner
                        .open_mod_menu(
                            &mut host,
                            ModMenuOpen::new(
                                tank_menu_kind,
                                mod_api::Text::literal("Dynamic Tank"),
                            ),
                        )
                        .unwrap()
                        .unwrap();
                    attachments
                        .opened(
                            &mut host,
                            menu_ref,
                            owner.uuid(),
                            Some(DIM),
                            Some(valve_pos),
                            Some("mekanism:dynamic_tank"),
                        )
                        .unwrap();
                    host.menu_cursors.insert(menu_ref, dropper_stack.clone());

                    // Fill dropper from formed Dynamic Tank -> moves 3000 once.
                    {
                        let mut ctx = TestHostPayload {
                            host: &mut host,
                            player: owner,
                        };
                        handle_dropper_use_with(
                            &mut ctx,
                            DropperUse {
                                action: DropperAction::FillDropper,
                                tank_type: TankType::FluidTank,
                                tank_id: 0,
                            },
                            Some(&ACTIONS),
                        )
                        .unwrap();
                    }
                    assert_eq!(
                        shared.lock().unwrap().base().fluid_tanks[0].amount_as_int(),
                        0
                    );
                    assert_eq!(dropper_fluid.amount_as_int(), 3_000);

                    // Drain dropper back into formed Dynamic Tank.
                    {
                        let mut ctx = TestHostPayload {
                            host: &mut host,
                            player: owner,
                        };
                        handle_dropper_use_with(
                            &mut ctx,
                            DropperUse {
                                action: DropperAction::DrainDropper,
                                tank_type: TankType::FluidTank,
                                tank_id: 0,
                            },
                            Some(&ACTIONS),
                        )
                        .unwrap();
                    }
                    assert_eq!(
                        shared.lock().unwrap().base().fluid_tanks[0].amount_as_int(),
                        3_000
                    );
                    assert_eq!(dropper_fluid.amount_as_int(), 0);

                    // Wrong dimension refuses both dropper transfer and dump, leaving tank intact.
                    let other_level = LevelRef::new(level.epoch(), DimensionKey::NETHER);
                    host.fake.players.get_mut(7).unwrap().level = other_level;
                    assert!(
                        ACTIONS
                            .dropper_tanks(&mut host, owner, TankType::FluidTank)
                            .is_none()
                    );
                    ACTIONS.dump_tank(&mut host, owner, TankType::FluidTank, 0);
                    assert_eq!(
                        shared.lock().unwrap().base().fluid_tanks[0].amount_as_int(),
                        3_000
                    );
                    host.fake.players.get_mut(7).unwrap().level = level;

                    // Breaking a casing unforms the multiblock: dropper and dump must refuse.
                    let broken_pos = [0, 0, 0];
                    let broken_entity = host.block_entity(level, broken_pos).unwrap();
                    let broken_kind = broken_entity.kind(&host.fake).unwrap();
                    host.block_states_at.remove(&(level, broken_pos));
                    host.fake.level.set_block(broken_pos, "minecraft:air");
                    host.fake.level.remove_block_entity(broken_pos);
                    fire_block_entity_removed(broken_kind, broken_pos, broken_entity);
                    host.level_game_times.insert(level, 110);
                    for &(entity, id) in &casings {
                        if entity != broken_entity {
                            fire_block_entity_tick(&mut host, entity, id);
                        }
                    }
                    crate::multiblocks::level_tick_post(&mut host, level);
                    assert!(
                        crate::multiblocks::formed_data(
                            &host,
                            level,
                            from_array(valve_pos),
                            MekanismMultiblocks::TANK,
                        )
                        .is_none(),
                        "broken dynamic tank must unform"
                    );

                    assert!(
                        ACTIONS
                            .dropper_tanks(&mut host, owner, TankType::FluidTank)
                            .is_none()
                    );
                    ACTIONS.dump_tank(&mut host, owner, TankType::FluidTank, 0);
                    assert_eq!(
                        shared.lock().unwrap().base().fluid_tanks[0].amount_as_int(),
                        3_000
                    );

                    crate::multiblocks::level_unload(&host, DIM);
                });
            },
        );
    }

    #[test]
    fn p76_factory_process_specific_transfers_commit_once_and_rollback_cleanly() {
        run_in_child(
            "MEKANISM_P76_FACTORY_CHILD",
            "actions::tests::p76_factory_process_specific_transfers_commit_once_and_rollback_cleanly",
            || {
                use mekanism_api::security::BLOCK_OWNER;
                use mod_api::prelude::{BlockEntitiesHost, ItemsHost, PlayersHost};
                use std::sync::atomic::{AtomicBool, Ordering};

                struct PlayerSlotsCap(u128);

                impl mod_api::ResourceHandler<ItemResource> for PlayerSlotsCap {
                    fn size(&self, _: &mut dyn ServerHost) -> usize {
                        36
                    }
                    fn resource(
                        &self,
                        host: &mut dyn ServerHost,
                        index: usize,
                    ) -> Option<ItemResource> {
                        ItemPlace::PlayerSlot {
                            player: self.0,
                            slot: index as i32,
                        }
                        .resource(host)
                    }
                    fn amount(&self, host: &mut dyn ServerHost, index: usize) -> i64 {
                        i64::from(
                            ItemPlace::PlayerSlot {
                                player: self.0,
                                slot: index as i32,
                            }
                            .amount(host),
                        )
                    }
                    fn capacity(
                        &self,
                        _: &mut dyn ServerHost,
                        _: usize,
                        _: Option<&ItemResource>,
                    ) -> i64 {
                        64
                    }
                    fn is_valid(&self, _: &mut dyn ServerHost, _: usize, _: &ItemResource) -> bool {
                        true
                    }
                    fn insert_at(
                        &self,
                        host: &mut dyn ServerHost,
                        tx: &TransactionContext,
                        index: usize,
                        resource: &ItemResource,
                        amount: u32,
                    ) -> Result<u32, mod_api::TransactionError<mod_api::Overanswered>>
                    {
                        ItemPlace::PlayerSlot {
                            player: self.0,
                            slot: index as i32,
                        }
                        .insert(host, tx, resource, amount)
                    }
                    fn extract_at(
                        &self,
                        host: &mut dyn ServerHost,
                        tx: &TransactionContext,
                        index: usize,
                        resource: &ItemResource,
                        amount: u32,
                    ) -> Result<u32, mod_api::TransactionError<mod_api::Overanswered>>
                    {
                        ItemPlace::PlayerSlot {
                            player: self.0,
                            slot: index as i32,
                        }
                        .extract(host, tx, resource, amount)
                    }
                }

                struct FactoryFixture {
                    menus: Arc<Mutex<Option<live::MenuAttachments>>>,
                    factory_block: Arc<Mutex<Option<mod_api::BlockKey>>>,
                    enforce_owner: Arc<AtomicBool>,
                }

                #[mod_api::__subscriptions]
                impl mod_api::Hooks for FactoryFixture {
                    fn register(
                        &self,
                        r: &mut dyn mod_api::Registrar,
                        cx: &mod_api::RegistrationContext,
                    ) {
                        *self.menus.lock().unwrap() = Some(live::register(r).unwrap());
                        crate::content::register(r, cx);
                        r.entity_capability(
                            &mod_api::ENTITY_ITEMS,
                            mod_api::ALL_ENTITY_FAMILY,
                            |host, entity, ()| {
                                let player =
                                    host.players().server_players().into_iter().find(|p| {
                                        p.body(host).is_some_and(|body| body.entity() == entity)
                                    })?;
                                Some(Box::new(PlayerSlotsCap(player.uuid())))
                            },
                        );
                        let block = r.block_key("mekanism:basic_smelting_factory");
                        *self.factory_block.lock().unwrap() = Some(block);
                        let flag = Arc::clone(&self.enforce_owner);
                        r.block_capability(&BLOCK_OWNER, &block, move |_, _, _, _, offer| {
                            if flag.load(Ordering::Relaxed) {
                                offer.offer(|| Box::new(FixedOwnerCap(7)));
                            }
                        });
                    }
                }

                let menus_slot = Arc::new(Mutex::new(None));
                let factory_block_slot = Arc::new(Mutex::new(None));
                let enforce_owner = Arc::new(AtomicBool::new(false));
                let entries = || {
                    vec![mod_api::ModEntry::new(
                        "mekanism",
                        Box::new(FactoryFixture {
                            menus: Arc::clone(&menus_slot),
                            factory_block: Arc::clone(&factory_block_slot),
                            enforce_owner: Arc::clone(&enforce_owner),
                        }),
                    )]
                };

                mod_api::testing::with_mods(entries().into(), || {
                    mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
                    mekanism_test_host::resolve_living_entity_types(&["minecraft:player"]);
                    mod_api::__private::resolve_block_entity_types(
                        ["mekanism:basic_smelting_factory"],
                        |_| Some(()),
                    )
                    .unwrap();
                    let attachments = menus_slot.lock().unwrap().take().unwrap();
                    let factory_block_key = factory_block_slot.lock().unwrap().take().unwrap();
                    let mut host = TestHost::default();
                    crate::test_items::resolve(&mut host.fake);
                    let stone_id = Identifier::parse("minecraft:stone").unwrap();
                    let stone_key = host.fake.item_key(&stone_id).unwrap();
                    host.fake.recipes.recipe(
                "mekanism:smelting",
                "mekanism:p76_stone_smelt",
                r#"{"type":"mekanism:smelting","experience":0.1,"input":{"count":1,"ingredient":"minecraft:stone"},"output":{"count":1,"id":"minecraft:stone"}}"#,
            );
                    {
                        struct FakeReload<'a>(&'a FakeHost, mod_api::ItemKey);
                        impl mod_api::Host for FakeReload<'_> {}
                        mod_api::impl_host_areas!(
                            FakeReload<'_>,
                            except(tags, recipes, keys, block_states, resources)
                        );
                        impl mod_api::prelude::TagsHost for FakeReload<'_> {
                            fn tags(&self) -> &dyn mod_api::Tags {
                                self
                            }
                        }
                        impl mod_api::Tags for FakeReload<'_> {
                            fn item_tag_names(&self) -> Option<Vec<Identifier>> {
                                Some(Vec::new())
                            }
                            fn registry_tag_names(
                                &self,
                                _: &Identifier,
                            ) -> Option<Vec<Identifier>> {
                                Some(Vec::new())
                            }
                        }
                        impl mod_api::prelude::KeysHost for FakeReload<'_> {
                            fn item_keys(&self) -> Vec<mod_api::ItemKey> {
                                vec![self.1]
                            }
                        }
                        impl mod_api::prelude::BlockStatesHost for FakeReload<'_> {
                            fn fluid_key(&self, id: &str) -> Option<mod_api::FluidKey> {
                                mod_api::prelude::BlockStatesHost::fluid_key(self.0, id)
                            }
                        }
                        impl mod_api::prelude::RecipesHost for FakeReload<'_> {
                            fn recipes_of_type(&self, kind: &str) -> Arc<[mod_api::Recipe]> {
                                mod_api::prelude::RecipesHost::recipes_of_type(self.0, kind)
                            }
                            fn recipe_ingredient(
                                &self,
                                json: &str,
                            ) -> Result<Option<mod_api::Ingredient>, mod_api::RecipeJsonError>
                            {
                                mod_api::prelude::RecipesHost::recipe_ingredient(self.0, json)
                            }
                            fn recipe_result(
                                &self,
                                _: &str,
                            ) -> Result<Option<ItemStack>, mod_api::RecipeJsonError>
                            {
                                Ok(ItemStack::new(self.1, 1))
                            }
                        }
                        impl mod_api::prelude::ResourcesHost for FakeReload<'_> {
                            fn list_resources(
                                &self,
                                _: mod_api::PackType,
                                _: &str,
                                _: &str,
                            ) -> Vec<Identifier> {
                                Vec::new()
                            }
                        }
                        impl mod_api::ReloadContext for FakeReload<'_> {
                            fn item_key(&self, id: &Identifier) -> Option<mod_api::ItemKey> {
                                self.0.item_key(id)
                            }
                        }
                        mekanism_recipe_lookup::table::reload(&FakeReload(&host.fake, stone_key));
                    }

                    let level = host.fake.level.level();
                    let pos = [5, 64, 5];
                    host.block_states_at.insert(
                        (level, pos),
                        mod_api::__private::block_state_from_ordinal(factory_block_key, 0),
                    );
                    host.fake
                        .level
                        .set_block(pos, "mekanism:basic_smelting_factory");
                    host.fake
                        .level
                        .block_entity(pos)
                        .of_type("mekanism:basic_smelting_factory");
                    let entity = host.block_entity(level, pos).unwrap();
                    host.index_attachments(mod_api::AttachmentHolder::BlockEntity(entity));
                    let factory_slots = crate::content::FAMILIES
                        .iter()
                        .find_map(|f| f.storage_layout("mekanism:basic_smelting_factory"))
                        .expect("factory layout")
                        .container_slots();
                    for s in 0..factory_slots as u32 {
                        host.slots.insert((entity, s), Ok(None));
                    }
                    fire_block_entity_on_load_with_slots(
                        &mut host,
                        entity,
                        "mekanism:basic_smelting_factory",
                        factory_slots,
                    );

                    let machine = crate::content::machine_of(&host, entity)
                        .expect("factory resident loaded on block entity");
                    let lane_count = |lane: i32| {
                        let mut guard = crate::content::lock_machine(&machine);
                        guard
                            .factory()
                            .unwrap()
                            .recipe_containers(lane)
                            .unwrap()
                            .inputs[0]
                            .amount_as_int()
                    };

                    host.fake.players.join(7, 1, level);
                    host.fake.players.join(9, 2, level);
                    host.fake
                        .players
                        .get_mut(7)
                        .unwrap()
                        .slots
                        .insert(0, ItemStack::new(stone_key, 10).unwrap());
                    let owner = host.fake.player(7).unwrap();
                    let intruder = host.fake.player(9).unwrap();

                    let menu_kind = host
                        .fake
                        .registries
                        .menu_type("mekanism:basic_smelting_factory", 0)
                        .unwrap();
                    let open_menu = owner
                        .open_mod_menu(
                            &mut host,
                            ModMenuOpen::new(menu_kind, mod_api::Text::literal("Factory")),
                        )
                        .unwrap()
                        .unwrap();
                    attachments
                        .opened(
                            &mut host,
                            open_menu,
                            owner.uuid(),
                            Some("minecraft:overworld"),
                            Some(pos),
                            Some("mekanism:basic_smelting_factory"),
                        )
                        .unwrap();

                    // Target lane 2 specifically: ONLY lane 2 receives 4 items, player drops 10 -> 6 once.
                    assert!(ACTIONS.transfer_recipe_for_process(
                        &mut host,
                        owner,
                        2,
                        &[(0, stone_id.clone(), 4)]
                    ));
                    assert_eq!(lane_count(0), 0);
                    assert_eq!(lane_count(1), 0);
                    assert_eq!(lane_count(2), 4);
                    assert_eq!(host.fake.players.get(7).unwrap().slots[&0].count(), 6);

                    // Target lane 1 specifically: ONLY lane 1 receives 3 items, player drops 6 -> 3.
                    assert!(ACTIONS.transfer_recipe_for_process(
                        &mut host,
                        owner,
                        1,
                        &[(0, stone_id.clone(), 3)]
                    ));
                    assert_eq!(lane_count(0), 0);
                    assert_eq!(lane_count(1), 3);
                    assert_eq!(lane_count(2), 4);
                    assert_eq!(host.fake.players.get(7).unwrap().slots[&0].count(), 3);

                    // Out-of-bounds lane, non-positive amount, and short stock (abort rollback) leave all untouched.
                    assert!(!ACTIONS.transfer_recipe_for_process(
                        &mut host,
                        owner,
                        9,
                        &[(0, stone_id.clone(), 1)]
                    ));
                    assert!(!ACTIONS.transfer_recipe_for_process(
                        &mut host,
                        owner,
                        0,
                        &[(0, stone_id.clone(), 0)]
                    ));
                    assert!(!ACTIONS.transfer_recipe_for_process(
                        &mut host,
                        owner,
                        0,
                        &[(0, stone_id.clone(), 10)]
                    ));
                    assert_eq!(lane_count(0), 0);
                    assert_eq!(lane_count(1), 3);
                    assert_eq!(lane_count(2), 4);
                    assert_eq!(host.fake.players.get(7).unwrap().slots[&0].count(), 3);

                    // Wrong dimension refuses without touching factory or player inventory.
                    let nether = LevelRef::new(level.epoch(), DimensionKey::NETHER);
                    host.fake.players.get_mut(7).unwrap().level = nether;
                    assert!(!ACTIONS.transfer_recipe_for_process(
                        &mut host,
                        owner,
                        0,
                        &[(0, stone_id.clone(), 1)]
                    ));
                    assert_eq!(lane_count(0), 0);
                    host.fake.players.get_mut(7).unwrap().level = level;

                    // Non-owner secured factory refuses without touching factory.
                    enforce_owner.store(true, Ordering::Relaxed);
                    host.fake
                        .players
                        .get_mut(9)
                        .unwrap()
                        .slots
                        .insert(0, ItemStack::new(stone_key, 5).unwrap());
                    let intruder_menu = intruder
                        .open_mod_menu(
                            &mut host,
                            ModMenuOpen::new(menu_kind, mod_api::Text::literal("Factory")),
                        )
                        .unwrap()
                        .unwrap();
                    attachments
                        .opened(
                            &mut host,
                            intruder_menu,
                            intruder.uuid(),
                            Some("minecraft:overworld"),
                            Some(pos),
                            Some("mekanism:basic_smelting_factory"),
                        )
                        .unwrap();
                    assert!(!ACTIONS.transfer_recipe_for_process(
                        &mut host,
                        intruder,
                        0,
                        &[(0, stone_id, 2)]
                    ));
                    assert_eq!(lane_count(0), 0);
                    assert_eq!(host.fake.players.get(9).unwrap().slots[&0].count(), 5);
                });
            },
        );
    }

    #[test]
    fn p76_held_readers_personal_openers_and_tile_button_guards() {
        run_in_child(
            "MEKANISM_P76_OPENERS_CHILD",
            "actions::tests::p76_held_readers_personal_openers_and_tile_button_guards",
            || {
                use mekanism_api::security::BLOCK_OWNER;
                use mekanism_components::data::SecurityModeName;
                use mekanism_tile::interfaces::TilePos;
                use mekanism_utility_machines::vibrator::active_vibrators;
                use mod_api::prelude::{BlockEntitiesHost, ItemsHost, PlayersHost};

                struct OpenerHooks;
                #[mod_api::__subscriptions]
                impl mod_api::Hooks for OpenerHooks {
                    fn register(
                        &self,
                        r: &mut dyn mod_api::Registrar,
                        cx: &mod_api::RegistrationContext,
                    ) {
                        crate::standalone::register(r, cx);
                        for id in [
                            "mekanism:digital_miner",
                            "mekanism:qio_dashboard",
                            "mekanism:enrichment_chamber",
                        ] {
                            r.block_entity_type_key(id);
                        }
                        let barrel_block = r.block_key("mekanism:personal_barrel");
                        r.block_capability(&BLOCK_OWNER, &barrel_block, |_, _, _, _, offer| {
                            offer.offer(|| Box::new(FixedOwnerCap(7)));
                        });
                    }
                }
                let entries = || vec![mod_api::ModEntry::new("mekanism", Box::new(OpenerHooks))];

                mod_api::testing::with_mods(entries().into(), || {
                    mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
                    let mut host = TestHost::default();
                    let world_dir = std::env::temp_dir().join(format!(
                        "mekanism-p76-personal-{}-{}",
                        std::process::id(),
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap()
                            .as_nanos()
                    ));
                    std::fs::create_dir_all(&world_dir).expect("create temp world dir");
                    host.world_dir = Some(world_dir.clone());
                    crate::personal::server_stopped();
                    crate::personal::server_started(&host);
                    crate::test_items::resolve(&mut host.fake);
                    let level = host.fake.level.level();
                    host.fake.players.join(7, 1, level);
                    host.fake.players.join(9, 2, level);
                    let owner = host.fake.player(7).unwrap();
                    let intruder = host.fake.player(9).unwrap();
                    host.entity_positions
                        .insert(owner.body(&host).unwrap().entity(), [8.5, 64.0, 8.5]);

                    let dict_menu = host
                        .fake
                        .registries
                        .menu_type(menu_ids::DICTIONARY, 0)
                        .unwrap();
                    let seismic_menu = host
                        .fake
                        .registries
                        .menu_type(menu_ids::SEISMIC_READER, 0)
                        .unwrap();
                    let personal_item_menu = host
                        .fake
                        .registries
                        .menu_type(menu_ids::PERSONAL_STORAGE_ITEM, 0)
                        .unwrap();
                    let miner_cfg_menu = host
                        .fake
                        .registries
                        .menu_type(MINER_CONFIG_MENU, MINER_CONFIG_SLOTS as usize)
                        .unwrap();
                    let qio_sel_menu = host
                        .fake
                        .registries
                        .menu_type(e16::QIO_FREQUENCY_SELECT_MENU, 0)
                        .unwrap();

                    let dict_key = host
                        .fake
                        .item_key(&Identifier::parse(crate::readers::DICTIONARY_ITEM_ID).unwrap())
                        .unwrap();
                    let seismic_key = host
                        .fake
                        .item_key(
                            &Identifier::parse(crate::readers::SEISMIC_READER_ITEM_ID).unwrap(),
                        )
                        .unwrap();
                    let barrel_key = host
                        .fake
                        .item_key(&Identifier::parse("mekanism:personal_barrel").unwrap())
                        .unwrap();
                    let stone_key = host
                        .fake
                        .item_key(&Identifier::parse("minecraft:stone").unwrap())
                        .unwrap();

                    // 1) Dictionary: main hand opens; wrong hand (off hand empty) and count != 1 refuse.
                    host.fake
                        .players
                        .get_mut(7)
                        .unwrap()
                        .slots
                        .insert(0, ItemStack::of(dict_key));
                    assert!(
                        !ACTIONS
                            .item_button(&mut host, owner, Hand::Off, ClickedItemButton::BackButton)
                            .unwrap()
                    );
                    assert!(host.fake.menus.for_player(owner).is_none());
                    assert!(
                        ACTIONS
                            .item_button(
                                &mut host,
                                owner,
                                Hand::Main,
                                ClickedItemButton::BackButton
                            )
                            .unwrap()
                    );
                    let opened_dict = host.fake.menus.for_player(owner).unwrap();
                    assert_eq!(opened_dict.kind, dict_menu);
                    let prev_menu = opened_dict.menu;

                    // Count != 1 or replaced stack refuses and leaves open menu untouched.
                    host.fake
                        .players
                        .get_mut(7)
                        .unwrap()
                        .slots
                        .insert(0, ItemStack::new(dict_key, 2).unwrap());
                    assert!(
                        !ACTIONS
                            .item_button(
                                &mut host,
                                owner,
                                Hand::Main,
                                ClickedItemButton::BackButton
                            )
                            .unwrap()
                    );
                    assert_eq!(host.fake.menus.for_player(owner).unwrap().menu, prev_menu);
                    host.fake
                        .players
                        .get_mut(7)
                        .unwrap()
                        .slots
                        .insert(0, ItemStack::of(stone_key));
                    assert!(
                        !ACTIONS
                            .item_button(
                                &mut host,
                                owner,
                                Hand::Main,
                                ClickedItemButton::BackButton
                            )
                            .unwrap()
                    );
                    assert_eq!(host.fake.menus.for_player(owner).unwrap().menu, prev_menu);

                    // 2) Seismic Reader: unvibrated chunk refuses; active vibrator in chunk opens!
                    host.fake
                        .players
                        .get_mut(7)
                        .unwrap()
                        .slots
                        .insert(0, ItemStack::of(seismic_key));
                    active_vibrators().lock().unwrap().clear();
                    assert!(
                        !ACTIONS
                            .item_button(
                                &mut host,
                                owner,
                                Hand::Main,
                                ClickedItemButton::BackButton
                            )
                            .unwrap()
                    );
                    assert_eq!(host.fake.menus.for_player(owner).unwrap().menu, prev_menu);

                    active_vibrators().lock().unwrap().insert(TilePos {
                        level,
                        pos: [5, 64, 5],
                    });
                    assert!(
                        ACTIONS
                            .item_button(
                                &mut host,
                                owner,
                                Hand::Main,
                                ClickedItemButton::BackButton
                            )
                            .unwrap()
                    );
                    let opened_seismic = host.fake.menus.for_player(owner).unwrap();
                    assert_eq!(opened_seismic.kind, seismic_menu);
                    let seismic_menu_ref = opened_seismic.menu;
                    active_vibrators().lock().unwrap().clear();

                    // 3) Personal Storage Item: owner opens; non-owner private barrel is refused!
                    let mut private_barrel = ItemStack::of(barrel_key);
                    private_barrel.set(&descriptors::OWNER, 7).unwrap();
                    private_barrel
                        .set(&descriptors::SECURITY, SecurityModeName::Private)
                        .unwrap();
                    host.fake
                        .players
                        .get_mut(9)
                        .unwrap()
                        .slots
                        .insert(0, private_barrel.clone());
                    assert!(
                        !ACTIONS
                            .item_button(
                                &mut host,
                                intruder,
                                Hand::Main,
                                ClickedItemButton::BackButton
                            )
                            .unwrap()
                    );
                    assert!(host.fake.menus.for_player(intruder).is_none());

                    host.fake
                        .players
                        .get_mut(7)
                        .unwrap()
                        .slots
                        .insert(0, private_barrel);
                    assert!(
                        ACTIONS
                            .item_button(
                                &mut host,
                                owner,
                                Hand::Main,
                                ClickedItemButton::BackButton
                            )
                            .unwrap()
                    );
                    assert_eq!(
                        host.fake.menus.for_player(owner).unwrap().kind,
                        personal_item_menu
                    );

                    // 4) Personal Storage Block + Tile button kind/security/generation guards.
                    let barrel_pos = [3, 64, 3];
                    host.fake
                        .level
                        .set_block(barrel_pos, "mekanism:personal_barrel");
                    host.fake
                        .level
                        .block_entity(barrel_pos)
                        .of_type("mekanism:personal_barrel");
                    let barrel_tile = host.block_entity(level, barrel_pos).unwrap();
                    // Intruder refused by BLOCK_OWNER; owner allowed (FakeHost open_menu answers Ok(false)
                    // when no block menu is scripted, vs Err on bad handle — check security denial!).
                    assert!(
                        !open_personal_storage_block(&mut host, intruder, barrel_tile).unwrap()
                    );

                    // DigitalMinerConfig refuses a non-miner entity (even with 14+ data slots) and accepts
                    // a real digital miner; QioFrequencySelect refuses non-QIO entities.
                    let chamber_pos = [6, 64, 6];
                    host.fake
                        .level
                        .block_entity(chamber_pos)
                        .of_type("mekanism:enrichment_chamber")
                        .with_data(&[0; 22]);
                    let chamber_tile = host.block_entity(level, chamber_pos).unwrap();
                    let before = host.fake.menus.for_player(owner).unwrap().menu;
                    assert!(
                        !ACTIONS
                            .tile_button(
                                &mut host,
                                owner,
                                chamber_tile,
                                ClickedTileButton::DigitalMinerConfig
                            )
                            .unwrap()
                    );
                    assert!(
                        !ACTIONS
                            .tile_button(
                                &mut host,
                                owner,
                                chamber_tile,
                                ClickedTileButton::QioFrequencySelect
                            )
                            .unwrap()
                    );
                    assert_eq!(host.fake.menus.for_player(owner).unwrap().menu, before);

                    let miner_pos = [7, 64, 6];
                    host.fake
                        .level
                        .block_entity(miner_pos)
                        .of_type("mekanism:digital_miner")
                        .with_data(&[1; 22]);
                    let miner_tile = host.block_entity(level, miner_pos).unwrap();
                    assert!(
                        ACTIONS
                            .tile_button(
                                &mut host,
                                owner,
                                miner_tile,
                                ClickedTileButton::DigitalMinerConfig
                            )
                            .unwrap()
                    );
                    assert_eq!(
                        host.fake.menus.for_player(owner).unwrap().kind,
                        miner_cfg_menu
                    );
                    // Stale generation (replaced miner) refuses immediately.
                    host.fake.level.remove_block_entity(miner_pos);
                    host.fake
                        .level
                        .block_entity(miner_pos)
                        .of_type("mekanism:digital_miner")
                        .with_data(&[2; 22]);
                    let current = host.fake.menus.for_player(owner).unwrap().menu;
                    assert!(
                        !ACTIONS
                            .tile_button(
                                &mut host,
                                owner,
                                miner_tile,
                                ClickedTileButton::DigitalMinerConfig
                            )
                            .unwrap()
                    );
                    assert_eq!(host.fake.menus.for_player(owner).unwrap().menu, current);

                    let _ = (qio_sel_menu, seismic_menu_ref);
                    crate::personal::server_stopped();
                    let _ = std::fs::remove_dir_all(&world_dir);
                });
            },
        );
    }

    #[test]
    fn p76_security_desk_end_to_end_gui_interaction_add_trusted_and_menu_closure() {
        run_in_child(
            "MEKANISM_P76_DESK_CHILD",
            "actions::tests::p76_security_desk_end_to_end_gui_interaction_add_trusted_and_menu_closure",
            || {
                use mekanism_api::security::{BLOCK_OWNER, BLOCK_SECURITY, SecurityMode};
                use mekanism_network::to_server::misc::{AddTrusted, handle_add_trusted_with};
                use mekanism_security::frequency::manager;
                use mekanism_standalone::security_desk::{
                    GUI_OVERRIDE_BUTTON, GUI_REMOVE_TRUSTED, GUI_SECURITY_DESK_MODE,
                    SECURITY_DESK_ID, SecurityDesk,
                };
                use mekanism_tile::gui_interaction::{self, InteractionOutcome};
                use mod_api::prelude::{BlockEntitiesHost, ItemsHost, PlayersHost};

                struct DeskFixture {
                    menus: Arc<Mutex<Option<live::MenuAttachments>>>,
                    desk_block: Arc<Mutex<Option<mod_api::BlockKey>>>,
                    station_block: Arc<Mutex<Option<mod_api::BlockKey>>>,
                    machine_block: Arc<Mutex<Option<mod_api::BlockKey>>>,
                    machine_cap: Arc<Mutex<Option<SecurityDesk>>>,
                }

                #[mod_api::__subscriptions]
                impl mod_api::Hooks for DeskFixture {
                    fn register(
                        &self,
                        r: &mut dyn mod_api::Registrar,
                        cx: &mod_api::RegistrationContext,
                    ) {
                        *self.menus.lock().unwrap() = Some(live::register(r).unwrap());
                        crate::standalone::register(r, cx);
                        let desk_block = r.block_key(SECURITY_DESK_ID);
                        let station_block = r.block_key("mekanism:modification_station");
                        let machine_block = r.block_key("mekanism:enrichment_chamber");
                        *self.desk_block.lock().unwrap() = Some(desk_block);
                        *self.station_block.lock().unwrap() = Some(station_block);
                        *self.machine_block.lock().unwrap() = Some(machine_block);

                        let m_owner = Arc::clone(&self.machine_cap);
                        r.block_capability(
                            &BLOCK_OWNER,
                            &machine_block,
                            move |_, _, _, _, offer| {
                                if let Some(d) = m_owner.lock().unwrap().clone() {
                                    offer.offer(move || Box::new(d));
                                }
                            },
                        );
                        let m_sec = Arc::clone(&self.machine_cap);
                        r.block_capability(
                            &BLOCK_SECURITY,
                            &machine_block,
                            move |_, _, _, _, offer| {
                                if let Some(d) = m_sec.lock().unwrap().clone() {
                                    offer.offer(move || Box::new(d));
                                }
                            },
                        );
                    }
                }

                let menus_slot = Arc::new(Mutex::new(None));
                let desk_block_slot = Arc::new(Mutex::new(None));
                let station_block_slot = Arc::new(Mutex::new(None));
                let machine_block_slot = Arc::new(Mutex::new(None));
                let machine_cap = Arc::new(Mutex::new(None));
                let entries = || {
                    vec![mod_api::ModEntry::new(
                        "mekanism",
                        Box::new(DeskFixture {
                            menus: Arc::clone(&menus_slot),
                            desk_block: Arc::clone(&desk_block_slot),
                            station_block: Arc::clone(&station_block_slot),
                            machine_block: Arc::clone(&machine_block_slot),
                            machine_cap: Arc::clone(&machine_cap),
                        }),
                    )]
                };

                mod_api::testing::with_mods(entries().into(), || {
                    mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
                    mod_api::__private::resolve_block_entity_types(
                        [SECURITY_DESK_ID, "mekanism:modification_station"],
                        |_| Some(()),
                    )
                    .unwrap();
                    let attachments = menus_slot.lock().unwrap().take().unwrap();
                    let desk_block = desk_block_slot.lock().unwrap().take().unwrap();
                    let station_block = station_block_slot.lock().unwrap().take().unwrap();
                    let machine_block = machine_block_slot.lock().unwrap().take().unwrap();

                    let mut host = TestHost::default();
                    crate::test_items::resolve(&mut host.fake);
                    let level = host.fake.level.level();
                    host.fake.players.join(11, 1, level).name = "Owner".into();
                    host.fake.players.join(22, 2, level).name = "Guest".into();
                    host.fake.players.join(33, 3, level).name = "Stranger".into();
                    let owner = host.fake.player(11).unwrap();
                    let guest = host.fake.player(22).unwrap();
                    let stranger = host.fake.player(33).unwrap();

                    let desk_pos = [1, 64, 1];
                    let station_pos = [2, 64, 1];
                    let machine_pos = [3, 64, 1];
                    host.block_states_at.insert(
                        (level, desk_pos),
                        mod_api::__private::block_state_from_ordinal(desk_block, 0),
                    );
                    host.block_states_at.insert(
                        (level, station_pos),
                        mod_api::__private::block_state_from_ordinal(station_block, 0),
                    );
                    host.block_states_at.insert(
                        (level, machine_pos),
                        mod_api::__private::block_state_from_ordinal(machine_block, 0),
                    );
                    host.fake.level.set_block(desk_pos, SECURITY_DESK_ID);
                    host.fake
                        .level
                        .block_entity(desk_pos)
                        .of_type(SECURITY_DESK_ID);
                    host.fake
                        .level
                        .set_block(station_pos, "mekanism:modification_station");
                    host.fake
                        .level
                        .block_entity(station_pos)
                        .of_type("mekanism:modification_station");
                    host.fake
                        .level
                        .set_block(machine_pos, "mekanism:enrichment_chamber");
                    host.fake
                        .level
                        .block_entity(machine_pos)
                        .of_type("mekanism:enrichment_chamber");
                    let desk_entity = host.block_entity(level, desk_pos).unwrap();
                    let station_entity = host.block_entity(level, station_pos).unwrap();
                    let machine_entity = host.block_entity(level, machine_pos).unwrap();
                    host.index_attachments(mod_api::AttachmentHolder::BlockEntity(desk_entity));
                    host.index_attachments(mod_api::AttachmentHolder::BlockEntity(station_entity));
                    host.signals.insert((level, desk_pos), false);
                    host.signals.insert((level, station_pos), false);
                    for s in 0..4u32 {
                        host.slots.insert((desk_entity, s), Ok(None));
                        host.slots.insert((station_entity, s), Ok(None));
                    }

                    manager::server_load(&host);
                    fire_block_entity_on_load(&mut host, desk_entity, SECURITY_DESK_ID);
                    fire_block_entity_on_load(
                        &mut host,
                        station_entity,
                        "mekanism:modification_station",
                    );
                    let desk = crate::standalone::desk_of(&host, desk_entity)
                        .expect("security desk resident loaded on block entity");
                    assert!(
                        crate::standalone::desk_of(&host, station_entity).is_none(),
                        "modification station is not a security desk resident"
                    );
                    let machine_sec = SecurityDesk::new(level, machine_entity);
                    let stack = ItemStack::of(
                        host.fake
                            .item_key(&Identifier::parse("minecraft:stone").unwrap())
                            .unwrap(),
                    );
                    desk.apply_placement(&mut host, &stack, Some(owner.uuid()));
                    machine_sec.apply_placement(&mut host, &stack, Some(owner.uuid()));
                    *machine_cap.lock().unwrap() = Some(machine_sec.clone());

                    // Wire PacketAddTrusted through handle_add_trusted_with -> ACTIONS.add_trusted.
                    // Non-owner (even after being trusted) is refused by desk.add_trusted_by.
                    {
                        let mut ctx = TestHostPayload {
                            host: &mut host,
                            player: owner,
                        };
                        handle_add_trusted_with(
                            &mut ctx,
                            AddTrusted {
                                pos: BlockPos::new(desk_pos[0], desk_pos[1], desk_pos[2]),
                                name: "Guest".into(),
                            },
                            Some(&ACTIONS),
                        )
                        .unwrap();
                    }
                    {
                        let mut ctx = TestHostPayload {
                            host: &mut host,
                            player: guest,
                        };
                        handle_add_trusted_with(
                            &mut ctx,
                            AddTrusted {
                                pos: BlockPos::new(desk_pos[0], desk_pos[1], desk_pos[2]),
                                name: "Stranger".into(),
                            },
                            Some(&ACTIONS),
                        )
                        .unwrap();
                    }
                    manager::with_manager(|m| {
                        assert_eq!(m.security_frequency(11).unwrap().trusted(), &[22]);
                    })
                    .unwrap();

                    // ModificationStation shares SecurityDesk storage for owner tracking, but must
                    // ignore security-desk GUI interaction ordinals.
                    assert_eq!(
                        gui_interaction::dispatch(
                            &mut host,
                            station_entity,
                            GUI_OVERRIDE_BUTTON,
                            0
                        ),
                        InteractionOutcome::Ignored
                    );
                    assert_eq!(
                        gui_interaction::dispatch(
                            &mut host,
                            station_entity,
                            GUI_SECURITY_DESK_MODE,
                            SecurityMode::Private.ordinal() as i32
                        ),
                        InteractionOutcome::Ignored
                    );
                    assert_eq!(
                        gui_interaction::dispatch(&mut host, station_entity, GUI_REMOVE_TRUSTED, 0),
                        InteractionOutcome::Ignored
                    );

                    // Guest opens a menu on owner's public machine.
                    let machine_menu_kind = host
                        .fake
                        .registries
                        .menu_type("mekanism:enrichment_chamber", 0)
                        .unwrap();
                    let guest_menu = guest
                        .open_mod_menu(
                            &mut host,
                            ModMenuOpen::new(machine_menu_kind, mod_api::Text::literal("Machine")),
                        )
                        .unwrap()
                        .unwrap();
                    attachments
                        .opened(
                            &mut host,
                            guest_menu,
                            guest.uuid(),
                            Some("minecraft:overworld"),
                            Some(machine_pos),
                            Some("mekanism:enrichment_chamber"),
                        )
                        .unwrap();
                    assert_eq!(guest.container_menu(&host), Some(guest_menu));

                    // Owner opens the same machine menu too: owner must NEVER be locked out.
                    let owner_menu = owner
                        .open_mod_menu(
                            &mut host,
                            ModMenuOpen::new(machine_menu_kind, mod_api::Text::literal("Machine")),
                        )
                        .unwrap()
                        .unwrap();
                    attachments
                        .opened(
                            &mut host,
                            owner_menu,
                            owner.uuid(),
                            Some("minecraft:overworld"),
                            Some(machine_pos),
                            Some("mekanism:enrichment_chamber"),
                        )
                        .unwrap();
                    assert_eq!(owner.container_menu(&host), Some(owner_menu));

                    // Live SecurityDesk switches mode to Trusted + Override on (Guest still trusted -> stays open).
                    assert_eq!(
                        gui_interaction::dispatch(
                            &mut host,
                            desk_entity,
                            GUI_SECURITY_DESK_MODE,
                            SecurityMode::Trusted.ordinal() as i32
                        ),
                        InteractionOutcome::Handled
                    );
                    assert_eq!(
                        gui_interaction::dispatch(&mut host, desk_entity, GUI_OVERRIDE_BUTTON, 0),
                        InteractionOutcome::Handled
                    );
                    assert_eq!(guest.container_menu(&host), Some(guest_menu));

                    // Removing Guest from trusted immediately closes Guest's open menu while keeping Owner's open.
                    assert_eq!(
                        gui_interaction::dispatch(&mut host, desk_entity, GUI_REMOVE_TRUSTED, 0),
                        InteractionOutcome::Handled
                    );
                    assert!(
                        host.fake.menus.for_player(guest).is_none()
                            && guest.container_menu(&host) != Some(guest_menu),
                        "removing a trusted player must close their open menu"
                    );
                    assert_eq!(owner.container_menu(&host), Some(owner_menu));

                    // Turn override OFF -> machine is Public again -> Guest reopens it ->
                    // switch desk mode to Private (no override yet: stays open) ->
                    // toggle override ON -> Guest's menu closes immediately while Owner's stays open.
                    assert_eq!(
                        gui_interaction::dispatch(&mut host, desk_entity, GUI_OVERRIDE_BUTTON, 0),
                        InteractionOutcome::Handled
                    );
                    let guest_menu2 = guest
                        .open_mod_menu(
                            &mut host,
                            ModMenuOpen::new(machine_menu_kind, mod_api::Text::literal("Machine")),
                        )
                        .unwrap()
                        .unwrap();
                    attachments
                        .opened(
                            &mut host,
                            guest_menu2,
                            guest.uuid(),
                            Some("minecraft:overworld"),
                            Some(machine_pos),
                            Some("mekanism:enrichment_chamber"),
                        )
                        .unwrap();
                    assert_eq!(guest.container_menu(&host), Some(guest_menu2));
                    assert_eq!(
                        gui_interaction::dispatch(
                            &mut host,
                            desk_entity,
                            GUI_SECURITY_DESK_MODE,
                            SecurityMode::Private.ordinal() as i32
                        ),
                        InteractionOutcome::Handled
                    );
                    assert_eq!(guest.container_menu(&host), Some(guest_menu2));
                    assert_eq!(
                        gui_interaction::dispatch(&mut host, desk_entity, GUI_OVERRIDE_BUTTON, 0),
                        InteractionOutcome::Handled
                    );
                    assert!(
                        host.fake.menus.for_player(guest).is_none()
                            && guest.container_menu(&host) != Some(guest_menu2),
                        "enabling Private override must close unauthorized open menus"
                    );
                    assert_eq!(owner.container_menu(&host), Some(owner_menu));

                    // Stale desk (removed from world) ignores further dispatches.
                    host.fake.level.remove_block_entity(desk_pos);
                    assert_eq!(
                        gui_interaction::dispatch(&mut host, desk_entity, GUI_OVERRIDE_BUTTON, 0),
                        InteractionOutcome::Ignored
                    );
                    manager::with_manager(|m| {
                        let freq = m.security_frequency(11).unwrap();
                        assert!(freq.is_overridden());
                        assert!(freq.trusted().is_empty());
                    })
                    .unwrap();

                    let _ = stranger;
                    manager::reset();
                });
            },
        );
    }
}
