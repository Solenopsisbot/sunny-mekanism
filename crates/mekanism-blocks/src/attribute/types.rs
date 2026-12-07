// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The attribute types (`mekanism.common.block.attribute.*`) and the constants Mekanism keeps in
//! `Attributes`.
//!
//! Every struct here answers the same question its Java class does, with the data a Sunrise mod
//! can act on: no registry objects, no NeoForge suppliers of classes. Where Mekanism reads a live
//! config value the field is a supplier, so a reload is seen the way `IntSupplier` was.

use super::Attribute;
use super::state::{AttributeState, StatePropertyDecl};
use mekanism_api::text::EnumColor;
use mekanism_api::tier::{BaseTier, Tier};
use mod_api::{BlockPos, Direction, ParticleOptions, SoundEventKey, VoxelShape};
use std::fmt;
use std::sync::Arc;

/// A block that is active (`AttributeStateActive`): the `active` property, plus optional ambient
/// light while active.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttributeStateActive {
    /// Light emitted while the state is active and 0 while inactive (`ambientLight`).
    pub ambient_light: u8,
}

impl Attribute for AttributeStateActive {
    fn state(&self) -> Option<&dyn AttributeState> {
        Some(self)
    }
}

impl AttributeState for AttributeStateActive {
    fn properties(&self) -> Vec<StatePropertyDecl> {
        vec![StatePropertyDecl::boolean("active", false)]
    }

    fn copied_properties(&self) -> Vec<&'static str> {
        vec!["active"]
    }
}

/// A block with an `open` state property (`AttributeStateOpen`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AttributeStateOpen;

/// The singleton open attribute (`AttributeStateOpen.INSTANCE`).
pub const OPEN: AttributeStateOpen = AttributeStateOpen;

impl Attribute for AttributeStateOpen {
    fn state(&self) -> Option<&dyn AttributeState> {
        Some(self)
    }
}

impl AttributeState for AttributeStateOpen {
    fn properties(&self) -> Vec<StatePropertyDecl> {
        vec![StatePropertyDecl::boolean("open", false)]
    }

    fn copied_properties(&self) -> Vec<&'static str> {
        vec!["open"]
    }
}

/// A boiler valve's mode (`AttributeStateBoilerValveMode.BoilerValveMode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoilerValveMode {
    /// Take steam in.
    Input,
    /// Send steam out.
    OutputSteam,
    /// Send coolant out.
    OutputCoolant,
}

impl BoilerValveMode {
    /// All three modes in ordinal order (`BoilerValveMode.VALUES`).
    pub const ALL: [Self; 3] = [Self::Input, Self::OutputSteam, Self::OutputCoolant];

    /// The serialized value (`getSerializedName`).
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::OutputSteam => "output_steam",
            Self::OutputCoolant => "output_coolant",
        }
    }

    /// The translation key of the mode's name (`MekanismLang.BOILER_VALVE_MODE_*`).
    pub const fn lang_key(self) -> &'static str {
        match self {
            Self::Input => "boiler.mekanism.valve_mode_input",
            Self::OutputSteam => "boiler.mekanism.valve_mode_output_steam",
            Self::OutputCoolant => "boiler.mekanism.valve_mode_output_coolant",
        }
    }

    /// The colour the mode's text takes (`EnumColor`).
    pub const fn color(self) -> EnumColor {
        match self {
            Self::Input => EnumColor::BrightGreen,
            Self::OutputSteam => EnumColor::Red,
            Self::OutputCoolant => EnumColor::DarkAqua,
        }
    }

    /// The mode a serialized value names.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.serialized_name() == name)
    }

    /// `IIncrementalEnum.byIndex`: the ordinal, clamped around the list (`ByIdMap` wraps).
    pub fn by_index(index: i32) -> Self {
        Self::ALL[index.rem_euclid(Self::ALL.len() as i32) as usize]
    }

    /// The number of modes (`IIncrementalEnum.valueCount`).
    pub const fn value_count() -> usize {
        Self::ALL.len()
    }
}

/// The mode property's serialized value order (`EnumProperty.create` order).
pub const BOILER_VALVE_MODES: &[&str] = &["input", "output_steam", "output_coolant"];

/// A boiler valve's mode property (`AttributeStateBoilerValveMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AttributeStateBoilerValveMode;

impl Attribute for AttributeStateBoilerValveMode {
    fn state(&self) -> Option<&dyn AttributeState> {
        Some(self)
    }
}

impl AttributeState for AttributeStateBoilerValveMode {
    fn properties(&self) -> Vec<StatePropertyDecl> {
        vec![StatePropertyDecl::enumeration(
            "mode",
            BOILER_VALVE_MODES,
            "input",
        )]
    }

    fn copied_properties(&self) -> Vec<&'static str> {
        vec!["mode"]
    }
}

/// A block's outline shape, either one for every state or one per facing
/// (`AttributeCustomShape`).
#[derive(Clone, Debug)]
pub enum AttributeCustomShape {
    /// One shape, whatever the block faces.
    Single(VoxelShape),
    /// A shape per facing direction; the block also needs a facing attribute.
    Facing(Vec<(Direction, VoxelShape)>),
    /// A shape per facing direction built on first use, from a shape table that is a union of
    /// hundreds of boxes (`BlockShapes.X`): a machine shape is only needed once a block is
    /// declared or a part answers a state's outline, and building the whole table for every
    /// declaration costs seconds.
    LazyFacing(fn() -> &'static [(Direction, VoxelShape)]),
}

impl AttributeCustomShape {
    /// The shape for `facing`, as `BlockBase.getShape` picks it.
    ///
    /// `None` where the table has no entry for the direction, which upstream treats as a
    /// programming error (it throws).
    pub fn shape_for(&self, facing: Option<Direction>) -> Option<&VoxelShape> {
        match self {
            Self::Single(shape) => Some(shape),
            Self::Facing(shapes) => Self::lookup(shapes, facing),
            Self::LazyFacing(table) => Self::lookup(table(), facing),
        }
    }

    fn lookup(
        shapes: &[(Direction, VoxelShape)],
        facing: Option<Direction>,
    ) -> Option<&VoxelShape> {
        let facing = facing?;
        shapes
            .iter()
            .find(|(direction, _)| *direction == facing)
            .map(|(_, shape)| shape)
    }

    /// Whether the block needs a facing attribute to answer a shape.
    pub const fn needs_facing(&self) -> bool {
        matches!(self, Self::Facing(_) | Self::LazyFacing(_))
    }
}

impl Attribute for AttributeCustomShape {}

/// Whether a custom selection box is drawn from a Java model (`AttributeCustomSelectionBox`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttributeCustomSelectionBox {
    /// True for a Java block model (`AttributeCustomSelectionBox.JAVA`), false for the JSON
    /// model's own box (`JSON`).
    pub java_model: bool,
}

/// `AttributeCustomSelectionBox.JSON`.
pub const CUSTOM_SELECTION_BOX_JSON: AttributeCustomSelectionBox =
    AttributeCustomSelectionBox { java_model: false };

/// `AttributeCustomSelectionBox.JAVA`.
pub const CUSTOM_SELECTION_BOX_JAVA: AttributeCustomSelectionBox =
    AttributeCustomSelectionBox { java_model: true };

impl Attribute for AttributeCustomSelectionBox {}

/// A machine's energy use and buffer size (`AttributeEnergy`).
#[derive(Clone)]
pub struct AttributeEnergy {
    /// Energy used per tick (`IntSupplier energyUsage`).
    pub energy_usage: Arc<dyn Fn() -> i64 + Send + Sync>,
    /// Ticks one operation takes before upgrades (`IntSupplier baseTicksRequired`).
    pub base_ticks_required: Arc<dyn Fn() -> i64 + Send + Sync>,
    /// The multiplier factories scale by (`baseMultiplier`).
    pub base_multiplier: i64,
}

/// How many ticks of use a machine's buffer holds (`AttributeEnergy.STORAGE_MULTIPLIER`).
pub const ENERGY_STORAGE_MULTIPLIER: i64 = 4;

impl AttributeEnergy {
    /// A machine whose buffer holds four ticks of use, or one operation's ticks when longer.
    pub fn new(
        energy_usage: Arc<dyn Fn() -> i64 + Send + Sync>,
        base_ticks_required: Arc<dyn Fn() -> i64 + Send + Sync>,
    ) -> Self {
        Self::with_multiplier(energy_usage, base_ticks_required, 1)
    }

    /// A machine with an extra multiplier over the ticks-based one.
    pub fn with_multiplier(
        energy_usage: Arc<dyn Fn() -> i64 + Send + Sync>,
        base_ticks_required: Arc<dyn Fn() -> i64 + Send + Sync>,
        base_multiplier: i64,
    ) -> Self {
        Self {
            energy_usage,
            base_ticks_required,
            base_multiplier,
        }
    }

    /// Energy used per tick (`getUsage`).
    pub fn usage(&self) -> i64 {
        (self.energy_usage)()
    }

    /// The buffer size in energy (`getStorage`).
    pub fn storage(&self) -> i64 {
        self.usage().wrapping_mul(self.multiplier())
    }

    /// Ticks one operation takes (`getBaseTicksRequired`).
    pub fn base_ticks_required(&self) -> i64 {
        (self.base_ticks_required)()
    }

    /// The multiplier over the usage (`getBaseMultiplier`).
    pub fn multiplier(&self) -> i64 {
        self.multiplier_for(self.base_ticks_required())
    }

    /// The multiplier for `ticks_required` (`getMultiplier`): the longer of the operation and
    /// four ticks, times the base multiplier.
    pub fn multiplier_for(&self, ticks_required: i64) -> i64 {
        ticks_required.max(ENERGY_STORAGE_MULTIPLIER) * self.base_multiplier
    }

    /// The attribute a factory of `processes` parallel operations uses (`scaleForFactory`).
    pub fn scale_for_factory(&self, processes: i64) -> Self {
        Self {
            energy_usage: self.energy_usage.clone(),
            base_ticks_required: self.base_ticks_required.clone(),
            base_multiplier: self.base_multiplier * processes,
        }
    }
}

impl fmt::Debug for AttributeEnergy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AttributeEnergy")
            .field("usage", &self.usage())
            .field("base_ticks_required", &self.base_ticks_required())
            .field("base_multiplier", &self.base_multiplier)
            .finish()
    }
}

impl PartialEq for AttributeEnergy {
    fn eq(&self, other: &Self) -> bool {
        self.usage() == other.usage()
            && self.base_ticks_required() == other.base_ticks_required()
            && self.base_multiplier == other.base_multiplier
    }
}

impl Attribute for AttributeEnergy {}

/// A block that stores energy itself, with the buffer size as a live value
/// (`AttributeEnergyStorage`).
#[derive(Clone)]
pub struct AttributeEnergyStorage {
    /// The buffer's capacity in energy (`LongSupplier energyStorage`).
    pub energy_storage: Arc<dyn Fn() -> i64 + Send + Sync>,
}

impl AttributeEnergyStorage {
    /// A storage of `capacity` energy.
    pub fn new(capacity: Arc<dyn Fn() -> i64 + Send + Sync>) -> Self {
        Self {
            energy_storage: capacity,
        }
    }

    /// The capacity (`getAsLong`).
    pub fn capacity(&self) -> i64 {
        (self.energy_storage)()
    }
}

impl fmt::Debug for AttributeEnergyStorage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AttributeEnergyStorage")
            .field("capacity", &self.capacity())
            .finish()
    }
}

impl PartialEq for AttributeEnergyStorage {
    fn eq(&self, other: &Self) -> bool {
        self.capacity() == other.capacity()
    }
}

impl Attribute for AttributeEnergyStorage {}

/// The factory kind a block makes (`AttributeFactoryType`).
///
/// Mekanism holds a `FactoryType` enum from package C2 here. C1 carries only its name, so the two
/// crates stay acyclic; C2 turns it back into its own enum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttributeFactoryType {
    /// The factory type's serialized name (`smelting`, `enriching`, ...).
    pub factory_type: &'static str,
}

impl Attribute for AttributeFactoryType {}

/// The menu a machine opens (`AttributeGui`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttributeGui {
    /// The menu declaration the block opens, by identifier (`ContainerTypeRegistryObject`).
    pub container: String,
    /// A name that replaces the block entity's own in the menu title
    /// (`customName`, an `ILangEntry`).
    pub custom_name: Option<&'static str>,
}

impl AttributeGui {
    /// A machine menu under the block entity's own name.
    pub fn new(container: impl Into<String>) -> Self {
        Self {
            container: container.into(),
            custom_name: None,
        }
    }

    /// A machine menu with its own title key.
    pub fn with_custom_name(container: impl Into<String>, name: &'static str) -> Self {
        Self {
            container: container.into(),
            custom_name: Some(name),
        }
    }

    /// Whether the menu has a name other than the default `container.` one
    /// (`hasCustomName`).
    pub fn has_custom_name(&self) -> bool {
        self.custom_name.is_some()
    }
}

impl Attribute for AttributeGui {}

/// A machine's own sound (`AttributeSound`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttributeSound {
    /// The sound event the machine plays (`SoundEventRegistryObject`).
    pub sound: SoundEventKey,
}

impl Attribute for AttributeSound {}

/// A tiered block (`AttributeTier`).
#[derive(Clone)]
pub struct AttributeTier {
    /// The tier object the block carries (`ITier`), asked for its [`BaseTier`].
    pub tier: Arc<dyn Tier + Send + Sync>,
}

impl AttributeTier {
    /// A tiered block.
    pub fn new(tier: Arc<dyn Tier + Send + Sync>) -> Self {
        Self { tier }
    }

    /// The tier's base tier (`tier.getBaseTier`).
    pub fn base_tier(&self) -> BaseTier {
        self.tier.base_tier()
    }
}

impl fmt::Debug for AttributeTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AttributeTier")
            .field("tier", &self.tier.serialized_name())
            .finish()
    }
}

impl PartialEq for AttributeTier {
    fn eq(&self, other: &Self) -> bool {
        self.tier.serialized_name() == other.tier.serialized_name()
    }
}

impl Attribute for AttributeTier {}

/// A block that can be upgraded into another block (`AttributeUpgradeable`).
#[derive(Clone, Default)]
pub struct AttributeUpgradeable {
    /// The block the upgrade produces, by identifier; `None` for a block with no upgrade
    /// (`upgradeBlock`).
    pub upgrade_block: Option<String>,
}

impl AttributeUpgradeable {
    /// A block whose upgrade is `upgrade_block`.
    pub fn new(upgrade_block: impl Into<String>) -> Self {
        Self {
            upgrade_block: Some(upgrade_block.into()),
        }
    }

    /// Whether the block upgrades into something.
    pub fn has_upgrade(&self) -> bool {
        self.upgrade_block.is_some()
    }
}

impl fmt::Debug for AttributeUpgradeable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AttributeUpgradeable")
            .field("upgrade_block", &self.upgrade_block)
            .finish()
    }
}

impl PartialEq for AttributeUpgradeable {
    fn eq(&self, other: &Self) -> bool {
        self.upgrade_block == other.upgrade_block
    }
}

impl Attribute for AttributeUpgradeable {}

/// The upgrades a machine accepts (`AttributeUpgradeSupport`), named by its upgrade tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttributeUpgradeSupport {
    /// The upgrade tag, without its `#`, that lists the supported upgrades (`TagKey<Upgrade>`).
    pub supported_upgrades: &'static str,
}

impl Attribute for AttributeUpgradeSupport {}

/// The upgrade tags Mekanism names (`MekanismTags.Upgrades`, in the `upgrade_support` tag
/// directory).
pub mod upgrade_tags {
    /// `MekanismTags.Upgrades.SIMPLE_MACHINE_UPGRADES`.
    pub const SIMPLE_MACHINE_UPGRADES: &str = "mekanism:upgrade_support/simple_machine";
    /// `MekanismTags.Upgrades.DEFAULT_MACHINE_UPGRADES`.
    pub const DEFAULT_MACHINE_UPGRADES: &str = "mekanism:upgrade_support/default_machine";
    /// `MekanismTags.Upgrades.DEFAULT_ADVANCED_MACHINE_UPGRADES`.
    pub const DEFAULT_ADVANCED_MACHINE_UPGRADES: &str =
        "mekanism:upgrade_support/default_advanced_machine";
    /// `MekanismTags.Upgrades.MUFFLING_ONLY`.
    pub const MUFFLING_ONLY: &str = "mekanism:upgrade_support/muffling_only";
    /// `MekanismTags.Upgrades.ANCHOR_ONLY`.
    pub const ANCHOR_ONLY: &str = "mekanism:upgrade_support/anchor_only";
    /// `MekanismTags.Upgrades.XP_CONTAINMENT_ONLY`.
    pub const XP_CONTAINMENT_ONLY: &str = "mekanism:upgrade_support/xp_containment_only";
    /// `MekanismTags.Upgrades.QIO_FILTER_HANDLER`.
    pub const QIO_FILTER_HANDLER: &str = "mekanism:upgrade_support/qio_filter_handler";
}

/// A custom explosion resistance (`AttributeCustomResistance`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AttributeCustomResistance {
    /// The resistance `BlockBase.getExplosionResistance` answers with.
    pub resistance: f32,
}

impl Attribute for AttributeCustomResistance {}

/// A fixed light emission (`AttributeLight`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttributeLight {
    /// Light emitted, 0 to 15.
    pub light: u8,
}

impl Attribute for AttributeLight {}

impl AttributeLight {
    /// A block emitting `light`.
    pub const fn new(light: u8) -> Self {
        Self { light }
    }
}

/// A particle a machine's block emits while active (`AttributeParticleFX.Particle`).
#[derive(Clone)]
pub struct AttributeParticle {
    /// The particle kind (`ParticleOptions`).
    pub kind: ParticleOptions,
    /// Where the particle starts, block-local (`Vec3`).
    pub pos: [f64; 3],
}

impl Attribute for AttributeParticle {}

/// One particle draw for an active machine (`Function<RandomSource, Particle>`).
pub type ParticleDrawFn =
    Arc<dyn Fn(&mut dyn mod_api::RandomSource) -> AttributeParticle + Send + Sync>;

/// Where a particle starts, drawn afresh each tick (`Function<RandomSource, Vec3>`).
pub type ParticlePosFn = Arc<dyn Fn(&mut dyn mod_api::RandomSource) -> [f64; 3] + Send + Sync>;

/// A block's active-machine particle effect (`AttributeParticleFX`).
#[derive(Clone, Default)]
pub struct AttributeParticleFX {
    /// One entry per particle per tick; a dense effect repeats its supplier
    /// (`particleFunctions`).
    pub particles: Vec<ParticleDrawFn>,
}

impl AttributeParticleFX {
    /// A dense effect: `density` draws of `supplier` per tick (`addDense`).
    pub fn add_dense(mut self, kind: ParticleOptions, density: usize, pos: ParticlePosFn) -> Self {
        for _ in 0..density {
            let kind = kind.clone();
            let pos = pos.clone();
            self.particles
                .push(Arc::new(move |random| AttributeParticle {
                    kind: kind.clone(),
                    pos: pos(random),
                }));
        }
        self
    }

    /// One particle per tick (`add`).
    pub fn add(mut self, kind: ParticleOptions, pos: ParticlePosFn) -> Self {
        self.particles
            .push(Arc::new(move |random| AttributeParticle {
                kind: kind.clone(),
                pos: pos(random),
            }));
        self
    }

    /// The draws this effect makes each tick (`getParticleFunctions`).
    pub fn particle_functions(&self) -> &[ParticleDrawFn] {
        &self.particles
    }
}

impl fmt::Debug for AttributeParticleFX {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AttributeParticleFX")
            .field("particles", &self.particles.len())
            .finish()
    }
}

impl Attribute for AttributeParticleFX {}

/// A block's position in a facing table, for callers that key shapes by a direction.
pub type DirectionalShapes = Vec<(Direction, VoxelShape)>;

/// The block position a bounding attribute's predicate is given.
pub type BoundingPos = BlockPos;
