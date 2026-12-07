// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Concrete chemical tanks and pigment chemicals (`mekanism.common.capabilities.chemical`,
//! `mekanism.common.chemical`).
//!
//! Covers:
//! - [`EnumColorPigment`][]: `common/chemical/EnumColorPigment.java`
//! - [`VariableCapacityChemicalTank`][]: `capabilities/chemical/VariableCapacityChemicalTank.java`
//! - [`ChemicalTankChemicalTank`][]: `capabilities/chemical/ChemicalTankChemicalTank.java`
//! - [`StackedWasteBarrel`][]: `capabilities/chemical/StackedWasteBarrel.java`

use crate::{
    MultiblockFormState, formed_predicate, not_external_formed_predicate, simulate_in_nested_tx,
};
use mekanism_api::chemical::{
    AlwaysAllowAttributeValidator, BasicChemical, BasicChemicalTank, Chemical,
    ChemicalAttributeValidator, ChemicalError, ChemicalInstance, ChemicalResource,
    ChemicalSerializer, ChemicalTank, ENUM_COLOR_PIGMENT_SERIALIZER_ID, MAX_LIGHT_LEVEL,
};
use mekanism_api::color_map::SupportsColorMap;
use mekanism_api::datamaps::chemical::attribute::{ChemicalAttribute, ChemicalRadioactivity};
use mekanism_api::functions::internal_only;
use mekanism_api::preconditions::PreconditionError;
use mekanism_api::resource::{LargeResourceStack, ResourceContainer, TransferError};
use mekanism_api::serialization_constants;
use mekanism_api::text::EnumColor;
use mekanism_api::tier::BaseTier;
use mekanism_api::transaction::RateLimitTracker;
use mekanism_api::{AutomationType, ContentsListener};
use mekanism_config::{GeneralConfig, MekanismConfig, TierConfig};
use mekanism_helpers::transaction::internal_only_rate_limit;
use mod_api::{Host, Identifier, InvalidTransactionContext, ServerHost, TransactionContext};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::sync::Arc;

// ---------------------------------------------------------------------------
// EnumColorPigment (`mekanism.common.chemical.EnumColorPigment`)
// ---------------------------------------------------------------------------

/// Default pigment texture identifier (`EnumColorPigment.PIGMENT_ICON`).
pub const PIGMENT_ICON: &str = BasicChemical::PIGMENT_ICON;

/// Default pigment light level (`EnumColorPigment.LIGHT_LEVEL = 0`).
pub const PIGMENT_DEFAULT_LIGHT_LEVEL: u8 = 0;

/// Pigment chemical whose ARGB tint tracks [`EnumColor`] (`mekanism.common.chemical.EnumColorPigment`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnumColorPigment {
    icon: Identifier,
    color: EnumColor,
    light_level: u8,
}

impl EnumColorPigment {
    /// Creates a validated [`EnumColorPigment`] (`light_level` in `0..=15`).
    pub fn new(icon: Identifier, color: EnumColor, light_level: u8) -> Result<Self, ChemicalError> {
        if light_level > MAX_LIGHT_LEVEL {
            return Err(ChemicalError::InvalidLightLevel(light_level));
        }
        Ok(Self {
            icon,
            color,
            light_level,
        })
    }

    /// Creates a pigment with [`PIGMENT_ICON`] and light level `0`
    /// (`new EnumColorPigment(EnumColor)`).
    pub fn from_color(color: EnumColor) -> Self {
        Self {
            icon: Identifier::parse(PIGMENT_ICON).expect("pigment icon id is valid"),
            color,
            light_level: PIGMENT_DEFAULT_LIGHT_LEVEL,
        }
    }

    /// Returns the underlying [`EnumColor`].
    pub const fn color(&self) -> EnumColor {
        self.color
    }

    /// Encodes this pigment matching `EnumColorPigment.CODEC`.
    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert(
            serialization_constants::TYPE.to_owned(),
            Value::String(ENUM_COLOR_PIGMENT_SERIALIZER_ID.to_owned()),
        );
        if self.icon.as_str() != PIGMENT_ICON {
            map.insert(
                serialization_constants::ICON.to_owned(),
                Value::String(self.icon.to_string()),
            );
        }
        map.insert(
            serialization_constants::COLOR.to_owned(),
            Value::String(self.color.registry_prefix().to_owned()),
        );
        if self.light_level != PIGMENT_DEFAULT_LIGHT_LEVEL {
            map.insert(
                serialization_constants::LIGHT_LEVEL.to_owned(),
                Value::from(self.light_level),
            );
        }
        Value::Object(map)
    }

    /// Decodes an [`EnumColorPigment`] from JSON matching `EnumColorPigment.CODEC`.
    pub fn from_json(value: &Value) -> Result<Self, ChemicalError> {
        let obj = value
            .as_object()
            .ok_or_else(|| ChemicalError::InvalidData("expected pigment JSON object".into()))?;
        let icon = match obj.get(serialization_constants::ICON) {
            Some(v) => {
                let s = v
                    .as_str()
                    .ok_or_else(|| ChemicalError::InvalidData("invalid pigment icon".into()))?;
                Identifier::parse(s)
                    .map_err(|_| ChemicalError::InvalidData(format!("invalid pigment icon: {s}")))?
            }
            None => Identifier::parse(PIGMENT_ICON).expect("pigment icon id is valid"),
        };
        let color_name = obj
            .get(serialization_constants::COLOR)
            .and_then(Value::as_str)
            .ok_or_else(|| ChemicalError::InvalidData("missing pigment color".into()))?;
        let color = EnumColor::from_serialized_name(color_name).ok_or_else(|| {
            ChemicalError::InvalidData(format!("unknown pigment EnumColor: {color_name}"))
        })?;
        let light_level = match obj.get(serialization_constants::LIGHT_LEVEL) {
            Some(v) => {
                let n = v
                    .as_u64()
                    .ok_or_else(|| ChemicalError::InvalidData("invalid light_level".into()))?;
                u8::try_from(n).map_err(|_| ChemicalError::InvalidLightLevel(u8::MAX))?
            }
            None => PIGMENT_DEFAULT_LIGHT_LEVEL,
        };
        Self::new(icon, color, light_level)
    }
}

impl Chemical for EnumColorPigment {
    fn serializer_id(&self) -> Identifier {
        Identifier::parse(ENUM_COLOR_PIGMENT_SERIALIZER_ID)
            .expect("enum_color_pigment serializer id is valid")
    }

    fn icon(&self) -> &Identifier {
        &self.icon
    }

    fn tint(&self) -> u32 {
        self.color.packed_color()
    }

    fn light_level(&self) -> u8 {
        self.light_level
    }
}

impl Serialize for EnumColorPigment {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_json().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for EnumColorPigment {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Self::from_json(&value).map_err(serde::de::Error::custom)
    }
}

/// Returns the [`ChemicalSerializer`] entry for `mekanism:enum_color_pigment`
/// (`MekanismChemicals.ENUM_COLOR_PIGMENT`, using `ChemicalSerializer.both`).
pub const fn enum_color_pigment_serializer() -> ChemicalSerializer {
    fn decode(value: &Value) -> Result<Box<dyn Chemical>, ChemicalError> {
        EnumColorPigment::from_json(value).map(|p| Box::new(p) as Box<dyn Chemical>)
    }
    fn encode(chemical: &dyn Chemical) -> Value {
        mekanism_api::chemical::encode_default_chemical_json(chemical)
    }
    ChemicalSerializer::both(decode, encode)
}

// ---------------------------------------------------------------------------
// VariableCapacityChemicalTank (`mekanism.common.capabilities.chemical.VariableCapacityChemicalTank`)
// ---------------------------------------------------------------------------

/// Chemical tank whose capacity is read dynamically from a supplier on every query and insertion
/// (`mekanism.common.capabilities.chemical.VariableCapacityChemicalTank`).
///
/// The underlying [`BasicChemicalTank`] is initialized with capacity `i64::MAX` so dynamic
/// capacity growth (e.g., multiblock formation or config reload) is never truncated, while
/// [`ResourceContainer::capacity_as_long`] and [`ResourceContainer::insert`] enforce the live
/// supplier value strictly.
pub struct VariableCapacityChemicalTank {
    inner: BasicChemicalTank,
    capacity: Arc<dyn Fn() -> i64 + Send + Sync>,
}

impl VariableCapacityChemicalTank {
    /// Creates a tank allowing all chemical attributes (`VariableCapacityChemicalTank.createAllValid`).
    pub fn create_all_valid(
        capacity: impl Fn() -> i64 + Send + Sync + 'static,
        can_extract: impl Fn(&ChemicalResource, AutomationType) -> bool + Send + Sync + 'static,
        can_insert: impl Fn(&ChemicalResource, AutomationType) -> bool + Send + Sync + 'static,
        validator: impl Fn(&dyn Host, &ChemicalResource) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Self {
        Self::create_full(
            capacity,
            can_extract,
            can_insert,
            validator,
            None,
            None,
            Some(Arc::new(AlwaysAllowAttributeValidator)),
            listener,
        )
    }

    /// Creates an output-only variable-capacity tank (`VariableCapacityChemicalTank.output(capacity, validator, listener)`).
    ///
    /// Matches Java line 28: internal insertion only, default attribute validator (`None`).
    pub fn output(
        capacity: impl Fn() -> i64 + Send + Sync + 'static,
        validator: impl Fn(&dyn Host, &ChemicalResource) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Self {
        Self::create_full(
            capacity,
            |_, _| true,
            internal_only,
            validator,
            None,
            None,
            None,
            listener,
        )
    }

    /// Creates a tank gated on a multiblock being formed for both insertion and extraction
    /// (`VariableCapacityChemicalTank.create(MultiblockData, ...)`).
    pub fn create_for_multiblock(
        multiblock: Arc<dyn MultiblockFormState>,
        capacity: impl Fn() -> i64 + Send + Sync + 'static,
        validator: impl Fn(&dyn Host, &ChemicalResource) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Self {
        let extract_mb = Arc::clone(&multiblock);
        Self::create_full(
            capacity,
            formed_predicate(extract_mb),
            formed_predicate(multiblock),
            validator,
            None,
            None,
            None,
            listener,
        )
    }

    /// Creates an unrestricted variable-capacity tank with default attribute validation
    /// (`VariableCapacityChemicalTank.create(capacity, listener)`).
    pub fn create(
        capacity: impl Fn() -> i64 + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Self {
        Self::create_filtered(capacity, |_, _| true, |_, _| true, |_, _| true, listener)
    }

    /// Creates a variable-capacity tank with custom predicates and default attribute validation.
    pub fn create_filtered(
        capacity: impl Fn() -> i64 + Send + Sync + 'static,
        can_extract: impl Fn(&ChemicalResource, AutomationType) -> bool + Send + Sync + 'static,
        can_insert: impl Fn(&ChemicalResource, AutomationType) -> bool + Send + Sync + 'static,
        validator: impl Fn(&dyn Host, &ChemicalResource) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Self {
        Self::create_full(
            capacity,
            can_extract,
            can_insert,
            validator,
            None,
            None,
            None,
            listener,
        )
    }

    /// Creates a multiblock input tank (blocks external extraction, gates both on `is_formed`)
    /// (`VariableCapacityChemicalTank.input(MultiblockData, ...)`).
    pub fn input_for_multiblock(
        multiblock: Arc<dyn MultiblockFormState>,
        capacity: impl Fn() -> i64 + Send + Sync + 'static,
        validator: impl Fn(&dyn Host, &ChemicalResource) -> bool + Send + Sync + 'static,
        attribute_validator: Option<Arc<dyn ChemicalAttributeValidator>>,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Self {
        let extract_mb = Arc::clone(&multiblock);
        Self::create_full(
            capacity,
            not_external_formed_predicate(extract_mb),
            formed_predicate(multiblock),
            validator,
            None,
            None,
            attribute_validator,
            listener,
        )
    }

    /// Creates a multiblock output tank (blocks external insertion, gates both on `is_formed`)
    /// (`VariableCapacityChemicalTank.output(MultiblockData, ...)`).
    pub fn output_for_multiblock(
        multiblock: Arc<dyn MultiblockFormState>,
        capacity: impl Fn() -> i64 + Send + Sync + 'static,
        validator: impl Fn(&dyn Host, &ChemicalResource) -> bool + Send + Sync + 'static,
        attribute_validator: Option<Arc<dyn ChemicalAttributeValidator>>,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Self {
        let extract_mb = Arc::clone(&multiblock);
        Self::create_full(
            capacity,
            formed_predicate(extract_mb),
            not_external_formed_predicate(multiblock),
            validator,
            None,
            None,
            attribute_validator,
            listener,
        )
    }

    /// Full constructor exposing rate limiters and attribute validator.
    #[allow(clippy::too_many_arguments)]
    pub fn create_full(
        capacity: impl Fn() -> i64 + Send + Sync + 'static,
        can_extract: impl Fn(&ChemicalResource, AutomationType) -> bool + Send + Sync + 'static,
        can_insert: impl Fn(&ChemicalResource, AutomationType) -> bool + Send + Sync + 'static,
        validator: impl Fn(&dyn Host, &ChemicalResource) -> bool + Send + Sync + 'static,
        insertion_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        extraction_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        attribute_validator: Option<Arc<dyn ChemicalAttributeValidator>>,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Self {
        let inner = BasicChemicalTank::create_full(
            i64::MAX,
            can_extract,
            can_insert,
            validator,
            insertion_rate_limiter,
            extraction_rate_limiter,
            attribute_validator,
            listener,
        )
        .expect("i64::MAX is a valid non-negative capacity");
        Self {
            inner,
            capacity: Arc::new(capacity),
        }
    }

    /// Returns the underlying [`BasicChemicalTank`].
    pub fn inner(&self) -> &BasicChemicalTank {
        &self.inner
    }

    /// Reads the live capacity supplier clamped to `>= 0`.
    fn live_capacity(&self) -> i64 {
        (self.capacity)().max(0)
    }
}

impl ResourceContainer<ChemicalResource> for VariableCapacityChemicalTank {
    fn as_stack(&self) -> LargeResourceStack<ChemicalResource> {
        self.inner.as_stack()
    }

    fn insert(
        &self,
        resource: &ChemicalResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        if amount < 0 {
            return Err(TransferError::NegativeAmount(amount));
        }
        if !host.transaction_matches(Some(tx)) {
            return Err(TransferError::InvalidTransaction);
        }
        if amount == 0 {
            return Ok(0);
        }
        let current = self.inner.as_stack();
        if !current.is_empty() && !current.matches(resource) {
            return Ok(0);
        }
        let cap = self.capacity_as_long(host, Some(resource));
        let room = cap
            .saturating_sub(current.amount())
            .clamp(0, i64::from(i32::MAX)) as i32;
        if room <= 0 {
            return Ok(0);
        }
        let capped = amount.min(room);
        self.inner
            .insert(resource, capped, host, tx, automation_type)
    }

    fn extract(
        &self,
        resource: &ChemicalResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        self.inner
            .extract(resource, amount, host, tx, automation_type)
    }

    fn capacity_as_long(&self, host: &dyn Host, resource: Option<&ChemicalResource>) -> i64 {
        match resource {
            None => self.live_capacity(),
            Some(res) if self.is_valid(host, res) => self.live_capacity(),
            Some(_) => 0,
        }
    }

    fn is_valid(&self, host: &dyn Host, resource: &ChemicalResource) -> bool {
        self.inner.is_valid(host, resource)
    }

    fn is_current_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
        self.inner.is_current_valid_for_extraction(automation_type)
    }

    fn is_valid_for_insertion(
        &self,
        host: &dyn Host,
        resource: &ChemicalResource,
        automation_type: AutomationType,
    ) -> bool {
        self.inner
            .is_valid_for_insertion(host, resource, automation_type)
    }

    fn set_contents(
        &self,
        contents: LargeResourceStack<ChemicalResource>,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), InvalidTransactionContext> {
        self.inner.set_contents(contents, tx)
    }
}

impl ChemicalTank for VariableCapacityChemicalTank {
    fn attribute_validator(&self) -> &dyn ChemicalAttributeValidator {
        self.inner.attribute_validator()
    }
}

// ---------------------------------------------------------------------------
// ChemicalTankChemicalTank (`mekanism.common.capabilities.chemical.ChemicalTankChemicalTank`)
// ---------------------------------------------------------------------------

/// Minimal tile-entity contract required by [`ChemicalTankChemicalTank`]
/// (replaces direct reference to `TileEntityChemicalTank` + `ChemicalTankTier`).
///
/// Implemented by `TileEntityChemicalTank` in package C3/E17.
pub trait ChemicalTankTile: Send + Sync {
    /// Live storage capacity in mB (`ChemicalTankTier#getCapacity`).
    fn capacity(&self) -> i64;
    /// Live internal item fill/drain transfer rate in mB/tick (`ChemicalTankTier#getTransferRate`).
    fn transfer_rate(&self) -> i32;
    /// Whether this tank is the Creative tier (`ChemicalTankTier#isCreative`).
    fn is_creative(&self) -> bool;
    /// Current level game time in ticks (`TileEntityMekanism#getGameTime`).
    fn game_time(&self) -> i64;
}

/// Config-backed [`ChemicalTankTile`] adapter reading live capacities and transfer rates from
/// [`TierConfig::chemical_tanks`].
pub struct TieredChemicalTankTile {
    tier: BaseTier,
    capacity: mekanism_config::CachedLongValue,
    transfer_rate: mekanism_config::CachedIntValue,
    game_time: Box<dyn Fn() -> i64 + Send + Sync>,
}

impl TieredChemicalTankTile {
    /// Builds an adapter for `tier` backed by `config` and `game_time`.
    pub fn new(
        tier: BaseTier,
        config: &TierConfig,
        game_time: impl Fn() -> i64 + Send + Sync + 'static,
    ) -> Self {
        let entry = &config.chemical_tanks[tier.ordinal()];
        Self {
            tier,
            capacity: entry.capacity.clone(),
            transfer_rate: entry.output.clone(),
            game_time: Box::new(game_time),
        }
    }

    /// Builds an adapter backed by the global [`MekanismConfig::tiers()`].
    pub fn global(tier: BaseTier, game_time: impl Fn() -> i64 + Send + Sync + 'static) -> Self {
        Self::new(tier, MekanismConfig::tiers(), game_time)
    }
}

impl ChemicalTankTile for TieredChemicalTankTile {
    fn capacity(&self) -> i64 {
        self.capacity.get_or_default()
    }

    fn transfer_rate(&self) -> i32 {
        self.transfer_rate.get_or_default()
    }

    fn is_creative(&self) -> bool {
        self.tier == BaseTier::Creative
    }

    fn game_time(&self) -> i64 {
        (self.game_time)()
    }
}

/// Chemical tank backing Mekanism's Chemical Tank block (`mekanism.common.capabilities.chemical.ChemicalTankChemicalTank`).
///
/// Applies internal-only rate limiting (for filling/draining items in the GUI slots) and Creative
/// tier semantics (empty + non-external insertion locks the type at max capacity; external
/// insertion into empty voids without changing contents; extraction is infinite).
pub struct ChemicalTankChemicalTank {
    inner: VariableCapacityChemicalTank,
    is_creative: bool,
}

impl ChemicalTankChemicalTank {
    /// Creates a [`ChemicalTankChemicalTank`] wired to `tile` (`ChemicalTankChemicalTank.create`).
    pub fn create(
        tile: Arc<dyn ChemicalTankTile>,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Self {
        let is_creative = tile.is_creative();
        let cap_tile = Arc::clone(&tile);
        let ins_time_tile = Arc::clone(&tile);
        let ins_rate_tile = Arc::clone(&tile);
        let ext_time_tile = Arc::clone(&tile);
        let ext_rate_tile = tile;

        let insertion_limiter = Box::new(internal_only_rate_limit(
            move || ins_time_tile.game_time(),
            move || ins_rate_tile.transfer_rate(),
        ));
        let extraction_limiter = Box::new(internal_only_rate_limit(
            move || ext_time_tile.game_time(),
            move || ext_rate_tile.transfer_rate(),
        ));
        let attr_validator = if is_creative {
            Some(Arc::new(AlwaysAllowAttributeValidator) as Arc<dyn ChemicalAttributeValidator>)
        } else {
            None
        };

        let inner = VariableCapacityChemicalTank::create_full(
            move || cap_tile.capacity(),
            |_, _| true,
            |_, _| true,
            |_, _| true,
            Some(insertion_limiter),
            Some(extraction_limiter),
            attr_validator,
            listener,
        );
        Self { inner, is_creative }
    }

    /// Returns whether this tank uses Creative-tier semantics.
    pub const fn is_creative(&self) -> bool {
        self.is_creative
    }

    /// Returns the underlying [`VariableCapacityChemicalTank`].
    pub const fn inner(&self) -> &VariableCapacityChemicalTank {
        &self.inner
    }
}

impl ResourceContainer<ChemicalResource> for ChemicalTankChemicalTank {
    fn as_stack(&self) -> LargeResourceStack<ChemicalResource> {
        self.inner.as_stack()
    }

    fn insert(
        &self,
        resource: &ChemicalResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        if self.is_creative {
            if self.is_empty() && !automation_type.is_external() {
                // Player manual or internal slot insertion into an empty creative tank sets the
                // type to full capacity (after verifying insertion would succeed in simulation).
                let simulated = simulate_in_nested_tx(host, tx, |host, sim_tx| {
                    self.inner
                        .insert(resource, amount, host, sim_tx, automation_type)
                })?;
                if simulated == 0 {
                    return Ok(0);
                }
                let cap = self.capacity_as_long(host, Some(resource));
                self.set_contents_parts(Some(resource.clone()), cap, Some((host, tx)))?;
                return Ok(amount);
            }
            // Simulate without mutating contents (empty + external acts as void; non-empty accepts
            // without changing stored amount).
            return simulate_in_nested_tx(host, tx, |host, sim_tx| {
                self.inner
                    .insert(resource, amount, host, sim_tx, automation_type)
            });
        }
        self.inner
            .insert(resource, amount, host, tx, automation_type)
    }

    fn extract(
        &self,
        resource: &ChemicalResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        if self.is_creative {
            return simulate_in_nested_tx(host, tx, |host, sim_tx| {
                self.inner
                    .extract(resource, amount, host, sim_tx, automation_type)
            });
        }
        self.inner
            .extract(resource, amount, host, tx, automation_type)
    }

    fn capacity_as_long(&self, host: &dyn Host, resource: Option<&ChemicalResource>) -> i64 {
        self.inner.capacity_as_long(host, resource)
    }

    fn is_valid(&self, host: &dyn Host, resource: &ChemicalResource) -> bool {
        self.inner.is_valid(host, resource)
    }

    fn is_current_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
        self.inner.is_current_valid_for_extraction(automation_type)
    }

    fn is_valid_for_insertion(
        &self,
        host: &dyn Host,
        resource: &ChemicalResource,
        automation_type: AutomationType,
    ) -> bool {
        self.inner
            .is_valid_for_insertion(host, resource, automation_type)
    }

    fn set_contents(
        &self,
        contents: LargeResourceStack<ChemicalResource>,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), InvalidTransactionContext> {
        self.inner.set_contents(contents, tx)
    }
}

impl ChemicalTank for ChemicalTankChemicalTank {
    fn attribute_validator(&self) -> &dyn ChemicalAttributeValidator {
        self.inner.attribute_validator()
    }
}

// ---------------------------------------------------------------------------
// StackedWasteBarrel (`mekanism.common.capabilities.chemical.StackedWasteBarrel`)
// ---------------------------------------------------------------------------

/// Attribute validator accepting exclusively radioactive chemicals
/// (`StackedWasteBarrel.ATTRIBUTE_VALIDATOR`).
#[derive(Clone, Copy, Debug, Default)]
pub struct WasteBarrelAttributeValidator;

impl ChemicalAttributeValidator for WasteBarrelAttributeValidator {
    fn validate(&self, attribute: &dyn ChemicalAttribute) -> bool {
        attribute.as_any().is::<ChemicalRadioactivity>()
    }

    fn process(&self, host: &dyn Host, resource: &ChemicalResource) -> bool {
        resource.is_radioactive(host)
    }
}

/// Minimal tile-entity contract required by [`StackedWasteBarrel`]
/// (replaces direct reference to `TileEntityRadioactiveWasteBarrel` + `WorldUtils.getTileEntity`).
///
/// Implemented by `TileEntityRadioactiveWasteBarrel` in package C3/E17.
pub trait WasteBarrelTile: Send + Sync {
    /// Returns the chemical tank of the radioactive waste barrel directly above (`pos.above()`),
    /// if one exists and is loaded.
    fn tank_above(&self, host: &mut dyn ServerHost) -> Option<Arc<dyn ChemicalTank>>;
}

/// Chemical tank backing Mekanism's Radioactive Waste Barrel
/// (`mekanism.common.capabilities.chemical.StackedWasteBarrel`).
///
/// Accepts only radioactive chemicals, reads its capacity from
/// `MekanismConfig.general.radioactive_waste_barrel_max_chemical` (default `512_000` mB), and
/// overflows matching excess insertions upwards into any stacked barrel directly above using
/// [`AutomationType::External`].
pub struct StackedWasteBarrel {
    inner: VariableCapacityChemicalTank,
    tile: Arc<dyn WasteBarrelTile>,
}

impl StackedWasteBarrel {
    /// Creates a [`StackedWasteBarrel`] backed by the global
    /// `MekanismConfig::general().radioactive_waste_barrel_max_chemical`.
    pub fn create(
        tile: Arc<dyn WasteBarrelTile>,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Self {
        Self::create_with_config(tile, MekanismConfig::general(), listener)
    }

    /// Creates a [`StackedWasteBarrel`] backed by a specific [`GeneralConfig`] instance.
    pub fn create_with_config(
        tile: Arc<dyn WasteBarrelTile>,
        general: &GeneralConfig,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Self {
        let max_chemical = general.radioactive_waste_barrel_max_chemical.clone();
        Self::create_with_capacity(tile, move || max_chemical.get_or_default(), listener)
    }

    /// Creates a [`StackedWasteBarrel`] with an explicit dynamic capacity supplier.
    pub fn create_with_capacity(
        tile: Arc<dyn WasteBarrelTile>,
        capacity: impl Fn() -> i64 + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Self {
        let inner = VariableCapacityChemicalTank::create_full(
            capacity,
            |_, _| true,
            |_, _| true,
            |_, _| true,
            None,
            None,
            Some(Arc::new(WasteBarrelAttributeValidator)),
            listener,
        );
        Self { inner, tile }
    }

    /// Returns the underlying [`VariableCapacityChemicalTank`].
    pub const fn inner(&self) -> &VariableCapacityChemicalTank {
        &self.inner
    }
}

impl ResourceContainer<ChemicalResource> for StackedWasteBarrel {
    fn as_stack(&self) -> LargeResourceStack<ChemicalResource> {
        self.inner.as_stack()
    }

    fn insert(
        &self,
        resource: &ChemicalResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        let mut inserted = self
            .inner
            .insert(resource, amount, host, tx, automation_type)?;
        // If leftover remains and this barrel holds the same chemical, overflow upwards.
        if inserted < amount
            && self.resource().as_ref() == Some(resource)
            && let Some(above) = self.tile.tank_above(host)
        {
            // External so it is not limited by internal rate limits.
            inserted += above.insert(
                resource,
                amount - inserted,
                host,
                tx,
                AutomationType::External,
            )?;
        }
        Ok(inserted)
    }

    fn extract(
        &self,
        resource: &ChemicalResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        self.inner
            .extract(resource, amount, host, tx, automation_type)
    }

    fn capacity_as_long(&self, host: &dyn Host, resource: Option<&ChemicalResource>) -> i64 {
        self.inner.capacity_as_long(host, resource)
    }

    fn is_valid(&self, host: &dyn Host, resource: &ChemicalResource) -> bool {
        self.inner.is_valid(host, resource)
    }

    fn is_current_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
        self.inner.is_current_valid_for_extraction(automation_type)
    }

    fn is_valid_for_insertion(
        &self,
        host: &dyn Host,
        resource: &ChemicalResource,
        automation_type: AutomationType,
    ) -> bool {
        self.inner
            .is_valid_for_insertion(host, resource, automation_type)
    }

    fn set_contents(
        &self,
        contents: LargeResourceStack<ChemicalResource>,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), InvalidTransactionContext> {
        self.inner.set_contents(contents, tx)
    }
}

impl ChemicalTank for StackedWasteBarrel {
    fn attribute_validator(&self) -> &dyn ChemicalAttributeValidator {
        self.inner.attribute_validator()
    }
}

// Keep PreconditionError referenced in doc/exports if callers check it.
#[allow(dead_code)]
const _: fn(PreconditionError) = |_| {};

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::chemical::ids as chem_ids;
    use mekanism_api::datamaps::ids as dm_ids;
    use mekanism_api::registries;
    use mekanism_test_host::TestHost;
    use mod_api::{HostTransaction, Tag, TransactionError};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};

    fn seed_radioactivity(host: &mut TestHost, entries: &[(&str, Tag)]) {
        host.fake.data_maps.set(
            registries::keys::CHEMICAL,
            dm_ids::CHEMICAL_RADIOACTIVITY,
            entries,
        );
    }

    struct MockMultiblock(AtomicBool);
    impl MultiblockFormState for MockMultiblock {
        fn is_formed(&self) -> bool {
            self.0.load(Ordering::Relaxed)
        }
    }

    struct MockWasteTile {
        above: Mutex<Option<Arc<dyn ChemicalTank>>>,
    }
    impl WasteBarrelTile for MockWasteTile {
        fn tank_above(&self, _host: &mut dyn ServerHost) -> Option<Arc<dyn ChemicalTank>> {
            self.above.lock().unwrap().clone()
        }
    }

    #[test]
    fn enum_color_pigment_codec_and_tint() {
        let red = EnumColorPigment::from_color(EnumColor::Red);
        assert_eq!(red.icon().as_str(), PIGMENT_ICON);
        assert_eq!(red.light_level(), 0);
        assert_eq!(red.tint(), EnumColor::Red.packed_color());
        assert_eq!(
            red.serializer_id().as_str(),
            ENUM_COLOR_PIGMENT_SERIALIZER_ID
        );

        // Minimal JSON (defaults icon + light_level) matching carried datapack JSON files.
        let minimal = serde_json::json!({
            "type": "mekanism:enum_color_pigment",
            "color": "red"
        });
        let decoded = EnumColorPigment::from_json(&minimal).unwrap();
        assert_eq!(decoded, red);
        assert_eq!(red.to_json(), minimal);

        // Explicit icon + light_level roundtrip.
        let glowing = EnumColorPigment::new(
            Identifier::parse("mekanism:custom/pigment").unwrap(),
            EnumColor::Aqua,
            12,
        )
        .unwrap();
        let json = serde_json::to_value(&glowing).unwrap();
        assert_eq!(json["color"], "aqua");
        assert_eq!(json["light_level"], 12);
        assert_eq!(
            serde_json::from_value::<EnumColorPigment>(json).unwrap(),
            glowing
        );

        // Light level > 15 rejected.
        assert_eq!(
            EnumColorPigment::new(
                Identifier::parse(PIGMENT_ICON).unwrap(),
                EnumColor::White,
                16
            ),
            Err(ChemicalError::InvalidLightLevel(16))
        );
    }

    #[test]
    fn variable_capacity_chemical_tank_grows_shrinks_and_gates_multiblock() {
        let mut host = TestHost::default();
        let cap = Arc::new(AtomicI64::new(0));
        let mb = Arc::new(MockMultiblock(AtomicBool::new(false)));
        let cap_reader = Arc::clone(&cap);

        let tank = VariableCapacityChemicalTank::input_for_multiblock(
            Arc::clone(&mb) as Arc<dyn MultiblockFormState>,
            move || cap_reader.load(Ordering::Relaxed),
            |_, _| true,
            Some(Arc::new(AlwaysAllowAttributeValidator)),
            None,
        );
        let hydrogen = ChemicalResource::parse(chem_ids::HYDROGEN).unwrap();

        // While unformed and capacity=0, cannot insert.
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                tank.insert(&hydrogen, 500, host, tx, AutomationType::External)
                    .unwrap(),
                0
            );
            Ok(())
        })
        .unwrap();

        // Form multiblock and grow capacity to 1000.
        mb.0.store(true, Ordering::Relaxed);
        cap.store(1_000, Ordering::Relaxed);
        assert_eq!(tank.capacity_as_long(&host, Some(&hydrogen)), 1_000);

        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                tank.insert(&hydrogen, 800, host, tx, AutomationType::External)
                    .unwrap(),
                800
            );
            // Input tank blocks external extraction, allows internal extraction.
            assert_eq!(
                tank.extract(&hydrogen, 200, host, tx, AutomationType::External)
                    .unwrap(),
                0
            );
            assert_eq!(
                tank.extract(&hydrogen, 200, host, tx, AutomationType::Internal)
                    .unwrap(),
                200
            );
            Ok(())
        })
        .unwrap();
        assert_eq!(tank.amount_as_long(), 600);

        // Grow capacity dynamically to 4000 and verify further insertion succeeds.
        cap.store(4_000, Ordering::Relaxed);
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                tank.insert(&hydrogen, 3_000, host, tx, AutomationType::External)
                    .unwrap(),
                3_000
            );
            Ok(())
        })
        .unwrap();
        assert_eq!(tank.amount_as_long(), 3_600);

        // Shrink capacity below stored amount: further inserts accept 0.
        cap.store(2_000, Ordering::Relaxed);
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                tank.insert(&hydrogen, 100, host, tx, AutomationType::External)
                    .unwrap(),
                0
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn chemical_tank_basic_rate_limit_and_creative_semantics() {
        let mut host = TestHost::default();
        seed_radioactivity(&mut host, &[]);
        let tiers = TierConfig::new();
        let tick = Arc::new(AtomicI64::new(1));

        // Basic tier: capacity 64,000 mB, internal transfer rate 1,000 mB/t.
        let tick_r = Arc::clone(&tick);
        let basic_tile = Arc::new(TieredChemicalTankTile::new(
            BaseTier::Basic,
            &tiers,
            move || tick_r.load(Ordering::Relaxed),
        ));
        let notifications = Arc::new(AtomicUsize::new(0));
        let hits = Arc::clone(&notifications);
        let basic = ChemicalTankChemicalTank::create(
            basic_tile,
            Some(Arc::new(move || {
                hits.fetch_add(1, Ordering::Relaxed);
            })),
        );
        let oxygen = ChemicalResource::parse(chem_ids::OXYGEN).unwrap();
        assert_eq!(basic.capacity_as_long(&host, Some(&oxygen)), 64_000);

        // Internal insertion is rate-limited to 1,000 mB/tick; external is unlimited up to capacity.
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                basic
                    .insert(&oxygen, 2_500, host, tx, AutomationType::Internal)
                    .unwrap(),
                1_000
            );
            assert_eq!(
                basic
                    .insert(&oxygen, 500, host, tx, AutomationType::Internal)
                    .unwrap(),
                0
            );
            assert_eq!(
                basic
                    .insert(&oxygen, 5_000, host, tx, AutomationType::External)
                    .unwrap(),
                5_000
            );
            Ok(())
        })
        .unwrap();
        assert_eq!(basic.amount_as_long(), 6_000);
        assert_eq!(notifications.load(Ordering::Relaxed), 1);

        // Aborting rolls back contents AND rate-limit consumption without firing listener.
        tick.store(2, Ordering::Relaxed);
        let _: Result<(), TransactionError<&str>> = host.transaction(|host, tx| {
            assert_eq!(
                basic
                    .extract(&oxygen, 1_500, host, tx, AutomationType::Internal)
                    .unwrap(),
                1_000
            );
            Err("abort")
        });
        assert_eq!(basic.amount_as_long(), 6_000);
        assert_eq!(notifications.load(Ordering::Relaxed), 1);
        // Full 1,000 internal extraction limit is still available on tick 2 after abort.
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                basic
                    .extract(&oxygen, 1_500, host, tx, AutomationType::Internal)
                    .unwrap(),
                1_000
            );
            Ok(())
        })
        .unwrap();
        assert_eq!(basic.amount_as_long(), 5_000);

        // Creative tier: capacity i64::MAX, allows radioactive chemicals, void on empty+external,
        // sets to i64::MAX on empty+manual/internal, infinite extraction.
        seed_radioactivity(
            &mut host,
            &[(chem_ids::NUCLEAR_WASTE, Tag::Double(0.01_f64.to_bits()))],
        );
        let waste = ChemicalResource::parse(chem_ids::NUCLEAR_WASTE).unwrap();
        assert!(!basic.is_valid(&host, &waste));

        let creative_tile = Arc::new(TieredChemicalTankTile::new(
            BaseTier::Creative,
            &tiers,
            || 1,
        ));
        let creative = ChemicalTankChemicalTank::create(creative_tile, None);
        assert!(creative.is_creative());
        assert!(creative.is_valid(&host, &waste));
        assert_eq!(creative.capacity_as_long(&host, Some(&waste)), i64::MAX);

        // Empty + external -> voids (returns accepted amount, stays empty).
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                creative
                    .insert(&waste, 500, host, tx, AutomationType::External)
                    .unwrap(),
                500
            );
            assert!(creative.is_empty());
            Ok(())
        })
        .unwrap();
        assert!(creative.is_empty());

        // Empty + manual -> sets to i64::MAX; aborting reverts back to empty!
        let _: Result<(), TransactionError<&str>> = host.transaction(|host, tx| {
            assert_eq!(
                creative
                    .insert(&waste, 10, host, tx, AutomationType::Manual)
                    .unwrap(),
                10
            );
            assert_eq!(creative.amount_as_long(), i64::MAX);
            Err("abort")
        });
        assert!(creative.is_empty());

        // Commit empty + manual -> stays at i64::MAX; extraction does not reduce stored amount.
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                creative
                    .insert(&waste, 10, host, tx, AutomationType::Manual)
                    .unwrap(),
                10
            );
            assert_eq!(
                creative
                    .extract(&waste, 50_000, host, tx, AutomationType::External)
                    .unwrap(),
                50_000
            );
            assert_eq!(creative.amount_as_long(), i64::MAX);
            Ok(())
        })
        .unwrap();
        assert_eq!(creative.amount_as_long(), i64::MAX);
    }

    #[test]
    fn stacked_waste_barrel_validates_radioactivity_overflows_upward_and_rolls_back() {
        let mut host = TestHost::default();
        seed_radioactivity(
            &mut host,
            &[(chem_ids::NUCLEAR_WASTE, Tag::Double(0.01_f64.to_bits()))],
        );
        let waste = ChemicalResource::parse(chem_ids::NUCLEAR_WASTE).unwrap();
        let hydrogen = ChemicalResource::parse(chem_ids::HYDROGEN).unwrap();
        assert!(waste.is_radioactive(&host));
        assert!(!hydrogen.is_radioactive(&host));

        // Default config capacity is 512,000 mB.
        let general = GeneralConfig::new();
        assert_eq!(
            general
                .radioactive_waste_barrel_max_chemical
                .get_or_default(),
            512_000
        );

        let top_tile = Arc::new(MockWasteTile {
            above: Mutex::new(None),
        });
        let top = Arc::new(StackedWasteBarrel::create_with_capacity(
            top_tile,
            || 1_000,
            None,
        ));
        let bottom_tile = Arc::new(MockWasteTile {
            above: Mutex::new(Some(Arc::clone(&top) as Arc<dyn ChemicalTank>)),
        });
        let bottom = StackedWasteBarrel::create_with_capacity(bottom_tile, || 1_000, None);

        // Non-radioactive chemicals are rejected.
        assert!(!bottom.is_valid(&host, &hydrogen));
        assert!(bottom.is_valid(&host, &waste));
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                bottom
                    .insert(&hydrogen, 500, host, tx, AutomationType::External)
                    .unwrap(),
                0
            );
            Ok(())
        })
        .unwrap();

        // Overflowing 1,600 mB into bottom (cap 1,000) fills bottom to 1,000 and top to 600.
        let _: Result<(), TransactionError<&str>> = host.transaction(|host, tx| {
            let inserted = bottom
                .insert(&waste, 1_600, host, tx, AutomationType::External)
                .unwrap();
            assert_eq!(inserted, 1_600);
            assert_eq!(bottom.amount_as_long(), 1_000);
            assert_eq!(top.amount_as_long(), 600);
            Err("rollback stack")
        });
        // Aborting rolls back BOTH barrels in the stack.
        assert!(bottom.is_empty());
        assert!(top.is_empty());

        // Commit overflow across both barrels, capped at total stack capacity 2,000.
        host.transaction(|host, tx| -> Result<(), ()> {
            let inserted = bottom
                .insert(&waste, 2_500, host, tx, AutomationType::External)
                .unwrap();
            assert_eq!(inserted, 2_000);
            Ok(())
        })
        .unwrap();
        assert_eq!(bottom.amount_as_long(), 1_000);
        assert_eq!(top.amount_as_long(), 1_000);
    }
}
