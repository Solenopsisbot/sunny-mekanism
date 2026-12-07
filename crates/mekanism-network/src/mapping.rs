// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! How each NeoForge `StreamCodec` Mekanism uses became a `Wire` field.
//!
//! A typed payload's body is the value's `Wire` encoding, so a field keeps its **value domain and
//! position** and takes Wire's own width. The three tables below are the whole mapping; anything
//! not in them is a plain struct/enum whose fields follow the same rules.
//!
//! # Widths
//!
//! | NeoForge codec | Mekanism uses it for | Port |
//! |---|---|---|
//! | `ByteBufCodecs.BOOL` | flags | `bool` (1 byte) |
//! | `ByteBufCodecs.BYTE` | window index, extra data | `i8` |
//! | `ByteBufCodecs.SHORT` | container window id, property index | `i16` |
//! | `ByteBufCodecs.VAR_INT` | counts, ids, extras, enum ids | `i32` |
//! | `ByteBufCodecs.VAR_LONG` | packed positions, capacity, counts | `i64` |
//! | `ByteBufCodecs.INT` | the QIO transfer id | `i32` |
//! | `ByteBufCodecs.FLOAT` / `DOUBLE` | network scale, radiation | `f32` / `f64` |
//! | `ByteBufCodecs.STRING_UTF8` with a bound | names, slot types | `String` (length-prefixed) |
//! | `ByteBufCodecs.BYTE_ARRAY` | tracked byte arrays | `Vec<u8>` |
//! | `ByteBufCodecs.optional(T)` | nullable values | `Option<T>` (1-byte tag, then the value) |
//! | `ByteBufCodecs.list()`/`map(...)` | property lists, item maps | `Vec<T>` / `Vec<(K, V)>` |
//! | `ByteBufCodecs.VECTOR3F` | lightning endpoints | `[f32; 3]` |
//! | `PacketUtils.OPTIONAL_DOUBLE_STREAM_CODEC` | optional magnitudes | `Option<f64>` |
//! | `ByteBufCodecs.TRUSTED_COMPOUND_TAG` | a tile's update tag | `mod_api::Compound` |
//! | `UUIDUtil.STREAM_CODEC` | player and QIO ids | `u128` |
//! | `BlockPos.STREAM_CODEC` | block positions | `mod_api::BlockPos` |
//! | `Direction.STREAM_CODEC` | block faces | `mod_api::Direction` |
//! | `Vec3.STREAM_CODEC` | delta movement | `mod_api::Vec3` |
//! | `Identifier.STREAM_CODEC` | recipe ids, radial paths | `mod_api::Identifier` |
//! | `EquipmentSlot.STREAM_CODEC` | gear slots | `mod_api::EquipmentSlot` |
//! | `InteractionHand.STREAM_CODEC` | the held hand | `mod_api::Hand` |
//! | `ItemStack.OPTIONAL_STREAM_CODEC` | a filter's item | `Option<ItemStack>` |
//! | `ByteBufCodecs.idMapper(ByIdMap.WRAP)` | Mekanism's enums | the enum, decoding `tag % len` like `ByIdMap.continuous(..., WRAP)` |
//! | `dispatch(type, codec)` | `PropertyData`, `PacketWindowSelect` | an enum: case index then the case's fields |
//!
//! # Values that became names
//!
//! | NeoForge | Port | Why |
//! |---|---|---|
//! | `ByteBufCodecs.holderRegistry(key)` (`Holder<Upgrade>`, `Holder<ModuleData>`) | `Identifier` | NeoForge sends a registry set index; Sunrise has no numeric datapack-registry table shared with the peer, so the id is sent. See `docs/gaps/port-c5.md`. |
//! | `ResourceKey.streamCodec(Registries.RECIPE)` | `Identifier` | The same: a recipe by its id, resolved on the receiving side. |
//! | `ItemResource.STREAM_CODEC`, `FluidResource.STREAM_CODEC` | `Identifier` | The resource's key; the port's `ItemResource`/`FluidResource` are process-local and carry components this codec does not. |
//! | `LargeResourceStack.ITEM_HELPER.streamCodec()` | [`transporter::ItemStackWire`] (`Identifier` + `i64`) | The stack's kind tag collapses: the codec is only ever used for items here. |
//! | `BaseFilter.GENERIC_STREAM_CODEC` | [`filter::FilterValue`] (a Wire enum: `FilterType` case, then that type's fields) | The dispatch and each type's own `StreamCodec` fields, in Java's order (`filter/FilterType.java:25-34` and the ten `STREAM_CODEC`s). |
//!
//! # Versioning
//!
//! The registrar's version is [`channel::PAYLOAD_VERSION`]. The schema fingerprint Wire derives
//! covers field types in order, so a reordered or retyped field refuses a peer that still has the
//! old codec; `channel::register` states what a version bump is for.
