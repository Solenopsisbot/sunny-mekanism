// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The block-type layer (`mekanism.common.content.blocktype`): `BlockType`, `BlockTypeTile`,
//! `Machine`, `Machine.FactoryMachine` and `Factory`.
//!
//! Mekanism's blocks do not subclass one behaviour each: the behaviour is data, held in a
//! `BlockType`'s `Map<Class, Attribute>` and read by the block class, its block entity and its
//! item. The four Java classes on top of `BlockType` only add defaults:
//!
//! | Mekanism | Here |
//! |---|---|
//! | `BlockType` | [`BlockType::new`] |
//! | `BlockTypeTile` | [`BlockType::tile`] |
//! | `Machine` | [`BlockType::machine`] |
//! | `Machine.FactoryMachine` | [`BlockType::factory_machine`] |
//! | `Factory` | [`BlockType::factory`] |
//!
//! A declaration is pure data, so [`kind`](BlockType::kind) records which class it stands for and
//! a package that registers the block asks it for the facts registration needs:
//! [`declare`](BlockType::declare) folds the attributes into a `mod_api::Block` (through C1's
//! [`apply_declaration`](crate::prefab::apply_declaration)) and
//! [`item_defaults`](BlockType::item_defaults) gives the block item the components
//! `BlockDeferredRegister` derives from attributes.
//!
//! Machine kinds themselves are in [`types`]; the shape table is in [`block_shapes`].

pub mod block_shapes;
pub mod factory_type;
pub mod parts;
pub mod types;

pub use factory_type::{FactoryTier, FactoryType};
pub use parts::{MachineParts, machine_part, tile_part};
pub use types::block_type;

use crate::attribute::features::{
    AttributeComparator, AttributeComputerIntegration, AttributeInventory, AttributeRedstone,
    AttributeSecurity, AttributeSideConfig,
};
use crate::attribute::state::AttributeStateFacing;
use crate::attribute::types::{
    AttributeCustomShape, AttributeEnergy, AttributeFactoryType, AttributeGui, AttributeSound,
    AttributeTier, AttributeUpgradeSupport, AttributeUpgradeable,
};
use crate::attribute::{Attribute, AttributeSet};
use crate::prefab::{
    PrefabKind, apply_declaration, glass_properties, multiblock_properties, tile_properties,
};
use mekanism_registration::{BlockEntry, MekanismBlockItemDefaults};
use mod_api::{Block, PushReaction};

/// Which Mekanism block-type class a declaration stands for, which is exactly the difference the
/// Java subclasses carried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeKind {
    /// `BlockType`: a decorative block with no block entity.
    Plain,
    /// `BlockTypeTile`: a block whose behaviour lives in a block entity.
    Tile,
    /// `Machine`: a tile block with the machine defaults (facing, sides, security, particles).
    Machine,
    /// `Machine.FactoryMachine`: a machine that has a factory form of every tier.
    FactoryMachine,
    /// `Factory`: one tier of a factory machine.
    Factory,
}

/// A block's type: its description key and the attributes every reader consults
/// (`mekanism.common.content.blocktype.BlockType`).
///
/// `AttributeSet::add` replaces an attribute of the same kind and `remove` deletes it, as Java's
/// `HashMap.put`/`remove` do, so a declaration may start from a class's defaults and override
/// individual facts (`Machine`'s particle effect, `Attributes.ACTIVE`'s light).
#[derive(Clone, Debug)]
pub struct BlockType {
    /// The block id this type declares (`MekanismBlockTypes.X`'s registry entry), which the type
    /// table indexes by; empty for a type built ad hoc.
    id: &'static str,
    description: &'static str,
    attributes: AttributeSet,
    kind: TypeKind,
    prefab: PrefabKind,
    /// The block entity the block creates (`getTileType`), by id (`mekanism:enrichment_chamber`).
    /// C3 owns the block entity types; a declaration only names one.
    tile_type: Option<&'static str>,
    /// The factory kind this machine's factories process across (`AttributeFactoryType`).
    factory_type: Option<FactoryType>,
    /// The factory tier this declaration is, for a [`TypeKind::Factory`].
    factory_tier: Option<FactoryTier>,
    /// Whether the machine class's default particle effect applies. It cannot be an attribute
    /// before particle keys exist, so it is a flag the part builder reads
    /// (`Machine`'s constructor, and the declarations that do `.without(AttributeParticleFX.class)`).
    default_effects: bool,
}

impl BlockType {
    /// A decorative block type (`new BlockType(description)`).
    pub fn new(description: &'static str) -> Self {
        Self {
            id: "",
            description,
            attributes: AttributeSet::new(),
            kind: TypeKind::Plain,
            prefab: PrefabKind::Base,
            tile_type: None,
            factory_type: None,
            factory_tier: None,
            default_effects: false,
        }
    }

    /// A tile block type (`new BlockTypeTile(tileEntityRegistrar, description)`).
    pub fn tile(tile_type: &'static str, description: &'static str) -> Self {
        Self {
            tile_type: Some(tile_type),
            prefab: PrefabKind::Tile,
            ..Self::new(description)
        }
        .with_kind(TypeKind::Tile)
    }

    /// A machine (`new Machine(tileEntityRegistrar, description)`).
    ///
    /// The defaults are the machine's: an active-state light of 8, a facing, an inventory, a
    /// security desk, a redstone input and a comparator read. The active particle effect is not
    /// an attribute here because a particle kind only exists once its provider is resolved; a
    /// machine part adds it (`parts::machine_effect`).
    pub fn machine(tile_type: &'static str, description: &'static str) -> Self {
        let mut block_type = Self::tile(tile_type, description);
        block_type.kind = TypeKind::Machine;
        block_type.prefab = PrefabKind::Tile;
        block_type.add(crate::attribute::constants::ACTIVE_LIGHT);
        block_type.add(AttributeStateFacing::horizontal_facing());
        block_type.add(AttributeInventory { custom_loot: false });
        block_type.add(AttributeSecurity);
        block_type.add(AttributeRedstone);
        block_type.add(AttributeComparator);
        block_type.default_effects = true;
        block_type
    }

    /// Whether the machine class's default particle effect applies
    /// (`.without(AttributeParticleFX.class)` clears it).
    pub const fn has_default_effects(&self) -> bool {
        self.default_effects
    }

    /// Drops the machine class's default particle effect
    /// (`.without(AttributeParticleFX.class)`).
    pub fn without_default_effects(&mut self) -> &mut Self {
        self.default_effects = false;
        self
    }

    /// A machine that has a factory form (`new FactoryMachine(tileEntity, description, type)`):
    /// its factory kind, and the basic factory it upgrades into.
    pub fn factory_machine(
        tile_type: &'static str,
        description: &'static str,
        factory_type: FactoryType,
    ) -> Self {
        let mut block_type = Self::machine(tile_type, description);
        block_type.kind = TypeKind::FactoryMachine;
        block_type.factory_type = Some(factory_type);
        block_type.add(AttributeFactoryType {
            factory_type: factory_type.serialized_name(),
        });
        block_type.add(AttributeUpgradeable::new(factory_block_id(
            FactoryTier::BASIC,
            factory_type,
        )));
        block_type
    }

    /// One tier of a factory (`new Factory(tileEntity, container, origMachine, tier)`).
    ///
    /// A factory copies the sound, factory kind and upgrade support of the machine it is the
    /// factory of, scales that machine's energy by the tier's process count, opens the factory
    /// menu and carries its tier; every tier below the ultimate upgrades into the next.
    pub fn factory(
        tile_type: &'static str,
        original: &BlockType,
        factory_type: FactoryType,
        tier: FactoryTier,
        container: &'static str,
    ) -> Self {
        let mut block_type =
            Self::factory_machine(tile_type, "description.mekanism.factory", factory_type);
        block_type.kind = TypeKind::Factory;
        block_type.prefab = PrefabKind::FactoryMachine;
        block_type.factory_tier = Some(tier);
        // A factory starts from the machine's form, whose upgrade points at the basic factory; a
        // factory upgrades into the next tier instead, and the ultimate tier into nothing
        // (`Factory`'s constructor only adds the attribute below the last tier).
        block_type.remove::<AttributeUpgradeable>();
        if let Some(sound) = original.get::<AttributeSound>() {
            block_type.add(sound.clone());
        }
        if let Some(upgrades) = original.get::<AttributeUpgradeSupport>() {
            block_type.add(*upgrades);
        }
        let energy = original
            .get::<AttributeEnergy>()
            .expect("a factory's machine declares an energy attribute")
            .scale_for_factory(tier.processes);
        block_type.add(energy);
        block_type.add(AttributeGui::new(container));
        block_type.add(AttributeTier::new(std::sync::Arc::new(tier)));
        if let Some(next) = tier.next() {
            block_type.add(AttributeUpgradeable::new(factory_block_id(
                next,
                factory_type,
            )));
        }
        block_type
    }

    /// The same type as the declaration of block `id`.
    pub fn named(mut self, id: &'static str) -> Self {
        self.id = id;
        self
    }

    /// The block id this type declares, or `""` for an ad-hoc type.
    pub const fn id(&self) -> &'static str {
        self.id
    }

    /// The block's registry handle (`BlockRegistryObject`): [`BlockEntry`] for this type's id.
    ///
    /// # Panics
    /// When the type has no id, which only an ad-hoc type has.
    pub fn entry(&self) -> BlockEntry {
        let (namespace, path) = self
            .id
            .split_once(':')
            .expect("a block type with an id is namespaced");
        BlockEntry::new(namespace, path)
    }

    fn with_kind(mut self, kind: TypeKind) -> Self {
        self.kind = kind;
        self
    }

    /// The description key (`getDescription`), a `description.mekanism.*` language entry.
    pub const fn description(&self) -> &'static str {
        self.description
    }

    /// The block-type class this declaration stands for.
    pub const fn kind(&self) -> TypeKind {
        self.kind
    }

    /// The prefab block class the declaration is registered with.
    pub const fn prefab(&self) -> PrefabKind {
        self.prefab
    }

    /// The block entity this block creates (`getTileType`), by id.
    pub const fn tile_type(&self) -> Option<&'static str> {
        self.tile_type
    }

    /// The factory kind a factory machine processes (`AttributeFactoryType.getFactoryType`).
    pub const fn factory_type(&self) -> Option<FactoryType> {
        self.factory_type
    }

    /// The tier, for a [`TypeKind::Factory`].
    pub const fn factory_tier(&self) -> Option<FactoryTier> {
        self.factory_tier
    }

    /// The attributes.
    pub const fn attributes(&self) -> &AttributeSet {
        &self.attributes
    }

    /// Whether the type has an attribute of kind `T` (`BlockType.has`).
    pub fn has<T: Attribute>(&self) -> bool {
        self.attributes.has::<T>()
    }

    /// The attribute of kind `T` (`BlockType.get`).
    pub fn get<T: Attribute>(&self) -> Option<&T> {
        self.attributes.get::<T>()
    }

    /// The attribute of kind `T`, panicking when absent (`BlockType.getOrThrow`).
    ///
    /// # Panics
    /// When the type has no attribute of kind `T`, as upstream throws `IllegalStateException`.
    pub fn get_or_throw<T: Attribute>(&self) -> &T {
        self.attributes.get_or_throw::<T>()
    }

    /// Whether the attribute of kind `T` exists and `checker` accepts it (`Attribute.matches`).
    pub fn matches<T: Attribute>(&self, checker: impl FnOnce(&T) -> bool) -> bool {
        self.attributes.matches::<T>(checker)
    }

    /// Adds an attribute, replacing one of the same kind (`BlockType.add`).
    pub fn add(&mut self, attribute: impl Attribute + 'static) -> &mut Self {
        self.attributes.add(attribute);
        self
    }

    /// Removes the attribute of kind `T` (`BlockType.remove`).
    pub fn remove<T: Attribute>(&mut self) -> &mut Self {
        self.attributes.remove::<T>();
        self
    }

    /// Copies the attribute of kind `T` from `other` (`setFrom(tile, T.class)`).
    ///
    /// # Panics
    /// When `other` has no attribute of kind `T`, as upstream's `getOrThrow` throws.
    pub fn copy_from<T: Attribute + Clone>(&mut self, other: &BlockType) -> &mut Self {
        let attribute = other
            .get::<T>()
            .expect("the copied-from block type has the copied attribute")
            .clone();
        self.add(attribute)
    }

    /// Every attribute, in insertion order (`getAll`).
    pub fn all(&self) -> impl ExactSizeIterator<Item = &std::sync::Arc<dyn Attribute>> {
        self.attributes.all()
    }

    /// The block item components `BlockDeferredRegister` derives from the type's attributes
    /// (`security`, `redstone_control`, `upgrades` and the description line).
    pub fn item_defaults(&self) -> MekanismBlockItemDefaults {
        MekanismBlockItemDefaults {
            security: self.has::<AttributeSecurity>(),
            redstone_control: self.has::<AttributeRedstone>(),
            upgrades: self.has::<AttributeUpgradeSupport>(),
            description_key: Some(self.description.to_owned()),
        }
    }

    /// Whether a block of this type has a block entity, which makes it piston-immovable
    /// (`BlockMekanism.getPistonPushReaction`).
    pub const fn has_block_entity(&self) -> bool {
        self.tile_type.is_some()
    }

    /// Folds this type into a block declaration: the prefab class's `Properties`, the attributes'
    /// state properties, defaults, light and shapes, and the piston rule.
    ///
    /// The declaration is the block's own facts only; map colour, template and item components
    /// stay with the registering package, which owns the vanilla template it copies.
    pub fn declare(&self, declaration: &mut Block) {
        match self.prefab {
            PrefabKind::Tile | PrefabKind::TileModel | PrefabKind::FactoryMachine => {
                tile_properties(declaration)
            }
            PrefabKind::Glass => glass_properties(declaration),
            PrefabKind::BasicMultiblock => multiblock_properties(declaration),
            PrefabKind::Base | PrefabKind::BaseModel => {}
        }
        apply_declaration(&self.attributes, declaration, None, false, false);
        if self.has_block_entity() && declaration.properties.push_reaction.is_none() {
            declaration.properties.push_reaction = Some(PushReaction::Immoveable);
        }
    }

    /// The block declaration for `entry`, copying the vanilla `template` the caller named.
    pub fn declaration(&self, entry: BlockEntry, template: &str) -> Block {
        let mut declaration = entry.declaration(template);
        self.declare(&mut declaration);
        declaration
    }

    /// The type's own shape, when it declares one (`AttributeCustomShape`).
    pub fn custom_shape(&self) -> Option<&AttributeCustomShape> {
        self.get::<AttributeCustomShape>()
    }

    /// The type's computer peripheral name (`AttributeComputerIntegration`).
    pub fn computer_name(&self) -> Option<&str> {
        self.get::<AttributeComputerIntegration>()
            .map(|integration| integration.name.as_str())
    }

    /// The side configuration the type supports (`AttributeSideConfig`).
    pub fn side_config(&self) -> Option<&AttributeSideConfig> {
        self.get::<AttributeSideConfig>()
    }
}

/// A factory block's id (`MekanismBlocks.registerFactory` through `registerTieredBlock`, which
/// prefixes the tier's lower name): `mekanism:<tier>_<type>_factory`.
pub fn factory_block_id(tier: FactoryTier, factory_type: FactoryType) -> String {
    format!(
        "mekanism:{}_{}_factory",
        tier.serialized_name(),
        factory_type.serialized_name()
    )
}
