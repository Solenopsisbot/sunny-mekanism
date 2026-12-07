// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Test-only helpers: a fake energy buffer, a readout over it, a screen of a declared menu type and
//! the element list of a built screen.
//!
//! The expected values in the tests are Mekanism's, from the Java constructors named at each test;
//! the helpers only stand in for the machine a screen would read.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use mekanism_api::energy::{EnergyContainer, EnergyTransferError};
use mekanism_gui::element::Element;
use mekanism_gui::gauge::TankReadout;
use mekanism_gui::screen::ScreenFrame;
use mekanism_recipes::cache::RecipeError;
use mekanism_screens::screen::MekanismScreen;
use mekanism_tile::prefab::Errors;
use mod_api::{ServerHost, Text, TransactionContext};

use crate::frames;
use crate::readout::{MachineReadout, TankView};

/// An energy buffer of `capacity`, holding `stored` (`BasicEnergyContainer`'s two reads).
pub struct FakeEnergy {
    stored: AtomicI64,
    capacity: i64,
}

impl FakeEnergy {
    /// A buffer of `capacity` holding `stored`.
    pub fn new(stored: i64, capacity: i64) -> Self {
        Self {
            stored: AtomicI64::new(stored),
            capacity,
        }
    }
}

impl EnergyContainer for FakeEnergy {
    fn amount_as_long(&self) -> i64 {
        self.stored.load(Ordering::Acquire)
    }

    fn capacity_as_long(&self) -> i64 {
        self.capacity
    }

    fn set_energy(
        &self,
        energy: i64,
        _tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), EnergyTransferError> {
        self.stored.store(energy.max(0), Ordering::Release);
        Ok(())
    }

    fn insert_energy(
        &self,
        amount: i32,
        _host: &mut dyn ServerHost,
        _tx: &TransactionContext,
        _automation_type: mekanism_api::AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        Ok(amount)
    }

    fn extract_energy(
        &self,
        amount: i32,
        _host: &mut dyn ServerHost,
        _tx: &TransactionContext,
        _automation_type: mekanism_api::AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        Ok(amount)
    }
}

/// A machine's energy buffer with 5,000 of 10,000 stored (`amountAsLong`, `capacityAsLong`).
pub fn energy() -> Arc<dyn EnergyContainer> {
    Arc::new(FakeEnergy::new(5_000, 10_000))
}

/// An empty error lamp set: every `getWarningCheck` answers false, so an element built from it
/// carries no warning art.
pub fn errors() -> Arc<Errors> {
    Arc::new(Errors::new([RecipeError::NOT_ENOUGH_ENERGY]))
}

/// A readout of a machine that is inactive and has made no progress, reading [`energy`].
pub fn readout() -> MachineReadout {
    MachineReadout::new(
        energy(),
        errors(),
        Arc::new(|| false),
        Arc::new(|| 0.0),
        Arc::new(|| 0),
    )
}

/// A readout of a machine that is active and half done, using 40 energy a tick and 7,777 of energy
/// on its last tick.
pub fn active_readout() -> MachineReadout {
    MachineReadout::new(
        energy(),
        errors(),
        Arc::new(|| true),
        Arc::new(|| 0.5),
        Arc::new(|| 40),
    )
    .with_energy_used(Arc::new(|| 7_777))
}

/// An empty tank: a gauge or bar built over it draws nothing.
pub fn tank() -> TankView {
    Arc::new(TankReadout::empty)
}

/// A 427 by 240 window with the panel of `menu`'s screen centred in it.
pub fn frame_for(menu: &str) -> ScreenFrame {
    let size = frames::frame_of(menu).expect("a declared machine screen");
    ScreenFrame::new(
        (427 - size.width) / 2,
        (240 - size.height) / 2,
        size.width,
        size.height,
        427,
        240,
        0,
    )
}

/// The screen of `menu`, with its panel and its two labels and no elements yet.
pub fn screen_for(menu: &str) -> MekanismScreen {
    let size = frames::frame_of(menu).expect("a declared machine screen");
    MekanismScreen::new(
        frame_for(menu),
        size.blueprint(),
        Text::literal("Machine"),
        Text::translate("container.inventory", Vec::new()),
    )
}

/// Every element of `screen`'s tree, in the order the screen added them: its class and its
/// rectangle in panel coordinates (`relativeX`, `relativeY`, `width`, `height`).
pub fn elements(screen: &MekanismScreen) -> Vec<(&'static str, [i32; 4])> {
    screen
        .root()
        .state()
        .children()
        .iter()
        .map(|child| {
            let rect = child.rect();
            (
                child.element_type(),
                [rect.x, rect.y, rect.width, rect.height],
            )
        })
        .collect()
}

/// The titles, labels and boxes `screen` draws (`drawForegroundText`'s parts).
pub fn labels(screen: &MekanismScreen) -> ([i32; 2], Option<i32>, [i32; 2], Option<i32>, bool) {
    let text = screen.root().text();
    (
        text.title_label,
        text.title_end,
        text.inventory_label,
        text.inventory_end,
        text.title_centred,
    )
}

/// A 427 by 240 window with `layout`'s factory panel centred in it.
pub fn frame_for_layout(layout: &crate::frames::FactoryLayout) -> ScreenFrame {
    let width = layout.width();
    let height = layout.height();
    ScreenFrame::new(
        (427 - width) / 2,
        (240 - height) / 2,
        width,
        height,
        427,
        240,
        0,
    )
}

/// Every item id this crate's tests resolve, in one list: the fake host's item table is
/// process-wide and first-wins, and tests run in parallel (BRIEF.md).
pub const TEST_ITEMS: [&str; 1] = ["minecraft:stone"];

/// Resolves [`TEST_ITEMS`] in `host`'s registry; every host is asked, because the table is
/// process-wide.
pub fn ensure_items(host: &mut mod_api::testing::FakeHost) {
    let ids: Vec<mod_api::Identifier> = TEST_ITEMS
        .iter()
        .map(|id| mod_api::Identifier::parse(id).expect("a test item id"))
        .collect();
    let _ = host.registries.resolve_items(ids.iter().cloned());
}

/// The item `id` names, after [`ensure_items`].
pub fn item(host: &mut mod_api::testing::FakeHost, id: &str) -> mod_api::ItemResource {
    use mod_api::prelude::*;
    ensure_items(host);
    let identifier = mod_api::Identifier::parse(id).expect("a test item id");
    let key = host.item_key(&identifier).expect("resolved item");
    mod_api::ItemResource::of(&mod_api::ItemStack::of(key))
}
