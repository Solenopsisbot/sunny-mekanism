// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The five transmitter families and the two per-side vocabularies
//! (`lib/transmitter/TransmissionType.java`, `lib/transmitter/ConnectionType.java`).
//!
//! [`TransmissionType`] is what a transmitter carries and what its network is called;
//! [`Kind`] is the Rust name for the same five things, used to pick a transmitter's storage and
//! acceptor type. Mekanism lets one transmitter carry several transmission types (only the
//! quantum entangloporter does); every transmitter this package forms networks for carries
//! exactly one, so a [`Kind`] is one family. [`Kind::ALL`] is in `TransmissionType`'s ordinal
//! order, which is how the expression `transmitter_nbt`/`transmission` was saved.
//!
//! [`Mode`] is `ConnectionType`: `Normal` (0), `Push` (1), `Pull` (2), `None` (3), saved as the
//! ordinal in each transmitter's `connection` int array.

use mod_api::Direction;

/// One transmitter family: what it carries and which network kind it forms.
///
/// Ordinals match `TransmissionType`'s: `ENERGY`, `FLUID`, `CHEMICAL`, `ITEM`, `HEAT`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Kind {
    /// Universal cable, `long` joules (`EnergyNetwork`).
    Energy = 0,
    /// Mechanical pipe, fluid (`FluidNetwork`).
    Fluid = 1,
    /// Pressurized tube, Mekanism chemicals (`ChemicalNetwork`).
    Chemical = 2,
    /// Logistical transporter, items in flight (`InventoryNetwork`).
    Item = 3,
    /// Thermodynamic conductor, temperature (`HeatNetwork`).
    Heat = 4,
}

/// What a transmitter carries, and the name of the network it forms
/// (`lib/transmitter/TransmissionType.java`).
///
/// `name` is the Java network class name (`EnergyNetwork`, ...), kept because Mekanism logs and
/// debugs by it; `transmission` is the resource word (`energy`, `fluids`, `chemicals`, `items`,
/// `heat`) that names the asset (`transmission/<word>`) and the translation key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum TransmissionType {
    /// `ENERGY("EnergyNetwork", "energy")`.
    Energy = 0,
    /// `FLUID("FluidNetwork", "fluids")`.
    Fluid = 1,
    /// `CHEMICAL("ChemicalNetwork", "chemicals")`.
    Chemical = 2,
    /// `ITEM("InventoryNetwork", "items")`.
    Item = 3,
    /// `HEAT("HeatNetwork", "heat")`.
    Heat = 4,
}

impl TransmissionType {
    /// `TransmissionType.values()`, in ordinal order.
    pub const ALL: [Self; 5] = [
        Self::Energy,
        Self::Fluid,
        Self::Chemical,
        Self::Item,
        Self::Heat,
    ];

    /// The Java network class name (`TransmissionType.getName`).
    pub const fn name(self) -> &'static str {
        match self {
            Self::Energy => "EnergyNetwork",
            Self::Fluid => "FluidNetwork",
            Self::Chemical => "ChemicalNetwork",
            Self::Item => "InventoryNetwork",
            Self::Heat => "HeatNetwork",
        }
    }

    /// The resource word (`TransmissionType.getTransmission`), the `getSerializedName`.
    pub const fn transmission(self) -> &'static str {
        match self {
            Self::Energy => "energy",
            Self::Fluid => "fluids",
            Self::Chemical => "chemicals",
            Self::Item => "items",
            Self::Heat => "heat",
        }
    }

    /// The translation key (`TransmissionType.getTranslationKey`).
    pub const fn translation_key(self) -> &'static str {
        match self {
            Self::Energy => "transmission.mekanism.energy",
            Self::Fluid => "transmission.mekanism.fluids",
            Self::Chemical => "transmission.mekanism.chemicals",
            Self::Item => "transmission.mekanism.items",
            Self::Heat => "transmission.mekanism.heat",
        }
    }

    /// This type as the family [`Kind`] the port builds networks for.
    pub const fn kind(self) -> Kind {
        match self {
            Self::Energy => Kind::Energy,
            Self::Fluid => Kind::Fluid,
            Self::Chemical => Kind::Chemical,
            Self::Item => Kind::Item,
            Self::Heat => Kind::Heat,
        }
    }
}

impl Kind {
    /// The five families, in `TransmissionType` ordinal order.
    pub const ALL: [Self; 5] = [
        Self::Energy,
        Self::Fluid,
        Self::Chemical,
        Self::Item,
        Self::Heat,
    ];

    /// The `TransmissionType` this family carries.
    pub const fn transmission_type(self) -> TransmissionType {
        match self {
            Self::Energy => TransmissionType::Energy,
            Self::Fluid => TransmissionType::Fluid,
            Self::Chemical => TransmissionType::Chemical,
            Self::Item => TransmissionType::Item,
            Self::Heat => TransmissionType::Heat,
        }
    }

    /// From `TransmissionType`'s ordinal, the value its codec maps.
    pub const fn from_ordinal(ordinal: u8) -> Option<Self> {
        match ordinal {
            0 => Some(Self::Energy),
            1 => Some(Self::Fluid),
            2 => Some(Self::Chemical),
            3 => Some(Self::Item),
            4 => Some(Self::Heat),
            _ => None,
        }
    }

    /// Whether a network of this family stores contents in its cells
    /// (`DynamicBufferedNetwork`): energy, fluid and chemical do; items and heat do not.
    pub const fn is_buffered(self) -> bool {
        matches!(self, Self::Energy | Self::Fluid | Self::Chemical)
    }

    /// Whether this family identifies its contents by a resource
    /// (`DynamicBufferedResourceNetwork`: one resource at a time).
    pub const fn is_resource(self) -> bool {
        matches!(self, Self::Fluid | Self::Chemical)
    }
}

/// A side's connection mode (`lib/transmitter/ConnectionType.java`).
///
/// Saved as the ordinal, so the order is Mekanism's and must not change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Mode {
    /// `NORMAL(0)`: accepts from and sends to the side.
    #[default]
    Normal = 0,
    /// `PUSH(1)`: sends to the side only.
    Push = 1,
    /// `PULL(2)`: accepts from the side only.
    Pull = 2,
    /// `NONE(3)`: does not connect on the side.
    None = 3,
}

impl Mode {
    /// `ConnectionType.values()`, in ordinal order.
    pub const ALL: [Self; 4] = [Self::Normal, Self::Push, Self::Pull, Self::None];

    /// From the saved ordinal (`ConnectionType.BY_ID`, out of range reads as `NORMAL`).
    pub const fn from_ordinal(ordinal: u8) -> Self {
        match ordinal {
            0 => Self::Normal,
            1 => Self::Push,
            2 => Self::Pull,
            _ => Self::None,
        }
    }

    /// From the saved ordinal keeping the clamp `ByIdMap.OutOfBoundsStrategy.ZERO` does
    /// (`ConnectionType.BY_ID`): anything past `NONE` reads as `NORMAL`.
    pub const fn from_saved(ordinal: u8) -> Self {
        match ordinal {
            0 => Self::Normal,
            1 => Self::Push,
            2 => Self::Pull,
            3 => Self::None,
            _ => Self::Normal,
        }
    }

    /// `getSerializedName`: the lower-case name the mode is saved and synced under.
    pub const fn serialized(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Push => "push",
            Self::Pull => "pull",
            Self::None => "none",
        }
    }

    /// `canAccept`: whether other things may insert into this side (`NORMAL` or `PULL`).
    pub const fn can_accept(self) -> bool {
        matches!(self, Self::Normal | Self::Pull)
    }

    /// `canSendTo`: whether this side may send out, or let others extract (`NORMAL` or `PUSH`).
    pub const fn can_send_to(self) -> bool {
        matches!(self, Self::Normal | Self::Push)
    }

    /// `canConnect`: whether the side connects to a transmitter at all (`NONE` does not).
    pub const fn can_connect(self) -> bool {
        !matches!(self, Self::None)
    }

    /// The translation key of the mode's name (`ConnectionType.getTranslationKey`).
    pub const fn translation_key(self) -> &'static str {
        match self {
            Self::Normal => "connection.mekanism.normal",
            Self::Push => "connection.mekanism.push",
            Self::Pull => "connection.mekanism.pull",
            Self::None => "connection.mekanism.none",
        }
    }
}

/// `EnumUtils.DIRECTIONS`: vanilla's `Direction.values()`, the order the six modes and connection
/// bitsets are in.
pub const DIRECTIONS: [Direction; 6] = Direction::ALL;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transmission_types_keep_mekanism_names_and_keys() {
        // `TransmissionType` declaration order and its two strings (TransmissionType.java:26-30).
        let expected = [
            ("EnergyNetwork", "energy", "transmission.mekanism.energy"),
            ("FluidNetwork", "fluids", "transmission.mekanism.fluids"),
            (
                "ChemicalNetwork",
                "chemicals",
                "transmission.mekanism.chemicals",
            ),
            ("InventoryNetwork", "items", "transmission.mekanism.items"),
            ("HeatNetwork", "heat", "transmission.mekanism.heat"),
        ];
        for (index, (name, transmission, key)) in expected.into_iter().enumerate() {
            let ty = TransmissionType::ALL[index];
            assert_eq!(ty as u8, index as u8, "ordinal");
            assert_eq!(ty.name(), name);
            assert_eq!(ty.transmission(), transmission);
            assert_eq!(ty.translation_key(), key);
            assert_eq!(ty.kind().transmission_type(), ty);
        }
    }

    #[test]
    fn modes_keep_mekanism_ordinals_and_permissions() {
        // ConnectionType.java:20-24 — NORMAL, PUSH, PULL, NONE, and their canAccept/canSendTo.
        let expected = [
            ("normal", true, true, true),
            ("push", false, true, true),
            ("pull", true, false, true),
            ("none", false, false, false),
        ];
        for (ordinal, (name, accept, send, connect)) in expected.into_iter().enumerate() {
            let mode = Mode::ALL[ordinal];
            assert_eq!(mode as u8, ordinal as u8, "saved ordinal");
            assert_eq!(mode.serialized(), name);
            assert_eq!(mode.can_accept(), accept, "{name} canAccept");
            assert_eq!(mode.can_send_to(), send, "{name} canSendTo");
            assert_eq!(mode.can_connect(), connect, "{name} canConnect");
            assert_eq!(Mode::from_ordinal(ordinal as u8), mode);
        }
        // `ByIdMap.OutOfBoundsStrategy.ZERO` reads a bad ordinal as NORMAL.
        assert_eq!(Mode::from_saved(9), Mode::Normal);
        // `Mth.clamp`-free read for our own saved data is the third value.
        assert_eq!(Mode::from_ordinal(9), Mode::None);
    }

    #[test]
    fn only_energy_fluid_chemical_buffer() {
        for kind in Kind::ALL {
            let buffered = matches!(kind, Kind::Energy | Kind::Fluid | Kind::Chemical);
            assert_eq!(kind.is_buffered(), buffered, "{kind:?}");
            assert_eq!(
                kind.is_resource(),
                matches!(kind, Kind::Fluid | Kind::Chemical),
                "{kind:?}"
            );
        }
    }
}
