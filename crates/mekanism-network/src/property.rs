// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.common.network.to_client.container.property`: one menu value as
//! `PacketUpdateContainer` carries it.
//!
//! Mekanism dispatches the payload on [`PropertyType`] and each type's own codec then writes the
//! property index and its value. [`PropertyData`] is that union: a case index, the `short`
//! property index, then the value — the same bytes in the same order.
//!
//! The values are B9's tracked values ([`mekanism_menus::sync`]): a menu syncs a `SyncableInt`
//! through `container.handleWindowProperty(property, value)`, which writes into the
//! [`TrackedList`](mekanism_menus::sync::TrackedList). [`PropertyData::apply`] is that write.

use mekanism_menus::sync::TrackedList;
use mod_api::Identifier;

/// What a tracked menu value can be (`PropertyType`), in ordinal order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PropertyType {
    /// A flag (`BOOLEAN`).
    Boolean,
    /// A signed byte (`BYTE`).
    Byte,
    /// A double (`DOUBLE`).
    Double,
    /// A float (`FLOAT`).
    Float,
    /// An int (`INT`).
    Int,
    /// A long (`LONG`).
    Long,
    /// A short (`SHORT`).
    Short,
    /// A byte array (`BYTE_ARRAY`).
    ByteArray,
    /// An item's key without a count (`ITEM_TYPE`).
    ItemType,
    /// A fluid's key (`FLUID_TYPE`).
    FluidType,
    /// A chemical's key (`CHEMICAL_TYPE`).
    ChemicalType,
    /// A whole item stack (`ITEM_STACK`).
    ItemStack,
    /// A resource and a `long` count (`LARGE_RESOURCE_STACK`).
    LargeResourceStack,
    /// A block position (`BLOCK_POS`).
    BlockPos,
}

impl PropertyType {
    /// Every type, in ordinal order (`PropertyType.values()`).
    pub const ALL: [Self; 14] = [
        Self::Boolean,
        Self::Byte,
        Self::Double,
        Self::Float,
        Self::Int,
        Self::Long,
        Self::Short,
        Self::ByteArray,
        Self::ItemType,
        Self::FluidType,
        Self::ChemicalType,
        Self::ItemStack,
        Self::LargeResourceStack,
        Self::BlockPos,
    ];

    /// The type's id, which is its ordinal (`ByIdMap.continuous(PropertyType::ordinal, ...)`).
    pub const fn tag(self) -> u32 {
        match self {
            Self::Boolean => 0,
            Self::Byte => 1,
            Self::Double => 2,
            Self::Float => 3,
            Self::Int => 4,
            Self::Long => 5,
            Self::Short => 6,
            Self::ByteArray => 7,
            Self::ItemType => 8,
            Self::FluidType => 9,
            Self::ChemicalType => 10,
            Self::ItemStack => 11,
            Self::LargeResourceStack => 12,
            Self::BlockPos => 13,
        }
    }

    /// The type for a tag, wrapping out-of-range ids like `ByIdMap.WRAP`.
    pub fn from_tag(tag: u32) -> Self {
        Self::ALL[(tag % Self::ALL.len() as u32) as usize]
    }

    /// Whether a value of this type can be created from an annotated field
    /// (`PropertyType#create`; `LARGE_RESOURCE_STACK` and `BLOCK_POS` have no default and are
    /// created through their own syncable types).
    pub const fn has_default(self) -> bool {
        !matches!(self, Self::LargeResourceStack | Self::BlockPos)
    }
}

/// One tracked menu value (`PropertyData` and its 14 subclasses).
///
/// The case index is the [`PropertyType`], then the property index, then the value: exactly what
/// `PropertyType.STREAM_CODEC.dispatch(PropertyData::getType, PropertyType::streamCodec)` writes.
#[derive(Clone, Debug, PartialEq, mod_api::Wire)]
pub enum PropertyData {
    /// A flag (`BooleanPropertyData`).
    Boolean {
        /// The property's index in the menu's tracked list (`getProperty`).
        property: i16,
        /// The value.
        value: bool,
    },
    /// A signed byte (`BytePropertyData`).
    Byte {
        /// The property's index.
        property: i16,
        /// The value.
        value: i8,
    },
    /// A double (`DoublePropertyData`).
    Double {
        /// The property's index.
        property: i16,
        /// The value.
        value: f64,
    },
    /// A float (`FloatPropertyData`).
    Float {
        /// The property's index.
        property: i16,
        /// The value.
        value: f32,
    },
    /// An int (`IntPropertyData`).
    Int {
        /// The property's index.
        property: i16,
        /// The value.
        value: i32,
    },
    /// A long (`LongPropertyData`).
    Long {
        /// The property's index.
        property: i16,
        /// The value.
        value: i64,
    },
    /// A short (`ShortPropertyData`).
    Short {
        /// The property's index.
        property: i16,
        /// The value.
        value: i16,
    },
    /// A byte array (`ByteArrayPropertyData`).
    ByteArray {
        /// The property's index.
        property: i16,
        /// The value.
        value: Vec<u8>,
    },
    /// An item's key (`ItemResourcePropertyData`; `ItemResource.STREAM_CODEC`).
    ItemType {
        /// The property's index.
        property: i16,
        /// The item's registry id.
        value: Identifier,
    },
    /// A fluid's key (`FluidResourcePropertyData`; `FluidResource.STREAM_CODEC`).
    FluidType {
        /// The property's index.
        property: i16,
        /// The fluid's registry id.
        value: Identifier,
    },
    /// A chemical's key (`ChemicalResourcePropertyData`; `ChemicalResource.STREAM_CODEC`).
    ChemicalType {
        /// The property's index.
        property: i16,
        /// The chemical's registry id.
        value: Identifier,
    },
    /// A whole stack (`ItemStackPropertyData`; `ItemStack.OPTIONAL_STREAM_CODEC`).
    ItemStack {
        /// The property's index.
        property: i16,
        /// The stack, `None` when empty.
        value: Option<mod_api::ItemStack>,
    },
    /// A resource and a `long` count (`ResourceStackPropertyData`).
    LargeResourceStack {
        /// The property's index.
        property: i16,
        /// The stack, with the resource kind it names.
        value: crate::qio::LargeResourceStackWire,
    },
    /// A block position (`BlockPosPropertyData`; `BlockPos.STREAM_CODEC`).
    BlockPos {
        /// The property's index.
        property: i16,
        /// The position, `None` when absent.
        value: Option<mod_api::BlockPos>,
    },
}

impl PropertyData {
    /// The value's type (`PropertyData#getType`).
    pub const fn property_type(&self) -> PropertyType {
        match self {
            Self::Boolean { .. } => PropertyType::Boolean,
            Self::Byte { .. } => PropertyType::Byte,
            Self::Double { .. } => PropertyType::Double,
            Self::Float { .. } => PropertyType::Float,
            Self::Int { .. } => PropertyType::Int,
            Self::Long { .. } => PropertyType::Long,
            Self::Short { .. } => PropertyType::Short,
            Self::ByteArray { .. } => PropertyType::ByteArray,
            Self::ItemType { .. } => PropertyType::ItemType,
            Self::FluidType { .. } => PropertyType::FluidType,
            Self::ChemicalType { .. } => PropertyType::ChemicalType,
            Self::ItemStack { .. } => PropertyType::ItemStack,
            Self::LargeResourceStack { .. } => PropertyType::LargeResourceStack,
            Self::BlockPos { .. } => PropertyType::BlockPos,
        }
    }

    /// The property's index in the menu's tracked list (`PropertyData#getProperty`).
    pub const fn property(&self) -> i16 {
        match *self {
            Self::Boolean { property, .. }
            | Self::Byte { property, .. }
            | Self::Double { property, .. }
            | Self::Float { property, .. }
            | Self::Int { property, .. }
            | Self::Long { property, .. }
            | Self::Short { property, .. }
            | Self::ByteArray { property, .. }
            | Self::ItemType { property, .. }
            | Self::FluidType { property, .. }
            | Self::ChemicalType { property, .. }
            | Self::ItemStack { property, .. }
            | Self::LargeResourceStack { property, .. }
            | Self::BlockPos { property, .. } => property,
        }
    }

    /// Applies the value to a menu's tracked list, as
    /// `PropertyData#handleWindowProperty(MekanismContainer)` does.
    ///
    /// Java's client container is the same class as the server's, so every property type has a
    /// setter: a `SyncableInt` takes its value back, a `SyncableItemStack` its whole stack. B9's
    /// [`TrackedList`] is the server-side tracker plus one client-side sink,
    /// [`TrackedList::apply_payload`] for a value whose bytes are the payload — which today is the
    /// byte array ([`mekanism_menus::sync::SyncableBytes`]). The rest report
    /// [`Applied::Unhandled`]: the wire is here, the client-side setter is B9's
    /// (`docs/gaps/port-c5.md`).
    pub fn apply(&self, tracked: &mut TrackedList) -> Applied {
        match self {
            // `SyncableBytes`' payload is the array itself, without a length prefix.
            Self::ByteArray { value, .. } => {
                if tracked.apply_payload(i32::from(self.property()), value) {
                    Applied::Accepted
                } else {
                    Applied::Unhandled(self.property_type())
                }
            }
            _ => Applied::Unhandled(self.property_type()),
        }
    }
}

/// What applying a [`PropertyData`] to a menu did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Applied {
    /// A tracked value took the value.
    Accepted,
    /// The menu has nothing tracked at that index for this type, or B9 has no client-side setter
    /// for it yet.
    Unhandled(PropertyType),
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::wire::{Reader, Writer};

    #[test]
    fn a_property_type_id_wraps_like_by_id_map() {
        assert_eq!(PropertyType::from_tag(0), PropertyType::Boolean);
        assert_eq!(PropertyType::from_tag(13), PropertyType::BlockPos);
        assert_eq!(PropertyType::from_tag(14), PropertyType::Boolean);
        assert_eq!(PropertyType::from_tag(28), PropertyType::Boolean);
        assert_eq!(PropertyType::ALL.len(), 14);
    }

    #[test]
    fn an_int_property_is_the_type_then_the_index_then_the_value() {
        // IntPropertyData.STREAM_CODEC = composite(SHORT property, VAR_INT value), behind the
        // PropertyType dispatch's id.
        let data = PropertyData::Int {
            property: 3,
            value: 0x0102_0304,
        };
        let mut writer = Writer::new();
        writer.put(&data);
        assert!(writer.error().is_none());
        let bytes = writer.into_bytes();
        let mut expected = 4u32.to_le_bytes().to_vec(); // PropertyType.INT
        expected.extend_from_slice(&3i16.to_le_bytes());
        expected.extend_from_slice(&0x0102_0304i32.to_le_bytes());
        assert_eq!(bytes, expected);

        let mut reader = Reader::new(&bytes);
        let decoded: PropertyData = reader.take().expect("the property decodes");
        assert_eq!(decoded, data);
        assert_eq!(decoded.property_type(), PropertyType::Int);
        assert_eq!(decoded.property(), 3);
    }
}
