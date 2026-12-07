// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The words a player sees for a network and a transmitter (`INetworkDataHandler`,
//! `DynamicBufferedResourceNetwork.getStoredInfo`, each network's `getTextComponent`, and
//! `Transmitter.onRightClick`'s overlay messages).
//!
//! Package E5 left these out: `MekanismLang` lives in `mekanism-api` but the network crate is below
//! the package that owns the language keys, so its `NetworkInfo` carries numbers and this module
//! turns them into text.
//!
//! # The keys, from Mekanism
//!
//! | Java | Key | Arguments |
//! |---|---|---|
//! | `NETWORK_DESCRIPTION` | `tooltip.mekanism.network_description` | family name, transmitters, acceptors |
//! | `ENERGY_NETWORK` / `FLUID_NETWORK` / … | the family's name | — |
//! | `NETWORK_MB_STORED` | stored millibuckets | the resource, the amount |
//! | `NETWORK_MB_PER_TICK` | the flow | the amount |
//! | `FLUID_NETWORK_NEEDED` | a bucket float | |
//! | `HEAT_NETWORK_STORED` / `HEAT_NETWORK_FLOW` / `…_FLOW_EFFICIENCY` | temperature displays | |
//! | `CONNECTION_TYPE` / `TOGGLE_COLOR` / `CURRENT_COLOR` / `REDSTONE_SENSITIVITY` / `TOGGLE_DIVERTER` | overlay messages | |

use mekanism_api::chemical::ChemicalInstance;
use mekanism_api::lang::MekanismLang;
use mekanism_api::text::{EnumColor, HasTextComponent, LangEntry, TextArg};
use mekanism_transmitters::{Kind, Net};
use mekanism_util::text::energy_display::EnergyDisplay;
use mekanism_util::unit_display;
use mod_api::Text;

use crate::cell::DiversionControl;
use crate::connections::contains_side;
use crate::shape::SIDES;

/// The bucket volume Mekanism divides a fluid network's room by (`FluidType.BUCKET_VOLUME`).
pub const BUCKET_VOLUME: f32 = 1_000.0;

/// `DynamicBufferedNetwork.getNetworkReaderCapacity`: what a computer reads as the network's capacity.
pub fn reader_capacity(net: &Net) -> Option<i64> {
    net.kind().is_buffered().then_some(net.capacity())
}

/// The family's own name (`MekanismLang.ENERGY_NETWORK` and friends).
pub const fn family_name(kind: Kind) -> MekanismLang {
    match kind {
        Kind::Energy => MekanismLang::EnergyNetwork,
        Kind::Fluid => MekanismLang::FluidNetwork,
        Kind::Chemical => MekanismLang::ChemicalNetwork,
        Kind::Item => MekanismLang::InventoryNetwork,
        Kind::Heat => MekanismLang::HeatNetwork,
    }
}

/// `getTextComponent`: "Energy Network: 4 transmitters, 2 acceptors".
pub fn network_description(net: &Net, acceptors: usize) -> Text {
    MekanismLang::NetworkDescription.translate_args(&[
        TextArg::from(family_name(net.kind())),
        TextArg::from(net.transmitters() as i64),
        TextArg::from(acceptors as i64),
    ])
}

/// `getNeededInfo`: what the network can still take, in the family's own unit.
pub fn needed_info(net: &Net, full_energy_display: bool) -> Option<Text> {
    let needed = (net.capacity() - net.amount()).max(0);
    match net.kind() {
        Kind::Energy => Some(EnergyDisplay::of(needed, full_energy_display).text_component()),
        Kind::Fluid => Some(
            MekanismLang::FluidNetworkNeeded
                .translate_args(&[TextArg::from(format!("{}", needed as f32 / BUCKET_VOLUME))]),
        ),
        // `ChemicalNetwork.getNeededInfo` is the plain number (`TextComponentUtil.build`).
        Kind::Chemical => Some(Text::literal(needed.to_string())),
        Kind::Item | Kind::Heat => None,
    }
}

/// `getStoredInfo`: what it holds.
///
/// `resource_name` is the held resource's registry id: the mod API names a fluid only through a
/// `Host`, and the network's cells hold a `FluidResource`, so the caller passes the name the tile
/// kept (`TransmitterState::resource_name`).
pub fn stored_info(
    net: &Net,
    full_energy_display: bool,
    resource_name: Option<&str>,
) -> Option<Text> {
    match net.kind() {
        Kind::Energy => Some(EnergyDisplay::of(net.amount(), full_energy_display).text_component()),
        Kind::Fluid | Kind::Chemical => {
            if net.amount() <= 0 {
                return Some(MekanismLang::None.translate());
            }
            let resource = net.last_type()?;
            Some(MekanismLang::NetworkMbStored.translate_args(&[
                TextArg::from(resource_arg(resource, resource_name)),
                TextArg::from(net.amount()),
            ]))
        }
        Kind::Heat => Some(
            MekanismLang::HeatNetworkStored.translate_args(&[TextArg::from(temperature_display(
                net.heat_stats().mean,
                true,
            ))]),
        ),
        Kind::Item => None,
    }
}

/// `getFlowInfo`: what it moved last tick.
pub fn flow_info(net: &Net, full_energy_display: bool) -> Option<Text> {
    match net.kind() {
        Kind::Energy => Some(MekanismLang::GenericPerTick.translate_args(&[TextArg::from(
            EnergyDisplay::of(net.prev_transfer(), full_energy_display).text_component(),
        )])),
        Kind::Fluid | Kind::Chemical => Some(
            MekanismLang::NetworkMbPerTick.translate_args(&[TextArg::from(net.prev_transfer())]),
        ),
        Kind::Heat => {
            let heat = net.heat_stats();
            let transferred = heat.transferred;
            let lost = heat.lost;
            let transferred_text = TextArg::from(temperature_display(transferred, false));
            let lost_text = TextArg::from(temperature_display(lost, false));
            if transferred + lost == 0.0 {
                return Some(
                    MekanismLang::HeatNetworkFlow.translate_args(&[transferred_text, lost_text]),
                );
            }
            Some(MekanismLang::HeatNetworkFlowEfficiency.translate_args(&[
                transferred_text,
                lost_text,
                TextArg::from(format!("{}%", efficiency(transferred, lost))),
            ]))
        }
        Kind::Item => None,
    }
}

/// `HeatNetwork.getFlowInfo`'s efficiency: `heatTransferred / (heatTransferred + heatLost) * 100`,
/// rounded to two decimals as `UnitDisplayUtils.roundDecimals(.., 2)` does.
fn efficiency(transferred: f64, lost: f64) -> f64 {
    let total = transferred + lost;
    if total == 0.0 {
        return 0.0;
    }
    unit_display::round_decimals(transferred / total * 100.0, 2)
}

/// A temperature in kelvin shown in the player's unit (`MekanismUtils.getTemperatureDisplay`).
fn temperature_display(kelvin: f64, shift: bool) -> Text {
    mekanism_util::mekanism::get_temperature_display(
        kelvin,
        mekanism_api::temperature::TemperatureUnit::Kelvin,
        shift,
    )
}

/// The resource argument of a stored line: the resource's display name.
///
/// A chemical names itself (`chemical.chemical_id()`); a fluid's id comes from the caller, because
/// the mod API names a fluid only through a `Host` (`docs/gaps/port-e6.md`).
fn resource_arg(resource: &mekanism_transmitters::Res, name: Option<&str>) -> String {
    match resource {
        mekanism_transmitters::Res::Fluid(_) => {
            fluid_translation_key(name.unwrap_or("minecraft:empty"))
        }
        mekanism_transmitters::Res::Chemical(chemical) => {
            mekanism_api::chemical::translation_key(Some(chemical.chemical_id()))
        }
    }
}

/// A fluid's translation key (`fluid_type.<ns>.<path>`), which is what Mekanism shows.
fn fluid_translation_key(id: &str) -> String {
    format!("fluid_type.{id}")
}

/// `Transmitter.onRightClick`'s redstone message: "Redstone sensitivity: on".
pub fn redstone_sensitivity(on: bool) -> Text {
    MekanismLang::RedstoneSensitivity.translate_colored_args(
        EnumColor::Gray,
        &[
            TextArg::EnumColor(EnumColor::Indigo),
            TextArg::from(if on {
                MekanismLang::On
            } else {
                MekanismLang::Off
            }),
        ],
    )
}

/// `TileEntityTransmitter.onSneakRightClick`'s message: "Connection type: pull".
pub fn connection_type(mode: mekanism_transmitters::Mode) -> Text {
    MekanismLang::ConnectionType
        .translate_colored_args(EnumColor::Gray, &[TextArg::from(mode_name(mode))])
}

/// A mode's display name (`ConnectionType`'s four `MekanismLang` entries).
pub const fn mode_name(mode: mekanism_transmitters::Mode) -> MekanismLang {
    match mode {
        mekanism_transmitters::Mode::Normal => MekanismLang::ConnectionNormal,
        mekanism_transmitters::Mode::Push => MekanismLang::ConnectionPush,
        mekanism_transmitters::Mode::Pull => MekanismLang::ConnectionPull,
        mekanism_transmitters::Mode::None => MekanismLang::ConnectionNone,
    }
}

/// `LogisticalTransporter.onConfigure`'s message: "Color: red", or "Color: none".
pub fn toggled_colour(colour: Option<EnumColor>) -> Text {
    MekanismLang::ToggleColor
        .translate_colored_args(EnumColor::Gray, &[TextArg::from(colour_name(colour))])
}

/// `LogisticalTransporter.onRightClick`'s message: "Current color: red".
pub fn current_colour(colour: Option<EnumColor>) -> Text {
    MekanismLang::CurrentColor
        .translate_colored_args(EnumColor::Gray, &[TextArg::from(colour_name(colour))])
}

/// `getColorName`: the colour's own name, or "none" in white (`MekanismLang.NONE`).
fn colour_name(colour: Option<EnumColor>) -> Text {
    match colour {
        Some(colour) => colour.colored_name(),
        None => MekanismLang::None.translate_colored(EnumColor::White),
    }
}

/// `DiversionTransporter.onRightClick`'s message: "Diversion control: high".
pub fn toggled_diversion(control: DiversionControl) -> Text {
    MekanismLang::ToggleDiverter.translate_colored_args(
        EnumColor::Gray,
        &[
            TextArg::EnumColor(EnumColor::Red),
            TextArg::from(diversion_name(control)),
        ],
    )
}

/// A diversion control's name.
pub const fn diversion_name(control: DiversionControl) -> MekanismLang {
    match control {
        DiversionControl::Disabled => MekanismLang::DiversionControlDisabled,
        DiversionControl::High => MekanismLang::DiversionControlHigh,
        DiversionControl::Low => MekanismLang::DiversionControlLow,
    }
}

/// The sides a bitset names, as the order `getSideLookingAt` walks them.
pub fn connected_sides(bits: u8) -> impl Iterator<Item = usize> {
    (0..SIDES).filter(move |side| contains_side(bits, *side))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_networks_name_its_family_its_size_and_its_acceptors() {
        // `NETWORK_DESCRIPTION(family, transmittersSize(), getAcceptorCount())`.
        assert_eq!(
            family_name(Kind::Energy).key(),
            MekanismLang::EnergyNetwork.key()
        );
        assert_eq!(
            family_name(Kind::Item).key(),
            MekanismLang::InventoryNetwork.key()
        );
        assert_eq!(
            MekanismLang::NetworkDescription.key(),
            "network.mekanism.description"
        );
    }

    #[test]
    fn a_missing_connection_shows_the_none_name() {
        for mode in mekanism_transmitters::Mode::ALL {
            let name = mode_name(mode);
            assert!(name.key().starts_with("connection.mekanism."));
        }
        assert_eq!(
            mode_name(mekanism_transmitters::Mode::Pull).key(),
            "connection.mekanism.pull"
        );
    }

    #[test]
    fn the_overlay_messages_keep_mekanisms_keys() {
        assert_eq!(
            MekanismLang::RedstoneSensitivity.key(),
            "configurator.mekanism.redstone_sensitivity"
        );
        assert_eq!(
            MekanismLang::ConnectionType.key(),
            "configurator.mekanism.mode_change"
        );
        assert_eq!(
            MekanismLang::ToggleColor.key(),
            "configurator.mekanism.toggle_color"
        );
        assert_eq!(
            MekanismLang::CurrentColor.key(),
            "configurator.mekanism.view_color"
        );
        assert_eq!(
            MekanismLang::ToggleDiverter.key(),
            "transmitter.mekanism.configurator.toggle_diverter"
        );
        for control in DiversionControl::ALL {
            assert!(
                diversion_name(control)
                    .key()
                    .starts_with("transmitter.mekanism.control.")
            );
        }
    }

    #[test]
    fn the_flow_efficiency_is_a_percentage_rounded_to_two_places() {
        // `heatTransferred / (transferred + lost) * 100`, `roundDecimals(.., 2)`.
        assert_eq!(efficiency(1.0, 1.0), 50.0);
        assert_eq!(efficiency(1.0, 3.0), 25.0);
        assert_eq!(efficiency(2.0, 1.0), 66.66);
        assert_eq!(efficiency(0.0, 0.0), 0.0);
    }

    #[test]
    fn sides_walk_in_direction_order() {
        assert_eq!(connected_sides(0b100101).collect::<Vec<_>>(), vec![0, 2, 5]);
        assert_eq!(connected_sides(0).collect::<Vec<_>>(), Vec::<usize>::new());
    }
}
