// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! All 84 Mekanism item data component declarations (`mekanism.common.registries.MekanismDataComponents`).
//!
//! Every component ID (`mekanism:<path>`) matches upstream Mekanism 10.8.0 verbatim — including
//! upstream's exact spelling `"mekanism:stabilzer_chunks"` — so items in carried recipe JSON,
//! loot tables, advancements, and existing saves decode identically.

use crate::containers::heat::HeatCapacitorDataComponent;
use crate::containers::resource::{
    AttachedChemicalsCodec, AttachedChemicalsComponent, AttachedFluidsCodec, AttachedItemsCodec,
};
use crate::data::{
    BlockDataComponent, ConfigurationDataComponent, FilterAwareComponent, FormulaComponentCodec,
    FrequencyAwareComponent, LockDataCodec, OverflowAwareCodec, PasteBucketConsumptionComponent,
    SecurityModeName, SpecializedTransporterComponent, StabilizedChunksComponent,
};
use crate::nbt_codec::{
    HostComponentCodec, bool_tag, decode_text_tag, decode_uuid_tag, encode_text_tag,
    encode_uuid_tag, tag_as_bool, tag_as_i32, tag_as_i64,
};
use crate::qio::{DriveContentsComponent, DriveMetadataComponent, PortableDashboardContentsCodec};
use crate::side_config::{
    AttachedEjectorComponent, AttachedSideConfigComponent, UpgradeAwareCodec,
};
use mekanism_api::inventory::ItemResourceCodec;
use mekanism_api::resource::ResourceTagCodec;
use mekanism_api::text::EnumColor;
use mekanism_api::tier::BaseTier;
use mekanism_registration::{ComponentEntry, ComponentRegister, ContentPackage, NamedEntry};
use mod_api::{
    Component, ComponentType, ComponentTypesEvent, Compound, Host, Identifier, ItemResource,
    JavaString, RegistrationContext, Tag, Text,
};

/// Metadata flags carried by a Mekanism `DataComponentType.Builder` declaration.
///
/// Container components opt out of the held-item swap animation. Persistence and encoding
/// cache flags describe the upstream codecs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ComponentSpec {
    pub entry: ComponentEntry,
    pub persistent: bool,
    pub ignore_swap_animation: bool,
    pub cache_encoding: bool,
}

impl ComponentSpec {
    fn to_component_type(self) -> ComponentType {
        let ty = self.entry.to_component_type();
        if self.ignore_swap_animation {
            ty.ignore_swap_animation()
        } else {
            ty
        }
    }

    const fn standard(entry: ComponentEntry) -> Self {
        Self {
            entry,
            persistent: true,
            ignore_swap_animation: false,
            cache_encoding: false,
        }
    }

    const fn cached(entry: ComponentEntry) -> Self {
        Self {
            entry,
            persistent: true,
            ignore_swap_animation: false,
            cache_encoding: true,
        }
    }

    const fn container(entry: ComponentEntry, cache_encoding: bool) -> Self {
        Self {
            entry,
            persistent: true,
            ignore_swap_animation: true,
            cache_encoding,
        }
    }

    const fn transient(entry: ComponentEntry) -> Self {
        Self {
            entry,
            persistent: false,
            ignore_swap_animation: false,
            cache_encoding: false,
        }
    }
}

// ============================================================================
// All 84 DataComponentType entries from MekanismDataComponents.java
// ============================================================================

pub const DESCRIPTION: ComponentEntry = ComponentEntry::mekanism("description");
pub const MODULE_CONTAINER: ComponentEntry = ComponentEntry::mekanism("module_container");

pub const ATTACHED_ENERGY: ComponentEntry = ComponentEntry::mekanism("energy");
pub const ATTACHED_ITEMS: ComponentEntry = ComponentEntry::mekanism("items");
pub const ATTACHED_FLUIDS: ComponentEntry = ComponentEntry::mekanism("fluids");
pub const ATTACHED_CHEMICALS: ComponentEntry = ComponentEntry::mekanism("chemicals");
pub const ATTACHED_HEAT: ComponentEntry = ComponentEntry::mekanism("heat");

pub const BIN_TIER: ComponentEntry = ComponentEntry::mekanism("tier/bin");
pub const CABLE_TIER: ComponentEntry = ComponentEntry::mekanism("tier/cable");
pub const CHEMICAL_TANK_TIER: ComponentEntry = ComponentEntry::mekanism("tier/chemical_tank");
pub const CONDUCTOR_TIER: ComponentEntry = ComponentEntry::mekanism("tier/conductor");
pub const ENERGY_CUBE_TIER: ComponentEntry = ComponentEntry::mekanism("tier/energy_cube");
pub const FACTORY_TIER: ComponentEntry = ComponentEntry::mekanism("tier/factory");
pub const FACTORY_TYPE: ComponentEntry = ComponentEntry::mekanism("factory_type");
pub const FLUID_TANK_TIER: ComponentEntry = ComponentEntry::mekanism("tier/fluid_tank");
pub const INDUCTION_CELL_TIER: ComponentEntry = ComponentEntry::mekanism("tier/induction_cell");
pub const INDUCTION_PROVIDER_TIER: ComponentEntry =
    ComponentEntry::mekanism("tier/induction_provider");
pub const PIPE_TIER: ComponentEntry = ComponentEntry::mekanism("tier/pipe");
pub const TRANSPORTER_TIER: ComponentEntry = ComponentEntry::mekanism("tier/transporter");
pub const SPECIALIZED_TRANSPORTER: ComponentEntry =
    ComponentEntry::mekanism("specialized_transporter");
pub const TUBE_TIER: ComponentEntry = ComponentEntry::mekanism("tier/tube");

pub const NUTRITIONAL_PASTE_CONSUMPTION: ComponentEntry =
    ComponentEntry::mekanism("paste_consumption");
pub const WASTE_DECAY: ComponentEntry = ComponentEntry::mekanism("waste_decay");

pub const DISASSEMBLER_MODE: ComponentEntry = ComponentEntry::mekanism("disassembler_mode");
pub const CONFIGURATOR_MODE: ComponentEntry = ComponentEntry::mekanism("configurator_mode");
pub const FLAMETHROWER_MODE: ComponentEntry = ComponentEntry::mekanism("flamethrower_mode");
pub const FREE_RUNNER_MODE: ComponentEntry = ComponentEntry::mekanism("free_runner_mode");
pub const JETPACK_MODE: ComponentEntry = ComponentEntry::mekanism("jetpack_mode");
pub const EDIT_MODE: ComponentEntry = ComponentEntry::mekanism("edit_mode");
pub const DUMP_MODE: ComponentEntry = ComponentEntry::mekanism("dump_mode");
pub const SECONDARY_DUMP_MODE: ComponentEntry = ComponentEntry::mekanism("secondary_dump_mode");
pub const REDSTONE_CONTROL: ComponentEntry = ComponentEntry::mekanism("redstone_control");
pub const REDSTONE_OUTPUT: ComponentEntry = ComponentEntry::mekanism("redstone_output");

pub const UPGRADE_TYPE: ComponentEntry = ComponentEntry::mekanism("upgrade_type");
pub const MODULE_TYPE: ComponentEntry = ComponentEntry::mekanism("module_type");

pub const DEFAULT_MANUALLY_SELECTED: ComponentEntry =
    ComponentEntry::mekanism("default_manually_selected");
pub const SCUBA_TANK_MODE: ComponentEntry = ComponentEntry::mekanism("scuba_tank_mode");
pub const ELECTRIC_BOW_MODE: ComponentEntry = ComponentEntry::mekanism("electric_bow_mode");
pub const BUCKET_MODE: ComponentEntry = ComponentEntry::mekanism("bucket_mode");
pub const ROTARY_MODE: ComponentEntry = ComponentEntry::mekanism("rotary_mode");
pub const AUTO: ComponentEntry = ComponentEntry::mekanism("auto");
pub const SORTING: ComponentEntry = ComponentEntry::mekanism("sorting");
pub const EJECT: ComponentEntry = ComponentEntry::mekanism("eject");
pub const PULL: ComponentEntry = ComponentEntry::mekanism("pull");
pub const ROUND_ROBIN: ComponentEntry = ComponentEntry::mekanism("round_robin");
pub const SINGLE_ITEM: ComponentEntry = ComponentEntry::mekanism("single");
pub const FUZZY: ComponentEntry = ComponentEntry::mekanism("fuzzy");
pub const SILK_TOUCH: ComponentEntry = ComponentEntry::mekanism("silk_touch");
pub const INVERSE: ComponentEntry = ComponentEntry::mekanism("inverse");
pub const INVERSE_REQUIRES_REPLACE: ComponentEntry = ComponentEntry::mekanism("inverse_replace");
pub const INSERT_INTO_FREQUENCY: ComponentEntry = ComponentEntry::mekanism("insert_into_frequency");

pub const FROM_RECIPE: ComponentEntry = ComponentEntry::mekanism("from_recipe");

pub const RADIUS: ComponentEntry = ComponentEntry::mekanism("radius");
pub const MIN_Y: ComponentEntry = ComponentEntry::mekanism("min_y");
pub const MAX_Y: ComponentEntry = ComponentEntry::mekanism("max_y");
pub const OVERFLOW_AWARE: ComponentEntry = ComponentEntry::mekanism("overflow");
pub const REPLACE_STACK: ComponentEntry = ComponentEntry::mekanism("replace_stack");

pub const DELAY: ComponentEntry = ComponentEntry::mekanism("delay");
pub const MIN_THRESHOLD: ComponentEntry = ComponentEntry::mekanism("min_threshold");
pub const MAX_THRESHOLD: ComponentEntry = ComponentEntry::mekanism("max_threshold");

pub const ENERGY_USAGE: ComponentEntry = ComponentEntry::mekanism("energy_usage");

pub const LONG_AMOUNT: ComponentEntry = ComponentEntry::mekanism("long_amount");
pub const ITEM_TARGET: ComponentEntry = ComponentEntry::mekanism("item_target");
pub const DRIVE_METADATA: ComponentEntry = ComponentEntry::mekanism("drive_metadata");
pub const DRIVE_CONTENTS: ComponentEntry = ComponentEntry::mekanism("drive_contents");

/// Note: Preserves Mekanism's exact upstream spelling `"stabilzer_chunks"` (missing `'i'`) so
/// existing saves and loot tables (`dimensional_stabilizer.json`) match verbatim.
pub const STABILIZER_CHUNKS: ComponentEntry = ComponentEntry::mekanism("stabilzer_chunks");

pub const ROBIT_NAME: ComponentEntry = ComponentEntry::mekanism("robit_name");
pub const ROBIT_SKIN: ComponentEntry = ComponentEntry::mekanism("robit_skin");

pub const PERSONAL_STORAGE_ID: ComponentEntry = ComponentEntry::mekanism("storage_id");

pub const LOCK: ComponentEntry = ComponentEntry::mekanism("lock");
pub const FORMULA_HOLDER: ComponentEntry = ComponentEntry::mekanism("formula");
pub const CONFIGURATION_DATA: ComponentEntry = ComponentEntry::mekanism("configuration_data");
pub const BLOCK_DATA: ComponentEntry = ComponentEntry::mekanism("block_data");
pub const COLOR: ComponentEntry = ComponentEntry::mekanism("color");

pub const OWNER: ComponentEntry = ComponentEntry::mekanism("owner");
pub const SECURITY: ComponentEntry = ComponentEntry::mekanism("security");
pub const EJECTOR: ComponentEntry = ComponentEntry::mekanism("ejector");
pub const SIDE_CONFIG: ComponentEntry = ComponentEntry::mekanism("side_config");
pub const UPGRADES: ComponentEntry = ComponentEntry::mekanism("upgrades");
pub const FILTER_AWARE: ComponentEntry = ComponentEntry::mekanism("filters");

pub const TELEPORTER_FREQUENCY: ComponentEntry = ComponentEntry::mekanism("teleporter_frequency");
pub const INVENTORY_FREQUENCY: ComponentEntry = ComponentEntry::mekanism("inventory_frequency");
pub const QIO_FREQUENCY: ComponentEntry = ComponentEntry::mekanism("qio_frequency");

pub const QIO_DASHBOARD: ComponentEntry = ComponentEntry::mekanism("qio_dashboard");

/// Every Mekanism data component with its upstream builder metadata (84 entries).
pub const ALL_SPECS: [ComponentSpec; 84] = [
    ComponentSpec::cached(DESCRIPTION),
    ComponentSpec::cached(MODULE_CONTAINER),
    ComponentSpec::container(ATTACHED_ENERGY, false),
    ComponentSpec::container(ATTACHED_ITEMS, true),
    ComponentSpec::container(ATTACHED_FLUIDS, true),
    ComponentSpec::container(ATTACHED_CHEMICALS, true),
    ComponentSpec::container(ATTACHED_HEAT, true),
    ComponentSpec::standard(BIN_TIER),
    ComponentSpec::standard(CABLE_TIER),
    ComponentSpec::standard(CHEMICAL_TANK_TIER),
    ComponentSpec::standard(CONDUCTOR_TIER),
    ComponentSpec::standard(ENERGY_CUBE_TIER),
    ComponentSpec::standard(FACTORY_TIER),
    ComponentSpec::standard(FACTORY_TYPE),
    ComponentSpec::standard(FLUID_TANK_TIER),
    ComponentSpec::standard(INDUCTION_CELL_TIER),
    ComponentSpec::standard(INDUCTION_PROVIDER_TIER),
    ComponentSpec::standard(PIPE_TIER),
    ComponentSpec::standard(TRANSPORTER_TIER),
    ComponentSpec::standard(SPECIALIZED_TRANSPORTER),
    ComponentSpec::standard(TUBE_TIER),
    ComponentSpec::standard(NUTRITIONAL_PASTE_CONSUMPTION),
    ComponentSpec::standard(WASTE_DECAY),
    ComponentSpec::standard(DISASSEMBLER_MODE),
    ComponentSpec::standard(CONFIGURATOR_MODE),
    ComponentSpec::standard(FLAMETHROWER_MODE),
    ComponentSpec::standard(FREE_RUNNER_MODE),
    ComponentSpec::standard(JETPACK_MODE),
    ComponentSpec::standard(EDIT_MODE),
    ComponentSpec::standard(DUMP_MODE),
    ComponentSpec::standard(SECONDARY_DUMP_MODE),
    ComponentSpec::standard(REDSTONE_CONTROL),
    ComponentSpec::standard(REDSTONE_OUTPUT),
    ComponentSpec::standard(UPGRADE_TYPE),
    ComponentSpec::standard(MODULE_TYPE),
    ComponentSpec::standard(DEFAULT_MANUALLY_SELECTED),
    ComponentSpec::standard(SCUBA_TANK_MODE),
    ComponentSpec::standard(ELECTRIC_BOW_MODE),
    ComponentSpec::standard(BUCKET_MODE),
    ComponentSpec::standard(ROTARY_MODE),
    ComponentSpec::standard(AUTO),
    ComponentSpec::standard(SORTING),
    ComponentSpec::standard(EJECT),
    ComponentSpec::standard(PULL),
    ComponentSpec::standard(ROUND_ROBIN),
    ComponentSpec::standard(SINGLE_ITEM),
    ComponentSpec::standard(FUZZY),
    ComponentSpec::standard(SILK_TOUCH),
    ComponentSpec::standard(INVERSE),
    ComponentSpec::standard(INVERSE_REQUIRES_REPLACE),
    ComponentSpec::standard(INSERT_INTO_FREQUENCY),
    ComponentSpec::transient(FROM_RECIPE),
    ComponentSpec::standard(RADIUS),
    ComponentSpec::standard(MIN_Y),
    ComponentSpec::standard(MAX_Y),
    ComponentSpec::cached(OVERFLOW_AWARE),
    ComponentSpec::standard(REPLACE_STACK),
    ComponentSpec::standard(DELAY),
    ComponentSpec::standard(MIN_THRESHOLD),
    ComponentSpec::standard(MAX_THRESHOLD),
    ComponentSpec::standard(ENERGY_USAGE),
    ComponentSpec::standard(LONG_AMOUNT),
    ComponentSpec::standard(ITEM_TARGET),
    ComponentSpec::standard(DRIVE_METADATA),
    ComponentSpec::cached(DRIVE_CONTENTS),
    ComponentSpec::standard(STABILIZER_CHUNKS),
    ComponentSpec::cached(ROBIT_NAME),
    ComponentSpec::standard(ROBIT_SKIN),
    ComponentSpec::standard(PERSONAL_STORAGE_ID),
    ComponentSpec::standard(LOCK),
    ComponentSpec::standard(FORMULA_HOLDER),
    ComponentSpec::standard(CONFIGURATION_DATA),
    ComponentSpec::standard(BLOCK_DATA),
    ComponentSpec::standard(COLOR),
    ComponentSpec::standard(OWNER),
    ComponentSpec::standard(SECURITY),
    ComponentSpec::cached(EJECTOR),
    ComponentSpec::cached(SIDE_CONFIG),
    ComponentSpec::cached(UPGRADES),
    ComponentSpec::cached(FILTER_AWARE),
    ComponentSpec::standard(TELEPORTER_FREQUENCY),
    ComponentSpec::standard(INVENTORY_FREQUENCY),
    ComponentSpec::standard(QIO_FREQUENCY),
    ComponentSpec::cached(QIO_DASHBOARD),
];

/// Every Mekanism [`ComponentEntry`] in registration order (84 entries).
pub const ALL: [ComponentEntry; 84] = [
    DESCRIPTION,
    MODULE_CONTAINER,
    ATTACHED_ENERGY,
    ATTACHED_ITEMS,
    ATTACHED_FLUIDS,
    ATTACHED_CHEMICALS,
    ATTACHED_HEAT,
    BIN_TIER,
    CABLE_TIER,
    CHEMICAL_TANK_TIER,
    CONDUCTOR_TIER,
    ENERGY_CUBE_TIER,
    FACTORY_TIER,
    FACTORY_TYPE,
    FLUID_TANK_TIER,
    INDUCTION_CELL_TIER,
    INDUCTION_PROVIDER_TIER,
    PIPE_TIER,
    TRANSPORTER_TIER,
    SPECIALIZED_TRANSPORTER,
    TUBE_TIER,
    NUTRITIONAL_PASTE_CONSUMPTION,
    WASTE_DECAY,
    DISASSEMBLER_MODE,
    CONFIGURATOR_MODE,
    FLAMETHROWER_MODE,
    FREE_RUNNER_MODE,
    JETPACK_MODE,
    EDIT_MODE,
    DUMP_MODE,
    SECONDARY_DUMP_MODE,
    REDSTONE_CONTROL,
    REDSTONE_OUTPUT,
    UPGRADE_TYPE,
    MODULE_TYPE,
    DEFAULT_MANUALLY_SELECTED,
    SCUBA_TANK_MODE,
    ELECTRIC_BOW_MODE,
    BUCKET_MODE,
    ROTARY_MODE,
    AUTO,
    SORTING,
    EJECT,
    PULL,
    ROUND_ROBIN,
    SINGLE_ITEM,
    FUZZY,
    SILK_TOUCH,
    INVERSE,
    INVERSE_REQUIRES_REPLACE,
    INSERT_INTO_FREQUENCY,
    FROM_RECIPE,
    RADIUS,
    MIN_Y,
    MAX_Y,
    OVERFLOW_AWARE,
    REPLACE_STACK,
    DELAY,
    MIN_THRESHOLD,
    MAX_THRESHOLD,
    ENERGY_USAGE,
    LONG_AMOUNT,
    ITEM_TARGET,
    DRIVE_METADATA,
    DRIVE_CONTENTS,
    STABILIZER_CHUNKS,
    ROBIT_NAME,
    ROBIT_SKIN,
    PERSONAL_STORAGE_ID,
    LOCK,
    FORMULA_HOLDER,
    CONFIGURATION_DATA,
    BLOCK_DATA,
    COLOR,
    OWNER,
    SECURITY,
    EJECTOR,
    SIDE_CONFIG,
    UPGRADES,
    FILTER_AWARE,
    TELEPORTER_FREQUENCY,
    INVENTORY_FREQUENCY,
    QIO_FREQUENCY,
    QIO_DASHBOARD,
];

/// Frequency component lookup key (`MekanismDataComponents.getFrequencyComponent`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FrequencyComponentKind {
    Teleporter,
    Inventory,
    Qio,
}

/// Returns the [`ComponentEntry`] for a built-in Mekanism frequency type
/// (`MekanismDataComponents.getFrequencyComponent`).
pub const fn frequency_component(kind: FrequencyComponentKind) -> ComponentEntry {
    match kind {
        FrequencyComponentKind::Teleporter => TELEPORTER_FREQUENCY,
        FrequencyComponentKind::Inventory => INVENTORY_FREQUENCY,
        FrequencyComponentKind::Qio => QIO_FREQUENCY,
    }
}

/// Registers all 84 Mekanism custom data component types into A8's [`ComponentRegister`].
pub fn register_components(components: &mut ComponentRegister<'_, '_>) {
    for spec in ALL_SPECS {
        components.register_type(spec.to_component_type());
    }
}

/// Registers all 84 Mekanism custom data component types directly into Sunrise's
/// [`ComponentTypesEvent`] (from `Hooks::component_types`).
pub fn register_component_types(event: &mut ComponentTypesEvent<'_>) {
    let mut reg = ComponentRegister::new(event);
    register_components(&mut reg);
}

/// [`ContentPackage`] registering all 84 Mekanism data component types through A8's
/// [`mekanism_registration::ModRegistry`].
#[derive(Clone, Copy, Debug, Default)]
pub struct ComponentsPackage;

impl ContentPackage for ComponentsPackage {
    fn package_name(&self) -> &'static str {
        "mekanism-components"
    }

    fn register_components(
        &self,
        _cx: &RegistrationContext,
        components: &mut ComponentRegister<'_, '_>,
    ) {
        register_components(components);
    }
}

// ============================================================================
// Typed mod_api::Component descriptors for primitive & host-independent types
// ============================================================================

/// Boolean `mod_api::Component` descriptor (`DataComponentDeferredRegister#registerBoolean`).
#[derive(Clone, Copy, Debug)]
pub struct BoolComponent(pub &'static str);

impl Component for BoolComponent {
    type Value = bool;

    fn id(&self) -> &str {
        self.0
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        tag_as_bool(value)
    }

    fn encode(&self, value: Self::Value) -> Tag {
        bool_tag(value)
    }
}

/// Signed `i32` `mod_api::Component` descriptor (`DataComponentDeferredRegister#registerInt`).
#[derive(Clone, Copy, Debug)]
pub struct IntComponent(pub &'static str);

impl Component for IntComponent {
    type Value = i32;

    fn id(&self) -> &str {
        self.0
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        tag_as_i32(value)
    }

    fn encode(&self, value: Self::Value) -> Tag {
        Tag::Int(value)
    }
}

/// Non-negative `i32` (`>= 0`) `mod_api::Component` descriptor
/// (`DataComponentDeferredRegister#registerNonNegativeInt`).
#[derive(Clone, Copy, Debug)]
pub struct NonNegativeIntComponent(pub &'static str);

impl Component for NonNegativeIntComponent {
    type Value = i32;

    fn id(&self) -> &str {
        self.0
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        tag_as_i32(value).filter(|&v| v >= 0)
    }

    fn encode(&self, value: Self::Value) -> Tag {
        Tag::Int(value.max(0))
    }
}

/// Non-negative `i64` (`>= 0`) `mod_api::Component` descriptor
/// (`ExtraCodecs.NON_NEGATIVE_LONG`, e.g. `mekanism:energy`, `mekanism:long_amount`).
#[derive(Clone, Copy, Debug)]
pub struct NonNegativeLongComponent(pub &'static str);

impl Component for NonNegativeLongComponent {
    type Value = i64;

    fn id(&self) -> &str {
        self.0
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        tag_as_i64(value).filter(|&v| v >= 0)
    }

    fn encode(&self, value: Self::Value) -> Tag {
        Tag::Long(value.max(0))
    }
}

/// UUID `mod_api::Component` descriptor (`UUIDUtil.CODEC`, `Tag::IntArray` of 4 ints).
#[derive(Clone, Copy, Debug)]
pub struct UuidComponent(pub &'static str);

impl Component for UuidComponent {
    type Value = u128;

    fn id(&self) -> &str {
        self.0
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        decode_uuid_tag(value)
    }

    fn encode(&self, value: Self::Value) -> Tag {
        encode_uuid_tag(value)
    }
}

/// Unit marker `mod_api::Component` descriptor (`Unit.CODEC` -> `{}`).
#[derive(Clone, Copy, Debug)]
pub struct UnitComponent(pub &'static str);

impl Component for UnitComponent {
    type Value = ();

    fn id(&self) -> &str {
        self.0
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        matches!(value, Tag::Compound(_)).then_some(())
    }

    fn encode(&self, _value: Self::Value) -> Tag {
        Tag::Compound(Compound::new())
    }
}

/// Namespaced [`Identifier`] `mod_api::Component` descriptor (used for `upgrade_type`,
/// `module_type`, `robit_skin`, `replace_stack`).
#[derive(Clone, Copy, Debug)]
pub struct IdComponent(pub &'static str);

impl Component for IdComponent {
    type Value = Identifier;

    fn id(&self) -> &str {
        self.0
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        let Tag::String(s) = value else {
            return None;
        };
        Identifier::parse(&s.to_string_lossy()).ok()
    }

    fn encode(&self, value: Self::Value) -> Tag {
        Tag::String(JavaString::from(value.to_string().as_str()))
    }
}

/// [`Text`] `mod_api::Component` descriptor (`ComponentSerialization.CODEC`, used for
/// `mekanism:description` and `mekanism:robit_name`).
#[derive(Clone, Copy, Debug)]
pub struct TextComponent(pub &'static str);

impl Component for TextComponent {
    type Value = Text;

    fn id(&self) -> &str {
        self.0
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        decode_text_tag(value)
    }

    fn encode(&self, value: Self::Value) -> Tag {
        encode_text_tag(&value)
    }
}

/// [`EnumColor`] `mod_api::Component` descriptor (`mekanism:color`).
#[derive(Clone, Copy, Debug)]
pub struct EnumColorComponent(pub &'static str);

impl Component for EnumColorComponent {
    type Value = EnumColor;

    fn id(&self) -> &str {
        self.0
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        let Tag::String(s) = value else {
            return None;
        };
        EnumColor::from_serialized_name(&s.to_string_lossy())
    }

    fn encode(&self, value: Self::Value) -> Tag {
        Tag::String(JavaString::from(value.registry_prefix()))
    }
}

/// [`BaseTier`] `mod_api::Component` descriptor for tier components (`mekanism:tier/*`).
#[derive(Clone, Copy, Debug)]
pub struct BaseTierComponent {
    pub id: &'static str,
    pub allow_creative: bool,
}

impl BaseTierComponent {
    pub const fn with_creative(id: &'static str) -> Self {
        Self {
            id,
            allow_creative: true,
        }
    }

    pub const fn four_tiers(id: &'static str) -> Self {
        Self {
            id,
            allow_creative: false,
        }
    }
}

impl Component for BaseTierComponent {
    type Value = BaseTier;

    fn id(&self) -> &str {
        self.id
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        let Tag::String(s) = value else {
            return None;
        };
        let tier = BaseTier::from_serialized_name(&s.to_string_lossy())?;
        if !self.allow_creative && tier == BaseTier::Creative {
            return None;
        }
        Some(tier)
    }

    fn encode(&self, value: Self::Value) -> Tag {
        Tag::String(JavaString::from(value.serialized_name()))
    }
}

/// [`SecurityModeName`] `mod_api::Component` descriptor (`mekanism:security`).
#[derive(Clone, Copy, Debug, Default)]
pub struct SecurityModeComponent;

impl Component for SecurityModeComponent {
    type Value = SecurityModeName;

    fn id(&self) -> &str {
        "mekanism:security"
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        let Tag::String(s) = value else {
            return None;
        };
        SecurityModeName::from_serialized_name(&s.to_string_lossy())
    }

    fn encode(&self, value: Self::Value) -> Tag {
        Tag::String(JavaString::from(value.serialized_name()))
    }
}

/// Host-aware codec for `mekanism:item_target` (`ItemResource.OPTIONAL_CODEC.orElse(EMPTY)`).
#[derive(Clone, Copy, Debug, Default)]
pub struct ItemTargetCodec;

impl HostComponentCodec for ItemTargetCodec {
    type Value = Option<ItemResource>;

    fn id(&self) -> &'static str {
        "mekanism:item_target"
    }

    fn encode(&self, host: &dyn Host, value: &Self::Value) -> Option<Tag> {
        match value {
            Some(res) => ItemResourceCodec.encode_resource(host, res),
            None => Some(Tag::Compound(Compound::new())),
        }
    }

    fn decode(&self, host: &dyn Host, tag: &Tag) -> Option<Self::Value> {
        match tag {
            Tag::Compound(c) if c.is_empty() => Some(None),
            other => match ItemResourceCodec.decode_resource(host, other) {
                Some(res) => Some(Some(res)),
                None => {
                    log::error!("Failed to load item target from NBT tag: {tag:?}");
                    Some(None)
                }
            },
        }
    }
}

/// Pre-built typed descriptors matching `MekanismDataComponents` fields for direct use with
/// `ItemStack::get`/`set`/`remove` and `HostComponentCodec`.
pub mod descriptors {
    use super::*;

    pub const DESCRIPTION: TextComponent = TextComponent("mekanism:description");
    pub const ATTACHED_ENERGY: NonNegativeLongComponent =
        NonNegativeLongComponent("mekanism:energy");
    pub const ATTACHED_ITEMS: AttachedItemsCodec = AttachedItemsCodec;
    pub const ATTACHED_FLUIDS: AttachedFluidsCodec = AttachedFluidsCodec;
    pub const ATTACHED_CHEMICALS: AttachedChemicalsComponent = AttachedChemicalsComponent;
    pub const ATTACHED_CHEMICALS_HOST: AttachedChemicalsCodec = AttachedChemicalsCodec;
    pub const ATTACHED_HEAT: HeatCapacitorDataComponent = HeatCapacitorDataComponent;

    pub const BIN_TIER: BaseTierComponent = BaseTierComponent::with_creative("mekanism:tier/bin");
    pub const CABLE_TIER: BaseTierComponent = BaseTierComponent::four_tiers("mekanism:tier/cable");
    pub const CHEMICAL_TANK_TIER: BaseTierComponent =
        BaseTierComponent::with_creative("mekanism:tier/chemical_tank");
    pub const CONDUCTOR_TIER: BaseTierComponent =
        BaseTierComponent::four_tiers("mekanism:tier/conductor");
    pub const ENERGY_CUBE_TIER: BaseTierComponent =
        BaseTierComponent::with_creative("mekanism:tier/energy_cube");
    pub const FACTORY_TIER: BaseTierComponent =
        BaseTierComponent::four_tiers("mekanism:tier/factory");
    pub const FLUID_TANK_TIER: BaseTierComponent =
        BaseTierComponent::with_creative("mekanism:tier/fluid_tank");
    pub const INDUCTION_CELL_TIER: BaseTierComponent =
        BaseTierComponent::four_tiers("mekanism:tier/induction_cell");
    pub const INDUCTION_PROVIDER_TIER: BaseTierComponent =
        BaseTierComponent::four_tiers("mekanism:tier/induction_provider");
    pub const PIPE_TIER: BaseTierComponent = BaseTierComponent::four_tiers("mekanism:tier/pipe");
    pub const TRANSPORTER_TIER: BaseTierComponent =
        BaseTierComponent::four_tiers("mekanism:tier/transporter");
    pub const SPECIALIZED_TRANSPORTER: SpecializedTransporterComponent =
        SpecializedTransporterComponent;
    pub const TUBE_TIER: BaseTierComponent = BaseTierComponent::four_tiers("mekanism:tier/tube");

    pub const NUTRITIONAL_PASTE_CONSUMPTION: PasteBucketConsumptionComponent =
        PasteBucketConsumptionComponent;
    pub const WASTE_DECAY: UnitComponent = UnitComponent("mekanism:waste_decay");

    pub const UPGRADE_TYPE: IdComponent = IdComponent("mekanism:upgrade_type");
    pub const MODULE_TYPE: IdComponent = IdComponent("mekanism:module_type");

    pub const DEFAULT_MANUALLY_SELECTED: BoolComponent =
        BoolComponent("mekanism:default_manually_selected");
    pub const SCUBA_TANK_MODE: BoolComponent = BoolComponent("mekanism:scuba_tank_mode");
    pub const ELECTRIC_BOW_MODE: BoolComponent = BoolComponent("mekanism:electric_bow_mode");
    pub const BUCKET_MODE: BoolComponent = BoolComponent("mekanism:bucket_mode");
    pub const ROTARY_MODE: BoolComponent = BoolComponent("mekanism:rotary_mode");
    pub const AUTO: BoolComponent = BoolComponent("mekanism:auto");
    pub const SORTING: BoolComponent = BoolComponent("mekanism:sorting");
    pub const EJECT: BoolComponent = BoolComponent("mekanism:eject");
    pub const PULL: BoolComponent = BoolComponent("mekanism:pull");
    pub const ROUND_ROBIN: BoolComponent = BoolComponent("mekanism:round_robin");
    pub const SINGLE_ITEM: BoolComponent = BoolComponent("mekanism:single");
    pub const FUZZY: BoolComponent = BoolComponent("mekanism:fuzzy");
    pub const SILK_TOUCH: BoolComponent = BoolComponent("mekanism:silk_touch");
    pub const INVERSE: BoolComponent = BoolComponent("mekanism:inverse");
    pub const INVERSE_REQUIRES_REPLACE: BoolComponent = BoolComponent("mekanism:inverse_replace");
    pub const INSERT_INTO_FREQUENCY: BoolComponent =
        BoolComponent("mekanism:insert_into_frequency");

    pub const FROM_RECIPE: UnitComponent = UnitComponent("mekanism:from_recipe");

    pub const RADIUS: NonNegativeIntComponent = NonNegativeIntComponent("mekanism:radius");
    pub const MIN_Y: IntComponent = IntComponent("mekanism:min_y");
    pub const MAX_Y: IntComponent = IntComponent("mekanism:max_y");
    pub const OVERFLOW_AWARE: OverflowAwareCodec = OverflowAwareCodec;
    pub const REPLACE_STACK: IdComponent = IdComponent("mekanism:replace_stack");

    pub const DELAY: IntComponent = IntComponent("mekanism:delay");
    pub const MIN_THRESHOLD: NonNegativeIntComponent =
        NonNegativeIntComponent("mekanism:min_threshold");
    pub const MAX_THRESHOLD: NonNegativeIntComponent =
        NonNegativeIntComponent("mekanism:max_threshold");
    pub const ENERGY_USAGE: NonNegativeIntComponent =
        NonNegativeIntComponent("mekanism:energy_usage");

    pub const LONG_AMOUNT: NonNegativeLongComponent =
        NonNegativeLongComponent("mekanism:long_amount");
    pub const ITEM_TARGET: ItemTargetCodec = ItemTargetCodec;
    pub const DRIVE_METADATA: DriveMetadataComponent = DriveMetadataComponent;
    pub const DRIVE_CONTENTS: DriveContentsComponent = DriveContentsComponent;
    pub const STABILIZER_CHUNKS: StabilizedChunksComponent = StabilizedChunksComponent;

    pub const ROBIT_NAME: TextComponent = TextComponent("mekanism:robit_name");
    pub const ROBIT_SKIN: IdComponent = IdComponent("mekanism:robit_skin");
    pub const PERSONAL_STORAGE_ID: UuidComponent = UuidComponent("mekanism:storage_id");

    pub const LOCK: LockDataCodec = LockDataCodec;
    pub const FORMULA_HOLDER: FormulaComponentCodec = FormulaComponentCodec;
    pub const CONFIGURATION_DATA: ConfigurationDataComponent = ConfigurationDataComponent;
    pub const BLOCK_DATA: BlockDataComponent = BlockDataComponent;
    pub const COLOR: EnumColorComponent = EnumColorComponent("mekanism:color");

    pub const OWNER: UuidComponent = UuidComponent("mekanism:owner");
    pub const SECURITY: SecurityModeComponent = SecurityModeComponent;
    pub const EJECTOR: AttachedEjectorComponent = AttachedEjectorComponent;
    pub const SIDE_CONFIG: AttachedSideConfigComponent = AttachedSideConfigComponent;
    pub const UPGRADES: UpgradeAwareCodec = UpgradeAwareCodec;
    pub const FILTER_AWARE: FilterAwareComponent = FilterAwareComponent;

    pub const TELEPORTER_FREQUENCY: FrequencyAwareComponent =
        FrequencyAwareComponent::new("mekanism:teleporter_frequency");
    pub const INVENTORY_FREQUENCY: FrequencyAwareComponent =
        FrequencyAwareComponent::new("mekanism:inventory_frequency");
    pub const QIO_FREQUENCY: FrequencyAwareComponent =
        FrequencyAwareComponent::new("mekanism:qio_frequency");
    pub const QIO_DASHBOARD: PortableDashboardContentsCodec = PortableDashboardContentsCodec;
}

/// Helper returning the full `namespace:path` string for any [`ComponentEntry`].
pub fn entry_id(entry: ComponentEntry) -> String {
    entry.id_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_attached_container_values_skip_the_held_item_swap_animation() {
        // MekanismDataComponents.java:126-142 and DataComponentDeferredRegister.java:56-66.
        let ignored: Vec<_> = ALL_SPECS
            .into_iter()
            .map(ComponentSpec::to_component_type)
            .filter(|ty| ty.ignore_swap_animation)
            .map(|ty| ty.id)
            .collect();
        assert_eq!(
            ignored,
            [
                "mekanism:energy",
                "mekanism:items",
                "mekanism:fluids",
                "mekanism:chemicals",
                "mekanism:heat",
            ]
        );
    }
}
