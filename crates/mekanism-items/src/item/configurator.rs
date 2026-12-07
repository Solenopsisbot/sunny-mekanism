// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ItemConfigurator` and `ConfiguratorMode`: Mekanism's wrench.
//!
//! The wrench's whole behaviour is its mode. `ConfiguratorMode` is the data (which transmission it
//! configures, its colour, whether it configures at all, its icon), and the item's answers to item
//! abilities and its tooltip are pure functions of that mode, so they live here and are tested.

use crate::interfaces::mode::{ModeComponent, SerializedMode};
use crate::item::{colored, declare, encoded};
use crate::lang;
use mekanism_api::IncrementalEnum;
use mekanism_api::item_abilities as abilities;
use mekanism_api::text::EnumColor;
use mekanism_components::TransmissionType;
use mekanism_helpers::radial::{EnumRadialData, RadialMode, RadialModeItem};
use mod_api::{Component, Identifier, Item, ItemStack, Rarity, Text};
use std::sync::{Arc, LazyLock};

/// A configurator's mode (`ItemConfigurator.ConfiguratorMode`), in declaration order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConfiguratorMode {
    ConfigurateItems = 0,
    ConfigurateFluids = 1,
    ConfigurateChemicals = 2,
    ConfigurateEnergy = 3,
    ConfigurateHeat = 4,
    Empty = 5,
    Rotate = 6,
    Wrench = 7,
}

impl ConfiguratorMode {
    /// All eight modes in ordinal order (`ConfiguratorMode.VALUES`).
    pub const ALL: [Self; 8] = [
        Self::ConfigurateItems,
        Self::ConfigurateFluids,
        Self::ConfigurateChemicals,
        Self::ConfigurateEnergy,
        Self::ConfigurateHeat,
        Self::Empty,
        Self::Rotate,
        Self::Wrench,
    ];

    /// The mode a new stack starts in (`getDefaultMode`).
    pub const DEFAULT: Self = Self::ConfigurateItems;

    /// The mode's serialized name (`getSerializedName`): the lower-case variant name.
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::ConfigurateItems => "configurate_items",
            Self::ConfigurateFluids => "configurate_fluids",
            Self::ConfigurateChemicals => "configurate_chemicals",
            Self::ConfigurateEnergy => "configurate_energy",
            Self::ConfigurateHeat => "configurate_heat",
            Self::Empty => "empty",
            Self::Rotate => "rotate",
            Self::Wrench => "wrench",
        }
    }

    /// Parses [`Self::serialized_name`].
    pub fn from_serialized_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.serialized_name() == name)
    }

    /// The transmission this mode configures (`getTransmission`), or `None` for the three modes that
    /// do something else.
    pub const fn transmission(self) -> Option<TransmissionType> {
        match self {
            Self::ConfigurateItems => Some(TransmissionType::Item),
            Self::ConfigurateFluids => Some(TransmissionType::Fluid),
            Self::ConfigurateChemicals => Some(TransmissionType::Chemical),
            Self::ConfigurateEnergy => Some(TransmissionType::Energy),
            Self::ConfigurateHeat => Some(TransmissionType::Heat),
            Self::Empty | Self::Rotate | Self::Wrench => None,
        }
    }

    /// Whether this mode configures a side's transmission type (`isConfigurating`).
    pub const fn is_configurating(self) -> bool {
        self.transmission().is_some()
    }

    /// The mode's colour (`ConfiguratorMode`'s `EnumColor`): bright green for the configuring modes,
    /// dark red for Empty, yellow for Rotate, pink for Wrench.
    pub const fn color(self) -> EnumColor {
        match self {
            Self::Empty => EnumColor::DarkRed,
            Self::Rotate => EnumColor::Yellow,
            Self::Wrench => EnumColor::Pink,
            _ => EnumColor::BrightGreen,
        }
    }

    /// The mode's language key: the configuring modes share
    /// [`lang::CONFIGURATOR_CONFIGURATE`] and are told apart by their transmission.
    pub const fn lang_key(self) -> &'static str {
        match self {
            Self::Empty => lang::CONFIGURATOR_EMPTY,
            Self::Rotate => lang::CONFIGURATOR_ROTATE,
            Self::Wrench => lang::CONFIGURATOR_WRENCH,
            _ => lang::CONFIGURATOR_CONFIGURATE,
        }
    }

    /// The mode's icon (`icon()`): the transmission's GUI texture for a configuring mode, and the
    /// radial icon otherwise.
    pub const fn icon(self) -> &'static str {
        match self {
            Self::Empty => "mekanism:radial/empty",
            Self::Rotate => "mekanism:radial/rotate",
            Self::Wrench => "mekanism:radial/wrench",
            // `Mekanism.rl("transmission/" + transmission)`.
            Self::ConfigurateItems => "mekanism:transmission/items",
            Self::ConfigurateFluids => "mekanism:transmission/fluids",
            Self::ConfigurateChemicals => "mekanism:transmission/chemicals",
            Self::ConfigurateEnergy => "mekanism:transmission/energy",
            Self::ConfigurateHeat => "mekanism:transmission/heat",
        }
    }

    /// The mode's display text (`getTextComponent`): the configuring modes name their transmission.
    pub fn text(self) -> Text {
        colored(
            match self.transmission() {
                Some(transmission) => Text::translate(
                    self.lang_key(),
                    vec![Text::translate(transmission_key(transmission), Vec::new())],
                ),
                None => Text::translate(self.lang_key(), Vec::new()),
            },
            self.color(),
        )
    }

    /// The radial menu's label for the mode (`sliceName`): the transmission's own name for a
    /// configuring mode, the display text otherwise.
    pub fn slice_name(self) -> Text {
        match self.transmission() {
            Some(transmission) if self.is_configurating() => colored(
                Text::translate(transmission_key(transmission), Vec::new()),
                self.color(),
            ),
            _ => self.text(),
        }
    }

    /// Whether this mode answers `ability` (`ItemConfigurator.canPerformAction`), or `None` for an
    /// ability the wrench says nothing about.
    ///
    /// `wrench_configure` is answered by any configuring mode; the per-transmission abilities
    /// require that exact mode; dismantle, empty and rotate each require their own.
    pub fn answers_ability(self, ability: &str) -> Option<bool> {
        Some(match ability {
            abilities::WRENCH_CONFIGURE => self.is_configurating(),
            abilities::WRENCH_CONFIGURE_CHEMICALS => matches!(self, Self::ConfigurateChemicals),
            abilities::WRENCH_CONFIGURE_ENERGY => matches!(self, Self::ConfigurateEnergy),
            abilities::WRENCH_CONFIGURE_FLUIDS => matches!(self, Self::ConfigurateFluids),
            abilities::WRENCH_CONFIGURE_HEAT => matches!(self, Self::ConfigurateHeat),
            abilities::WRENCH_CONFIGURE_ITEMS => matches!(self, Self::ConfigurateItems),
            abilities::WRENCH_DISMANTLE => matches!(self, Self::Wrench),
            abilities::WRENCH_EMPTY => matches!(self, Self::Empty),
            abilities::WRENCH_ROTATE => matches!(self, Self::Rotate),
            _ => return None,
        })
    }

    /// Whether the click with this mode bypasses a block's own use (`doesSneakBypassUse`): the
    /// wrench mode, so a wrench can always dismantle even where sneaking would place a block.
    pub const fn bypasses_sneak_use(self) -> bool {
        matches!(self, Self::Wrench)
    }
}

impl RadialMode for ConfiguratorMode {
    fn slice_name(&self) -> Text {
        Self::slice_name(*self)
    }

    fn icon(&self) -> Identifier {
        Identifier::parse(Self::icon(*self)).expect("static radial icon")
    }

    fn color(&self) -> Option<EnumColor> {
        Some(Self::color(*self))
    }
}

impl RadialModeItem for ItemConfigurator {
    type Mode = ConfiguratorMode;
    type Data = EnumRadialData<ConfiguratorMode>;
    const ITEM_ID: &'static str = "mekanism:configurator";

    fn typed_radial_data(&self) -> &'static Arc<Self::Data> {
        static DATA: LazyLock<Arc<EnumRadialData<ConfiguratorMode>>> = LazyLock::new(|| {
            Arc::new(EnumRadialData::with_first_default(
                Identifier::parse(CONFIGURATOR_MODE.id()).expect("static radial menu id"),
                ConfiguratorMode::ALL.to_vec(),
            ))
        });
        &DATA
    }

    fn current_mode(&self, stack: &ItemStack) -> Self::Mode {
        self.mode(stack)
    }

    fn radial_component(&self) -> impl Component<Value = Self::Mode> {
        CONFIGURATOR_MODE
    }
}

impl IncrementalEnum for ConfiguratorMode {
    fn value_count() -> usize {
        Self::ALL.len()
    }

    fn by_index(index: usize) -> Self {
        // `ByIdMap.continuous(..., OutOfBoundsStrategy.ZERO)`.
        Self::ALL.get(index).copied().unwrap_or(Self::DEFAULT)
    }

    fn ordinal(self) -> usize {
        self as usize
    }
}

/// The configurator's mode component (`MekanismDataComponents.CONFIGURATOR_MODE`).
pub const CONFIGURATOR_MODE: ModeComponent<ConfiguratorMode> =
    ModeComponent::new("mekanism:configurator_mode");

impl SerializedMode for ConfiguratorMode {
    fn serialized_name(&self) -> &'static str {
        ConfiguratorMode::serialized_name(*self)
    }

    fn from_serialized_name(name: &str) -> Option<Self> {
        ConfiguratorMode::from_serialized_name(name)
    }
}

/// The language key naming a transmission type (`TransmissionType.getLangEntry()`).
pub const fn transmission_key(transmission: TransmissionType) -> &'static str {
    match transmission {
        TransmissionType::Energy => "transmission.mekanism.energy",
        TransmissionType::Fluid => "transmission.mekanism.fluids",
        TransmissionType::Chemical => "transmission.mekanism.chemicals",
        TransmissionType::Item => "transmission.mekanism.items",
        TransmissionType::Heat => "transmission.mekanism.heat",
    }
}

/// The configurator (`ItemConfigurator`): one rare-in-function item that configures, empties and
/// rotates Mekanism blocks according to its mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemConfigurator {
    mode: ConfiguratorMode,
}

impl Default for ItemConfigurator {
    fn default() -> Self {
        Self::new()
    }
}

impl ItemConfigurator {
    /// A configurator whose new stacks start in [`ConfiguratorMode::DEFAULT`].
    pub const fn new() -> Self {
        Self {
            mode: ConfiguratorMode::DEFAULT,
        }
    }

    /// The default mode this item's stacks start in (`getDefaultMode`).
    pub const fn default_mode(self) -> ConfiguratorMode {
        self.mode
    }

    /// The stack's mode (`getMode`), falling back to the default.
    pub fn mode(self, stack: &ItemStack) -> ConfiguratorMode {
        crate::interfaces::mode::mode_of(stack, &CONFIGURATOR_MODE, self.mode)
    }

    /// The item declaration: one item, uncommon, starting in this item's default mode.
    pub fn declaration(&self, id: &str) -> Item {
        declare(
            id,
            "minecraft:stick",
            Some(1),
            Some(Rarity::Uncommon),
            vec![encoded(&CONFIGURATOR_MODE, self.mode)],
        )
    }

    /// The HUD line (`addHUDStrings`): `Mode: <mode>` in pink.
    pub fn hud_line(mode: ConfiguratorMode) -> Text {
        colored(
            Text::translate(lang::MODE, vec![mode.text()]),
            EnumColor::Pink,
        )
    }

    /// The mode's own tooltip (`ConfiguratorMode.addToTooltip`): `State: <mode>` in pink.
    pub fn state_tooltip(mode: ConfiguratorMode) -> Text {
        colored(
            Text::translate(lang::STATE, vec![mode.text()]),
            EnumColor::Pink,
        )
    }

    /// The line the crosshair shows while scrolling the mode (`getScrollTextComponent`).
    pub fn scroll_text(mode: ConfiguratorMode) -> Text {
        mode.text()
    }
}
