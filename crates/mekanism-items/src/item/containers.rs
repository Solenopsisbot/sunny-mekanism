// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ItemGaugeDropper` and `ItemNutritionalPasteBucket`: the two items that hold and pour a fluid.
//!
//! Both store their contents in package A9's components (`mekanism:fluids`, `mekanism:chemicals`)
//! through its container types, so what this module owns is the bar the gauge dropper shows, the
//! two tanks it carries, and the rule for when the paste bucket drinks instead of pouring.

use crate::item::{ComponentPatch, declare, encoded, use_cooldown};
use mekanism_api::AutomationType;
use mekanism_api::chemical::{ChemicalResource, ChemicalResourceCodec};
use mekanism_api::fluid::{FluidResource, FluidResourceCodec};
use mekanism_api::resource::ResourceTagCodec;
use mekanism_api::transaction::manual_bypass_rate_limit;
use mekanism_components::containers::ComponentBackedAccess;
use mekanism_components::containers::container_type::{EnergyContainerType, storage_bar_width};
use mekanism_components::containers::resource::{
    AttachedResources, CapacitySupplier, ComponentBackedResourceContainer,
    ComponentBackedResourceHandler,
};
use mekanism_components::data::PasteBucketConsumption;
use mekanism_components::registry::descriptors;
use mekanism_config::MekanismConfig;
use mod_api::{
    ComponentId, Compound, Item, ItemPlace, JavaString, Overanswered, Rarity, Registrar,
    ResourceHandler, ServerHost, Tag, TransactionContext, TransactionError,
};
use std::sync::Arc;

/// Vanilla's `FluidType.BUCKET_VOLUME`: one bucket is 1000 mB.
pub const BUCKET_VOLUME: i32 = 1_000;

/// The gauge dropper's two tanks (`ItemGaugeDropper.MERGED_TANK_CREATOR`): one fluid tank and one
/// chemical tank, both of `gear.gaugeDropperCapacity` and both moving at most
/// `gear.gaugeDroppedTransferRate` a tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GaugeDropperTanks {
    /// Each tank's capacity in mB (`gear.gaugeDropperCapacity`, default 16 buckets).
    pub capacity: i64,
    /// The transfer rate each tick (`gear.gaugeDroppedTransferRate`, default 250 mB).
    pub transfer_rate: i32,
}

impl GaugeDropperTanks {
    /// The tanks as `MekanismConfig` declares them.
    pub fn from_config() -> Self {
        let gear = MekanismConfig::gear();
        Self {
            capacity: gear.gauge_dropper_capacity.get(),
            transfer_rate: gear.gauge_dropped_transfer_rate.get(),
        }
    }
}

/// A gauge dropper (`ItemGaugeDropper`): a hand-held dropper that holds one fluid and one chemical
/// and shows whichever is fuller in its bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemGaugeDropper;

impl ItemGaugeDropper {
    /// The item declaration: one item, uncommon.
    pub fn declaration(&self, id: &str) -> Item {
        declare(
            id,
            "minecraft:stick",
            Some(1),
            Some(Rarity::Uncommon),
            Vec::<ComponentPatch>::new(),
        )
    }

    /// Whether the bar shows (`isBarVisible`): only when something is stored in either tank.
    ///
    /// Java reports the bar as visible when the chemical handler is non-empty, and otherwise when
    /// the fluid handler is, so an empty dropper shows no bar at all rather than an empty one.
    pub const fn bar_visible(has_chemical: bool, has_fluid: bool) -> bool {
        has_chemical || has_fluid
    }

    /// The bar's width (`getBarWidth`): the fuller of the two tanks, in `0..=13` pixels.
    ///
    /// `Math.max(ContainerType.CHEMICAL.getBarWidth, ContainerType.FLUID.getBarWidth)`, each of
    /// which divides its tank's contents by its capacity.
    pub fn bar_width(fluid: (i64, i64), chemical: (i64, i64)) -> i32 {
        let ratio = |(stored, capacity): (i64, i64)| {
            if capacity <= 0 {
                0.0
            } else {
                EnergyContainerType::divide_to_level(stored, capacity)
            }
        };
        storage_bar_width(ratio(fluid)).max(storage_bar_width(ratio(chemical)))
    }

    /// The bar's colour (`getBarColor`): the fluid's own tint when the fluid tank has anything in
    /// it, otherwise the chemical's.
    ///
    /// `ContainerType.FLUID.getRGBDurabilityForDisplay(fluid)` and the same call on the chemical
    /// container, which package A9 computes.
    pub const fn bar_color(fluid_rgb: Option<u32>, chemical_rgb: u32) -> u32 {
        match fluid_rgb {
            Some(rgb) => rgb,
            None => chemical_rgb,
        }
    }

    /// Whether a use dumps the contents (`use`): only while sneaking, so a plain right-click does
    /// nothing and the dropper can be filled.
    pub const fn dumps_on_use(sneaking: bool) -> bool {
        sneaking
    }

    /// The dropper's fluid tank as an item capability (`MERGED_TANK_CREATOR`'s fluid half): one
    /// `mekanism:fluids` container of `gear.gaugeDropperCapacity`, moving
    /// `gear.gaugeDroppedTransferRate` a tick (`ItemGaugeDropper.java:28-35`).
    pub fn fluid_handler(place: ItemPlace) -> impl ResourceHandler<FluidResource> {
        let tanks = GaugeDropperTanks::from_config();
        item_tank_handler(
            place,
            "mekanism:fluids",
            Arc::new(FluidResourceCodec),
            "mekanism:chemicals",
            ChemicalResourceCodec,
            capacity(tanks.capacity),
            tanks.transfer_rate,
        )
    }

    /// The dropper's chemical tank (`MERGED_TANK_CREATOR`'s chemical half), the same numbers over
    /// `mekanism:chemicals` (`ItemGaugeDropper.java:32-34`).
    pub fn chemical_handler(place: ItemPlace) -> impl ResourceHandler<ChemicalResource> {
        let tanks = GaugeDropperTanks::from_config();
        item_tank_handler(
            place,
            "mekanism:chemicals",
            Arc::new(ChemicalResourceCodec),
            "mekanism:fluids",
            FluidResourceCodec,
            capacity(tanks.capacity),
            tanks.transfer_rate,
        )
    }

    /// Registers the two capabilities the gauge dropper answers
    /// (`ItemGaugeDropper.MERGED_TANK_CREATOR`): `mekanism:fluids` and `mekanism:chemicals` on
    /// item `id`, so the dropper packet (`PacketDropperUse.java:120`) reaches its tanks.
    pub fn register(&self, registrar: &mut dyn Registrar, id: &str) {
        registrar.item_capability(&mod_api::ITEM_FLUIDS, id, |_host, place| {
            Some(Box::new(Self::fluid_handler(place.clone())))
        });
        registrar.item_capability(
            &mekanism_api::chemical::ITEM_CHEMICALS,
            id,
            |_host, place| Some(Box::new(Self::chemical_handler(place.clone()))),
        );
    }
}

/// The gauge dropper's capacity as a [`CapacitySupplier`]: the same for every item of the stack.
fn capacity(capacity: i64) -> CapacitySupplier {
    Arc::new(move |_| capacity)
}

/// One of the gauge dropper's two item-side tanks (`ComponentBackedFluidTank`/
/// `ComponentBackedChemicalTank` built by `MERGED_TANK_CREATOR`): one container behind
/// `component`, at `capacity`, moving at most `rate` a tick.
///
/// The rate limit bypasses manual automation, as Java's `ComponentBackedResourceContainer`
/// constructor does for every item container (`createManualBypassRateLimit`,
/// `ComponentBackedResourceContainer.java:38-40`); the clock is the item handler's own, which a
/// capability query builds fresh, so it has no tick to cross.
fn item_tank_handler<R, O>(
    place: ItemPlace,
    component: &str,
    codec: Arc<dyn ResourceTagCodec<R>>,
    other_component: &str,
    other_codec: impl ResourceTagCodec<O> + 'static,
    capacity: CapacitySupplier,
    rate: i32,
) -> impl ResourceHandler<R>
where
    O: Clone + PartialEq + Send + Sync + 'static,
    R: Clone + PartialEq + Send + Sync + 'static,
{
    let component = ComponentId::new(component).expect("a declared item component");
    let access = ComponentBackedAccess::new(place, None);
    let other_component = ComponentId::new(other_component).expect("a declared item component");
    let other_empty = {
        let access = access.clone();
        move |host: &mut dyn ServerHost| match access.read_component(host, &other_component) {
            None => true,
            Some(tag) => AttachedResources::decode_nbt(host, &other_codec, &tag)
                .is_some_and(|attached| !attached.has_non_empty_contents()),
        }
    };
    let tank = ComponentBackedResourceHandler::new(access, 1, move |place, index| {
        let component = component.clone();
        let capacity = Arc::clone(&capacity);
        let codec = Arc::clone(&codec);
        Arc::new(ComponentBackedResourceContainer::new(
            place,
            component,
            codec,
            Arc::new(|_| Some(AttachedResources::with_empty_slots(1))),
            index,
            Arc::new(|_, _| true),
            Arc::new(|_, _| true),
            Arc::new(|_, _| true),
            capacity,
            Some(Box::new(manual_bypass_rate_limit(|| 0, move || rate))),
            Some(Box::new(manual_bypass_rate_limit(|| 0, move || rate))),
        ))
    })
    .with_automation_type(AutomationType::Manual);
    MergedTankHandler { tank, other_empty }
}

/// The wrappers in MergedTank.java:25-26 gate insertion on the other tank's current contents.
struct MergedTankHandler<T, F> {
    tank: T,
    other_empty: F,
}

impl<R, T: ResourceHandler<R>, F: Fn(&mut dyn ServerHost) -> bool> ResourceHandler<R>
    for MergedTankHandler<T, F>
{
    fn size(&self, host: &mut dyn ServerHost) -> usize {
        self.tank.size(host)
    }
    fn resource(&self, host: &mut dyn ServerHost, index: usize) -> Option<R> {
        self.tank.resource(host, index)
    }
    fn amount(&self, host: &mut dyn ServerHost, index: usize) -> u64 {
        self.tank.amount(host, index)
    }
    fn capacity(&self, host: &mut dyn ServerHost, index: usize, resource: Option<&R>) -> u64 {
        self.tank.capacity(host, index, resource)
    }
    fn is_valid(&self, host: &mut dyn ServerHost, index: usize, resource: &R) -> bool {
        self.tank.is_valid(host, index, resource)
    }
    fn insert_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &R,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        if !(self.other_empty)(host) {
            return Ok(0);
        }
        self.tank.insert_at(host, tx, index, resource, amount)
    }
    fn extract_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &R,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        self.tank.extract_at(host, tx, index, resource, amount)
    }
}

/// A nutritional paste bucket (`ItemNutritionalPasteBucket`).
///
/// Java extends vanilla's `BucketItem`, so a use that is not a drink pours the paste like any other
/// bucket; a use that is a drink starts vanilla's consumable. The drink gate is the part that is
/// this item's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemNutritionalPasteBucket;

impl ItemNutritionalPasteBucket {
    /// The item declaration: a bucket of nutritional paste that leaves an empty bucket and carries
    /// `mekanism:nutritional_paste_consumption`.
    pub fn declaration(&self, id: &str) -> Item {
        declare(
            id,
            "minecraft:stick",
            None,
            None,
            vec![
                default_drink(),
                buckets_into(),
                encoded(
                    &descriptors::NUTRITIONAL_PASTE_CONSUMPTION,
                    PasteBucketConsumption,
                ),
            ],
        )
    }

    /// The item declaration for an item whose use also has vanilla's consumable cooldown.
    pub fn declaration_with_cooldown(&self, id: &str, seconds: f32) -> Item {
        let mut item = self.declaration(id);
        item.components.push(use_cooldown(seconds));
        item
    }

    /// Whether a use drinks (`ItemNutritionalPasteBucket.use`).
    ///
    /// Java requires `player.canEat(false)`, a bucket's worth of paste to feed at least one food
    /// point (`BUCKET_VOLUME / general.nutritionalPasteMBPerFood > 0`), and either playing mode or no
    /// sneak: while sneaking, the paste pours like a bucket so it can be placed in the world.
    pub fn drinks(
        can_eat: bool,
        paste_mb_per_food: i32,
        playing_mode: bool,
        sneaking: bool,
    ) -> bool {
        if !can_eat || paste_mb_per_food <= 0 {
            return false;
        }
        if BUCKET_VOLUME / paste_mb_per_food <= 0 {
            return false;
        }
        playing_mode || !sneaking
    }

    /// Whether a use drinks, with the config's own value
    /// (`general.nutritionalPasteMBPerFood`).
    pub fn drinks_with_config(can_eat: bool, playing_mode: bool, sneaking: bool) -> bool {
        Self::drinks(
            can_eat,
            MekanismConfig::general()
                .nutritional_paste_mb_per_food
                .get(),
            playing_mode,
            sneaking,
        )
    }
}

/// Vanilla's `Consumables.defaultDrink()`: 1.6 seconds of the drink animation, the generic drink
/// sound, consume particles, and no extra effects.
fn default_drink() -> ComponentPatch {
    let mut consumable = Compound::new();
    consumable.insert(
        JavaString::from("consume_seconds"),
        Tag::Float(1.6_f32.to_bits()),
    );
    consumable.insert(
        JavaString::from("animation"),
        Tag::String(JavaString::from("drink")),
    );
    consumable.insert(
        JavaString::from("sound"),
        Tag::String(JavaString::from("minecraft:entity.generic.drink")),
    );
    consumable.insert(JavaString::from("has_consume_particles"), Tag::Byte(1));
    consumable.insert(
        JavaString::from("on_consume_effects"),
        Tag::List(Vec::new()),
    );
    (
        "minecraft:consumable".to_owned(),
        Some(Tag::Compound(consumable)),
    )
}

/// Vanilla's `Item.Properties.usingConvertsTo(Items.BUCKET)`: the empty bucket left behind.
fn buckets_into() -> ComponentPatch {
    let mut remainder = Compound::new();
    remainder.insert(
        JavaString::from("id"),
        Tag::String(JavaString::from("minecraft:bucket")),
    );
    remainder.insert(JavaString::from("count"), Tag::Int(1));
    (
        "minecraft:use_remainder".to_owned(),
        Some(Tag::Compound(remainder)),
    )
}
