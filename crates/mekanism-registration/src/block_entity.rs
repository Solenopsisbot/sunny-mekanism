// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Block entity type registration (`TileEntityTypeDeferredRegister` and
//! `TileEntityTypeRegistryObject`).
//!
//! Wraps Sunrise's [`Registrar::block_entity_type`], [`Registrar::block_entity_part`],
//! [`Registrar::block_entity_part_with_state`], and [`Registrar::block_entity_capability`] so a
//! machine package declares its block entity type, valid blocks, ticker selector, structure
//! transform, Parts, and conditional capabilities in one builder chain during `Hooks::register`.

use crate::block::BlockEntry;
use crate::entry::{MEKANISM_MODID, NamedEntry, RegistryId};
use mod_api::{
    BlockCapabilityOffer, BlockEntityPart, BlockEntityPartError, BlockEntityPartState,
    BlockEntityRef, BlockEntityStateError, BlockEntityTransform, BlockEntityTypeKey, BlockMetadata,
    BlockSide, BlockState, CapabilityKey, LevelHost, LogicalSide, Registrar,
};
use std::sync::Arc;

/// Compile-time handle for a block entity type (`TileEntityTypeRegistryObject`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BlockEntityEntry {
    id: RegistryId,
}

impl BlockEntityEntry {
    /// Creates a block entity type handle in an explicit `namespace`.
    pub const fn new(namespace: &'static str, path: &'static str) -> Self {
        Self {
            id: RegistryId::new(namespace, path),
        }
    }

    /// Creates a block entity type handle in the `"mekanism"` namespace.
    pub const fn mekanism(path: &'static str) -> Self {
        Self::new(MEKANISM_MODID, path)
    }

    /// Creates a block entity type handle sharing a [`BlockEntry`]'s exact namespace and path
    /// (matching `TileEntityTypeDeferredRegister.java:171`).
    pub const fn from_block(block: BlockEntry) -> Self {
        Self {
            id: block.registry_id(),
        }
    }

    /// Returns the underlying [`RegistryId`].
    pub const fn registry_id(self) -> RegistryId {
        self.id
    }

    /// Requests an already-declared [`BlockEntityTypeKey`] in `Hooks::register`.
    pub fn request(self, r: &mut dyn Registrar) -> ResolvedBlockEntity {
        let key = r.block_entity_type_key(&self.id_string());
        ResolvedBlockEntity { id: self.id, key }
    }
}

impl NamedEntry for BlockEntityEntry {
    fn namespace(&self) -> &str {
        self.id.namespace()
    }

    fn name(&self) -> &str {
        self.id.name()
    }
}

/// Startup-resolved block entity type handle wrapping Sunrise's [`BlockEntityTypeKey`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ResolvedBlockEntity {
    id: RegistryId,
    key: BlockEntityTypeKey,
}

impl ResolvedBlockEntity {
    /// Creates a resolved handle from a [`RegistryId`] and [`BlockEntityTypeKey`].
    pub const fn new(id: RegistryId, key: BlockEntityTypeKey) -> Self {
        Self { id, key }
    }

    /// Returns the compile-time [`RegistryId`].
    pub const fn registry_id(self) -> RegistryId {
        self.id
    }

    /// Returns the resolved Sunrise [`BlockEntityTypeKey`].
    pub const fn key(self) -> BlockEntityTypeKey {
        self.key
    }

    /// Returns `true` if `other` matches this block entity type's key.
    pub fn is(self, other: BlockEntityTypeKey) -> bool {
        self.key == other
    }
}

impl NamedEntry for ResolvedBlockEntity {
    fn namespace(&self) -> &str {
        self.id.namespace()
    }

    fn name(&self) -> &str {
        self.id.name()
    }
}

/// Entry point for declaring block entity types inside `Hooks::register`
/// (`TileEntityTypeDeferredRegister`).
pub struct BlockEntityRegister;

impl BlockEntityRegister {
    /// Starts a [`BlockEntityBuilder`] for `entry`, initially binding no blocks (call `.block` or
    /// `.blocks` before `.build`).
    pub fn builder<'a>(
        r: &'a mut dyn Registrar,
        entry: BlockEntityEntry,
    ) -> BlockEntityBuilder<'a> {
        BlockEntityBuilder::new(r, entry)
    }

    /// Starts a [`BlockEntityBuilder`] whose type ID and initial valid block both match `block`
    /// (`TileEntityTypeDeferredRegister.builder(block, factory)`).
    pub fn for_block<'a>(r: &'a mut dyn Registrar, block: BlockEntry) -> BlockEntityBuilder<'a> {
        BlockEntityBuilder::new(r, BlockEntityEntry::from_block(block)).block(block)
    }
}

type DeferredCapabilityFn = Box<dyn FnOnce(&mut dyn Registrar, &BlockEntityTypeKey)>;
type DeferredPartFn =
    Box<dyn FnOnce(&mut dyn Registrar, &BlockEntityTypeKey) -> Result<(), BlockEntityPartError>>;
type DeferredStatefulPartFn =
    Box<dyn FnOnce(&mut dyn Registrar, &BlockEntityTypeKey) -> Result<(), BlockEntityStateError>>;

type TickerSelectorFn =
    Box<dyn Fn(&dyn BlockMetadata, BlockState, LogicalSide) -> bool + Send + Sync + 'static>;

/// Builder mirroring `TileEntityTypeDeferredRegister.BlockEntityTypeBuilder`.
///
/// Collects valid blocks, optional structure transform, optional ticker selector, Parts, and
/// conditional capability providers (with `.without_capability` exclusion support mirroring
/// `BlockEntityTypeBuilder.without`), then registers them onto `dyn Registrar` in [`Self::build`].
pub struct BlockEntityBuilder<'a> {
    registrar: &'a mut dyn Registrar,
    entry: BlockEntityEntry,
    blocks: Vec<String>,
    transform: Option<Box<dyn BlockEntityTransform>>,
    ticker: Option<TickerSelectorFn>,
    capabilities: Vec<(&'static str, bool, DeferredCapabilityFn)>,
    parts: Vec<DeferredPartFn>,
    stateful_parts: Vec<DeferredStatefulPartFn>,
}

impl<'a> BlockEntityBuilder<'a> {
    fn new(registrar: &'a mut dyn Registrar, entry: BlockEntityEntry) -> Self {
        Self {
            registrar,
            entry,
            blocks: Vec::new(),
            transform: None,
            ticker: None,
            capabilities: Vec::new(),
            parts: Vec::new(),
            stateful_parts: Vec::new(),
        }
    }

    /// Adds a valid [`BlockEntry`] that may hold this block entity type.
    pub fn block(mut self, block: BlockEntry) -> Self {
        let id = block.id_string();
        if !self.blocks.contains(&id) {
            self.blocks.push(id);
        }
        self
    }

    /// Adds several valid [`BlockEntry`] values.
    pub fn blocks(mut self, blocks: &[BlockEntry]) -> Self {
        for &block in blocks {
            self = self.block(block);
        }
        self
    }

    /// Adds valid block IDs by raw string (bare names use the declaring mod's namespace).
    pub fn block_ids(mut self, ids: &[&str]) -> Self {
        for &id in ids {
            let owned = id.to_owned();
            if !self.blocks.contains(&owned) {
                self.blocks.push(owned);
            }
        }
        self
    }

    /// Sets the [`BlockEntityTransform`] applied during structure placement.
    pub fn transform(mut self, step: impl BlockEntityTransform) -> Self {
        self.transform = Some(Box::new(step));
        self
    }

    /// Selects which block states and logical sides run attached ticking Parts
    /// (Sunrise's counterpart to `clientTicker`/`serverTicker`/`commonTicker` selection).
    pub fn ticker_when(
        mut self,
        select: impl Fn(&dyn BlockMetadata, BlockState, LogicalSide) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.ticker = Some(Box::new(select));
        self
    }

    /// Runs ticking Parts only on the logical server (`serverTicker`).
    pub fn server_ticker_only(self) -> Self {
        self.ticker_when(|_, _, side| side == LogicalSide::Server)
    }

    /// Runs ticking Parts only on the logical client (`clientTicker`).
    pub fn client_ticker_only(self) -> Self {
        self.ticker_when(|_, _, side| side == LogicalSide::Client)
    }

    /// Attaches a stateless [`BlockEntityPart`] to this type when built.
    pub fn part<P: BlockEntityPart>(mut self, part: P) -> Self {
        self.parts
            .push(Box::new(move |r, key| r.block_entity_part(key, part)));
        self
    }

    /// Attaches a stateful [`BlockEntityPartState`] Part to this type when built.
    pub fn part_with_state<P: BlockEntityPartState>(mut self, part: P) -> Self {
        self.stateful_parts.push(Box::new(move |r, key| {
            r.block_entity_part_with_state(key, part)
        }));
        self
    }

    /// Registers a block-entity capability provider unconditionally (`BlockEntityTypeBuilder.with`).
    pub fn with_capability<T: ?Sized + 'static>(
        self,
        key: &'static CapabilityKey<T>,
        provider: impl Fn(
            &dyn LevelHost,
            BlockSide,
            BlockState,
            BlockEntityRef,
            &mut BlockCapabilityOffer<'_, T>,
        ) + Send
        + Sync
        + 'static,
    ) -> Self {
        self.with_capability_if(key, true, provider)
    }

    /// Registers a block-entity capability provider only when `should_apply` is true
    /// (`BlockEntityTypeBuilder.with(capability, provider, BooleanSupplier)`).
    pub fn with_capability_if<T: ?Sized + 'static>(
        mut self,
        key: &'static CapabilityKey<T>,
        should_apply: bool,
        provider: impl Fn(
            &dyn LevelHost,
            BlockSide,
            BlockState,
            BlockEntityRef,
            &mut BlockCapabilityOffer<'_, T>,
        ) + Send
        + Sync
        + 'static,
    ) -> Self {
        self.capabilities.push((
            key.name,
            should_apply,
            Box::new(move |r, be_key| {
                r.block_entity_capability(key, be_key, provider);
            }),
        ));
        self
    }

    /// Removes any previously staged capability providers matching `capability_name`
    /// (`BlockEntityTypeBuilder.without`).
    ///
    /// Useful when a machine preset (such as `mekBuilder` in package C3) attaches the standard
    /// energy/item/fluid/chemical/heat capabilities and a specific tile drops one it never uses.
    pub fn without_capability(mut self, capability_name: &str) -> Self {
        self.capabilities
            .retain(|(name, _, _)| *name != capability_name);
        self
    }

    /// Applies a reusable preset function (such as package C3's `mek_builder` defaults).
    pub fn apply(self, preset: impl FnOnce(Self) -> Self) -> Self {
        preset(self)
    }

    /// Declares the block entity type, attaches every Part, and registers every enabled capability
    /// provider onto the [`Registrar`].
    pub fn build(self) -> Result<ResolvedBlockEntity, BlockEntityStateError> {
        let block_refs: Vec<&str> = self.blocks.iter().map(String::as_str).collect();
        let mut builder = self
            .registrar
            .block_entity_type(&self.entry.id_string())
            .blocks(&block_refs);
        if let Some(transform) = self.transform {
            builder = builder.transform(BoxedTransform(Arc::from(transform)));
        }
        if let Some(ticker) = self.ticker {
            builder = builder.ticker_when(move |meta, state, side| ticker(meta, state, side));
        }
        let key = builder.build();

        for part in self.parts {
            part(self.registrar, &key).map_err(BlockEntityStateError::Part)?;
        }
        for part in self.stateful_parts {
            part(self.registrar, &key)?;
        }
        for (_, should_apply, register_cap) in self.capabilities {
            if should_apply {
                register_cap(self.registrar, &key);
            }
        }
        Ok(ResolvedBlockEntity {
            id: self.entry.id,
            key,
        })
    }
}

struct BoxedTransform(Arc<dyn BlockEntityTransform>);

impl BlockEntityTransform for BoxedTransform {
    fn transform(
        &self,
        data: &mut mod_api::Compound,
        transform: mod_api::StructureTransform,
    ) -> Result<(), mod_api::TransformRefusal> {
        self.0.transform(data, transform)
    }
}
