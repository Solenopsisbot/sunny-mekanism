// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.tools.common.MekanismTools`' wiring: the module's startup registration and the two
//! data hooks beside it.
//!
//! `lib.rs`'s `Hooks` forwards here, one call per moment, so the call and the note on what cannot
//! be wired yet sit beside each other:
//!
//! | Hook | Body |
//! |---|---|
//! | [`register`] | `MekanismToolsConfig.registerConfigs`, `ToolsDataComponents.registerTooltipAppenders`, the item keys the creative tabs insert, then `Mekanism.addModule(instance)` |
//! | [`register_items`] | `ToolsItems.ITEMS.register` (91 items: 7 vanilla paxels and 6 materials' 14 pieces) |
//! | [`register_component_types`] | `ToolsDataComponents.register` (`mekanismtools:hp`) |
//! | [`build_creative_mode_tab_contents`] | `ToolsCreativeTabs.addToExistingTabs` |
//!
//! Everything a startup call cannot reach yet is marked `// GAP(...)` here and carries a row in
//! `docs/gaps/port-w6.md`; the rows package F3 already filed are named by number.

use crate::{LOG_TAG, MekanismTools};
use mekanism_tools::components::{HP, HpTooltip};
use mekanism_tools::config::ToolsConfigs;
use mekanism_tools::{creative, items};
use mod_api::{
    Component, ComponentType, ComponentTypesEvent, CreativeTabOutput, CreativeTabPermissions,
    CreativeTabPlacement, CreativeTabVisibility, ItemKey, ItemStack, ItemsEvent, Registrar,
    RegistrationContext, TooltipPlacement,
};
use std::sync::{Arc, Mutex, MutexGuard};

/// The two vanilla tabs' item lists, resolved when the module registers.
///
/// A creative listener is handed the tab's name and the output only — not a `Host` — so the item
/// keys every stack is built from have to be requested during registration, where
/// `Registrar::item_key` answers them (`ToolsCreativeTabs.addToExistingTabs`' order is
/// `mekanism_tools::creative`'s).
static TABS: Mutex<Option<TabItems>> = Mutex::new(None);

/// The keys of the two vanilla tabs' insert lists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TabItems {
    /// `CreativeModeTabs.TOOLS_AND_UTILITIES`.
    pub tools_and_utilities: Vec<ItemKey>,
    /// `CreativeModeTabs.COMBAT`.
    pub combat: Vec<ItemKey>,
}

fn tabs() -> MutexGuard<'static, Option<TabItems>> {
    TABS.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// The keys [`register`] resolved, or `None` before it ran.
pub fn tab_items() -> Option<TabItems> {
    tabs().clone()
}

/// `MekanismTools`' constructor: configs, the durability tooltip appender, the creative order's
/// item keys, and the module registration, then `commonSetup`'s log line.
pub fn register(registrar: &mut dyn Registrar, _context: &RegistrationContext) {
    log::info!(
        "{LOG_TAG} Version {} initializing...",
        crate::version_number()
    );

    // `MekanismToolsConfig.registerConfigs(modContainer)`: materials, tools, tools-client, in
    // `MekanismToolsConfig`' field order.
    if let Err(err) = ToolsConfigs::global().register(registrar) {
        log::error!("{LOG_TAG} Failed to register the Tools configs: {err:?}");
    }

    // `ToolsDataComponents.registerTooltipAppenders`: `mekanismtools:hp`'s line goes before
    // vanilla's unbreakable line (`registerComponentAppenderBefore(DISPLAY_HP,
    // DataComponents.UNBREAKABLE, …)`).
    registrar.register_tooltip_appender(
        Component::id(&HP),
        TooltipPlacement::Before(String::from("minecraft:unbreakable")),
        Arc::new(HpTooltip),
    );

    // `ToolsCreativeTabs.addToExistingTabs` inserts stacks, so the keys are requested here:
    // `Registrar::item_key` validates them after every declaration.
    let tools_and_utilities = creative::tools_and_utilities()
        .iter()
        .map(|id| registrar.item_key(id))
        .collect();
    let combat = creative::combat()
        .iter()
        .map(|id| registrar.item_key(id))
        .collect();
    *tabs() = Some(TabItems {
        tools_and_utilities,
        combat,
    });

    for material in mekanism_tools::PaxelMaterial::all() {
        let paxel = mekanism_tools::Paxel::new(material);
        let key = registrar.item_key(&paxel.id());
        registrar.item_part(key, paxel);
    }

    // `Mekanism.addModule(instance = this)`.
    mekanism::add_module(Arc::new(MekanismTools));

    // `commonSetup`: `Mekanism.logger.info("Loaded 'Mekanism: Tools' module.")`.
    log::info!("{LOG_TAG} Loaded 'Mekanism: Tools' module.");

    // GAP(F3 #4): `NeoForge.EVENT_BUS.addListener(FinalizeSpawnEvent.class,
    // MobEquipmentHelper::onLivingSpecialSpawn)` has no counterpart here. Sunrise's
    // `finalize_spawn` hook lends the mob being spawned but not the level's random source, and
    // every one of `MobEquipment::on_living_special_spawn`'s rolls draws from it
    // (`mekanism-tools/src/mob_equipment.rs:199`). `docs/gaps/port-f3.md` row 4 has the shape that
    // would let this crate subscribe; `docs/gaps/port-w6.md` repeats it for the wiring pass.

    registrar.register_crafting_recipe_serializer(
        mekanism_tools::recipe::SERIALIZER,
        mekanism_tools::PaxelRecipe,
    );
}

/// `ToolsItems.ITEMS.register`: every declared item, in `ToolsItems`' order.
pub fn register_items(_context: &RegistrationContext, event: &mut ItemsEvent<'_>) {
    let declared = items::all_items();
    let count = declared.len();
    for item in declared {
        if let Err(error) = event.register(item) {
            log::error!("{LOG_TAG} item declaration refused: {error:?}");
        }
    }
    // `ToolsItems` declares 7 vanilla paxels and 6 materials' 14 items.
    log::debug!("{LOG_TAG} declared {count} items");
}

/// `ToolsDataComponents.register`: `mekanismtools:hp`, a unit component.
///
/// It is a unit: the durability tooltip reads the stack's `minecraft:max_damage` and damage, and
/// the component marks the item as one of the module's rather than carrying a value
/// (`mekanism_tools::components::HP`).
pub fn register_component_types(
    _context: &RegistrationContext,
    event: &mut ComponentTypesEvent<'_>,
) {
    event.register(ComponentType::new(Component::id(&HP)));
}

/// `ToolsCreativeTabs.addToExistingTabs`: the gear goes at the end of each vanilla tab's parent
/// and search lists.
///
/// The module's own tab (`mekanismtools:mekanismtools`, `ToolsCreativeTabs.registerMain`) cannot
/// be declared: the mod API has no creative-tab registration surface (A8's row, repeated in
/// `docs/gaps/port-w6.md`), so `creative::tab_items`' 91 items reach only these two tabs.
pub fn build_creative_mode_tab_contents(
    tab: &str,
    _features: &[String],
    _permissions: CreativeTabPermissions,
    output: &mut dyn CreativeTabOutput,
) {
    let Some(keys) = tab_items() else {
        return;
    };
    let list = if tab == creative::TOOLS_AND_UTILITIES {
        keys.tools_and_utilities
    } else if tab == creative::COMBAT {
        keys.combat
    } else {
        return;
    };
    for key in list {
        let stack = ItemStack::of(key);
        if let Err(error) = output.insert(
            CreativeTabPlacement::Last,
            stack,
            CreativeTabVisibility::Both,
        ) {
            log::warn!("{LOG_TAG} creative insert into {tab} refused: {error:?}");
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::__private::game::RegistrationContextNew;
    use mod_api::testing::with_mods;
    use mod_api::{ModEntry, Mods};

    fn entries() -> Vec<ModEntry> {
        vec![ModEntry::new(crate::MODID, Box::new(MekanismTools))]
    }

    fn mods() -> Mods {
        entries().into()
    }

    /// The three config files `MekanismToolsConfig` declares, in its field order
    /// (`MekanismToolsConfig.java:20-22`).
    #[test]
    fn register_declares_the_materials_tools_and_client_configs() {
        with_mods(mods(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let configs = mod_api::__private::parts_installation::registered_configs();
            let mine: Vec<String> = configs
                .iter()
                .filter(|config| config.mod_id() == crate::MODID)
                .map(|config| config.file.to_string_lossy().into_owned())
                .collect();
            assert_eq!(
                mine,
                [
                    "Mekanism/tools-materials-startup.toml",
                    "Mekanism/tools.toml",
                    "Mekanism/tools-client.toml",
                ]
            );
        });
    }

    /// `ToolsItems.ITEMS`: 7 vanilla paxels + 6 materials * 14 items.
    #[test]
    fn the_items_hook_declares_every_tool_and_armour_piece() {
        with_mods(mods(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let _guard = mod_api::__private::RegistrationGuard::open();
            let context = mod_api::RegistrationContext::new();
            let mut declared = Vec::new();
            mod_api::dispatch_items(&context, &mut |listen| {
                assert!(listen(&mut |item| {
                    declared.push(item.answer.id.clone());
                    Ok(())
                }));
            });
            assert_eq!(declared.len(), 7 + 6 * 14);
            assert_eq!(declared[0], "mekanismtools:wood_paxel");
            assert!(declared.contains(&String::from("mekanismtools:bronze_paxel")));
            assert!(declared.contains(&String::from("mekanismtools:steel_nautilus_armor")));
        });
    }

    /// `ToolsDataComponents.DISPLAY_HP` is one component, and its appender is the module's.
    #[test]
    fn the_hp_component_and_its_tooltip_are_registered() {
        with_mods(mods(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let appenders = mod_api::__private::tooltip_appenders();
            let mine: Vec<(&str, &TooltipPlacement)> = appenders
                .iter()
                .map(|part| (part.component(), part.placement()))
                .collect();
            assert_eq!(
                mine,
                [(
                    "mekanismtools:hp",
                    &TooltipPlacement::Before(String::from("minecraft:unbreakable")),
                )]
            );
            assert_eq!(Component::id(&HP), "mekanismtools:hp");
        });
    }

    /// Every item the tab lists resolves to a key at registration, so the creative listener has
    /// one stack to insert per id (`ToolsCreativeTabs` adds 37 and 54 items).
    #[test]
    fn registration_resolves_the_two_vanilla_tabs_item_keys() {
        with_mods(mods(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let keys = tab_items().expect("Hooks::register resolved the tabs");
            assert_eq!(
                keys.tools_and_utilities.len(),
                creative::tools_and_utilities().len()
            );
            assert_eq!(keys.combat.len(), creative::combat().len());
            assert_eq!(keys.tools_and_utilities.len(), 6 * 5 + 7);
            assert_eq!(keys.combat.len(), 6 * 9);
        });
    }

    /// The module list is how the core mod reaches an addon's client callbacks
    /// (`Mekanism.addModule`), and Tools' version and name are its own.
    #[test]
    fn registration_adds_the_module_to_the_core_mods_list() {
        with_mods(mods(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let module = mekanism::modules_loaded()
                .into_iter()
                .find(|module| module.name() == crate::MODULE_NAME)
                .expect("Tools registered itself with the core mod");
            assert_eq!(module.version(), crate::version_number());
        });
    }
}
