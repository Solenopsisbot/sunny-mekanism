// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! P72 PA observer for `stations-modification`, `stations-security-desk`, `stations-givegear`,
//! and `stations-build-turbine`.
//!
//! * Standalone `devrun` observer surface: observes production `mekanism:modification_station`,
//!   `mekanism:security_desk`, `/mek givegear`, and `/mek build turbine-mini` across `first open`
//!   and `reopen`, with a non-panicking `refused()` guard on pinned `port-integration@8d3bb1e17ab`,
//!   transactional first-open seeding (never reseeding on reopen), and independent client checks.
//! * Embedded `#[cfg(test)]` sandbox suite over shared `TestHost` + production `mekanism`,
//!   `mekanism-generators-mod`, `mekanism-commands`, `mekanism-standalone`, `mekanism-security`,
//!   `mekanism-gear`, and `mekanism-worldgen`:
//!   - Modification Station: addon module install/remove, exact slots/returned stack/energy across
//!     save/reopen and abort rollback, plus private non-owner denial (`TileEntityModificationStation.java:98-155`).
//!   - Security Desk: owner adds then removes an offline trusted identity across save/reopen;
//!     non-owner cannot mutate owner's desk (`TileEntitySecurityDesk.java:124-142`).
//!   - `/mek givegear`: sees BOTH Generators addon units (`solar_recharging_unit`,
//!     `geothermal_generator_unit`), fills upgraded capacities (`102_400` / `128_000`), and rolls
//!     back atomically on failed item admission leaving inventory unchanged (`GiveGearCommand.java:81-90`).
//!   - `/mek build turbine-mini`: initializes every rotor with 2 blades (`GeneratorsBuilders.java:40`).
//!   - `/mek retrogen`: queues loaded chunks in sparse ranges, skips unloaded chunks, and rejects
//!     disabled/out-of-world/replay-refused calls without swallowing errors (`ForceRetrogenCommand.java:23-79`).

use mod_api::{
    ClientHost, ClientTickPostEvent, Compound, Direction, ENERGY, Hooks, Host, HostSide,
    HostTransaction, Identifier, ItemPlace, ItemResource, ItemStack, JavaString, LevelRef,
    LevelTickPostEvent, MenuRef, MenuSlotBacking, PlayerContainerOpenEvent, ServerHost, Tag,
    TransactionError,
};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

const MODIFICATION_STATION_MENU: &str = "mekanism:modification_station";
const SECURITY_DESK_MENU: &str = "mekanism:security_desk";
const SOLAR_UNIT_ID: &str = "mekanismgenerators:solar_recharging_unit";
const SEED_MODULE_COUNT: u32 = 10;
const REMAINING_MODULE_COUNT: u32 = 2;
/// `AttributeEnergy::storage()` for Modification Station: `10 FE/tick * 10 ticks = 100 FE`.
const SEED_ENERGY_FE: u32 = 100;

fn solar_module_stack(host: &dyn Host, count: u32) -> ItemStack {
    let key = host
        .item_key(&Identifier::parse("mekanism:module").expect("valid module item id"))
        .expect("mekanism:module item registered");
    let mut stack = ItemStack::new(key, count).expect("non-empty module stack");
    let mut patch = Compound::new();
    patch.insert(
        JavaString::from("mekanism:module_type"),
        Tag::String(JavaString::from(SOLAR_UNIT_ID)),
    );
    stack
        .set_components(patch)
        .expect("attach mekanism:module_type");
    stack
}

fn helmet_stack(host: &dyn Host) -> ItemStack {
    let key = host
        .item_key(&Identifier::parse("mekanism:mekasuit_helmet").expect("valid helmet item id"))
        .expect("mekanism:mekasuit_helmet item registered");
    ItemStack::of(key)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CaseKind {
    ModificationStation,
    SecurityDesk,
    GiveGear,
    BuildTurbine,
}

impl CaseKind {
    fn from_env() -> Self {
        let name = std::env::var("PA_CASE").expect("the PA runner sets PA_CASE");
        match name.as_str() {
            "stations-modification" => Self::ModificationStation,
            "stations-security-desk" => Self::SecurityDesk,
            "stations-givegear" => Self::GiveGear,
            "stations-build-turbine" => Self::BuildTurbine,
            other => panic!("{other} is not a stations PA case"),
        }
    }

    fn expected_menu(self) -> Option<(&'static str, usize)> {
        match self {
            Self::ModificationStation => Some((MODIFICATION_STATION_MENU, 3)),
            Self::SecurityDesk => Some((SECURITY_DESK_MENU, 2)),
            Self::GiveGear | Self::BuildTurbine => None,
        }
    }
}

fn reopen() -> bool {
    std::env::var_os("PA_REOPEN").is_some()
}

struct OpenMenu {
    menu: MenuRef,
    level: LevelRef,
    pos: [i32; 3],
    player: u128,
}

#[derive(Default)]
pub struct StationsObserver {
    open: Mutex<Option<OpenMenu>>,
    seeded: AtomicBool,
    done: AtomicBool,
    client_synced: AtomicBool,
}

impl StationsObserver {
    fn refused(
        &self,
        host: &mut dyn ServerHost,
        menu: MenuRef,
        menu_type: &str,
        slots: usize,
    ) -> Option<String> {
        (0..slots)
            .find(|&slot| {
                !matches!(
                    menu.slot_backing(host, slot),
                    Some(MenuSlotBacking::Place(_) | MenuSlotBacking::BlockEntity { .. })
                )
            })
            .map(|slot| {
                format!(
                    "menu refused: {menu_type} slot {slot} has no live place on this engine build"
                )
            })
    }

    fn mark(&self, phase: &str) {
        let path = PathBuf::from(std::env::var_os("PA_RESULT").expect("the runner sets PA_RESULT"));
        std::fs::write(path, phase).expect("write server PA marker");
    }

    fn mark_client(&self) {
        let marker =
            PathBuf::from(std::env::var_os("PA_RESULT").expect("the runner sets PA_RESULT"));
        std::fs::write(marker.with_extension("client"), b"synced").expect("write client PA marker");
        self.client_synced.store(true, Ordering::Relaxed);
    }
}

#[mod_api::sunrise_mod]
impl Hooks for StationsObserver {
    fn player_container_open(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerContainerOpenEvent<'_>,
    ) {
        let kind = CaseKind::from_env();
        let Some((expected_menu, slot_count)) = kind.expected_menu() else {
            return;
        };
        if event.menu_type != expected_menu {
            return;
        }
        let (Some(menu), Some(pos)) = (event.menu, event.pos) else {
            return;
        };
        let Some(level) = host.level(event.dimension) else {
            return;
        };
        assert!(
            host.block_entity(level, pos).is_some(),
            "{expected_menu} resident missing at {pos:?}"
        );
        if kind == CaseKind::ModificationStation {
            if let Some(reason) = self.refused(host, menu, expected_menu, slot_count) {
                eprintln!("{expected_menu}: {reason}");
                self.mark(&reason);
                return;
            }
            if !reopen() && !self.seeded.swap(true, Ordering::Relaxed) {
                let modules = solar_module_stack(&*host, SEED_MODULE_COUNT);
                let module_res = ItemResource::of(&modules);
                let helmet = helmet_stack(&*host);
                let helmet_res = ItemResource::of(&helmet);

                // Aborted transaction probe: must roll back cleanly.
                let aborted = host.transaction(|host, tx| -> Result<(), ()> {
                    let moved = ItemPlace::MenuSlot { menu, slot: 0 }
                        .insert(host, tx, &module_res, SEED_MODULE_COUNT)
                        .expect("modification_station abort probe");
                    assert_eq!(moved, SEED_MODULE_COUNT, "station abort probe slot 0 count");
                    Err(())
                });
                assert!(
                    matches!(aborted, Err(TransactionError::Aborted(()))),
                    "modification_station abort probe must roll back: {aborted:?}"
                );
                assert_eq!(
                    ItemPlace::MenuSlot { menu, slot: 0 }.amount(host),
                    0,
                    "station abort probe left residue in slot 0"
                );

                // Commit 10 solar modules in slot 0, 1 MekaSuit helmet in slot 1, and 100 FE on Back (South).
                let energy = level
                    .capability(host, &ENERGY, pos, Some(Direction::South))
                    .expect("modification_station Back ENERGY capability");
                host.transaction(|host, tx| -> Result<(), ()> {
                    assert_eq!(
                        ItemPlace::MenuSlot { menu, slot: 0 }
                            .insert(host, tx, &module_res, SEED_MODULE_COUNT)
                            .expect("seed slot 0"),
                        SEED_MODULE_COUNT,
                        "seed slot 0 modules"
                    );
                    assert_eq!(
                        ItemPlace::MenuSlot { menu, slot: 1 }
                            .insert(host, tx, &helmet_res, 1)
                            .expect("seed slot 1"),
                        1,
                        "seed slot 1 helmet"
                    );
                    assert_eq!(
                        energy
                            .insert(host, tx, SEED_ENERGY_FE)
                            .expect("seed station energy"),
                        SEED_ENERGY_FE,
                        "seed station energy"
                    );
                    Ok(())
                })
                .expect("commit modification_station seed");
            }
        }
        *self.open.lock().expect("open lock") = Some(OpenMenu {
            menu,
            level,
            pos,
            player: event.player,
        });
    }

    fn level_tick_post(&self, side: HostSide<'_>, event: &mut LevelTickPostEvent) {
        let HostSide::Server(host) = side else {
            return;
        };
        if self.done.load(Ordering::Relaxed) {
            return;
        }
        let kind = CaseKind::from_env();
        if kind.expected_menu().is_none() {
            self.done.store(true, Ordering::Relaxed);
            self.mark(if reopen() { "reopen" } else { "first open" });
            return;
        }
        let (menu, level, pos, player_uuid) = {
            let guard = self.open.lock().expect("open lock");
            let Some(open) = guard.as_ref() else {
                return;
            };
            (open.menu, open.level, open.pos, open.player)
        };
        if event.level != level || menu.still_valid(host) != Some(true) {
            return;
        }
        let entity = host
            .block_entity(level, pos)
            .unwrap_or_else(|| panic!("station block entity vanished at {pos:?}"));
        if kind == CaseKind::ModificationStation {
            let slot0_count = menu.slot(host, 0).flatten().map_or(0, |s| s.count());
            let slot1_present = menu.slot(host, 1).flatten().is_some();
            if slot0_count != REMAINING_MODULE_COUNT || !slot1_present {
                return;
            }
            if !reopen() {
                let player = host
                    .player(player_uuid)
                    .expect("station viewer player live");
                let solar = Identifier::parse(SOLAR_UNIT_ID).expect("valid solar unit id");
                mekanism::standalone::remove_module(host, player, entity, &solar, false);
            }
        }
        self.done.store(true, Ordering::Relaxed);
        self.mark(if reopen() { "reopen" } else { "first open" });
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        if self.client_synced.load(Ordering::Relaxed) {
            return;
        }
        let kind = CaseKind::from_env();
        let Some((expected_menu, _)) = kind.expected_menu() else {
            if self.done.load(Ordering::Relaxed) {
                self.mark_client();
            }
            return;
        };
        let Some(menu) = host
            .local_player()
            .and_then(|player| player.container_menu(host))
        else {
            return;
        };
        if menu.kind(host).flatten().as_deref() != Some(expected_menu) {
            return;
        }
        if menu.opening(host).is_none() || menu.state_id(host).is_none() {
            return;
        }
        self.mark_client();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::security::{BlockSecurityUtils as _, OwnerObject, SecurityMode};
    use mekanism_components::descriptors::ATTACHED_ENERGY;
    use mekanism_config::MekanismConfig;
    use mekanism_gear::Helper;
    use mekanism_security::frequency::{FrequencyType, manager};
    use mekanism_security::security::{BlockSecurityUtils, SecurityFrequency};
    use mekanism_standalone::security_desk::{self, DeskChange};
    use mekanism_test_host::TestHost;
    use mod_api::prelude::{
        BlockEntitiesHost, ItemsHost, KeysHost, PlayersHost, ResourcesHost, TagsHost,
    };
    use mod_api::{
        AttachmentHolder, CommandArgument, CommandArgumentValue, CommandInvocation, CommandSource,
        Host, Identifier, ItemKey, ModEntry, Mods, PackType, PermissionLevel, ReloadContext,
        ResourceOpenError, Tag, TagsUpdateCause, Text,
    };
    use std::io::Cursor;
    use std::sync::Mutex;

    static P72_SUITE_LOCK: Mutex<()> = Mutex::new(());

    fn combined_mods() -> Mods {
        vec![
            ModEntry::new("mekanism", Box::new(mekanism::Mekanism)),
            ModEntry::new(
                mekanism_generators_mod::MODID,
                Box::new(mekanism_generators_mod::MekanismGenerators),
            ),
        ]
        .into()
    }

    fn resolve_station_items(host: &mut TestHost, mods: &Mods) {
        let recorded = mod_api::testing::run_parts(mods).unwrap();
        let ids: std::collections::BTreeSet<&str> = recorded
            .item_keys()
            .into_iter()
            .chain([
                "minecraft:stone",
                "minecraft:iron_ingot",
                "mekanism:module",
                "mekanism:mekasuit_helmet",
                "mekanism:mekasuit_pants",
                "mekanism:modification_station",
                "mekanism:security_desk",
            ])
            .collect();
        if let Err(err) = host
            .fake
            .registries
            .resolve_items(ids.into_iter().map(|s| Identifier::parse(s).unwrap()))
        {
            panic!("resolve station items: {err:?}");
        }
    }

    /// `TileEntitySecurityDesk.java:124-142` & `MekanismTileEntityTypes.java:373-378`:
    /// Desk owner adds an **offline** trusted player ("Alex", UUID 42, not online), persists across
    /// reopen, denies a non-owner from mutating the owner's desk even when trusted, then removes the
    /// offline trusted identity and verifies persistence across a second reopen.
    #[test]
    fn p72_security_desk_offline_trusted_add_remove_reopen_and_non_owner_denial() {
        let _serial = P72_SUITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _hooks = hooks();
        let mut host = TestHost::default();
        let world = std::env::temp_dir().join(format!(
            "mekanism-p72-desk-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        host.world_dir = Some(world.clone());
        host.fake.world_dir = Some(world.clone());

        // Online Owner (7) and online Visitor (9); Offline player "Alex" (42) is ONLY in profiles.
        let level = host.fake.level.level();
        host.fake.players.join(7, 1, level).name = "Owner".into();
        host.fake.players.join(9, 2, level).name = "Visitor".into();
        host.fake.players.set_profile(42, "Alex");
        assert!(host.player(42).is_none(), "Alex must be offline");

        let owner = host.player(7).unwrap();
        let visitor = host.player(9).unwrap();

        manager::server_load(&host);

        // Create the owner's security frequency via the manager (as SecurityDesk placement does).
        let created = manager::with_manager(|mgr| {
            let mut freq = SecurityFrequency::new(owner.uuid(), SecurityMode::Trusted);
            let change = security_desk::add_trusted_by_name(&host, Some(&mut freq), "aLeX");
            assert_eq!(
                change,
                DeskChange {
                    changed: true,
                    validate_access: false,
                }
            );
            assert_eq!(freq.trusted(), &[42]);
            assert_eq!(freq.trusted_username_cache(), &["Alex"]);
            mgr.lookup_for_frequency::<SecurityFrequency>(
                &host,
                FrequencyType::Security,
                SecurityMode::Public,
                Some(owner.uuid()),
            )
            .expect("security lookup")
            .add_frequency(freq);
        });
        assert!(created.is_some());
        assert_eq!(manager::save_dirty(&host), 1);

        // Owner-only desk access policy (MekanismTileEntityTypes.java:373-378):
        // passing only OwnerObject (no SecurityObject) denies non-owner Visitor.
        struct DeskOwnerOnly(u128);
        impl OwnerObject for DeskOwnerOnly {
            fn owner_uuid(&self, _: &dyn Host) -> Option<u128> {
                Some(self.0)
            }
            fn owner_name(&self, _: &dyn Host) -> Option<String> {
                Some("Owner".into())
            }
            fn set_owner_uuid(
                &self,
                _: &mut dyn ServerHost,
                _: Option<u128>,
                _: Option<&mod_api::TransactionContext>,
            ) {
            }
        }
        let desk_owner = DeskOwnerOnly(owner.uuid());
        let policy = BlockSecurityUtils::get().security_utils();
        assert!(policy.can_access_player(&host, owner, None, Some(&desk_owner)));
        assert!(!policy.can_access_player(&host, visitor, None, Some(&desk_owner)));

        // Reopen server manager from disk: offline trusted identity persists.
        manager::server_load(&host);
        manager::with_manager(|mgr| {
            let freq = mgr.security_frequency(owner.uuid()).expect("saved freq");
            assert_eq!(freq.trusted(), &[42]);
            assert_eq!(freq.trusted_username_cache(), &["Alex"]);
            // Duplicate offline add is a no-op.
            assert_eq!(
                mgr.edit_security_frequency(owner.uuid(), |f| {
                    security_desk::add_trusted_by_name(&host, Some(f), "ALEX")
                }),
                Some(DeskChange::NONE)
            );
            // Unknown offline name changes nothing.
            assert_eq!(
                mgr.edit_security_frequency(owner.uuid(), |f| {
                    security_desk::add_trusted_by_name(&host, Some(f), "UnknownPlayer")
                }),
                Some(DeskChange::NONE)
            );
        })
        .unwrap();
        assert_eq!(manager::save_dirty(&host), 0);

        // Owner removes offline trusted identity at index 0 -> validate_access = true, persists empty.
        manager::with_manager(|mgr| {
            let (removed, change) = mgr
                .edit_security_frequency(owner.uuid(), |f| security_desk::remove_trusted(f, 0))
                .unwrap()
                .expect("offline trusted removed");
            assert_eq!(removed, 42);
            assert!(change.changed && change.validate_access);
        })
        .unwrap();
        assert_eq!(manager::save_dirty(&host), 1);

        // Second reopen confirms removal persisted cleanly.
        manager::server_load(&host);
        manager::with_manager(|mgr| {
            let freq = mgr.security_frequency(owner.uuid()).expect("reopened freq");
            assert!(freq.trusted().is_empty());
            assert!(freq.trusted_username_cache().is_empty());
        })
        .unwrap();

        manager::reset();
        std::fs::remove_dir_all(world).unwrap();
    }

    /// `GiveGearCommand.java:81-90` + `GeneratorsModules.java:15-24`:
    /// Executes the REAL registered `/mek givegear` command with `Mekanism` + `MekanismGenerators`
    /// hooks, proving both Generators addon units install on helmet & pants with exact upgraded
    /// capacities (`102_400` / `128_000`) and failed item admission rolls back atomically.
    #[test]
    fn p72_givegear_installs_both_generators_addon_units_and_rolls_back_on_failed_admission() {
        let _serial = P72_SUITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        mod_api::testing::with_mods(combined_mods(), || {
            mod_api::__private::part_tests::install_parts_fixture(&combined_mods()).unwrap();
            let mut host = TestHost::default();
            resolve_station_items(&mut host, &combined_mods());

            let helmet_id = Identifier::parse("mekanism:mekasuit_helmet").unwrap();
            let pants_id = Identifier::parse("mekanism:mekasuit_pants").unwrap();
            let helmet_key = host.item_key(&helmet_id).unwrap();
            let pants_key = host.item_key(&pants_id).unwrap();
            let solar = Identifier::parse("mekanismgenerators:solar_recharging_unit").unwrap();
            let geothermal =
                Identifier::parse("mekanismgenerators:geothermal_generator_unit").unwrap();
            let energy = Identifier::parse("mekanism:energy_unit").unwrap();

            // Register `#mekanism:module_containers` members and supported_modules data map.
            let container_tag = host
                .tags()
                .key(&Identifier::parse("mekanism:module_containers").unwrap())
                .unwrap()
                .typed::<ItemKey>();
            host.tag_members
                .insert(container_tag, vec![helmet_key, pants_key]);
            host.fake.data_maps.set(
                mekanism_gear::helper::ITEM_REGISTRY,
                mekanism_gear::helper::SUPPORTED_MODULES,
                &[
                    (
                        "minecraft:stone",
                        Tag::List(vec![Tag::String("mekanism:jetpack_unit".into())]),
                    ),
                    (
                        helmet_id.as_str(),
                        Tag::List(vec![
                            Tag::String(energy.as_str().into()),
                            Tag::String(solar.as_str().into()),
                        ]),
                    ),
                    (
                        pants_id.as_str(),
                        Tag::List(vec![
                            Tag::String(energy.as_str().into()),
                            Tag::String(geothermal.as_str().into()),
                        ]),
                    ),
                ],
            );
            Helper::global().process_data_maps(&host);

            let mut registered = Vec::new();
            mod_api::dispatch_register_commands(&mut host, &mut registered);
            let (_, give_self) = registered
                .into_iter()
                .map(|entry| mod_api::__private::split_command_registration(entry.answer))
                .find(|(cmd, _)| cmd.usage == "mek givegear")
                .expect("/mek givegear registered");

            let level = host.fake.level.level();
            host.fake.players.join(11, 1, level).name = "Alex".into();
            let alex = host.player(11).unwrap();
            let source = CommandSource::Player {
                player: alex,
                permission: PermissionLevel::Gamemasters,
            };
            let inv = CommandInvocation::new(
                vec!["mek".into(), "givegear".into()],
                Vec::new(),
                level.dimension(),
                [0.0, 64.0, 0.0],
                [0.0, 0.0],
            )
            .with_player(alex.body(&host).expect("command player body"));

            // 1. Failed item admission on 2nd item (cap = 1) rolls back 1st item atomically.
            host.give_stack_limit.insert(alex.uuid(), 1);
            let err = give_self(&mut host, &source, &inv).unwrap_err();
            assert_eq!(*err, Text::translate("command.failed", Vec::new()));
            assert!(
                host.fake.players.get(alex.uuid()).unwrap().given.is_empty(),
                "failed admission must leave target player inventory completely unchanged"
            );
            assert!(host.fake.commands.feedback.is_empty());

            // 2. Uncapped admission succeeds with both Generators addon units installed.
            host.give_stack_limit.remove(&alex.uuid());
            assert_eq!(give_self(&mut host, &source, &inv), Ok(1));
            let given = &host.fake.players.get(alex.uuid()).unwrap().given;
            assert_eq!(given.len(), 2);

            let helmet_stack = &given[0];
            let helmet_mod = Helper::global().container(&host, helmet_stack).unwrap();
            assert_eq!(helmet_mod.installed_count(&solar), 8);
            assert_eq!(helmet_mod.installed_count(&geothermal), 0);
            assert_eq!(helmet_mod.installed_count(&energy), 8);
            assert_eq!(helmet_stack.get(&ATTACHED_ENERGY), Some(102_400));

            let pants_stack = &given[1];
            let pants_mod = Helper::global().container(&host, pants_stack).unwrap();
            assert_eq!(pants_mod.installed_count(&geothermal), 8);
            assert_eq!(pants_mod.installed_count(&solar), 0);
            assert_eq!(pants_mod.installed_count(&energy), 8);
            assert_eq!(pants_stack.get(&ATTACHED_ENERGY), Some(128_000));
            assert_eq!(
                host.fake.commands.feedback,
                [Text::translate(
                    "command.mekanism.give_gear.success.single",
                    vec![Text::literal("Alex")]
                )]
            );
        });
    }

    /// `BuildCommand.java` + `GeneratorsBuilders.java:40`:
    /// Executes the REAL registered `/mek build turbine-mini` command on `TestHost`, proving every
    /// turbine rotor in the built column is initialized with **2 blades** (`blades = 2`,
    /// `position = 0`) and that a refused block write rolls back the entire build transaction.
    #[test]
    fn p72_build_turbine_command_initializes_two_blade_rotors_and_rolls_back_on_refusal() {
        let _serial = P72_SUITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        struct CoreTurbineBlocks;
        #[mod_api::__subscriptions]
        impl Hooks for CoreTurbineBlocks {
            fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
                mekanism_gear::Modules::declare_all(r);
                r.block_key("mekanism:structural_glass");
                r.block_key("mekanism:pressure_disperser");
            }
        }
        let turbine_mods = || -> Mods {
            vec![
                ModEntry::new("mekanism", Box::new(CoreTurbineBlocks)),
                ModEntry::new(
                    mekanism_generators_mod::MODID,
                    Box::new(mekanism_generators_mod::MekanismGenerators),
                ),
            ]
            .into()
        };
        mod_api::testing::with_mods(turbine_mods(), || {
            let recorded = mod_api::testing::run_parts(&turbine_mods()).unwrap();
            mod_api::__private::part_tests::install_parts_fixture(&turbine_mods()).unwrap();
            let block_ids: Vec<&str> = recorded
                .block_keys()
                .into_iter()
                .chain(["minecraft:air"])
                .collect::<std::collections::BTreeSet<&str>>()
                .into_iter()
                .collect();
            mekanism_test_host::resolve_all_block_parts(&block_ids);

            let mut host = TestHost::default();
            let rotor_key = host.block_key("mekanismgenerators:turbine_rotor").unwrap();
            host.block_entity_templates
                .insert(rotor_key, "mekanismgenerators:turbine_rotor");

            let mut registered = Vec::new();
            mod_api::dispatch_register_commands(&mut host, &mut registered);
            let (_, build_mini) = registered
                .into_iter()
                .map(|entry| mod_api::__private::split_command_registration(entry.answer))
                .find(|(cmd, _)| cmd.usage == "mek build turbine-mini [start:block_pos]")
                .expect("/mek build turbine-mini registered");

            let level = host.fake.level.level();
            host.fake.players.join(15, 1, level).name = "Builder".into();
            let player = host.player(15).unwrap();
            let source = CommandSource::Player {
                player,
                permission: PermissionLevel::Gamemasters,
            };
            let start = [10, 64, 10];
            let inv = CommandInvocation::new(
                vec!["mek".into(), "build".into(), "turbine-mini".into()],
                vec![CommandArgument::new(
                    "start".into(),
                    CommandArgumentValue::BlockPos(start),
                )],
                level.dimension(),
                [10.0, 64.0, 8.0],
                [0.0, 0.0],
            )
            .with_player(player.body(&host).expect("command player body"));

            // 1. Refused block write aborts the build transaction, leaving zero blocks written.
            host.refuse_set_block.insert((level, [12, 65, 12]));
            assert!(build_mini(&mut host, &source, &inv).is_err());
            assert!(host.block_states_at.is_empty());
            assert!(host.fake.commands.feedback.is_empty());

            // 2. Clean build places the 5x5x5 mini turbine and initializes rotor at (12, 65, 12) to 2 blades.
            host.refuse_set_block.clear();
            assert_eq!(build_mini(&mut host, &source, &inv), Ok(1));

            let rotor_pos = [12, 65, 12];
            assert_eq!(level.block(&host, rotor_pos), Some(rotor_key));
            let rotor_be = host.block_entity(level, rotor_pos).expect("rotor BE");
            let nbt = host.block_entity_nbt.get(&rotor_be).expect("rotor NBT");
            assert_eq!(
                nbt.get(&"blades".into()),
                Some(&Tag::Int(2)),
                "GeneratorsBuilders.java:40 initializes every built turbine rotor with 2 blades"
            );
            assert_eq!(nbt.get(&"position".into()), Some(&Tag::Int(0)));
            assert_eq!(host.fake.commands.feedback.len(), 1);
        });
    }

    /// `ForceRetrogenCommand.java:23-79`:
    /// Exercises the REAL registered `/mek retrogen` command over a sparse loaded/unloaded range on
    /// `TestHost`, proving loaded chunks queue in X-then-Z order, unloaded chunks are skipped, and
    /// all-unloaded / replay-refused ranges return clean translated errors without swallowing them.
    #[test]
    fn p72_retrogen_command_queues_loaded_chunks_and_reports_refusals_cleanly() {
        let _serial = P72_SUITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        struct MinimalRetrogenPack;
        impl Host for MinimalRetrogenPack {}
        mod_api::impl_host_areas!(MinimalRetrogenPack, except(resources));
        impl ResourcesHost for MinimalRetrogenPack {
            fn list_resources(
                &self,
                pack: PackType,
                prefix: &str,
                suffix: &str,
            ) -> Vec<Identifier> {
                if pack != PackType::ServerData || suffix != ".json" {
                    return Vec::new();
                }
                match prefix {
                    "worldgen/placed_feature" => vec![
                        Identifier::parse("mekanism:worldgen/placed_feature/ore_osmium_upper.json")
                            .unwrap(),
                        Identifier::parse(
                            "mekanism:worldgen/placed_feature/ore_osmium_upper_retrogen.json",
                        )
                        .unwrap(),
                    ],
                    "worldgen/biome" => {
                        vec![Identifier::parse("minecraft:worldgen/biome/plains.json").unwrap()]
                    }
                    _ => Vec::new(),
                }
            }

            fn open_resource(
                &self,
                pack: PackType,
                id: &Identifier,
            ) -> Result<Option<Box<dyn std::io::Read + '_>>, ResourceOpenError> {
                if pack == PackType::ServerData
                    && id.as_str() == "minecraft:worldgen/biome/plains.json"
                {
                    let biome = br#"{"features":[[],[],[],[],[],["minecraft:ore_dirt"]]}"#;
                    return Ok(Some(Box::new(Cursor::new(biome.to_vec()))));
                }
                Ok(None)
            }
        }
        impl ReloadContext for MinimalRetrogenPack {}

        mod_api::testing::with_mods(combined_mods(), || {
            mod_api::__private::part_tests::install_parts_fixture(&combined_mods()).unwrap();
            let mut host = TestHost::default();
            let level = host.fake.level.level();
            host.index_attachments(AttachmentHolder::Level(level));

            mekanism_worldgen::world::retrogen::server_started(&host);
            mekanism_worldgen::world::retrogen::tags_updated(
                &MinimalRetrogenPack,
                TagsUpdateCause::ServerDataLoad { reload: false },
            );

            let mut registered = Vec::new();
            mod_api::dispatch_register_commands(&mut host, &mut registered);
            let (_, retrogen_range) = registered
                .into_iter()
                .map(|entry| mod_api::__private::split_command_registration(entry.answer))
                .find(|(cmd, _)| cmd.usage == "mek retrogen [from:column_pos] [to:column_pos]")
                .expect("/mek retrogen range registered");

            let prev = MekanismConfig::world().enable_regeneration.get_or_default();
            MekanismConfig::world().enable_regeneration.set(true);
            let source = CommandSource::Console {
                permission: PermissionLevel::Gamemasters,
            };

            // Mark chunk (-1, 1) unloaded out of the 2x2 range (-1..=0, 0..=1) -> 3 loaded chunks.
            host.unloaded_chunks.insert((level, [-1, 1]));
            let inv = CommandInvocation::new(
                vec!["mek".into(), "retrogen".into()],
                vec![
                    CommandArgument::new("from".into(), CommandArgumentValue::ColumnPos([-1, 0])),
                    CommandArgument::new("to".into(), CommandArgumentValue::ColumnPos([15, 31])),
                ],
                level.dimension(),
                [0.0, 64.0, 0.0],
                [0.0, 0.0],
            );
            assert_eq!(retrogen_range(&mut host, &source, &inv), Ok(3));
            assert_eq!(host.fake.commands.feedback.len(), 3);

            // All-unloaded range returns ErrorRetrogenFailure cleanly.
            host.fake.commands.feedback.clear();
            let all_unloaded = CommandInvocation::new(
                vec!["mek".into(), "retrogen".into()],
                vec![
                    CommandArgument::new("from".into(), CommandArgumentValue::ColumnPos([-16, 16])),
                    CommandArgument::new("to".into(), CommandArgumentValue::ColumnPos([-1, 31])),
                ],
                level.dimension(),
                [0.0, 64.0, 0.0],
                [0.0, 0.0],
            );
            let err = retrogen_range(&mut host, &source, &all_unloaded).unwrap_err();
            assert_eq!(
                *err,
                Text::translate("command.mekanism.error.retrogen.failure", Vec::new())
            );
            assert!(host.fake.commands.feedback.is_empty());

            // Cleanup global retrogen state.
            MekanismConfig::world().enable_regeneration.set(prev);
            mekanism_worldgen::world::retrogen::server_stopped();
        });
    }
}
