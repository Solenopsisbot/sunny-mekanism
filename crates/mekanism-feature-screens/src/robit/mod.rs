// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Robit's screens (`mekanism.client.gui.robit`, 7 files, 458 Java lines).
//!
//! | Java | Here |
//! |---|---|
//! | `GuiRobit` (65) | [`base`]: the side column of five window buttons every Robit screen has |
//! | `GuiRobitMain` (130) | [`main`]: the greeting screen with its energy bar and six buttons |
//! | `GuiRobitInventory` (26), `GuiRobitCrafting` (38), `GuiRobitSmelting` (46), `GuiRobitRepair` (150) | [`screens`] |
//!
//! All five are vanilla-sized panels. Their shared half is five 18-pixel image buttons in a holder
//! strip on the panel's right edge — main, crafting, inventory, smelting and repair — each of which
//! asks the server for that window, and the security tab at `(imageWidth, 120)`
//! (`GuiRobit.java:36-64`). A press for the screen already open does nothing
//! (`shouldOpenGui`).

pub mod base;
pub mod main;
pub mod screens;

pub use base::{ROBIT_TAB_Y, RobitGuiType, add_robit_column, send_entity_gui_interaction};
pub use main::{RobitMainGeometry, RobitMainView};
pub use screens::{ROBIT_COST_FILL, RobitRepairGeometry, add_robit_smelting};

use std::sync::Arc;

use mekanism_menus::container_type::{ContainerTarget, ids};
use mekanism_menus::sync::join_long;
use mekanism_screens::screen::MekanismScreen;
use mekanism_screens::screen::registry::{ElementSources, MenuData, ScreenCatalog, ScreenKind};
use mod_api::MenusRegistrar;

/// Vanilla Robit default energy capacity (`RobitDefaults::MAX_ENERGY`, 100_000 J).
const ROBIT_MAX_ENERGY: f64 = 100_000.0;
/// Vanilla Robit smelting duration (`SMELTING_TICKS`, 200 ticks).
const ROBIT_SMELTING_TICKS: f32 = 200.0;

struct LiveRobitMain {
    data: MenuData,
}

impl RobitMainView for LiveRobitMain {
    fn name(&self) -> String {
        String::from("Robit")
    }

    fn owner_name(&self) -> String {
        String::new()
    }

    fn energy(&self) -> i64 {
        match (self.data.get(0), self.data.get(1)) {
            (Some(hi), Some(lo)) => join_long(hi, lo),
            _ => 0,
        }
    }

    fn energy_level(&self) -> f64 {
        (self.energy().max(0) as f64 / ROBIT_MAX_ENERGY).clamp(0.0, 1.0)
    }

    fn following(&self) -> bool {
        false
    }

    fn drop_pickup(&self) -> bool {
        false
    }
}

fn entity_id_from_extra(extra: &[u8]) -> Option<i32> {
    match ContainerTarget::read(extra) {
        Ok((ContainerTarget::Entity { id }, _)) => Some(id),
        _ => None,
    }
}

/// Registers the client menu screens for the three shipped Robit menus (`mekanism:main_robit`,
/// `mekanism:inventory_robit`, `mekanism:smelting_robit`).
///
/// `// GAP(B5)`: `mekanism:crafting_robit` and `mekanism:repair_robit` are held entity workstation
/// menus and stay strictly absent and unregistered.
pub fn register_screens(registrar: &mut dyn MenusRegistrar) -> Result<(), String> {
    let mut catalog = ScreenCatalog::new();
    let main_blueprint = crate::frames::feature_screen(ids::MAIN_ROBIT)
        .expect("main_robit frame")
        .blueprint();
    catalog.insert(
        ScreenKind::new(ids::MAIN_ROBIT, main_blueprint).with_elements(Arc::new(
            |screen: &mut MekanismScreen, sources: &ElementSources| {
                if let Some(entity_id) = entity_id_from_extra(&sources.extra) {
                    main::add_robit_main(
                        screen,
                        entity_id,
                        Arc::new(LiveRobitMain {
                            data: sources.data.clone(),
                        }),
                        mekanism_gui::window::SkinInputs::default,
                    );
                }
            },
        )),
    );

    let inv_blueprint = crate::frames::feature_screen(ids::INVENTORY_ROBIT)
        .expect("inventory_robit frame")
        .blueprint();
    catalog.insert(
        ScreenKind::new(ids::INVENTORY_ROBIT, inv_blueprint).with_elements(Arc::new(
            |screen: &mut MekanismScreen, sources: &ElementSources| {
                if let Some(entity_id) = entity_id_from_extra(&sources.extra) {
                    add_robit_column(screen, entity_id, RobitGuiType::Inventory);
                }
            },
        )),
    );

    let smelting_blueprint = crate::frames::feature_screen(ids::SMELTING_ROBIT)
        .expect("smelting_robit frame")
        .blueprint();
    catalog.insert(
        ScreenKind::new(ids::SMELTING_ROBIT, smelting_blueprint).with_elements(Arc::new(
            |screen: &mut MekanismScreen, sources: &ElementSources| {
                if let Some(entity_id) = entity_id_from_extra(&sources.extra) {
                    let data = sources.data.clone();
                    add_robit_smelting(screen, entity_id, move || {
                        (data.get(0).unwrap_or(0) as f32 / ROBIT_SMELTING_TICKS).clamp(0.0, 1.0)
                    });
                }
            },
        )),
    );

    catalog.register(registrar)
}
