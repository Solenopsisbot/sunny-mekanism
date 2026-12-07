// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `TransporterStack.STREAM_CODEC`: one item in transit through a logistical transporter, as the
//! client is told about it.
//!
//! `TransporterStack` itself is package E6's (`common/content/transporter`); what travels is a
//! value with exactly these fields, so [`TransporterStackWire`] is that value and
//! [`TransporterStackWire::to_transporter`] is the bridge E6 will read it through.

use mekanism_api::text::EnumColor;
use mod_api::Identifier;
use mod_api::wire::{Reader, Wire, WireError, WireSchema, Writer};

/// A stack and a `long` count (`LargeResourceStack.ITEM_HELPER.streamCodec`): the amount, then the
/// item only when the stack is not empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemAndCount {
    /// The count, `0` for an empty stack.
    pub amount: i64,
    /// The item's registry id, present exactly when `amount > 0`.
    pub item: Option<Identifier>,
}

impl ItemAndCount {
    /// An empty stack (`LargeResourceStack.ITEM_HELPER.empty()`).
    pub const fn empty() -> Self {
        Self {
            amount: 0,
            item: None,
        }
    }

    /// A stack of `amount` of `item`, or empty when the amount is not positive.
    pub fn new(item: Identifier, amount: i64) -> Self {
        if amount <= 0 {
            return Self::empty();
        }
        Self {
            amount,
            item: Some(item),
        }
    }

    /// Whether the stack holds nothing.
    pub const fn is_empty(&self) -> bool {
        self.amount <= 0
    }
}

impl Wire for ItemAndCount {
    const MIN: usize = <i64 as Wire>::MIN;

    fn describe(schema: &mut WireSchema) -> u64 {
        WireSchema::mix(
            <i64 as Wire>::describe(schema),
            <Identifier as Wire>::describe(schema),
        )
    }

    fn put(&self, out: &mut Writer) {
        out.put(&self.amount);
        if !self.is_empty()
            && let Some(item) = &self.item
        {
            out.put(item);
        }
    }

    fn take(input: &mut Reader<'_>) -> Result<Self, WireError> {
        let amount = input.take::<i64>()?;
        if amount <= 0 {
            return Ok(Self::empty());
        }
        Ok(Self {
            amount,
            item: Some(input.take()?),
        })
    }
}

/// Where a stack is heading (`TransporterStack.Path`), in ordinal order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Path {
    /// Towards its destination (`DEST`).
    Dest,
    /// Back home (`HOME`).
    Home,
    /// Nowhere yet (`NONE`).
    None,
}

impl Path {
    /// Every path, in ordinal order (`Path.values()`).
    pub const ALL: [Self; 3] = [Self::Dest, Self::Home, Self::None];

    /// The path's id, which is its ordinal.
    pub const fn tag(self) -> u32 {
        match self {
            Self::Dest => 0,
            Self::Home => 1,
            Self::None => 2,
        }
    }

    /// The path for a tag, wrapping out-of-range ids like `ByIdMap.WRAP`.
    pub fn from_tag(tag: u32) -> Self {
        Self::ALL[(tag % Self::ALL.len() as u32) as usize]
    }

    /// Whether the path leads somewhere (`hasTarget`).
    pub const fn has_target(self) -> bool {
        !matches!(self, Self::None)
    }

    /// Whether the path leads home (`isHome`).
    pub const fn is_home(self) -> bool {
        matches!(self, Self::Home)
    }
}

/// The part of a `TransporterStack` the client is told (`TransporterStack.STREAM_CODEC`).
///
/// The codec is `composite(EnumColor.OPTIONAL_STREAM_CODEC, VAR_INT progress,
/// VAR_LONG originalLocation, Path.STREAM_CODEC, optional(VAR_LONG clientNext),
/// optional(VAR_LONG clientPrev), LargeResourceStack.ITEM_HELPER.streamCodec())`, and a decode
/// replaces a progress of `0` with `5` (`updateForPos`' special case), which is kept here.
#[derive(Clone, Debug, PartialEq)]
pub struct TransporterStackWire {
    /// The stack's colour, `None` for uncoloured (`EnumColor.OPTIONAL_STREAM_CODEC`).
    pub color: Option<EnumColor>,
    /// Its progress along its path (`VAR_INT`), `5` when the sender wrote `0`.
    pub progress: i32,
    /// The packed block position it started at (`VAR_LONG`).
    pub original_location: i64,
    /// Where it is heading (`Path.STREAM_CODEC`).
    pub path_type: Path,
    /// The next position on its path, `None` for `Long.MAX_VALUE`.
    pub client_next: Option<i64>,
    /// The previous position on its path, `None` for `Long.MAX_VALUE`.
    pub client_prev: Option<i64>,
    /// What it carries (`LargeResourceStack.ITEM_HELPER.streamCodec`).
    pub item: ItemAndCount,
}

impl TransporterStackWire {
    /// The value's codec's own correction: a decoded `progress` of `0` becomes `5`
    /// (`TransporterStack.STREAM_CODEC`'s constructor).
    pub fn normalized(mut self) -> Self {
        if self.progress == 0 {
            self.progress = 5;
        }
        self
    }
}

impl Wire for TransporterStackWire {
    const MIN: usize = <u8 as Wire>::MIN + <i32 as Wire>::MIN + <i64 as Wire>::MIN;

    fn describe(schema: &mut WireSchema) -> u64 {
        // The seven fields, in codec order.
        let mut hash = <Option<EnumColor> as Wire>::describe(schema);
        for part in [
            <i32 as Wire>::describe(schema),
            <i64 as Wire>::describe(schema),
            <u32 as Wire>::describe(schema),
            <Option<i64> as Wire>::describe(schema),
            <Option<i64> as Wire>::describe(schema),
            <ItemAndCount as Wire>::describe(schema),
        ] {
            hash = WireSchema::mix(hash, part);
        }
        hash
    }

    fn put(&self, out: &mut Writer) {
        out.put(&self.color);
        out.put(&self.progress);
        out.put(&self.original_location);
        out.put(&self.path_type.tag());
        out.put(&self.client_next);
        out.put(&self.client_prev);
        out.put(&self.item);
    }

    fn take(input: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            color: input.take()?,
            progress: input.take()?,
            original_location: input.take()?,
            path_type: Path::from_tag(input.take::<u32>()?),
            client_next: input.take()?,
            client_prev: input.take()?,
            item: input.take()?,
        }
        .normalized())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(raw: &str) -> Identifier {
        Identifier::parse(raw).expect("a valid id")
    }

    #[test]
    fn a_stack_is_colour_progress_position_path_neighbours_then_item() {
        let stack = TransporterStackWire {
            color: Some(EnumColor::Red),
            progress: 7,
            original_location: -12_345,
            path_type: Path::Home,
            client_next: Some(99),
            client_prev: None,
            item: ItemAndCount::new(id("minecraft:iron_ingot"), 3),
        };
        let mut writer = Writer::new();
        writer.put(&stack);
        assert!(writer.error().is_none());
        let bytes = writer.into_bytes();

        let mut expected = Vec::new();
        expected.push(1u8); // Some
        expected.extend_from_slice(&(EnumColor::Red as u32).to_le_bytes());
        expected.extend_from_slice(&7i32.to_le_bytes());
        expected.extend_from_slice(&(-12_345i64).to_le_bytes());
        expected.extend_from_slice(&1u32.to_le_bytes()); // Path.HOME
        expected.push(1u8);
        expected.extend_from_slice(&99i64.to_le_bytes());
        expected.push(0u8); // None
        expected.extend_from_slice(&3i64.to_le_bytes());
        let mut item = Writer::new();
        item.put(&id("minecraft:iron_ingot"));
        expected.extend_from_slice(&item.into_bytes());
        assert_eq!(bytes, expected);

        let mut reader = Reader::new(&bytes);
        let decoded: TransporterStackWire = reader.take().expect("the stack decodes");
        assert_eq!(decoded, stack);
    }

    #[test]
    fn a_zero_progress_becomes_five_as_the_codec_s_constructor_does() {
        let stack = TransporterStackWire {
            color: None,
            progress: 0,
            original_location: 0,
            path_type: Path::None,
            client_next: None,
            client_prev: None,
            item: ItemAndCount::empty(),
        }
        .normalized();
        assert_eq!(stack.progress, 5);
        // An empty item writes only its zero amount.
        let mut writer = Writer::new();
        writer.put(&stack);
        let bytes = writer.into_bytes();
        assert_eq!(&bytes[bytes.len() - 8..], &0i64.to_le_bytes());
    }
}
