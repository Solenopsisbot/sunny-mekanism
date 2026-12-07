// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `BulkQIOData` and the two value shapes the QIO payloads share: a resource with a `long` count
//! (`LargeResourceStack.StackHelper.streamCodec`) and an item a QIO frequency keys by UUID
//! (`UUIDItemResource.STREAM_CODEC`).
//!
//! QIO itself is package E16's; this module is only what crosses the wire.

pub use mekanism_qio::menu::stack_size;
use mod_api::Identifier;
use mod_api::wire::{Reader, Wire, WireError, WireSchema, Writer};

/// Which kind of resource a stack holds (`ResourceStackPropertyData.ResourceType`), in ordinal
/// order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResourceKind {
    /// An item (`ITEM`).
    Item,
    /// A fluid (`FLUID`).
    Fluid,
    /// A chemical (`CHEMICAL`).
    Chemical,
}

impl ResourceKind {
    /// Every kind, in ordinal order (`ResourceType.values()`).
    pub const ALL: [Self; 3] = [Self::Item, Self::Fluid, Self::Chemical];

    /// The kind's id, which is its ordinal.
    pub const fn tag(self) -> u32 {
        match self {
            Self::Item => 0,
            Self::Fluid => 1,
            Self::Chemical => 2,
        }
    }

    /// The kind for a tag, wrapping out-of-range ids like `ByIdMap.WRAP`.
    pub fn from_tag(tag: u32) -> Self {
        Self::ALL[(tag % Self::ALL.len() as u32) as usize]
    }
}

/// A resource and a `long` amount (`LargeResourceStack`), with the kind tag
/// `ResourceStackPropertyData` writes ahead of it.
///
/// The stack's own codec writes the amount and then the resource, **only when the stack is not
/// empty**: an amount of zero or less is the empty stack, with no resource after it. The resource
/// is sent as its registry id (`ItemResource`/`FluidResource`/`ChemicalResource.STREAM_CODEC`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LargeResourceStackWire {
    /// The resource kind (`ResourceType`).
    pub kind: ResourceKind,
    /// The amount, `0` for an empty stack (`LargeResourceStack#amount`).
    pub amount: i64,
    /// The resource, present exactly when `amount > 0` (`LargeResourceStack#resource`).
    pub resource: Option<Identifier>,
}

impl LargeResourceStackWire {
    /// An empty stack of `kind` (`LargeResourceStack.StackHelper`'s empty instance).
    pub const fn empty(kind: ResourceKind) -> Self {
        Self {
            kind,
            amount: 0,
            resource: None,
        }
    }

    /// A stack of `kind` holding `amount` of `resource`, or the empty stack when the amount is not
    /// positive (`new LargeResourceStack(resource, amount)`, which collapses to empty).
    pub fn new(kind: ResourceKind, resource: Identifier, amount: i64) -> Self {
        if amount <= 0 {
            return Self::empty(kind);
        }
        Self {
            kind,
            amount,
            resource: Some(resource),
        }
    }

    /// Whether the stack holds nothing.
    pub const fn is_empty(&self) -> bool {
        self.amount <= 0
    }
}

impl Wire for LargeResourceStackWire {
    const MIN: usize = <u32 as Wire>::MIN + <i64 as Wire>::MIN;

    fn describe(schema: &mut WireSchema) -> u64 {
        let fields = WireSchema::mix(
            <u32 as Wire>::describe(schema),
            <i64 as Wire>::describe(schema),
        );
        WireSchema::mix(fields, <Identifier as Wire>::describe(schema))
    }

    fn put(&self, out: &mut Writer) {
        out.put(&self.kind.tag());
        out.put(&self.amount);
        if !self.is_empty()
            && let Some(resource) = &self.resource
        {
            out.put(resource);
        }
    }

    fn take(input: &mut Reader<'_>) -> Result<Self, WireError> {
        let kind = ResourceKind::from_tag(input.take::<u32>()?);
        let amount = input.take::<i64>()?;
        if amount <= 0 {
            return Ok(Self::empty(kind));
        }
        Ok(Self {
            kind,
            amount,
            resource: Some(input.take()?),
        })
    }
}

/// An item a QIO frequency keys by UUID (`UUIDItemResource`): the UUID its entries are stored
/// under and the item (`ItemResource.STREAM_CODEC`, sent as the item's registry id).
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct UUIDItemResourceWire {
    /// The UUID the frequency stores the item under (`UUIDItemResource#getUUID`).
    pub uuid: u128,
    /// The item itself, without a count (`UUIDItemResource#getItemType`).
    pub item: Identifier,
}

/// What a QIO item viewer shows (`BulkQIOData`): the frequency's contents, its capacities and the
/// total, sent inside the container's opening packet.
///
/// `BulkQIOData` is not a payload of its own: `QIOItemViewerContainer` writes it into its
/// container-open data and E16 reads it back. [`Self::encode`] and [`Self::decode`] are the
/// `encodeToPacket`/`fromPacket` pair, so a container can carry it in any packet that has a byte
/// tail; [`Self::to_wire`] is the same value as a `Wire` field.
#[derive(Clone, Debug, Default, PartialEq, Eq, mod_api::Wire)]
pub struct BulkQioData {
    /// The frequency's contents, one entry per stored item
    /// (`QIOItemTypeData`: UUID, item, count).
    pub inventory: Vec<(UUIDItemResourceWire, i64)>,
    /// How many items the frequency can hold (`getTotalItemCountCapacity`).
    pub count_capacity: i64,
    /// How many distinct item types the frequency can hold (`getTotalItemTypeCapacity`).
    pub type_capacity: i32,
    /// The number of items stored, summed over the entries (`totalItems`).
    pub total_items: i64,
}

impl BulkQioData {
    /// A viewer with no frequency (`BulkQIOData.INITIAL_SERVER`'s shape for a container with no
    /// frequency: empty, zero capacities).
    pub fn empty() -> Self {
        Self::default()
    }

    /// Reads the frequency's contents into a viewer value, summing the counts as `fromPacket`
    /// does.
    pub fn new(
        inventory: Vec<(UUIDItemResourceWire, i64)>,
        count_capacity: i64,
        type_capacity: i32,
    ) -> Self {
        let total_items = inventory.iter().map(|(_, count)| *count).sum();
        Self {
            inventory,
            count_capacity,
            type_capacity,
            total_items,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(raw: &str) -> Identifier {
        Identifier::parse(raw).expect("a valid id")
    }

    #[test]
    fn a_large_resource_stack_writes_its_amount_and_only_then_its_resource() {
        let stack = LargeResourceStackWire::new(ResourceKind::Fluid, id("minecraft:water"), 1_000);
        let mut writer = Writer::new();
        writer.put(&stack);
        assert!(writer.error().is_none());
        let bytes = writer.into_bytes();
        let mut expected = 1u32.to_le_bytes().to_vec(); // ResourceType.FLUID
        expected.extend_from_slice(&1_000i64.to_le_bytes());
        // The resource, as the identifier codec writes it (namespace, then path).
        let mut resource = Writer::new();
        resource.put(&id("minecraft:water"));
        expected.extend_from_slice(&resource.into_bytes());
        assert_eq!(bytes, expected);

        let empty = LargeResourceStackWire::empty(ResourceKind::Chemical);
        let mut writer = Writer::new();
        writer.put(&empty);
        let bytes = writer.into_bytes();
        // The tag and a zero amount; no resource follows.
        let mut expected = 2u32.to_le_bytes().to_vec();
        expected.extend_from_slice(&0i64.to_le_bytes());
        assert_eq!(bytes, expected);
    }

    #[test]
    fn an_empty_stack_decodes_back_without_a_resource() {
        let stack = LargeResourceStackWire::new(ResourceKind::Item, id("minecraft:stone"), 0);
        assert!(stack.is_empty());
        let mut writer = Writer::new();
        writer.put(&stack);
        let bytes = writer.into_bytes();
        let mut reader = Reader::new(&bytes);
        let decoded: LargeResourceStackWire = reader.take().expect("the stack decodes");
        assert_eq!(decoded, stack);
        assert_eq!(decoded.resource, None);
    }
}
