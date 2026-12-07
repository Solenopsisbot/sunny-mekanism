// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `common/inventory/container/sync` — the typed values a Mekanism menu tracks and synchronises.
//!
//! Java's `ISyncableData` is a getter/setter pair over a field with a remembered last value: the
//! menu asks every entry `isDirty()` each broadcast and sends the ones that moved. The port keeps
//! that shape ([`SyncableData`], [`Syncable`]) and adds the one thing Java never needed: an
//! *encoding* onto Sunrise's menu data slots, which carry one `i32` each.
//!
//! | Java | Width in data slots | Encoding |
//! |---|---:|---|
//! | `SyncableInt` | 1 | the value |
//! | `SyncableShort` | 1 | sign-extended |
//! | `SyncableByte` | 1 | sign-extended |
//! | `SyncableBoolean` | 1 | `0`/`1` |
//! | `SyncableFloat` | 1 | [`f32::to_bits`] |
//! | `SyncableEnum` | 1 | the ordinal |
//! | `SyncableRegistryEntry` | 1 | the registry id |
//! | `SyncableLong` | 2 | high, low |
//! | `SyncableDouble` | 2 | the bits of the `f64`, high, low |
//! | `SyncableBlockPos` | 4 | `1`/`0`, `x`, `y`, `z` |
//! | `SyncableItemStack` (count only) | 1 | the count ([`StackCount`]) |
//! | `SyncableLargeResourceStack` (amount only) | 2 | the `long` amount ([`ResourceAmount`]) |
//! | `SyncableItemStack` (type change), `SyncableResource`, `SyncableLargeResourceStack` (type change), `SyncableBlockPos` | — | a mod payload ([`PayloadSyncable`]): [`SyncableItemStack`], [`SyncableResource`], [`SyncableLargeResourceStack`], [`SyncableBlockPos`] |
//! | `SyncableByteArray`, `SyncableStreamCodec`, `SyncableFrequencyList` | — | a mod payload ([`PayloadSyncable`]) |
//!
//! Sunrise's own menu data is one `i32` per declared slot (`docs/modding/src/how-to/world/machine-menu-data.md`),
//! so a value wider than one slot is split here, in the same order every time, and the client joins
//! it back. A value too wide for data slots travels as a mod payload instead, which a menu records
//! with [`TrackedList::track_payload`]; [`SyncablePayload`] and its four aliases are the tracking
//! half and package C5's `PropertyData` is the transport.
//!
//! A tracked payload's getter may ask the same reader a scalar's does ([`TrackedList::attach`]):
//! [`MenuValue`] answers either the scalar a data slot carries or the bytes a payload entry does,
//! so a machine that owns its values states them once by name (`MenuPlan::track_payload_machine`,
//! W45).

use std::sync::{Arc, Mutex};

/// How a tracked value moved since the last observation (`ISyncableData.DirtyType`).
///
/// `Size` is Mekanism's optimisation for a stack: only its count changed, so only the count is
/// sent and the client keeps the item type it already has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DirtyType {
    /// Nothing changed since the last observation.
    #[default]
    Clean,
    /// Only the size of a stack changed.
    Size,
    /// The whole value changed.
    Dirty,
}

impl DirtyType {
    /// `DirtyType.get(dirty)`.
    pub const fn of_dirty(dirty: bool) -> Self {
        if dirty { Self::Dirty } else { Self::Clean }
    }

    /// Whether anything changed at all.
    pub const fn is_dirty(self) -> bool {
        !matches!(self, Self::Clean)
    }
}

/// One value kind a menu can carry in its data slots (`DataSlot`, `SyncableInt` and friends).
///
/// A value knows how many `i32` slots it needs ([`SyncValue::WIDTH`]) and how to move between the
/// two sides in that width. The implementations are the primitive types Java gives a `Syncable*`
/// class, so a menu states its value and the encoding is the same everywhere.
pub trait SyncValue: Clone + PartialEq + Send + Sync + 'static {
    /// How many menu data slots this value occupies.
    const WIDTH: usize;

    /// Writes this value into `out`, which holds exactly [`Self::WIDTH`] slots.
    fn encode(&self, out: &mut [i32]);

    /// Reads a value back from [`Self::WIDTH`] slots, or `None` when the slots do not encode one.
    fn decode(value: &[i32]) -> Option<Self>;

    /// How this value moved since `last`.
    fn dirty(&self, last: &Self) -> DirtyType {
        if self == last {
            DirtyType::Clean
        } else {
            DirtyType::Dirty
        }
    }

    /// The value a machine's own scalar carries, in this value's shape.
    ///
    /// A machine reports its live scalar as a [`MenuScalar`] and the tracked value picks the half
    /// that matches it (`MenuPlan::track_machine`); a shape a machine never states (an enum, a
    /// position) answers `None` and the tracker skips that sample.
    fn from_scalar(_scalar: MenuScalar) -> Option<Self> {
        None
    }
}

/// One scalar a machine's own tracked value holds, as the machine reports it
/// (`SyncableInt.create(this::getX, …)`).
///
/// The four shapes a machine's own menu value is: the getter reads the machine's field and the
/// tracker ([`TrackedList::attach`]) asks it by name, so a value does not need a shared cell beside
/// the machine it belongs to (`docs/briefs/wiring-8.md`, W41).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MenuScalar {
    /// A `boolean` (`SyncableBoolean`).
    Bool(bool),
    /// An `int` (`SyncableInt`).
    Int(i32),
    /// A `long` (`SyncableLong`).
    Long(i64),
    /// A `double` (`SyncableDouble`).
    Double(f64),
}

/// One value a machine answers for its own tracked entry, by the name the menu tracks it under:
/// the scalar a data slot carries ([`MenuScalar`]) or the value's `Wire` bytes for a payload entry.
///
/// Java's tracker holds a method reference on the tile and the value's `Syncable*` subclass decides
/// how it travels; the port keeps the machine's one reader ([`MenuOwner`]) and answers both shapes
/// from it, so a family adds no second cell for a wide value (`docs/briefs/wiring-9.md`, W45).
#[derive(Clone, Debug, PartialEq)]
pub enum MenuValue {
    /// A value that travels in menu data slots (`SyncableInt`, `SyncableBoolean`, …).
    Scalar(MenuScalar),
    /// A payload value's `Wire` bytes (`SyncableItemStack`'s whole stack, `SyncableResource`, …).
    Payload(Vec<u8>),
}

/// Splits a `long` into its two data slots: the high half first, as the wire order every caller
/// reads back.
pub const fn split_long(value: i64) -> [i32; 2] {
    [(value >> 32) as i32, value as i32]
}

/// Joins [`split_long`]'s two slots back into the `long`.
pub const fn join_long(high: i32, low: i32) -> i64 {
    ((high as i64) << 32) | (low as u32 as i64)
}

impl SyncValue for i32 {
    const WIDTH: usize = 1;

    fn encode(&self, out: &mut [i32]) {
        out[0] = *self;
    }

    fn decode(value: &[i32]) -> Option<Self> {
        value.first().copied()
    }

    fn from_scalar(scalar: MenuScalar) -> Option<Self> {
        match scalar {
            MenuScalar::Int(value) => Some(value),
            _ => None,
        }
    }
}

impl SyncValue for i16 {
    const WIDTH: usize = 1;

    fn encode(&self, out: &mut [i32]) {
        out[0] = i32::from(*self);
    }

    fn decode(value: &[i32]) -> Option<Self> {
        i16::try_from(value.first().copied()?).ok()
    }
}

impl SyncValue for i8 {
    const WIDTH: usize = 1;

    fn encode(&self, out: &mut [i32]) {
        out[0] = i32::from(*self);
    }

    fn decode(value: &[i32]) -> Option<Self> {
        i8::try_from(value.first().copied()?).ok()
    }
}

impl SyncValue for bool {
    const WIDTH: usize = 1;

    fn encode(&self, out: &mut [i32]) {
        out[0] = i32::from(*self);
    }

    fn decode(value: &[i32]) -> Option<Self> {
        match value.first()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    fn from_scalar(scalar: MenuScalar) -> Option<Self> {
        match scalar {
            MenuScalar::Bool(value) => Some(value),
            _ => None,
        }
    }
}

/// A `float` travels as its bits, so it round-trips exactly (Java's `FloatPropertyData` sends the
/// `float` itself, and the port has one `i32` to put it in).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FloatBits(pub f32);

impl SyncValue for FloatBits {
    const WIDTH: usize = 1;

    fn encode(&self, out: &mut [i32]) {
        out[0] = self.0.to_bits() as i32;
    }

    fn decode(value: &[i32]) -> Option<Self> {
        Some(Self(f32::from_bits(value.first().copied()? as u32)))
    }
}

impl SyncValue for i64 {
    const WIDTH: usize = 2;

    fn encode(&self, out: &mut [i32]) {
        out[..2].copy_from_slice(&split_long(*self));
    }

    fn decode(value: &[i32]) -> Option<Self> {
        Some(join_long(value.first().copied()?, value.get(1).copied()?))
    }

    fn from_scalar(scalar: MenuScalar) -> Option<Self> {
        match scalar {
            MenuScalar::Long(value) => Some(value),
            _ => None,
        }
    }
}

/// A `double`, the shape a machine's own `SyncableDouble` field has.
///
/// It encodes exactly as [`DoubleBits`] does (two slots, the `long` bits high then low), so a
/// machine may state its loss as an `f64` and a client decode it as either.
impl SyncValue for f64 {
    const WIDTH: usize = 2;

    fn encode(&self, out: &mut [i32]) {
        out[..2].copy_from_slice(&split_long(self.to_bits() as i64));
    }

    fn decode(value: &[i32]) -> Option<Self> {
        Some(f64::from_bits(
            join_long(value.first().copied()?, value.get(1).copied()?) as u64,
        ))
    }

    fn from_scalar(scalar: MenuScalar) -> Option<Self> {
        match scalar {
            MenuScalar::Double(value) => Some(value),
            _ => None,
        }
    }
}

/// A `double`, which needs a `long`'s two slots plus the bit juggling.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DoubleBits(pub f64);

impl SyncValue for DoubleBits {
    const WIDTH: usize = 2;

    fn encode(&self, out: &mut [i32]) {
        out[..2].copy_from_slice(&split_long(self.0.to_bits() as i64));
    }

    fn decode(value: &[i32]) -> Option<Self> {
        Some(Self(f64::from_bits(
            join_long(value.first().copied()?, value.get(1).copied()?) as u64,
        )))
    }
}

/// A block position, which may be absent (`SyncableBlockPos`'s `@Nullable BlockPos`).
///
/// Four slots: whether one is set, then `x`, `y` and `z`. Java sends the position as one
/// `BlockPosPropertyData`; the port needs the presence flag because a `BlockPos` has no value that
/// means "absent".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SyncBlockPos(pub Option<[i32; 3]>);

impl SyncValue for SyncBlockPos {
    const WIDTH: usize = 4;

    fn encode(&self, out: &mut [i32]) {
        match self.0 {
            None => out[..4].fill(0),
            Some([x, y, z]) => {
                out[0] = 1;
                out[1] = x;
                out[2] = y;
                out[3] = z;
            }
        }
    }

    fn decode(value: &[i32]) -> Option<Self> {
        match *value.first()? {
            0 => Some(Self(None)),
            1 => Some(Self(Some([*value.get(1)?, *value.get(2)?, *value.get(3)?]))),
            _ => None,
        }
    }
}

/// The count of a stack (`SyncableItemStack`'s `SIZE` half): only a count change is reported, so the
/// client only replaces the number and keeps the type it was sent earlier.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StackCount(pub i32);

impl SyncValue for StackCount {
    const WIDTH: usize = 1;

    fn encode(&self, out: &mut [i32]) {
        out[0] = self.0;
    }

    fn decode(value: &[i32]) -> Option<Self> {
        Some(Self(value.first().copied()?))
    }

    fn dirty(&self, last: &Self) -> DirtyType {
        if self == last {
            DirtyType::Clean
        } else {
            DirtyType::Size
        }
    }
}

/// The amount of a resource stack (`SyncableLargeResourceStack`'s `SIZE` half), the `long` twin of
/// [`StackCount`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResourceAmount(pub i64);

impl SyncValue for ResourceAmount {
    const WIDTH: usize = 2;

    fn encode(&self, out: &mut [i32]) {
        out[..2].copy_from_slice(&split_long(self.0));
    }

    fn decode(value: &[i32]) -> Option<Self> {
        Some(Self(join_long(
            value.first().copied()?,
            value.get(1).copied()?,
        )))
    }

    fn dirty(&self, last: &Self) -> DirtyType {
        if self == last {
            DirtyType::Clean
        } else {
            DirtyType::Size
        }
    }
}

/// One tracked value of a menu (`ISyncableData`).
///
/// The menu keeps these in a [`TrackedList`], asks each `is_dirty` on every broadcast and hands the
/// [`Dirty`](DirtyType::Dirty) ones to the client as data slots.
pub trait SyncableData: Send {
    /// How many menu data slots this entry occupies; `0` for a payload entry, which travels in its
    /// own message instead.
    fn width(&self) -> usize;

    /// Reads the current value, remembers it and says how it moved since the last read
    /// (`ISyncableData.isDirty`).
    fn is_dirty(&mut self) -> DirtyType;

    /// Writes the current value into `out`, exactly [`Self::width`] slots.
    fn encode(&self, out: &mut [i32]);

    /// Applies a value the server sent to this side (`handleWindowProperty`). Returns whether it
    /// was applied: a value out of range for the slot is dropped, as Java's cast-and-set is.
    fn apply(&mut self, value: &[i32]) -> bool;
}

type Getter<T> = Box<dyn Fn() -> T + Send + Sync>;
type Setter<T> = Box<dyn Fn(T) + Send + Sync>;

/// One value a menu reads from somewhere and writes back into that same place
/// (`SyncableInt.create(getter, setter)` and every sibling).
///
/// The port keeps Java's getter/setter pair rather than owning a cell, because the value lives on
/// the machine, the item or the player, not on the tracker. [`Syncable::of_cell`] is the common
/// case where it *is* the tracker's own cell.
pub struct Syncable<T: SyncValue> {
    get: Getter<T>,
    set: Setter<T>,
    last: T,
}

impl<T: SyncValue> Syncable<T> {
    /// Creates a tracked value with the value both sides start from: Java's `defaultValue` on a
    /// `SyncableEnum`, and the type's default (`0`, `false`, empty) on the primitive syncables.
    pub fn create(
        initial: T,
        get: impl Fn() -> T + Send + Sync + 'static,
        set: impl Fn(T) + Send + Sync + 'static,
    ) -> Self {
        Self {
            get: Box::new(get),
            set: Box::new(set),
            last: initial,
        }
    }

    /// A tracked value over a shared cell, which is Java's `create(int[] array, int idx)` and the
    /// shape a menu uses for data it computes itself.
    pub fn of_cell(cell: Arc<Mutex<T>>) -> Self {
        let initial = cell.lock().expect("sync cell poisoned").clone();
        let read = Arc::clone(&cell);
        let write = Arc::clone(&cell);
        Self::create(
            initial,
            move || read.lock().expect("sync cell poisoned").clone(),
            move |value| *write.lock().expect("sync cell poisoned") = value,
        )
    }

    /// The current value (`get`).
    pub fn get(&self) -> T {
        (self.get)()
    }

    /// Writes the value back (`set`).
    pub fn set(&self, value: T) {
        (self.set)(value);
    }
}

impl<T: SyncValue> SyncableData for Syncable<T> {
    fn width(&self) -> usize {
        T::WIDTH
    }

    fn is_dirty(&mut self) -> DirtyType {
        let current = self.get();
        let dirty = current.dirty(&self.last);
        if dirty.is_dirty() {
            self.last = current;
        }
        dirty
    }

    fn encode(&self, out: &mut [i32]) {
        assert_eq!(out.len(), T::WIDTH, "a syncable writes exactly its width");
        self.get().encode(out);
    }

    fn apply(&mut self, value: &[i32]) -> bool {
        match T::decode(value) {
            Some(decoded) => {
                self.set(decoded);
                true
            }
            None => false,
        }
    }
}

/// A value a menu sends by its ordinal (`SyncableEnum`), as every Mekanism mode, tier and status
/// enum does.
pub trait SyncOrdinal: Copy + PartialEq + Send + Sync + 'static {
    /// The value's ordinal on the wire (`Enum.ordinal`).
    fn ordinal(self) -> i32;

    /// The value an ordinal names (Java's `IntFunction<ENUM> decoder`, which throws for an
    /// unknown one; the port answers `None` and the client keeps what it had).
    fn from_ordinal(ordinal: i32) -> Option<Self>;
}

/// An enum-valued tracked value (`SyncableEnum`).
pub struct SyncableEnum<T: SyncOrdinal> {
    get: Getter<T>,
    set: Setter<T>,
    last: T,
}

impl<T: SyncOrdinal> SyncableEnum<T> {
    /// Java's `SyncableEnum.create(decoder, defaultValue, getter, setter)`.
    pub fn create(
        default: T,
        get: impl Fn() -> T + Send + Sync + 'static,
        set: impl Fn(T) + Send + Sync + 'static,
    ) -> Self {
        Self {
            get: Box::new(get),
            set: Box::new(set),
            last: default,
        }
    }

    /// An enum-valued tracked value over a shared cell.
    pub fn of_cell(cell: Arc<Mutex<T>>) -> Self {
        let initial = *cell.lock().expect("sync cell poisoned");
        let read = Arc::clone(&cell);
        let write = Arc::clone(&cell);
        Self::create(
            initial,
            move || *read.lock().expect("sync cell poisoned"),
            move |value| *write.lock().expect("sync cell poisoned") = value,
        )
    }

    /// The current value.
    pub fn get(&self) -> T {
        (self.get)()
    }

    /// Writes the value back.
    pub fn set(&self, value: T) {
        (self.set)(value);
    }
}

impl<T: SyncOrdinal> SyncableData for SyncableEnum<T> {
    fn width(&self) -> usize {
        1
    }

    fn is_dirty(&mut self) -> DirtyType {
        let current = self.get();
        if current == self.last {
            DirtyType::Clean
        } else {
            self.last = current;
            DirtyType::Dirty
        }
    }

    fn encode(&self, out: &mut [i32]) {
        out[0] = self.get().ordinal();
    }

    fn apply(&mut self, value: &[i32]) -> bool {
        let Some(ordinal) = value.first().copied() else {
            return false;
        };
        match T::from_ordinal(ordinal) {
            Some(decoded) => {
                self.set(decoded);
                true
            }
            None => false,
        }
    }
}

/// A registry entry a menu sends by its registry id (`SyncableRegistryEntry`), which the client
/// turns back into the entry it knows under that id.
///
/// Java keys these by `Registry<V>`; the port keeps the registry lookup in the value
/// ([`RegistryEntry`]), so the tracker only ever moves an `i32` id.
pub trait SyncRegistryId: Copy + PartialEq + Send + Sync + 'static {
    /// The entry's registry id (`Registry.getId`).
    fn registry_id(self) -> i32;

    /// The entry a registry id names (`Registry.byId`), `None` when nothing is registered there.
    fn from_registry_id(id: i32) -> Option<Self>;
}

/// An entry of a registry, as a [`SyncValue`]: encoded by its id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegistryEntry<T: SyncRegistryId>(pub T);

impl<T: SyncRegistryId> SyncValue for RegistryEntry<T> {
    const WIDTH: usize = 1;

    fn encode(&self, out: &mut [i32]) {
        out[0] = self.0.registry_id();
    }

    fn decode(value: &[i32]) -> Option<Self> {
        Some(Self(T::from_registry_id(value.first().copied()?)?))
    }
}

/// A tracked value too wide for one menu data slot (`SyncableByteArray`, `SyncableStreamCodec`,
/// `SyncableFrequencyList`, and the full value of a `SyncableItemStack`, `SyncableResource` or
/// `SyncableLargeResourceStack`): Java sends one `ByteArrayPropertyData` carrying a `StreamCodec`
/// payload.
///
/// Sunrise's menu data slots are `i32` each, so these values need a mod payload, which is package
/// C5's. The tracker keeps them, reports when they changed and hands out the bytes, so a menu's
/// value list stays complete and the transport can be plugged in without touching a menu.
/// [`TrackedList::take_dirty`] reports them separately from the data slots.
pub trait PayloadSyncable: Send {
    /// Reads the current value, remembers it and says whether it moved (`isDirty`, compared by
    /// value or by hash as Java does for the byte-shaped ones).
    fn is_dirty(&mut self) -> DirtyType;

    /// The bytes the payload carries (`getPropertyData`'s encoded form).
    fn payload(&self) -> Vec<u8>;

    /// Applies bytes that arrived from the server (`set(registryAccess, rawData)`).
    fn apply_payload(&mut self, bytes: &[u8]) -> bool;
}

/// A byte-array tracked value (`SyncableByteArray`), dirtied by comparing the array's hash as Java
/// does. Its setter receives whatever the payload decoded.
pub struct SyncableBytes {
    get: Box<dyn Fn() -> Vec<u8> + Send + Sync>,
    set: Box<dyn Fn(Vec<u8>) + Send + Sync>,
    last_hash: u64,
}

impl SyncableBytes {
    /// Creates a byte-array tracked value.
    pub fn create(
        get: impl Fn() -> Vec<u8> + Send + Sync + 'static,
        set: impl Fn(Vec<u8>) + Send + Sync + 'static,
    ) -> Self {
        Self {
            get: Box::new(get),
            set: Box::new(set),
            // Java starts at hash 0, the "nothing seen yet" value.
            last_hash: 0,
        }
    }

    /// The current bytes.
    pub fn get(&self) -> Vec<u8> {
        (self.get)()
    }
}

/// Java's `Arrays.hashCode`: 31-based, starting at 1, over the signed bytes.
fn java_array_hash(bytes: &[u8]) -> i32 {
    let mut hash = 1i32;
    for byte in bytes {
        hash = hash.wrapping_mul(31).wrapping_add(i32::from(*byte as i8));
    }
    hash
}

/// A tracked value that travels as a mod payload, encoded by its own `Wire` form
/// (`SyncableItemStack`'s whole stack, `SyncableResource`, `SyncableLargeResourceStack`'s type
/// change and `SyncableBlockPos`).
///
/// Java's `SyncableStreamCodec` is the same shape: a getter, a setter and a remembered last value,
/// with the bytes the value's stream codec writes as the payload. Here the codec is the mod API's
/// [`Wire`](mod_api::wire::Wire) form of `T`, which is also what
/// [`PayloadSyncable::payload`] hands the transport, so a `PropertyData` of the matching shape
/// applies straight through [`TrackedList::apply_payload`].
///
/// `T` is the shape `PropertyData` carries, not the value the menu holds: an item stack is an
/// `Option<ItemStack>` (an empty slot is `None`), a position an `Option<BlockPos>`.
pub struct SyncablePayload<T> {
    get: Box<dyn Fn() -> T + Send + Sync>,
    set: Box<dyn Fn(T) + Send + Sync>,
    last: Option<T>,
}

impl<T> SyncablePayload<T> {
    /// Creates a payload-tracked value from its getter and its setter (`create`).
    ///
    /// The remembered value starts at `None`, which Java's `Syncable*` do too: the first
    /// `is_dirty` reports `Dirty` so the client receives the value even when it is the default.
    pub fn create(
        get: impl Fn() -> T + Send + Sync + 'static,
        set: impl Fn(T) + Send + Sync + 'static,
    ) -> Self {
        Self {
            get: Box::new(get),
            set: Box::new(set),
            last: None,
        }
    }
}

impl<T> PayloadSyncable for SyncablePayload<T>
where
    T: Clone + PartialEq + Send + 'static + mod_api::wire::Wire,
{
    fn is_dirty(&mut self) -> DirtyType {
        let value = (self.get)();
        if self.last.as_ref() == Some(&value) {
            DirtyType::Clean
        } else {
            self.last = Some(value);
            DirtyType::Dirty
        }
    }

    fn payload(&self) -> Vec<u8> {
        let mut writer = mod_api::wire::Writer::new();
        writer.put(&(self.get)());
        writer.into_bytes()
    }

    fn apply_payload(&mut self, bytes: &[u8]) -> bool {
        let mut reader = mod_api::wire::Reader::new(bytes);
        let Ok(value) = reader.take::<T>() else {
            return false;
        };
        (self.set)(value);
        true
    }
}

/// A menu's tracked item stack (`SyncableItemStack`'s whole-value payload).
pub type SyncableItemStack = SyncablePayload<Option<mod_api::ItemStack>>;

/// A menu's tracked resource (`SyncableResource`): the value it names, by registry id.
pub type SyncableResource = SyncablePayload<mod_api::Identifier>;

/// A menu's tracked resource stack (`SyncableLargeResourceStack`): the resource its amount belongs
/// to, which is the half that travels as a payload; the amount itself is [`ResourceAmount`]'s two
/// data slots.
pub type SyncableLargeResourceStack = SyncablePayload<Option<mod_api::Identifier>>;

/// A menu's tracked block position (`SyncableBlockPos`'s whole-value payload).
pub type SyncableBlockPos = SyncablePayload<Option<mod_api::BlockPos>>;

impl PayloadSyncable for SyncableBytes {
    fn is_dirty(&mut self) -> DirtyType {
        let hash = u64::from(java_array_hash(&self.get()).cast_unsigned());
        if hash == self.last_hash {
            DirtyType::Clean
        } else {
            self.last_hash = hash;
            DirtyType::Dirty
        }
    }

    fn payload(&self) -> Vec<u8> {
        // Java copies the array so a payload never shares storage with the value.
        self.get()
    }

    fn apply_payload(&mut self, bytes: &[u8]) -> bool {
        (self.set)(bytes.to_vec());
        true
    }
}

/// One data slot the server changed, as `ClientboundContainerSetDataPacket` carries it: the slot
/// index and its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DataSlotUpdate {
    /// The menu data slot's index.
    pub slot: i32,
    /// The value it now holds.
    pub value: i32,
}

/// Everything a broadcast has to send: the data slots that moved, and the payloads that did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncUpdate {
    /// The data slots to send, in tracked order.
    pub data: Vec<DataSlotUpdate>,
    /// The payloads to send: property index and its bytes, in tracked order.
    pub payloads: Vec<(i32, Vec<u8>)>,
}

impl SyncUpdate {
    fn append_words(out: &mut Vec<DataSlotUpdate>, first: i32, words: Vec<i32>) {
        out.extend(
            words
                .into_iter()
                .enumerate()
                .map(|(offset, value)| DataSlotUpdate {
                    slot: first + offset as i32,
                    value,
                }),
        );
    }

    /// Whether there is nothing to send.
    pub fn is_empty(&self) -> bool {
        self.data.is_empty() && self.payloads.is_empty()
    }
}

/// Where a tracked value ended up: its property index and, when it uses data slots, its first one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tracked {
    /// The entry's position in the tracked list, Java's `property` index.
    pub property: i32,
    /// The first menu data slot it occupies, or `None` for a payload entry.
    pub slot: Option<i32>,
    /// How many data slots it occupies (`0` for a payload entry).
    pub width: usize,
}

struct FixedEntry {
    slot: i32,
    sync: Box<dyn SyncableData>,
}

type Sample = Box<dyn FnMut(bool, i32, &mut SyncUpdate) + Send>;

enum Entry {
    Fixed(FixedEntry),
    Payload(Box<dyn PayloadSyncable>),
    /// Server-side getter with no value to send until its first successful sample.
    Sampled(Sample),
}

/// The one reader a machine's own tracked values ask for their live value, by the name the menu
/// tracks them under (`TrackedList::attach`): a scalar's value or a payload's bytes
/// ([`MenuValue`]).
pub type MenuOwner = Arc<dyn Fn(&str) -> Option<MenuValue> + Send + Sync>;

/// A menu's tracked values, in registration order (`MekanismContainer.trackedData`).
///
/// Java indexes the list by the entry's position, which is also the property index its
/// `PacketUpdateContainer` names. The port keeps that index and adds each fixed-width entry's data
/// slot range, which advances by the entry's width. A payload entry takes a property index but no
/// data slot, because it does not travel in them.
#[derive(Default)]
pub struct TrackedList {
    entries: Vec<Entry>,
    next_slot: i32,
    /// Values tracked for one thing inside the menu (Java's `specificTrackedData`), by an opaque
    /// key the caller chooses.
    specific: Vec<(u64, Vec<Tracked>)>,
    /// The machine behind a tracked value of its own (`MenuPlan::track_machine` and
    /// `MenuPlan::track_payload_machine`), or `None` for a list built where there is no machine
    /// (the client's plan).
    ///
    /// It is inert data: `take_dirty`/`take_all`/`apply_*` never call it; a tracked getter does.
    owner: Option<MenuOwner>,
}

impl TrackedList {
    /// An empty list.
    pub fn new() -> Self {
        Self::default()
    }

    /// Attaches the machine a tracked value of its own reads its live value from, by name: a
    /// scalar's value in menu data slots or a payload's bytes ([`MenuValue`]).
    ///
    /// The menu list must not keep the machine alive, so the caller hands a closure over a weak
    /// handle (`MachinePart::store_menu_values`).
    pub fn attach(&mut self, owner: MenuOwner) {
        self.owner = Some(owner);
    }

    /// Whether a machine is attached to read its own values from.
    pub fn attached(&self) -> bool {
        self.owner.is_some()
    }

    /// The attached machine's reader, for a tracked value that reads it
    /// (`MenuPlan::track_machine`, `MenuPlan::track_payload_machine`).
    pub fn owner(&self) -> Option<MenuOwner> {
        self.owner.clone()
    }

    /// Tracks `sync` (`MekanismContainer.track`), returning where it landed.
    pub fn track(&mut self, sync: impl SyncableData + 'static) -> Tracked {
        self.track_boxed(Box::new(sync))
    }

    /// Tracks a value that needs a mod payload rather than data slots.
    pub fn track_payload(&mut self, sync: impl PayloadSyncable + 'static) -> Tracked {
        let property = self.entries.len() as i32;
        self.entries.push(Entry::Payload(Box::new(sync)));
        Tracked {
            property,
            slot: None,
            width: 0,
        }
    }

    /// Tracks a server-side scalar. Sample once per broadcast, emitting its words together.
    pub fn track_sampled<T: SyncValue>(
        &mut self,
        get: impl Fn() -> Option<T> + Send + 'static,
    ) -> Tracked {
        let slot = self.next_slot;
        self.track_sample(T::WIDTH, get, move |value, _, update| {
            let mut words = vec![0; T::WIDTH];
            value.encode(&mut words);
            SyncUpdate::append_words(&mut update.data, slot, words);
        })
    }

    /// Tracks a server-side payload. An unavailable sample has no wire representation.
    pub fn track_sampled_payload<T: PartialEq + Send + mod_api::wire::Wire + 'static>(
        &mut self,
        get: impl Fn() -> Option<T> + Send + 'static,
    ) -> Tracked {
        self.track_sample(0, get, |value, property, update| {
            let mut writer = mod_api::wire::Writer::new();
            writer.put(value);
            update.payloads.push((property, writer.into_bytes()));
        })
    }

    fn track_sample<T: PartialEq + Send + 'static>(
        &mut self,
        width: usize,
        get: impl Fn() -> Option<T> + Send + 'static,
        emit: impl Fn(&T, i32, &mut SyncUpdate) + Send + 'static,
    ) -> Tracked {
        let tracked = Tracked {
            property: self.entries.len() as i32,
            slot: (width != 0).then_some(self.next_slot),
            width,
        };
        self.next_slot += width as i32;
        let mut last = None;
        self.entries
            .push(Entry::Sampled(Box::new(move |all, property, update| {
                if let Some(current) = get() {
                    if all || last.as_ref() != Some(&current) {
                        emit(&current, property, update);
                        last = Some(current);
                    }
                } else if all && let Some(previous) = &last {
                    emit(previous, property, update);
                }
            })));
        tracked
    }

    fn track_boxed(&mut self, sync: Box<dyn SyncableData>) -> Tracked {
        let property = self.entries.len() as i32;
        let width = sync.width();
        let slot = self.next_slot;
        self.next_slot += width as i32;
        self.entries.push(Entry::Fixed(FixedEntry { slot, sync }));
        Tracked {
            property,
            slot: Some(slot),
            width,
        }
    }

    /// How many property indices the list has handed out.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether nothing is tracked.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The next data slot index a newly tracked fixed-width value would take.
    pub fn next_slot(&self) -> i32 {
        self.next_slot
    }

    /// Asks every entry whether it moved and returns what to send (`broadcastChanges`' dirty scan).
    pub fn take_dirty(&mut self) -> SyncUpdate {
        self.collect(false)
    }

    /// Sends each available property, including unchanged values, for a new viewer.
    pub fn take_all(&mut self) -> SyncUpdate {
        self.collect(true)
    }

    fn collect(&mut self, all: bool) -> SyncUpdate {
        let mut update = SyncUpdate::default();
        for (index, entry) in self.entries.iter_mut().enumerate() {
            match entry {
                Entry::Fixed(fixed) => {
                    if fixed.sync.is_dirty().is_dirty() || all {
                        fixed.push_all(&mut update.data);
                    }
                }
                Entry::Payload(sync) => {
                    if sync.is_dirty().is_dirty() || all {
                        update.payloads.push((index as i32, sync.payload()));
                    }
                }
                Entry::Sampled(sample) => sample(all, index as i32, &mut update),
            }
        }
        update
    }

    /// Applies a data slot the server sent (`handleWindowProperty(short, int)`). Returns whether a
    /// tracked value accepted it.
    pub fn apply_data_slot(&mut self, slot: i32, value: i32) -> bool {
        let Some(entry) = self.entries.iter_mut().find_map(|entry| match entry {
            Entry::Fixed(fixed) if fixed.covers(slot) => Some(fixed),
            _ => None,
        }) else {
            return false;
        };
        entry.apply(slot, value)
    }

    /// Applies a payload the server sent (`handleWindowProperty(short, byte[])`).
    pub fn apply_payload(&mut self, property: i32, bytes: &[u8]) -> bool {
        match self.entries.get_mut(property as usize) {
            Some(Entry::Payload(sync)) => sync.apply_payload(bytes),
            _ => false,
        }
    }

    /// Tracks a set of values for one thing inside the menu and sends them all
    /// (`startTrackingServer`): Java offsets the initial send by the number of entries already
    /// tracked, which the port takes from the next free data slot.
    pub fn start_tracking(
        &mut self,
        key: u64,
        syncables: Vec<Box<dyn SyncableData>>,
    ) -> SyncUpdate {
        let mut update = SyncUpdate::default();
        let mut tracked = Vec::with_capacity(syncables.len());
        for sync in syncables {
            let first = self.track_boxed(sync);
            if let Some(Entry::Fixed(fixed)) = self.entries.get(first.property as usize) {
                // The initial send carries every value even if it equals the remembered one,
                // because the client has not seen this tracker before.
                fixed.push_all(&mut update.data);
            }
            tracked.push(first);
        }
        self.specific.push((key, tracked));
        update
    }

    /// Stops tracking the values tracked under `key` (`stopTracking`).
    ///
    /// Java removes the entries from its list, which moves every later entry's property index down.
    /// The port removes them too, but never renumbers a data slot: a slot the client has seen keeps
    /// its meaning, so the freed ones simply go unused.
    pub fn stop_tracking(&mut self, key: u64) -> bool {
        let Some(index) = self.specific.iter().position(|(found, _)| *found == key) else {
            return false;
        };
        let (_, tracked) = self.specific.remove(index);
        // Highest property index first, so removing one never moves another's index.
        let mut properties: Vec<i32> = tracked.iter().map(|entry| entry.property).collect();
        properties.sort_unstable_by(|a, b| b.cmp(a));
        for property in properties {
            self.entries.remove(property as usize);
        }
        true
    }

    /// Where the values tracked under `key` start, for a test or a diagnostic.
    pub fn specific(&self, key: u64) -> Option<&[Tracked]> {
        self.specific
            .iter()
            .find(|(found, _)| *found == key)
            .map(|(_, tracked)| tracked.as_slice())
    }
}

impl FixedEntry {
    fn covers(&self, slot: i32) -> bool {
        slot >= self.slot && slot < self.slot + self.sync.width() as i32
    }

    fn push_all(&self, out: &mut Vec<DataSlotUpdate>) {
        let mut value = vec![0i32; self.sync.width()];
        self.sync.encode(&mut value);
        SyncUpdate::append_words(out, self.slot, value);
    }

    fn apply(&mut self, slot: i32, value: i32) -> bool {
        // A wide value arrives one slot at a time; the port reassembles the value from the slots it
        // already holds plus the one that arrived, as Java's `set(long)` expects the whole `long`.
        let mut assembled = vec![0i32; self.sync.width()];
        self.sync.encode(&mut assembled);
        assembled[(slot - self.slot) as usize] = value;
        self.sync.apply(&assembled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell<T: SyncValue>(value: T) -> Arc<Mutex<T>> {
        Arc::new(Mutex::new(value))
    }

    #[test]
    fn a_long_takes_two_slots_high_then_low() {
        // 0x0000_0001_0000_0002 is 1 in its high half and 2 in its low one.
        let mut out = [0i32; 2];
        (0x0000_0001_0000_0002i64).encode(&mut out);
        assert_eq!(out, [1, 2]);
        assert_eq!(i64::decode(&out), Some(0x0000_0001_0000_0002));
        // A negative long keeps its sign through the round trip.
        let mut out = [0i32; 2];
        (-5i64).encode(&mut out);
        assert_eq!(out, [-1, -5]);
        assert_eq!(i64::decode(&out), Some(-5));
        assert_eq!(split_long(7), [0, 7]);
        assert_eq!(join_long(0, 7), 7);
    }

    #[test]
    fn a_double_a_float_and_a_block_position_round_trip_exactly() {
        for value in [0.0f64, 1.5, -2.25, f64::MIN_POSITIVE, f64::MAX] {
            let mut out = [0i32; 2];
            DoubleBits(value).encode(&mut out);
            assert_eq!(DoubleBits::decode(&out), Some(DoubleBits(value)));
        }
        for value in [0.0f32, 1.5, -2.25, f32::MIN_POSITIVE] {
            let mut out = [0i32; 1];
            FloatBits(value).encode(&mut out);
            assert_eq!(FloatBits::decode(&out), Some(FloatBits(value)));
        }
        for value in [None, Some([0, 64, 0]), Some([-1, -64, 299_999_999])] {
            let mut out = [0i32; 4];
            SyncBlockPos(value).encode(&mut out);
            assert_eq!(SyncBlockPos::decode(&out), Some(SyncBlockPos(value)));
        }
        // An absent position sends four zeros, and a presence flag that is neither 0 nor 1 is
        // refused rather than read as one.
        let mut out = [9i32; 4];
        SyncBlockPos(None).encode(&mut out);
        assert_eq!(out, [0, 0, 0, 0]);
        assert_eq!(SyncBlockPos::decode(&[2, 0, 0, 0]), None);
    }

    #[test]
    fn the_small_integers_sign_extend_into_their_slot() {
        let mut out = [0i32; 1];
        (-1i8).encode(&mut out);
        assert_eq!(out, [-1]);
        (-300i16).encode(&mut out);
        assert_eq!(out, [-300]);
        assert_eq!(i8::decode(&[200]), None);
        assert_eq!(i16::decode(&[70_000]), None);
        assert!(bool::decode(&[0]).is_some_and(|value| !value));
        assert!(bool::decode(&[1]).is_some_and(|value| value));
        assert_eq!(bool::decode(&[2]), None);
    }

    #[test]
    fn a_stack_count_that_changed_is_only_a_size_change() {
        let last = StackCount(64);
        assert_eq!(StackCount(64).dirty(&last), DirtyType::Clean);
        assert_eq!(StackCount(63).dirty(&last), DirtyType::Size);
        let last = ResourceAmount(1000);
        assert_eq!(ResourceAmount(1000).dirty(&last), DirtyType::Clean);
        assert_eq!(ResourceAmount(999).dirty(&last), DirtyType::Size);
        // A plain value reports a whole change.
        assert_eq!(7i32.dirty(&7), DirtyType::Clean);
        assert_eq!(7i32.dirty(&8), DirtyType::Dirty);
    }

    #[test]
    fn a_tracked_value_reports_each_change_once() {
        let value = cell(5i32);
        let mut syncable = Syncable::of_cell(Arc::clone(&value));
        // The first observation matches the value it started with.
        assert_eq!(syncable.is_dirty(), DirtyType::Clean);
        *value.lock().unwrap() = 6;
        assert_eq!(syncable.is_dirty(), DirtyType::Dirty);
        assert_eq!(syncable.is_dirty(), DirtyType::Clean);
        // A value that arrived from the server writes back through the setter.
        let remote = cell(0i32);
        let mut syncable = Syncable::of_cell(Arc::clone(&remote));
        assert!(syncable.apply(&[42]));
        assert_eq!(*remote.lock().unwrap(), 42);
    }

    #[test]
    fn an_enum_travels_as_its_ordinal_and_keeps_what_it_has_for_an_unknown_one() {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Mode {
            Empty,
            Filled,
            Draining,
        }
        impl SyncOrdinal for Mode {
            fn ordinal(self) -> i32 {
                match self {
                    Self::Empty => 0,
                    Self::Filled => 1,
                    Self::Draining => 2,
                }
            }

            fn from_ordinal(ordinal: i32) -> Option<Self> {
                match ordinal {
                    0 => Some(Self::Empty),
                    1 => Some(Self::Filled),
                    2 => Some(Self::Draining),
                    _ => None,
                }
            }
        }
        let mode = Arc::new(Mutex::new(Mode::Empty));
        let mut syncable = SyncableEnum::of_cell(Arc::clone(&mode));
        *mode.lock().unwrap() = Mode::Draining;
        assert_eq!(syncable.is_dirty(), DirtyType::Dirty);
        let mut out = [0i32; 1];
        syncable.encode(&mut out);
        assert_eq!(out, [2]);
        // An ordinal this build does not know leaves the value alone.
        assert!(!syncable.apply(&[9]));
        assert_eq!(*mode.lock().unwrap(), Mode::Draining);
        assert!(syncable.apply(&[1]));
        assert_eq!(*mode.lock().unwrap(), Mode::Filled);
    }

    #[test]
    fn a_registry_entry_travels_as_its_id() {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        struct Entry(i32);
        impl SyncRegistryId for Entry {
            fn registry_id(self) -> i32 {
                self.0
            }

            fn from_registry_id(id: i32) -> Option<Self> {
                (id >= 0).then_some(Self(id))
            }
        }
        let entry = cell(RegistryEntry(Entry(3)));
        let mut syncable = Syncable::of_cell(Arc::clone(&entry));
        let mut out = [0i32; 1];
        syncable.encode(&mut out);
        assert_eq!(out, [3]);
        assert!(!syncable.apply(&[-1]));
        assert_eq!(*entry.lock().unwrap(), RegistryEntry(Entry(3)));
        assert!(syncable.apply(&[7]));
        assert_eq!(*entry.lock().unwrap(), RegistryEntry(Entry(7)));
    }

    #[test]
    fn the_tracked_list_numbers_its_slots_by_width() {
        let mut tracked = TrackedList::new();
        let int = tracked.track(Syncable::of_cell(cell(1i32)));
        let long = tracked.track(Syncable::of_cell(cell(2i64)));
        let flag = tracked.track(Syncable::of_cell(cell(false)));
        let pos = tracked.track(Syncable::of_cell(cell(SyncBlockPos(None))));
        assert_eq!(int.slot, Some(0));
        assert_eq!(long.slot, Some(1));
        assert_eq!(flag.slot, Some(3));
        assert_eq!(pos.slot, Some(4));
        assert_eq!(tracked.next_slot(), 8);
        assert_eq!(tracked.len(), 4);
    }

    #[test]
    fn a_broadcast_sends_only_what_moved_and_an_initial_send_sends_everything() {
        let int = cell(1i32);
        let long = cell(2i64);
        let mut tracked = TrackedList::new();
        tracked.track(Syncable::of_cell(Arc::clone(&int)));
        tracked.track(Syncable::of_cell(Arc::clone(&long)));
        // Nothing moved yet.
        assert!(tracked.take_dirty().is_empty());
        // The initial send carries every value.
        assert_eq!(
            tracked.take_all().data,
            vec![
                DataSlotUpdate { slot: 0, value: 1 },
                DataSlotUpdate { slot: 1, value: 0 },
                DataSlotUpdate { slot: 2, value: 2 },
            ]
        );
        *long.lock().unwrap() = 0x0000_0003_0000_0004;
        assert_eq!(
            tracked.take_dirty().data,
            vec![
                DataSlotUpdate { slot: 1, value: 3 },
                DataSlotUpdate { slot: 2, value: 4 },
            ]
        );
        assert!(tracked.take_dirty().is_empty());
    }

    #[test]
    fn a_wide_value_arrives_one_slot_at_a_time_and_is_put_back_together() {
        let long = cell(0i64);
        let mut tracked = TrackedList::new();
        tracked.track(Syncable::of_cell(Arc::clone(&long)));
        // The client gets the high half and then the low half, as two packets would carry them.
        assert!(tracked.apply_data_slot(0, 0x10));
        assert!(tracked.apply_data_slot(1, 0x20));
        assert_eq!(*long.lock().unwrap(), 0x0000_0010_0000_0020);
        // A slot no tracked value covers is refused rather than ignored silently.
        assert!(!tracked.apply_data_slot(2, 1));
        assert!(!tracked.apply_data_slot(-1, 1));
    }

    #[test]
    fn a_payload_value_takes_a_property_index_but_no_data_slot() {
        let bytes = Arc::new(Mutex::new(vec![1u8, 2]));
        let read = Arc::clone(&bytes);
        let write = Arc::clone(&bytes);
        let mut tracked = TrackedList::new();
        let first = tracked.track(Syncable::of_cell(cell(5i32)));
        let payload = tracked.track_payload(SyncableBytes::create(
            move || read.lock().unwrap().clone(),
            move |value| *write.lock().unwrap() = value,
        ));
        assert_eq!(first.slot, Some(0));
        assert_eq!(payload.slot, None);
        assert_eq!(payload.property, 1);
        // The payload did not consume a data slot.
        assert_eq!(tracked.next_slot(), 1);
        let update = tracked.take_dirty();
        assert!(update.data.is_empty());
        assert_eq!(update.payloads, vec![(1, vec![1, 2])]);
        // A payload the server sends is applied to the value behind it.
        assert!(tracked.apply_payload(1, &[7, 8, 9]));
        assert_eq!(*bytes.lock().unwrap(), vec![7, 8, 9]);
        assert!(!tracked.apply_payload(0, &[1]));
        // Java's `Arrays.hashCode` over the bytes: 1, then 31 * 1 + 1 = 32, then 31 * 32 + 2.
        assert_eq!(java_array_hash(&[1, 2]), 994);
        assert_eq!(java_array_hash(&[]), 1);
    }

    #[test]
    fn a_specific_tracker_sends_its_values_and_can_be_stopped() {
        let a = cell(1i32);
        let b = cell(2i32);
        let mut tracked = TrackedList::new();
        tracked.track(Syncable::of_cell(cell(9i32)));
        // `startTrackingServer` sends the new values at the offsets they land at.
        let update = tracked.start_tracking(
            42,
            vec![
                Box::new(Syncable::of_cell(Arc::clone(&a))),
                Box::new(Syncable::of_cell(Arc::clone(&b))),
            ],
        );
        assert_eq!(
            update.data,
            vec![
                DataSlotUpdate { slot: 1, value: 1 },
                DataSlotUpdate { slot: 2, value: 2 },
            ]
        );
        assert_eq!(tracked.specific(42).map(|entries| entries.len()), Some(2));
        assert!(tracked.stop_tracking(42));
        assert_eq!(tracked.specific(42), None);
        // The first value is still tracked; the specific ones are gone.
        assert_eq!(tracked.len(), 1);
        assert!(!tracked.stop_tracking(42));
    }

    /// A menu's wide value (`SyncableItemStack`'s whole stack) travels as its own payload: the
    /// tracker hands out the stack's bytes and takes the ones the server sent back.
    ///
    /// The bytes are the mod API's wire form of the value `PropertyData` carries, so
    /// `ItemStackPropertyData`'s `Option<ItemStack>` is exactly what travels
    /// (`to_client/container/property/ItemStackPropertyData.java`).
    #[test]
    fn a_wide_tracked_value_travels_as_a_payload_and_applies_back() {
        let held: Arc<Mutex<Option<mod_api::ItemStack>>> = Arc::new(Mutex::new(None));
        let read = Arc::clone(&held);
        let write = Arc::clone(&held);
        let mut tracked = TrackedList::new();
        tracked.track(Syncable::of_cell(cell(3i32)));
        let payload = tracked.track_payload(SyncableItemStack::create(
            move || read.lock().unwrap().clone(),
            move |value| *write.lock().unwrap() = value,
        ));
        assert_eq!(payload.property, 1);
        assert_eq!(payload.slot, None);

        // Nothing was held, so the first send carries the empty value, in the wire form
        // `ItemStackPropertyData` uses.
        let update = tracked.take_dirty();
        assert!(update.data.is_empty());
        assert_eq!(update.payloads.len(), 1);
        let (property, bytes) = &update.payloads[0];
        assert_eq!(*property, 1);
        let mut reader = mod_api::wire::Reader::new(bytes);
        assert_eq!(
            reader
                .take::<Option<mod_api::ItemStack>>()
                .expect("the payload is the value's wire form"),
            None
        );

        // The server sends a stack: the setter receives it.
        let stack = crate::test_support::item("minecraft:iron_ingot", 2);
        let mut writer = mod_api::wire::Writer::new();
        writer.put(&Some(stack.clone()));
        assert!(writer.error().is_none());
        assert!(tracked.apply_payload(1, &writer.into_bytes()));
        assert_eq!(held.lock().unwrap().as_ref(), Some(&stack));
        // A property index nothing tracks, or bytes that are not the value, are refused.
        assert!(!tracked.apply_payload(0, &[1]));
        assert!(!tracked.apply_payload(1, &[0xFF, 0xFF]));
    }
}
