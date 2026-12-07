// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Block and block-item registration (`BlockDeferredRegister` and `BlockRegistryObject`).
//!
//! In Sunrise, a [`mod_api::Block`] declaration submitted in `Hooks::blocks` automatically creates
//! its paired block item unless `with_item(false)` is set. [`BlockEntry`] is the compile-time
//! counterpart of `BlockRegistryObject`, [`ResolvedBlock`] holds the resolved [`BlockKey`] and
//! optional [`ItemKey`], and [`BlockRegister`] wraps [`BlocksEvent`].

use crate::entry::{MEKANISM_MODID, NamedEntry, RegistryId};
use crate::item::ItemEntry;
use mod_api::{
    Block, BlockKey, BlockMetadata, BlockState, BlockStateError, BlocksEvent, DeclarationError,
    Host, HostBlockStates, ItemKey, Registrar, Tag, Text,
};

/// Canonical data component IDs automatically attached to Mekanism block items by
/// `BlockDeferredRegister.java:69-80`.
pub mod default_components {
    /// Security mode component (`MekanismDataComponents.SECURITY`).
    pub const SECURITY: &str = "mekanism:security";
    /// Redstone control mode component (`MekanismDataComponents.REDSTONE_CONTROL`).
    pub const REDSTONE_CONTROL: &str = "mekanism:redstone_control";
    /// Installed upgrades component (`MekanismDataComponents.UPGRADES`).
    pub const UPGRADES: &str = "mekanism:upgrades";
    /// Block description tooltip component (`MekanismDataComponents.DESCRIPTION`).
    pub const DESCRIPTION: &str = "mekanism:description";
}

/// Optional Mekanism default components attached to a block's generated item
/// (`BlockDeferredRegister.java:69-80`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MekanismBlockItemDefaults {
    /// Attach `mekanism:security = "public"` (`AttributeSecurity`).
    pub security: bool,
    /// Attach `mekanism:redstone_control = "disabled"` (`AttributeRedstone`).
    pub redstone_control: bool,
    /// Attach empty `mekanism:upgrades` compound (`AttributeUpgradeSupport`).
    pub upgrades: bool,
    /// Attach `mekanism:description` translation key (`IHasDescription`).
    pub description_key: Option<String>,
}

impl MekanismBlockItemDefaults {
    /// Appends the configured default component patches onto `block.components`.
    pub fn apply_to(&self, block: &mut Block) {
        if self.security {
            block.components.push((
                default_components::SECURITY.to_owned(),
                Some(Tag::String("public".into())),
            ));
        }
        if self.redstone_control {
            block.components.push((
                default_components::REDSTONE_CONTROL.to_owned(),
                Some(Tag::String("disabled".into())),
            ));
        }
        if self.upgrades {
            block.components.push((
                default_components::UPGRADES.to_owned(),
                Some(Tag::Compound(Default::default())),
            ));
        }
        if let Some(key) = &self.description_key {
            let mut compound = mod_api::Compound::new();
            compound.insert("translate".into(), Tag::String(key.as_str().into()));
            block.components.push((
                default_components::DESCRIPTION.to_owned(),
                Some(Tag::Compound(compound)),
            ));
        }
    }
}

/// Compile-time typed handle for a Mekanism block and its optional paired block item
/// (`BlockRegistryObject`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BlockEntry {
    id: RegistryId,
    has_item: bool,
    use_block_description_prefix: bool,
    name_color: Option<u32>,
}

impl BlockEntry {
    /// Creates a block handle with a paired block item in an explicit `namespace`.
    pub const fn new(namespace: &'static str, path: &'static str) -> Self {
        Self {
            id: RegistryId::new(namespace, path),
            has_item: true,
            use_block_description_prefix: true,
            name_color: None,
        }
    }

    /// Creates a block handle with a paired block item in the `"mekanism"` namespace.
    pub const fn mekanism(path: &'static str) -> Self {
        Self::new(MEKANISM_MODID, path)
    }

    /// Creates a block-only handle with no paired item (`BlockDeferredRegister.registerBlockOnly`).
    pub const fn block_only(namespace: &'static str, path: &'static str) -> Self {
        Self {
            id: RegistryId::new(namespace, path),
            has_item: false,
            use_block_description_prefix: true,
            name_color: None,
        }
    }

    /// Creates a block-only handle in `"mekanism"` with no paired item.
    pub const fn mekanism_block_only(path: &'static str) -> Self {
        Self::block_only(MEKANISM_MODID, path)
    }

    /// Sets whether the block item uses `block.<ns>.<path>` (default `true`) or `item.<ns>.<path>`.
    pub const fn with_block_description_prefix(mut self, use_prefix: bool) -> Self {
        self.use_block_description_prefix = use_prefix;
        self
    }

    /// Attaches a 24-bit RGB name color for the paired block item (applied via
    /// `Hooks::modify_default_components`, matching `ItemRegistryObject.getNameColor`).
    pub const fn with_name_color(mut self, rgb: u32) -> Self {
        self.name_color = Some(rgb & 0x00FF_FFFF);
        self
    }

    /// Returns the underlying [`RegistryId`].
    pub const fn registry_id(self) -> RegistryId {
        self.id
    }

    /// Whether this block declares a paired block item.
    pub const fn has_item(self) -> bool {
        self.has_item
    }

    /// Returns the paired [`ItemEntry`] when this block has an item (`BlockRegistryObject.asItem` /
    /// `getItemHolder`).
    pub const fn item_entry(self) -> Option<ItemEntry> {
        if self.has_item {
            let mut item = ItemEntry::from_id(self.id)
                .with_block_description_prefix(self.use_block_description_prefix);
            if let Some(rgb) = self.name_color {
                item = item.with_name_color(rgb);
            }
            Some(item)
        } else {
            None
        }
    }

    /// Starts a [`mod_api::Block`] declaration for this entry copying vanilla `template`.
    pub fn declaration(self, template: &str) -> Block {
        let mut block = Block::new(self.id_string(), template).with_item(self.has_item);
        block.use_block_description_prefix = self.use_block_description_prefix;
        block
    }

    /// Requests the startup-validated [`BlockKey`] (and paired [`ItemKey`], if any) in
    /// `Hooks::register`.
    pub fn request(self, r: &mut dyn Registrar) -> ResolvedBlock {
        let id_str = self.id_string();
        let block = r.block_key(&id_str);
        let item = self.has_item.then(|| r.item_key(&id_str));
        ResolvedBlock {
            id: self.id,
            block,
            item,
        }
    }

    /// Resolves this block from a live [`Host`]'s completed registries.
    pub fn resolve(self, host: &dyn Host) -> Option<ResolvedBlock> {
        let id_str = self.id_string();
        let block = host.block_key(&id_str)?;
        let item = if self.has_item {
            host.item_key(&self.identifier())
        } else {
            None
        };
        Some(ResolvedBlock {
            id: self.id,
            block,
            item,
        })
    }

    /// Owned translation key `block.<namespace>.<path>` (`BlockRegistryObject.getTranslationKey`).
    pub fn block_translation_key(self) -> String {
        self.language_key("block")
    }

    /// Translatable display name (`BlockRegistryObject.getTextComponent`).
    pub fn translated_name(self) -> Text {
        Text::translate(self.block_translation_key(), Vec::new())
    }
}

impl NamedEntry for BlockEntry {
    fn namespace(&self) -> &str {
        self.id.namespace()
    }

    fn name(&self) -> &str {
        self.id.name()
    }
}

/// Startup-resolved block handle holding Sunrise's [`BlockKey`] and optional paired [`ItemKey`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ResolvedBlock {
    id: RegistryId,
    block: BlockKey,
    item: Option<ItemKey>,
}

impl ResolvedBlock {
    /// Creates a resolved handle from explicit keys.
    pub const fn new(id: RegistryId, block: BlockKey, item: Option<ItemKey>) -> Self {
        Self { id, block, item }
    }

    /// Returns the compile-time [`RegistryId`].
    pub const fn registry_id(self) -> RegistryId {
        self.id
    }

    /// Returns the resolved Sunrise [`BlockKey`].
    pub const fn block_key(self) -> BlockKey {
        self.block
    }

    /// Returns the resolved paired [`ItemKey`], or `None` for block-only registrations.
    pub const fn item_key(self) -> Option<ItemKey> {
        self.item
    }

    /// Checks whether `other` matches this block's key (`MekanismDeferredHolder.is`).
    pub fn is_block(self, other: BlockKey) -> bool {
        self.block == other
    }

    /// Checks whether `other` matches this block's paired item key (`DoubleWrappedRegistryObject.isSecondary`).
    pub fn is_item(self, other: ItemKey) -> bool {
        self.item == Some(other)
    }

    /// Returns this block's default [`BlockState`] (`BlockRegistryObject.defaultState`).
    pub fn default_state(self, host: &dyn Host) -> Result<BlockState, BlockStateError> {
        host.block_states().default_state(self.block)
    }
}

impl NamedEntry for ResolvedBlock {
    fn namespace(&self) -> &str {
        self.id.namespace()
    }

    fn name(&self) -> &str {
        self.id.name()
    }
}

/// Ergonomic block declaration helper wrapping Sunrise's [`BlocksEvent`] (`BlockDeferredRegister`).
pub struct BlockRegister<'a, 'b> {
    event: &'a mut BlocksEvent<'b>,
}

impl<'a, 'b> BlockRegister<'a, 'b> {
    /// Wraps a [`BlocksEvent`] borrowed from `Hooks::blocks`.
    pub fn new(event: &'a mut BlocksEvent<'b>) -> Self {
        Self { event }
    }

    /// Registers a block declared from `entry` copying vanilla `template`, applying `configure`.
    pub fn register(
        &mut self,
        entry: BlockEntry,
        template: &str,
        configure: impl FnOnce(&mut Block),
    ) -> Result<(), DeclarationError> {
        let mut block = entry.declaration(template);
        configure(&mut block);
        self.event.register(block)
    }

    /// Registers a simple block copying vanilla `template` with no extra overrides.
    pub fn register_simple(
        &mut self,
        entry: BlockEntry,
        template: &str,
    ) -> Result<(), DeclarationError> {
        self.event.register(entry.declaration(template))
    }

    /// Registers a Mekanism block with its standard optional block-item components
    /// (`SECURITY`, `REDSTONE_CONTROL`, `UPGRADES`, `DESCRIPTION`).
    pub fn register_mek(
        &mut self,
        entry: BlockEntry,
        template: &str,
        defaults: &MekanismBlockItemDefaults,
        configure: impl FnOnce(&mut Block),
    ) -> Result<(), DeclarationError> {
        let mut block = entry.declaration(template);
        if block.item {
            defaults.apply_to(&mut block);
        }
        configure(&mut block);
        self.event.register(block)
    }

    /// Registers a block with no paired block item (`BlockDeferredRegister.registerBlockOnly`).
    pub fn register_block_only(
        &mut self,
        entry: BlockEntry,
        template: &str,
        configure: impl FnOnce(&mut Block),
    ) -> Result<(), DeclarationError> {
        let mut block = entry.declaration(template).with_item(false);
        configure(&mut block);
        self.event.register(block)
    }

    /// Submits a pre-built [`mod_api::Block`] declaration directly.
    pub fn register_decl(&mut self, block: Block) -> Result<(), DeclarationError> {
        self.event.register(block)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_entry_builds_paired_item_and_translation_key() {
        const ORE: BlockEntry = BlockEntry::mekanism("osmium_ore");
        assert_eq!(ORE.id_string(), "mekanism:osmium_ore");
        assert_eq!(ORE.block_translation_key(), "block.mekanism.osmium_ore");
        assert!(ORE.has_item());
        let item = ORE.item_entry().expect("ore has block item");
        assert_eq!(item.id_string(), "mekanism:osmium_ore");
        assert_eq!(item.item_translation_key(), "block.mekanism.osmium_ore");

        const BOUNDING: BlockEntry = BlockEntry::mekanism_block_only("bounding_block");
        assert!(!BOUNDING.has_item());
        assert!(BOUNDING.item_entry().is_none());
        let decl = BOUNDING.declaration("minecraft:barrier");
        assert!(!decl.item);
    }

    #[test]
    fn mek_block_item_defaults_attach_expected_component_keys() {
        let defaults = MekanismBlockItemDefaults {
            security: true,
            redstone_control: true,
            upgrades: true,
            description_key: Some("description.mekanism.enrichment_chamber".into()),
        };
        let mut block = BlockEntry::mekanism("enrichment_chamber").declaration("minecraft:stone");
        defaults.apply_to(&mut block);

        let keys: Vec<&str> = block.components.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            keys,
            [
                "mekanism:security",
                "mekanism:redstone_control",
                "mekanism:upgrades",
                "mekanism:description",
            ]
        );
    }
}
