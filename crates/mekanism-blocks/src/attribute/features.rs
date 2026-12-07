// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The marker and behaviour attributes (`Attributes.java`'s nested classes, plus
//! `AttributeMultiblock`, `AttributeSideConfig` and `AttributeCustomPathType`).
//!
//! These carry no state property; they say what a machine *is* (secured, comparator-readable,
//! inventory-bearing, redstone-emitting, part of a multiblock) and the block part or a later
//! package acts on it.

use super::Attribute;
use mod_api::{BlockEntityRef, BlockState, Direction, LevelHost, PathType};
use std::sync::Arc;

/// A block that supports security (`Attributes.AttributeSecurity`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AttributeSecurity;

impl Attribute for AttributeSecurity {}

/// A block that supports comparators (`Attributes.AttributeComparator`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AttributeComparator;

impl Attribute for AttributeComparator {}

/// A block with an inventory (`Attributes.AttributeInventory`).
///
/// Mekanism's generic builder type only exists so the datagen loot builder can be consumed here;
/// Sunrise reads loot from data files, so the constructor's flag survives and the builder does
/// not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AttributeInventory {
    /// Whether the block's loot table applies a custom contents function
    /// (`customLootBuilder != null`).
    pub custom_loot: bool,
}

impl AttributeInventory {
    /// An inventory whose loot table saves its contents.
    pub const fn with_contents() -> Self {
        Self { custom_loot: true }
    }

    /// Whether the block's loot function should run (`applyLoot`).
    pub const fn applies_loot(&self) -> bool {
        self.custom_loot
    }
}

impl Attribute for AttributeInventory {}

/// A block that integrates with computer mods (`Attributes.AttributeComputerIntegration`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttributeComputerIntegration {
    /// The name the computer mod's peripheral is registered under (`name`).
    pub name: String,
}

impl Attribute for AttributeComputerIntegration {}

/// A block with a redstone input configuration (`Attributes.AttributeRedstone`).
///
/// The only property it changes upstream is that such a block must not conduct redstone through
/// itself. Sunrise has no declaration for the conductor bit yet (see
/// `docs/gaps/port-c1.md`), so the attribute is carried for the machine components that read it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AttributeRedstone;

impl Attribute for AttributeRedstone {}

/// When mobs may spawn on a block (`Attributes.AttributeMobSpawn`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MobSpawnRule {
    /// A sturdy top face with light below 14, vanilla's default (`NEVER` is the exception).
    Default,
    /// Never (`AttributeMobSpawn.NEVER`).
    Never,
    /// Only outside a formed multiblock (`AttributeMobSpawn.WHEN_NOT_FORMED`).
    WhenNotFormed,
}

/// A block's mob-spawn rule (`Attributes.AttributeMobSpawn`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttributeMobSpawn {
    /// The rule the block declares.
    pub rule: MobSpawnRule,
}

impl AttributeMobSpawn {
    /// `AttributeMobSpawn.NEVER`.
    pub const NEVER: Self = Self {
        rule: MobSpawnRule::Never,
    };
    /// `AttributeMobSpawn.WHEN_NOT_FORMED`.
    pub const WHEN_NOT_FORMED: Self = Self {
        rule: MobSpawnRule::WhenNotFormed,
    };
}

impl Attribute for AttributeMobSpawn {}

/// A block's custom path classification (`Attributes.AttributeMobSpawn`'s sibling,
/// `AttributeCustomPathType` / `PathCheck`).
pub trait PathCheck: Send + Sync {
    /// The path type at `pos`, or `None` to keep the game's own (`getBlockPathType`).
    fn path_type(
        &self,
        level: &dyn LevelHost,
        pos: [i32; 3],
        state: BlockState,
    ) -> Option<PathType>;
}

/// A block whose path classification a multiblock changes (`AttributeCustomPathType`).
#[derive(Clone)]
pub struct AttributeCustomPathType {
    /// The check (`pathCheck`).
    pub check: Arc<dyn PathCheck>,
}

impl std::fmt::Debug for AttributeCustomPathType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AttributeCustomPathType")
            .finish_non_exhaustive()
    }
}

impl AttributeCustomPathType {
    /// A block whose own cells are fences while a multiblock forms around them
    /// (`AttributeCustomPathType.WHEN_NOT_FORMED`).
    pub fn when_not_formed() -> Self {
        Self {
            check: Arc::new(WhenNotFormed),
        }
    }
}

/// `AttributeCustomPathType.WHEN_NOT_FORMED`'s check: a fence inside a formed multiblock.
struct WhenNotFormed;

impl PathCheck for WhenNotFormed {
    fn path_type(
        &self,
        _level: &dyn LevelHost,
        _pos: [i32; 3],
        _state: BlockState,
    ) -> Option<PathType> {
        // `WorldUtils.isInsideFormedMultiblock` needs the multiblock system (package E8); until
        // it is wired the check answers nothing, which is the game's own classification.
        None
    }
}

impl Attribute for AttributeCustomPathType {}

/// The signal an emitter answers at a side (`ToIntBiFunction<TILE, Direction>`).
pub type RedstoneLevelFn =
    Arc<dyn Fn(&dyn LevelHost, BlockEntityRef, Option<Direction>) -> i32 + Send + Sync>;

/// Whether redstone wire may connect to a side (`BiPredicate<BlockState, Direction>`). The level
/// is the block callback's read-only view, so a rule that needs the state's `facing` reads it
/// through `LevelHost::block_states()` (`AttributeSet::facing_in`).
pub type WireConnectFn =
    Arc<dyn Fn(&dyn LevelHost, BlockState, Option<Direction>) -> bool + Send + Sync>;

/// A block that emits redstone (`Attributes.AttributeRedstoneEmitter`).
#[derive(Clone)]
pub struct AttributeRedstoneEmitter {
    /// The signal at `side` (`ToIntBiFunction<TILE, Direction>`); `None` names no side, the
    /// "no direction" read `ownSignal` makes.
    pub redstone_level: RedstoneLevelFn,
    /// Whether redstone wire may connect to `side` (`canWireConnect`); the default is vanilla's,
    /// "any direction but none".
    pub can_wire_connect: WireConnectFn,
}

impl std::fmt::Debug for AttributeRedstoneEmitter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AttributeRedstoneEmitter")
            .finish_non_exhaustive()
    }
}

impl AttributeRedstoneEmitter {
    /// An emitter with vanilla's wire connection rule.
    pub fn new(redstone_level: RedstoneLevelFn) -> Self {
        Self {
            redstone_level,
            can_wire_connect: Arc::new(|_, _, direction| direction.is_some()),
        }
    }

    /// An emitter with its own wire connection rule.
    pub fn with_wire_rule(
        redstone_level: RedstoneLevelFn,
        can_wire_connect: WireConnectFn,
    ) -> Self {
        Self {
            redstone_level,
            can_wire_connect,
        }
    }
}

impl Attribute for AttributeRedstoneEmitter {}

/// Java's own wire rule for an emitter that faces one way
/// (`(state, direction) -> direction != null && direction.getOpposite() == Attribute.getFacing(state)`,
/// `MekanismBlockTypes.java:696`): wire connects only on the block's back, and a state whose
/// facing cannot be read keeps vanilla's default, "any direction but none".
pub fn back_face_wire(direction: Option<Direction>, facing: Option<Direction>) -> bool {
    match facing {
        Some(facing) => direction.is_some_and(|direction| direction.opposite() == facing),
        None => direction.is_some(),
    }
}

/// How a block takes part in a multiblock (`AttributeMultiblock.MultiblockType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MultiblockType {
    /// The controller block (`EXTERNAL`).
    External,
    /// A structural block inside the shell (`STRUCTURAL`).
    Structural,
    /// A block treated as part of the inside (`INTERNAL`).
    Internal,
}

/// A block that is part of a multiblock (`AttributeMultiblock`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttributeMultiblock {
    /// Which part of the multiblock the block is.
    pub kind: MultiblockType,
}

impl AttributeMultiblock {
    /// `AttributeMultiblock.EXTERNAL`.
    pub const EXTERNAL: Self = Self {
        kind: MultiblockType::External,
    };
    /// `AttributeMultiblock.STRUCTURAL`.
    pub const STRUCTURAL: Self = Self {
        kind: MultiblockType::Structural,
    };
    /// `AttributeMultiblock.INTERNAL`.
    pub const INTERNAL: Self = Self {
        kind: MultiblockType::Internal,
    };
}

impl Attribute for AttributeMultiblock {}

/// The transmission kinds a side configuration covers (`AttributeSideConfig`).
///
/// Mekanism's `Set<TransmissionType>` is ordered for the GUI, so this keeps a vector. Package E5
/// owns the `TransmissionType` enum; the names here are its serialized names.
pub mod transmission {
    /// `TransmissionType.ENERGY`.
    pub const ENERGY: &str = "energy";
    /// `TransmissionType.FLUID`.
    pub const FLUID: &str = "fluids";
    /// `TransmissionType.CHEMICAL`.
    pub const CHEMICAL: &str = "chemicals";
    /// `TransmissionType.ITEM`.
    pub const ITEM: &str = "items";
    /// `TransmissionType.HEAT`.
    pub const HEAT: &str = "heat";
}

/// The transmissions a machine's side configuration covers (`AttributeSideConfig`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttributeSideConfig {
    /// Supported types, in the order the GUI shows them.
    pub supported_types: Vec<&'static str>,
}

impl AttributeSideConfig {
    /// `AttributeSideConfig.create`: at least one type, in display order.
    ///
    /// # Panics
    /// With no types, as upstream throws `IllegalArgumentException`.
    pub fn create(types: impl IntoIterator<Item = &'static str>) -> Self {
        let supported_types: Vec<&'static str> = types.into_iter().collect();
        assert!(
            !supported_types.is_empty(),
            "Expected at least one supported transmission type"
        );
        Self { supported_types }
    }

    /// `AttributeSideConfig.ELECTRIC_MACHINE`: items and energy.
    pub fn electric_machine() -> Self {
        Self::create([transmission::ITEM, transmission::ENERGY])
    }

    /// `AttributeSideConfig.ADVANCED_ELECTRIC_MACHINE`: items, chemicals and energy.
    pub fn advanced_electric_machine() -> Self {
        Self::create([
            transmission::ITEM,
            transmission::CHEMICAL,
            transmission::ENERGY,
        ])
    }

    /// Whether the configuration covers `transmission`.
    pub fn supports(&self, transmission: &str) -> bool {
        self.supported_types.contains(&transmission)
    }
}

impl Attribute for AttributeSideConfig {}
