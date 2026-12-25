// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `MekanismItems`: the core mod's standalone items, in Java's declaration order.
//!
//! A block's item is declared with its block (`block.item`), so this table is every item that is
//! not a block: the hand-held machines, the gear, the resources and the crafting parts. Java's
//! `MekanismItems` is one `ItemDeferredRegister` whose field order *is* the registry order, and
//! registration order is content identity for a creative tab, a recipe viewer and a mod that
//! appends to one, so [`all`] walks `MekanismItems.java`'s fields in their own order rather than
//! grouping them by the crate that owns each class.
//!
//! | Upstream | Here |
//! |---|---|
//! | `MekanismItems.java:76-114` (the hand-held machines, in E13) | [`mekanism_items`]' declarations |
//! | `MekanismItems.java:116-119` (the four QIO drives) | [`plain`] over `mekanism:drive_metadata`/`drive_contents` |
//! | `MekanismItems.java:121-141` (armour, in E14/E15) | `mekanism_tools_gear`'s and `mekanism_gear`'s declarations |
//! | `MekanismItems.java:143-215` (modules, circuits, alloys, resources) | [`plain`], [`resource_item`] and the two declarations E13 has |
//! | `MekanismItems.java:218-268` (tools and the elytra, in E14) | `mekanism_tools_gear`'s declarations and `mekanism_gear`'s `MekaTool` |
//! | `MekanismItems.java:289-297` (`PROCESSED_RESOURCES`) | [`processed_resources`], the same two nested loops |
//! | `MekanismFluids.NUTRITIONAL_PASTE`'s bucket (`FluidDeferredRegister.java:139`) | the last entry of [`all`] |
//!
//! A plain Java item (`ITEMS.register("sawdust")`) is a declaration with the template's own facts
//! and nothing else, which is what [`plain`] builds; an item with behaviour takes its declaration
//! from the package that owns the class (`ItemRobit::declaration`, `ItemAlloy::declaration`, …),
//! because the components a new stack starts with are that class's `Item.Properties`.
//!
//! # What is not here
//!
//! * **`bio_fuel`'s cooking fuel.** `properties.cookingFuel(MekanismContextIntProviders
//!   .COOKING_TIME_BIO_FUEL)` refers to a datapack-registry entry the port does not declare
//!   (`register_datapack_registries`, package A8's gap), so the item is declared and the reference
//!   is `docs/gaps/port-w21.md` row 4.

use mekanism_api::tier::{AlloyTier, BaseTier};
use mekanism_components::qio::{DriveCapacity, DriveContents, DriveMetadata};
use mekanism_components::registry::descriptors;
use mekanism_gear::item::{MekaSuitPart, MekaTool};
use mekanism_registration::item::{ItemEntry, apply_name_color_defaults};
use mekanism_tools_gear::{
    AtomicDisassembler, Canteen, ElectricBow, Flamethrower, FreeRunners, HazmatSuit, HdpeElytra,
    Jetpack, ScubaMask, ScubaTank,
};
use mekanism_worldgen::resource::{IResource, MiscResource, PrimaryResource, ResourceType};
use mod_api::{
    Component, Item, ItemsEvent, ModifyDefaultComponentsEvent, Rarity, RegistrationContext, Tag,
};

/// The items whose default name is coloured (`ItemDeferredRegister.setNameColor`, applied by
/// `Hooks::modify_default_components`).
///
/// `ItemDeferredRegister.java:58-67` is the moment: the register keeps each entry's
/// `TextColor` and colours `minecraft:item_name` once the item's defaults are built. Six
/// declarations take one — the configurator (`MekanismItems.java:86-93`, `EnumColor.AQUA`), the
/// three pellets (`:176-178`, their `EnumColor`), the four tier installers (`:302-304`, the target
/// tier's colour), and the four QIO drives (`:311-315`, the drive tier's colour). The colours are
/// the enums' own `getTextColor()`: `EnumColor`'s `AQUA` (`0x30FFF9`), `PURPLE` (`0xA460D9`),
/// `GRAY` (`0xCFCFCF`) and `INDIGO` (`0x559EFF`), and `BaseTier`'s `BASIC` (`0x5FFFB8`),
/// `ADVANCED` (`0xFF806A`), `ELITE` (`0x4BF8FF`) and `ULTIMATE` (`0xF787FF`).
pub fn name_colored_entries() -> Vec<ItemEntry> {
    use mekanism_api::SupportsColorMap;
    let entry = |id: &'static str, rgb: u32| ItemEntry::mekanism(id).with_name_color(rgb);
    vec![
        entry(
            "configurator",
            mekanism_api::text::EnumColor::Aqua.text_color().value(),
        ),
        entry(
            "pellet_antimatter",
            mekanism_api::text::EnumColor::Purple.text_color().value(),
        ),
        entry(
            "pellet_plutonium",
            mekanism_api::text::EnumColor::Gray.text_color().value(),
        ),
        entry(
            "pellet_polonium",
            mekanism_api::text::EnumColor::Indigo.text_color().value(),
        ),
        entry("basic_tier_installer", BaseTier::Basic.text_color().value()),
        entry(
            "advanced_tier_installer",
            BaseTier::Advanced.text_color().value(),
        ),
        entry("elite_tier_installer", BaseTier::Elite.text_color().value()),
        entry(
            "ultimate_tier_installer",
            BaseTier::Ultimate.text_color().value(),
        ),
        entry("qio_drive_base", BaseTier::Basic.text_color().value()),
        entry(
            "qio_drive_hyper_dense",
            BaseTier::Advanced.text_color().value(),
        ),
        entry(
            "qio_drive_time_dilating",
            BaseTier::Elite.text_color().value(),
        ),
        entry(
            "qio_drive_supermassive",
            BaseTier::Ultimate.text_color().value(),
        ),
    ]
}

/// `Hooks::modify_default_components`: `ItemDeferredRegister`'s
/// default-component listener (`ItemDeferredRegister.java:58-67`), which colours the name of every
/// entry that took a `setNameColor`/`EnumColor`/tier colour.
pub fn modify_default_components(event: &mut ModifyDefaultComponentsEvent<'_>) {
    apply_name_color_defaults(event, &name_colored_entries());
}

/// A component patch entry a declaration applies over its template: the component's id and the
/// value to set, or `None` to remove the template's (`Item.Properties.component`).
type ComponentPatch = (String, Option<Tag>);

/// The vanilla item a Mekanism item with no vanilla counterpart copies: vanilla's own default
/// `Item.Properties` (stack size 64, common, no components), which is what `ITEMS.register(name)`
/// starts from. `mekanism-registration` uses the same template for `register_plain`.
const PLAIN_TEMPLATE: &str = "minecraft:stick";

/// The component that makes a stack fire resistant (`Item.Properties.fireResistant`).
///
/// 26.3 renamed `minecraft:fire_resistant` to `minecraft:damage_resistant`, whose value is the
/// damage-type set the stack survives (`sunrise_world`'s datafix 4064 does the same rename).
const DAMAGE_RESISTANT: &str = "minecraft:damage_resistant";

/// The component that says which trim material an item provides (`Item.Properties.trimMaterial`).
const PROVIDES_TRIM_MATERIAL: &str = "minecraft:provides_trim_material";

/// A component set from a value's own encoding (`Component::encode`).
fn encoded<C: Component>(descriptor: &C, value: C::Value) -> ComponentPatch {
    (descriptor.id().to_owned(), Some(descriptor.encode(value)))
}

/// `Item.Properties.fireResistant()`: the stack survives fire.
fn fire_resistant() -> ComponentPatch {
    (
        DAMAGE_RESISTANT.to_owned(),
        Some(Tag::compound([(
            "types",
            Tag::String("#minecraft:is_fire".into()),
        )])),
    )
}

/// `Item.Properties.trimMaterial(key)`: the item is the trim material `id`
/// (`minecraft:provides_trim_material`, whose value is the material's registry id).
fn provides_trim_material(id: &str) -> ComponentPatch {
    (
        PROVIDES_TRIM_MATERIAL.to_owned(),
        Some(Tag::String(id.into())),
    )
}

/// A plain item (`ITEMS.register(name)`, `ItemDeferredRegister.java:83`), or the same item with a
/// rarity (`ITEMS.register(name, rarity)`, `:90`).
fn plain(id: &str, rarity: Option<Rarity>) -> Item {
    declare(id, rarity, Vec::new())
}

/// A plain item with components of its own.
fn declare(id: &str, rarity: Option<Rarity>, components: Vec<ComponentPatch>) -> Item {
    // `mod_api::Item` is `#[non_exhaustive]`, so it is built from its constructor and then set.
    let mut item = Item::new(id, PLAIN_TEMPLATE);
    item.rarity = rarity;
    item.components = components;
    item
}

/// `MekanismItems.registerResource` (`MekanismItems.java:291-293`): an item made of `resource` in
/// `resource_type`'s form, with the property each resource gives its items
/// (`IResource.modifyProperties`: refined obsidian's are fire resistant, an ingot provides its
/// metal's trim material).
fn resource_item(resource_type: ResourceType, resource: &impl IResource) -> Item {
    let id = format!(
        "mekanism:{}_{}",
        resource_type.registry_prefix(),
        resource.registry_suffix()
    );
    declare(
        &id,
        None,
        resource_components(resource, Some(resource_type)),
    )
}

/// `MiscResource.modifyProperties(properties, null)`: a resource's own item — `fluorite_gem`,
/// whose id `MekanismItems.java:187` passes literally rather than deriving it.
fn resource_item_own(resource: &impl IResource, id: &str) -> Item {
    declare(id, None, resource_components(resource, None))
}

/// The components `IResource.modifyProperties` sets on one of its items.
fn resource_components(
    resource: &impl IResource,
    resource_type: Option<ResourceType>,
) -> Vec<ComponentPatch> {
    let properties = resource.item_properties(resource_type);
    let mut components = Vec::new();
    if let Some(material) = properties.trim_material {
        components.push(provides_trim_material(material));
    }
    if properties.fire_resistant {
        components.push(fire_resistant());
    }
    components
}

/// One QIO drive (`MekanismItems.registerQIODrive`, `MekanismItems.java:311-315`): one stack, its
/// empty contents and its capacity.
///
/// The tier the Java helper passes as `baseTier` only colours the name (`ITEMS.register(name,
/// SupportsColorMap, …)`); the drive's facts are these two components.
fn qio_drive(name: &str, count: i64, types: i32) -> Item {
    let capacity =
        DriveCapacity::new(count, types).expect("a QIO drive's capacity is not negative");
    let metadata = DriveMetadata::new(0, 0, capacity).expect("a fresh drive stores nothing");
    let mut item = declare(
        &format!("mekanism:qio_drive_{name}"),
        None,
        vec![
            encoded(&descriptors::DRIVE_METADATA, metadata),
            encoded(&descriptors::DRIVE_CONTENTS, DriveContents::EMPTY),
        ],
    );
    item.max_stack_size = Some(1);
    item
}

/// `Hooks::items`: `MekanismItems.ITEMS.register`.
///
/// Every declaration goes through one `ItemsEvent`, in [`all`]'s order. A refused declaration stops
/// startup (`Hooks::items`' contract), so the error is logged with the item's id, which is the only
/// thing the caller can act on.
pub fn register(_context: &RegistrationContext, event: &mut ItemsEvent<'_>) {
    let items = all();
    let count = items.len();
    for item in items {
        let id = item.id.clone();
        if let Err(error) = event.register(item) {
            log::error!(
                "{} {id} item declaration refused: {error:?}",
                crate::LOG_TAG
            );
        }
    }
    log::debug!("{} declared {count} items", crate::LOG_TAG);
}

const INSTALLERS: [(&str, Option<BaseTier>, BaseTier); 4] = [
    ("basic_tier_installer", None, BaseTier::Basic),
    (
        "advanced_tier_installer",
        Some(BaseTier::Basic),
        BaseTier::Advanced,
    ),
    (
        "elite_tier_installer",
        Some(BaseTier::Advanced),
        BaseTier::Elite,
    ),
    (
        "ultimate_tier_installer",
        Some(BaseTier::Elite),
        BaseTier::Ultimate,
    ),
];

/// The item capabilities Mekanism's items answer, one registration per item
/// (`ItemDeferredRegister`'s `addCapabilities` at each item's declaration).
///
/// Called from [`crate::registration::register`]; the item may be declared later in the pass,
/// which `Registrar::item_capability` allows.
pub fn register_capabilities(registrar: &mut dyn mod_api::Registrar) {
    // `ItemGaugeDropper.MERGED_TANK_CREATOR` (`ItemGaugeDropper.java:28-35`): the fluid and
    // chemical tanks the dropper packet fills and drains (`PacketDropperUse.java:120-130`).
    mekanism_items::ItemGaugeDropper.register(registrar, GAUGE_DROPPER);
    crate::qio_actions::register_portable_dashboard(registrar);
    let formula = registrar.item_key("mekanism:crafting_formula");
    registrar.item_part(formula, mekanism_items::ItemCraftingFormula);
    let card = registrar.item_key("mekanism:configuration_card");
    registrar.item_part(card, mekanism_items::ItemConfigurationCard);
    let configurator = registrar.item_key("mekanism:configurator");
    registrar.item_part(configurator, Configurator);
    let upgrade = registrar.item_key("mekanism:upgrade");
    registrar.item_part(upgrade, Upgrade);
    let reader = registrar.item_key("mekanism:network_reader");
    registrar.item_part(reader, NetworkReader);
    let seismic = registrar.item_key("mekanism:seismic_reader");
    registrar.item_part(seismic, SeismicReader);
    let dictionary = registrar.item_key("mekanism:dictionary");
    registrar.item_part(dictionary, mekanism_items::ItemDictionary);
    for (name, from, to) in INSTALLERS {
        let key = registrar.item_key(&format!("mekanism:{name}"));
        registrar.item_part(key, mekanism_items::ItemTierInstaller::new(from, to));
    }
    for tier in [AlloyTier::Infused, AlloyTier::Reinforced, AlloyTier::Atomic] {
        let key = registrar.item_key(&format!("mekanism:alloy_{}", tier.serialized_name()));
        registrar.item_part(key, mekanism_items::ItemAlloy::new(tier));
    }
}

/// `MekanismItems`' items, in `MekanismItems.java`'s declaration order.
pub fn all() -> Vec<Item> {
    let mut items = Vec::new();
    items.extend(handheld());
    items.extend(drives());
    items.extend(armour());
    items.extend(parts_and_alloys());
    items.extend(resources());
    items.extend(tools());
    items.extend(processed_resources());
    // `MekanismFluids.NUTRITIONAL_PASTE`'s bucket, which `FluidDeferredRegister` registers from
    // the fluid rather than from `MekanismItems` (`FluidDeferredRegister.java:139`): its id is the
    // bucket item its `WorldFluid` names (`crate::fluids`), so it is declared here with the items.
    items.push(
        mekanism_items::ItemNutritionalPasteBucket.declaration("mekanism:nutritional_paste_bucket"),
    );
    items
}

/// The gauge dropper's id, which its declaration and its two item capabilities (`mekanism:fluids`
/// and `mekanism:chemicals`) must agree on (`MekanismItems.java:104`).
pub const GAUGE_DROPPER: &str = "mekanism:gauge_dropper";

/// The hand-held machines (`MekanismItems.java:76-114`), all of them package E13's classes.
fn handheld() -> Vec<Item> {
    let mut energy_tablet = mekanism_items::ItemEnergized.declaration("mekanism:energy_tablet");
    // `MekanismItems.java:84`: `new ItemEnergized(properties.rarity(Rarity.UNCOMMON))`.
    energy_tablet.rarity = Some(Rarity::Uncommon);
    vec![
        mekanism_items::ItemRobit.declaration("mekanism:robit"),
        energy_tablet,
        mekanism_items::ItemConfigurator::new().declaration("mekanism:configurator"),
        mekanism_items::ItemNetworkReader.declaration("mekanism:network_reader"),
        mekanism_items::ItemDictionary.declaration("mekanism:dictionary"),
        mekanism_items::ItemPortableTeleporter.declaration("mekanism:portable_teleporter"),
        mekanism_items::ItemConfigurationCard.declaration("mekanism:configuration_card"),
        mekanism_items::ItemCraftingFormula.declaration("mekanism:crafting_formula"),
        mekanism_items::ItemSeismicReader.declaration("mekanism:seismic_reader"),
        mekanism_items::ItemGaugeDropper.declaration(GAUGE_DROPPER),
        mekanism_items::ItemGeigerCounter.declaration("mekanism:geiger_counter"),
        mekanism_items::ItemDosimeter.declaration("mekanism:dosimeter"),
        Canteen.declaration(),
        mekanism_items::ItemPortableQIODashboard.declaration("mekanism:portable_qio_dashboard"),
    ]
}

/// The four QIO drives (`MekanismItems.java:116-119`).
fn drives() -> Vec<Item> {
    vec![
        qio_drive("base", 16_000, 128),
        qio_drive("hyper_dense", 128_000, 256),
        qio_drive("time_dilating", 1_024_000, 1_024),
        qio_drive("supermassive", 16_000_000_000, 8_192),
    ]
}

/// The armour (`MekanismItems.java:121-141`): the hazmat suit and the MekaSuit.
fn armour() -> Vec<Item> {
    let hazmat = [
        ("mekanism:hazmat_mask", HazmatSuit::MASK),
        ("mekanism:hazmat_gown", HazmatSuit::GOWN),
        ("mekanism:hazmat_pants", HazmatSuit::PANTS),
        ("mekanism:hazmat_boots", HazmatSuit::BOOTS),
    ];
    let mut items: Vec<Item> = hazmat
        .into_iter()
        .map(|(id, piece)| piece.declaration(id))
        .collect();
    // The MekaSuit (`MekanismItems.java:126-141`), whose pieces' declarations `mekanism-gear`
    // owns (`MekaSuitPart::declaration`).
    items.extend(MekaSuitPart::ALL.into_iter().map(MekaSuitPart::declaration));
    items
}

/// The crafting parts, the alloys and the resource items `MekanismItems` names one by one
/// (`MekanismItems.java:143-215`).
fn parts_and_alloys() -> Vec<Item> {
    let mut items = vec![
        plain("mekanism:module_base", None),
        plain("mekanism:module", None),
        mekanism_items::ItemUpgrade.declaration("mekanism:upgrade"),
    ];
    // The four tier installers (`MekanismItems.java:147-150`, `registerInstaller`).
    for (name, from, to) in INSTALLERS {
        items.push(
            mekanism_items::ItemTierInstaller::new(from, to)
                .declaration(&format!("mekanism:{name}")),
        );
    }
    // The four control circuits (`MekanismItems.java:152-155`, `registerCircuit`).
    for tier in [
        BaseTier::Basic,
        BaseTier::Advanced,
        BaseTier::Elite,
        BaseTier::Ultimate,
    ] {
        items.push(plain(
            &format!("mekanism:{}_control_circuit", tier.serialized_name()),
            None,
        ));
    }
    // The three alloys (`MekanismItems.java:158-160`, `registerAlloy`): each names its rarity.
    for (tier, rarity) in [
        (AlloyTier::Infused, Rarity::Uncommon),
        (AlloyTier::Reinforced, Rarity::Rare),
        (AlloyTier::Atomic, Rarity::Epic),
    ] {
        let mut item = mekanism_items::ItemAlloy::new(tier)
            .declaration(&format!("mekanism:alloy_{}", tier.serialized_name()));
        item.rarity = Some(rarity);
        items.push(item);
    }
    // The six enriched resources (`MekanismItems.java:162-167`), then the loose items beside them.
    for resource in [
        MiscResource::Carbon,
        MiscResource::Redstone,
        MiscResource::Diamond,
        MiscResource::RefinedObsidian,
    ] {
        items.push(resource_item(ResourceType::Enriched, &resource));
    }
    for resource in [PrimaryResource::Gold, PrimaryResource::Tin] {
        items.push(resource_item(ResourceType::Enriched, &resource));
    }
    items.extend([
        plain("mekanism:hdpe_pellet", Some(Rarity::Uncommon)),
        plain("mekanism:hdpe_rod", Some(Rarity::Uncommon)),
        plain("mekanism:hdpe_sheet", Some(Rarity::Uncommon)),
        plain("mekanism:hdpe_stick", Some(Rarity::Uncommon)),
        plain("mekanism:electrolytic_core", Some(Rarity::Uncommon)),
        plain("mekanism:teleportation_core", Some(Rarity::Rare)),
        // The three pellets (`:176-178`) take an `EnumColor` name; `// GAP` row 1.
        plain("mekanism:pellet_antimatter", None),
        plain("mekanism:pellet_plutonium", None),
        plain("mekanism:pellet_polonium", None),
        plain("mekanism:reprocessed_fissile_fragment", Some(Rarity::Rare)),
        plain("mekanism:enriched_iron", None),
        plain("mekanism:sawdust", None),
        plain("mekanism:salt", None),
        plain("mekanism:substrate", None),
        // `bio_fuel`'s cooking fuel is `// GAP` row 3.
        plain("mekanism:bio_fuel", None),
        plain("mekanism:dye_base", None),
        // `fluorite_gem` is the fluorite resource's own item (`MiscResource.FLUORITE
        // .modifyProperties(properties, null)`), so it provides fluorite's trim material.
        resource_item_own(&MiscResource::Fluorite, "mekanism:fluorite_gem"),
        plain("mekanism:yellow_cake_uranium", Some(Rarity::Uncommon)),
        // `Properties::fireResistant` (`MekanismItems.java:189`).
        declare(
            "mekanism:dirty_netherite_scrap",
            None,
            vec![fire_resistant()],
        ),
    ]);
    items
}

/// The dusts, ingots and nuggets `MekanismItems` names individually (`MekanismItems.java:191-215`):
/// the misc resources' items, all of them `registerResource` rows.
fn resources() -> Vec<Item> {
    let mut items = Vec::new();
    let dusts = [
        MiscResource::Bronze,
        MiscResource::LapisLazuli,
        MiscResource::Coal,
        MiscResource::Charcoal,
        MiscResource::Quartz,
        MiscResource::Emerald,
        MiscResource::Diamond,
        MiscResource::Netherite,
        MiscResource::Steel,
        MiscResource::Sulfur,
        MiscResource::Lithium,
        MiscResource::RefinedObsidian,
        MiscResource::Obsidian,
        MiscResource::Fluorite,
    ];
    for resource in dusts {
        items.push(resource_item(ResourceType::Dust, &resource));
    }
    for resource in [MiscResource::Bronze, MiscResource::RefinedObsidian] {
        items.push(resource_item(ResourceType::Ingot, &resource));
    }
    // `ingot_refined_glowstone` is its own class (`ItemRefinedGlowstoneIngot`, a piglin currency)
    // over the refined glowstone resource's properties (`MekanismItems.java:208`).
    let mut refined_glowstone_ingot =
        mekanism_items::ItemRefinedGlowstoneIngot.declaration("mekanism:ingot_refined_glowstone");
    refined_glowstone_ingot
        .components
        .extend(resource_components(
            &MiscResource::RefinedGlowstone,
            Some(ResourceType::Ingot),
        ));
    items.push(refined_glowstone_ingot);
    items.push(resource_item(ResourceType::Ingot, &MiscResource::Steel));
    // The nuggets, in `MekanismItems.java:212-215`'s order.
    for resource in [
        MiscResource::RefinedObsidian,
        MiscResource::Bronze,
        MiscResource::RefinedGlowstone,
        MiscResource::Steel,
    ] {
        items.push(resource_item(ResourceType::Nugget, &resource));
    }
    items
}

/// The tools and the elytra (`MekanismItems.java:218-268`), package E14's classes and the
/// Meka-Tool (`mekanism-gear`'s `MekaTool`).
fn tools() -> Vec<Item> {
    vec![
        AtomicDisassembler.declaration(),
        ElectricBow.declaration(),
        Flamethrower.declaration(),
        MekaTool.declaration(),
        FreeRunners::PLAIN.declaration(),
        FreeRunners::ARMORED.declaration(),
        ScubaMask.declaration("mekanism:scuba_mask"),
        ScubaTank.declaration(),
        Jetpack::PLAIN.declaration(),
        Jetpack::ARMORED.declaration(),
        HdpeElytra.declaration("mekanism:hdpe_elytra"),
    ]
}

/// `PROCESSED_RESOURCES` (`MekanismItems.java:289-297`): one item per form each metal is made in,
/// in the two nested loops' order — the resource type outside, the metal inside.
fn processed_resources() -> Vec<Item> {
    let mut items = Vec::new();
    for resource_type in ResourceType::ALL {
        for resource in PrimaryResource::ALL {
            if resource.has(resource_type) {
                items.push(resource_item(resource_type, &resource));
            }
        }
    }
    items
}

use mekanism_items::parts::{can_access, clicked_hand};
use mod_api::{Direction, HostSide, HostTransaction, InteractionResult, ItemPart, UseOnEvent};

#[derive(Clone)]
struct Upgrade;

#[mod_api::sunrise_part]
impl ItemPart for Upgrade {
    fn use_on(&self, side: HostSide<'_>, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        use mekanism_tile::component::upgrade::HandInstall;
        let HostSide::Server(host) = side else {
            return None;
        };
        let player = host.player(event.player)?;
        if !player.body(host)?.entity().is_shift_key_down(host)? {
            return Some(InteractionResult::Pass);
        }
        let level = player.level(host)?;
        let entity = host.block_entity(level, event.pos)?;
        let machine = crate::content::machine_of(host, entity)?;
        let upgrades = crate::content::lock_machine(&machine).upgrades()?;
        let Some(place) = clicked_hand(host, player, event.hand, event.stack) else {
            return Some(InteractionResult::Fail);
        };
        Some(
            match host.transaction(|host, tx| upgrades.install_from_hand(host, tx, &place)) {
                Ok(HandInstall::Full | HandInstall::Staged(_)) => InteractionResult::SuccessServer,
                Ok(HandInstall::Refused) => InteractionResult::Pass,
                Err(error) => {
                    log::warn!("upgrade install refused: {error:?}");
                    InteractionResult::Fail
                }
            },
        )
    }
}

#[derive(Clone)]
struct Configurator;

#[mod_api::sunrise_part]
impl ItemPart for Configurator {
    fn can_perform_action(
        &self,
        _: &mod_api::ItemAbilityContext<'_>,
        event: &mut mod_api::CanPerformActionEvent<'_>,
    ) {
        use mekanism_items::item::configurator::{CONFIGURATOR_MODE, ConfiguratorMode};
        if let Some(answer) = event
            .stack
            .get(&CONFIGURATOR_MODE)
            .unwrap_or(ConfiguratorMode::DEFAULT)
            .answers_ability(event.ability)
        {
            event.can_perform = answer;
        }
    }

    fn use_on(&self, side: HostSide<'_>, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        use mekanism_api::lang::MekanismLang;
        use mekanism_api::text::{EnumColor, LangEntry, TextArg};
        use mekanism_items::item::configurator::{
            CONFIGURATOR_MODE, ConfiguratorMode, transmission_key,
        };
        use mod_api::{HostBlockStates, InteractionResult::*, Text};
        let HostSide::Server(host) = side else {
            return None;
        };
        let player = host.player(event.player)?;
        let level = player.level(host)?;
        if clicked_hand(host, player, event.hand, event.stack).is_none()
            || !can_access(host, player, level, event.pos)
        {
            return Some(Fail);
        }
        let face = Direction::ALL
            .into_iter()
            .find(|face| face.normal() == event.face)?;
        let sneak = player.body(host)?.entity().is_shift_key_down(host)?;
        let mode = mekanism_robit::entity::item_component(
            host,
            &mod_api::ItemResource::of(event.stack),
            &CONFIGURATOR_MODE,
        )
        .unwrap_or(ConfiguratorMode::DEFAULT);
        let entity = host.block_entity(level, event.pos);
        if let Some(kind) = mode.transmission() {
            if let Some(handler) = entity.and_then(mekanism_tile::gui_interaction::handler)
                && let Some(config) = handler.side_config()
                && let Some(info) = config.config_for(kind)
            {
                let side = config.side(face);
                let old = info.data_type(side);
                let data = if sneak {
                    info.increment_data_type(side)
                } else {
                    old
                };
                if !sneak || old != data {
                    if sneak {
                        config.side_changed(kind, side);
                    }
                    let message = if sneak {
                        MekanismLang::ConfiguratorToggleMode
                    } else {
                        MekanismLang::ConfiguratorViewMode
                    };
                    let line = message.translate_colored_args(
                        EnumColor::Gray,
                        &[
                            TextArg::from(Text::translate(transmission_key(kind), vec![])),
                            TextArg::EnumColor(data.color()),
                            TextArg::from(Text::translate(
                                format!("side_data.mekanism.{}", data.serialized_name()),
                                vec![],
                            )),
                            TextArg::from(data.color().colored_name()),
                        ],
                    );
                    if let Err(error) = player.action_bar(host, line) {
                        log::warn!("configurator overlay: {error:?}");
                    }
                }
                return Some(SuccessServer);
            }
            let target =
                level.capability(host, &mekanism_api::CONFIGURABLE, event.pos, Some(face))?;
            return Some(if sneak {
                target.on_sneak_right_click(host, level, player)
            } else {
                target.on_right_click(host, level, player)
            });
        }
        if mode == ConfiguratorMode::Rotate && entity.is_some() {
            use mekanism_blocks::attribute::state::{AttributeStateFacing, direction_name};
            let state = level.block_state(host, event.pos)?;
            let block = mekanism_blocks::block_type(state.block().id(host)?)?;
            let facing = block.get::<AttributeStateFacing>()?;
            let to = if sneak { face.opposite() } else { face };
            if facing.can_rotate && facing.supports(to) {
                let next =
                    match state.with(&host.block_states(), facing.property, direction_name(to)) {
                        Ok(next) => next,
                        Err(error) => {
                            log::warn!("configurator rotation: {error:?}");
                            return Some(Fail);
                        }
                    };
                if next != state {
                    match level.set_block(
                        host,
                        event.pos,
                        next,
                        mod_api::BlockUpdateFlags::NEIGHBORS | mod_api::BlockUpdateFlags::CLIENTS,
                    ) {
                        Ok(true) => {}
                        Ok(false) => return Some(Fail),
                        Err(error) => {
                            log::warn!("configurator rotation: {error:?}");
                            return Some(Fail);
                        }
                    }
                }
            }
            return Some(Success);
        }
        Some(Pass)
    }
}

#[derive(Clone)]
struct SeismicReader;

#[mod_api::sunrise_part]
impl ItemPart for SeismicReader {
    fn use_item(
        &self,
        side: HostSide<'_>,
        event: &mut mod_api::UseItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let HostSide::Server(host) = side else {
            return Some(InteractionResult::SuccessServer);
        };
        let player = host.player(event.player)?;
        if clicked_hand(host, player, event.hand, event.stack).is_none() {
            return Some(InteractionResult::Fail);
        }
        let level = player.level(host)?;
        let [x, _, z] = player.body(host)?.entity().block_position(host)?;
        let vibrated = mekanism_utility_machines::vibrator::active_vibrators()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|tile| {
                tile.level == level && tile.pos[0] >> 4 == x >> 4 && tile.pos[2] >> 4 == z >> 4
            });
        if vibrated {
            // `ItemSeismicReader.java:38`: fire before opening the seismic reader screen.
            crate::criteria::view_vibrations_logged(host, player);
            return None;
        } // The reader menu Part handles this chunk.
        let message = mekanism_util::mekanism::log_format_colored(
            mekanism_api::text::EnumColor::Red,
            mekanism_api::lang::MekanismLang::NoVibrations.into(),
        );
        tell(host, player, message);
        Some(InteractionResult::SuccessServer)
    }
}

fn tell(host: &mut dyn mod_api::ServerHost, player: mod_api::PlayerRef, line: mod_api::Text) {
    match player.tell(host, line) {
        Ok(true) => {}
        Ok(false) => log::warn!("reader message player unavailable"),
        Err(error) => log::warn!("reader message refused: {error:?}"),
    }
}

struct ReadNetwork<'a> {
    net: &'a mekanism_transmitters::Net,
    resource_name: Option<&'a str>,
}

impl mekanism_items::NetworkInfo for ReadNetwork<'_> {
    fn transmitters(&self) -> usize {
        self.net.transmitters()
    }
    fn acceptors(&self) -> usize {
        self.net.acceptor_count()
    }
    fn needed_info(&self, advanced: bool) -> Option<mod_api::Text> {
        mekanism_transmitter_blocks::text::needed_info(self.net, advanced)
    }
    fn stored_info(&self, advanced: bool) -> Option<mod_api::Text> {
        mekanism_transmitter_blocks::text::stored_info(self.net, advanced, self.resource_name)
    }
    fn flow_info(&self, advanced: bool) -> Option<mod_api::Text> {
        mekanism_transmitter_blocks::text::flow_info(self.net, advanced)
    }
    fn capacity(&self) -> Option<mod_api::Text> {
        mekanism_transmitter_blocks::text::reader_capacity(self.net)
            .map(|amount| mod_api::Text::literal(amount.to_string()))
    }
}

#[derive(Clone)]
struct NetworkReader;

#[mod_api::sunrise_part]
impl ItemPart for NetworkReader {
    fn use_on(&self, side: HostSide<'_>, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        use mekanism_api::lang::MekanismLang;
        use mekanism_api::text::{EnumColor, LangEntry, TextArg};
        use mekanism_items::item::readers::{
            ItemNetworkReader, border_line, bracketed, network_lines,
        };
        use mekanism_transmitter_blocks::networks::with_level_networks;
        let HostSide::Server(host) = side else {
            return Some(InteractionResult::Pass);
        };
        let player = host.player(event.player)?;
        let level = player.level(host)?;
        if host.block_entity(level, event.pos).is_none() {
            return Some(InteractionResult::Pass);
        }
        if clicked_hand(host, player, event.hand, event.stack).is_none() {
            return Some(InteractionResult::Fail);
        }
        let face = Direction::ALL
            .into_iter()
            .find(|face| face.normal() == event.face)?;
        let advanced = player.body(host)?.entity().is_shift_key_down(host)?;
        let mut lines = Vec::new();
        let mut inspect_heat = true;
        let transmitter = with_level_networks(level, |nets| {
            let Some(state) = nets.state(event.pos) else {
                return false;
            };
            lines.push(border_line(Some(bracketed(
                ItemNetworkReader::network_heading(),
            ))));
            if let Some(net) = nets.nets.net_at(event.pos) {
                lines.extend(network_lines(
                    &ReadNetwork {
                        net,
                        resource_name: state.resource_name(),
                    },
                    advanced,
                ));
            } else {
                lines.push(MekanismLang::NoNetwork.translate());
                inspect_heat = false;
            }
            true
        }) == Some(true);
        if inspect_heat
            && let Some(heat) = level.capability(
                host,
                &mekanism_api::heat::HEAT,
                event.pos,
                Some(face.opposite()),
            )
        {
            if !transmitter {
                lines.push(border_line(Some(bracketed(
                    ItemNetworkReader::network_heading(),
                ))));
            }
            let value = mekanism_util::mekanism::get_temperature_display(
                heat.temperature(host),
                mekanism_api::temperature::TemperatureUnit::Kelvin,
                true,
            );
            lines.push(
                MekanismLang::NetworkReaderTemperature.translate_colored_args(
                    EnumColor::Gray,
                    &[TextArg::EnumColor(EnumColor::DarkGray), value.into()],
                ),
            );
        }
        if !lines.is_empty() {
            lines.push(border_line(None));
        } else {
            with_level_networks(level, |nets| {
                use mekanism_items::item::compile_list;
                use mekanism_transmitters::cell::{neighbour, opposite_side};
                let mut seen = Vec::new();
                for side in 0..6 {
                    let neighbour_pos = neighbour(event.pos, side);
                    let Some(net) = nets.nets.net_at(neighbour_pos) else {
                        continue;
                    };
                    if seen.contains(&net.id()) {
                        continue;
                    }
                    let sides: Vec<_> = Direction::ALL
                        .iter()
                        .enumerate()
                        .filter(|(side, _)| {
                            net.has_acceptor(neighbour(event.pos, *side), opposite_side(*side))
                        })
                        .map(|(_, dir)| mekanism_blocks::attribute::state::direction_name(*dir))
                        .collect();
                    if sides.is_empty() {
                        continue;
                    }
                    seen.push(net.id());
                    lines.push(border_line(Some(compile_list(&[net
                        .kind()
                        .transmission_type()
                        .transmission()]))));
                    lines.push(
                        MekanismLang::NetworkReaderConnectedSides.translate_colored_args(
                            EnumColor::Gray,
                            &[
                                TextArg::EnumColor(EnumColor::DarkGray),
                                compile_list(&sides).into(),
                            ],
                        ),
                    );
                    lines.push(border_line(None));
                }
            });
        }
        for line in lines {
            tell(host, player, line);
        }
        Some(InteractionResult::Consume)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_registration::NamedEntry;

    /// ItemGaugeDropper.java:28-35 supplies the fluid and chemical views of the same item.
    #[test]
    fn registration_accepts_both_gauge_dropper_capabilities() {
        use mod_api::{Hooks, ModEntry, Registrar, testing::run_parts};

        struct Dropper;
        #[mod_api::__subscriptions]
        impl Hooks for Dropper {
            fn register(&self, registrar: &mut dyn Registrar, _: &RegistrationContext) {
                register_capabilities(registrar);
                let dropper = registrar.item_key(GAUGE_DROPPER);
                assert!(registrar.is_item_capability_registered(&mod_api::ITEM_FLUIDS, &dropper));
                assert!(registrar.is_item_capability_registered(
                    &mekanism_api::chemical::ITEM_CHEMICALS,
                    &dropper
                ));
            }
        }
        let recorded = run_parts(&[ModEntry::new("mekanism", Box::new(Dropper))]).unwrap();
        assert!(recorded.item_keys().contains(&GAUGE_DROPPER));
    }

    /// ItemCraftingFormula.java:24–30 and ItemConfigurationCard.java:108–117.
    /// A plain click passes. A delayed sneak click cannot wipe the other item now in that hand.
    #[test]
    fn registered_tools_refuse_replaced_hands() {
        use mekanism_test_host::TestHost;
        use mod_api::prelude::{ItemsHost, PlayersHost};
        use mod_api::{
            Hand, Hooks, HostSide, Identifier, InteractionResult, ItemStack, ModEntry, Registrar,
            testing,
        };
        struct Tools;
        #[mod_api::__subscriptions]
        impl Hooks for Tools {
            fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
                register_capabilities(r);
            }

            fn items(&self, context: &RegistrationContext, event: &mut ItemsEvent<'_>) {
                super::register(context, event);
            }
        }
        let entries = || vec![ModEntry::new("mekanism", Box::new(Tools))];
        testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let mut host = TestHost::default();
            // The shared list holds every item `register` declares.
            crate::test_items::resolve(&mut host.fake);
            let names = [
                "mekanism:crafting_formula",
                "mekanism:configuration_card",
                "mekanism:configurator",
            ];
            let ids = names.map(|id| Identifier::parse(id).unwrap());
            let [formula, card, configurator] =
                ids.map(|id| ItemStack::of(host.fake.item_key(&id).unwrap()));
            host.fake
                .join(7, 41)
                .slots
                .insert(-106, configurator.clone());
            let entity = host.fake.player(7).unwrap().body(&host).unwrap().entity();
            for (sneaking, expected) in [
                (false, InteractionResult::Pass),
                (true, InteractionResult::Fail),
            ] {
                host.sneaking.insert(entity, sneaking);
                for stack in [&formula, &card] {
                    let mut answer = None;
                    mod_api::dispatch_use_item(
                        HostSide::Server(&mut host),
                        mod_api::__private::UseItemCall {
                            stack,
                            hand: Hand::Off,
                            player: 7,
                            player_entity_id: 41,
                            result: &mut answer,
                        },
                    );
                    assert_eq!(answer, Some(expected));
                }
            }
            // ItemConfigurator.java:108–155: refused edits have no charge or hand mutation.
            host.fake
                .players
                .get_mut(7)
                .unwrap()
                .slots
                .insert(-106, formula.clone());
            let face = [0, 1, 0];
            let mut answer = None;
            mod_api::dispatch_use_on(
                HostSide::Server(&mut host),
                mod_api::__private::UseOnCall {
                    stack: &configurator,
                    pos: [0; 3],
                    face,
                    hand: Hand::Off,
                    hit: mod_api::BlockHit::new([0.5, 1.0, 0.5], face, false),
                    player: 7,
                    player_entity_id: 41,
                    result: &mut answer,
                },
            );
            assert_eq!(answer, Some(InteractionResult::Fail));
            assert_eq!(
                host.fake.players.get(7).unwrap().slots.get(&-106),
                Some(&formula)
            );
        })
    }

    fn ids() -> Vec<String> {
        all().into_iter().map(|item| item.id).collect()
    }

    fn by_id(id: &str) -> Item {
        all()
            .into_iter()
            .find(|item| item.id == id)
            .unwrap_or_else(|| panic!("{id} is declared"))
    }

    /// The registry order is `MekanismItems.java`'s field order: Java's `ItemDeferredRegister`
    /// registers in field order and every consumer (a creative tab, a recipe viewer) reads that
    /// order. The expected list is the file's own sequence, block by block: 14 hand-held items
    /// (`:76-114`), 4 drives (`:116-119`), 8 armour pieces (`:121-141`, the hazmat suit then the
    /// MekaSuit), 39 parts (`:143-189`), 22 misc-resource items (`:191-215`), 11 tools (`:218-268`)
    /// and 47 processed resources (`:289-297`, whose two nested loops put one form before the next),
    /// then the nutritional paste's bucket (`FluidDeferredRegister.java:139`).
    #[test]
    fn the_table_is_mekanism_items_in_java_order() {
        let expected: &[&str] = &[
            // Hand-held (`MekanismItems.java:76-114`).
            "robit",
            "energy_tablet",
            "configurator",
            "network_reader",
            "dictionary",
            "portable_teleporter",
            "configuration_card",
            "crafting_formula",
            "seismic_reader",
            "gauge_dropper",
            "geiger_counter",
            "dosimeter",
            "canteen",
            "portable_qio_dashboard",
            // QIO drives (`:116-119`).
            "qio_drive_base",
            "qio_drive_hyper_dense",
            "qio_drive_time_dilating",
            "qio_drive_supermassive",
            // Hazmat (`:121-124`).
            "hazmat_mask",
            "hazmat_gown",
            "hazmat_pants",
            "hazmat_boots",
            // The MekaSuit's four pieces (`:126-141`).
            "mekasuit_helmet",
            "mekasuit_bodyarmor",
            "mekasuit_pants",
            "mekasuit_boots",
            // Modules, the upgrade and the installers (`:143-150`).
            "module_base",
            "module",
            "upgrade",
            "basic_tier_installer",
            "advanced_tier_installer",
            "elite_tier_installer",
            "ultimate_tier_installer",
            // Circuits, alloys and the enriched resources (`:152-167`).
            "basic_control_circuit",
            "advanced_control_circuit",
            "elite_control_circuit",
            "ultimate_control_circuit",
            "alloy_infused",
            "alloy_reinforced",
            "alloy_atomic",
            "enriched_carbon",
            "enriched_redstone",
            "enriched_diamond",
            "enriched_refined_obsidian",
            "enriched_gold",
            "enriched_tin",
            // HDPE, the cores, the pellets and the loose items (`:169-189`).
            "hdpe_pellet",
            "hdpe_rod",
            "hdpe_sheet",
            "hdpe_stick",
            "electrolytic_core",
            "teleportation_core",
            "pellet_antimatter",
            "pellet_plutonium",
            "pellet_polonium",
            "reprocessed_fissile_fragment",
            "enriched_iron",
            "sawdust",
            "salt",
            "substrate",
            "bio_fuel",
            "dye_base",
            "fluorite_gem",
            "yellow_cake_uranium",
            "dirty_netherite_scrap",
            // The misc resources' dusts (`:191-204`).
            "dust_bronze",
            "dust_lapis_lazuli",
            "dust_coal",
            "dust_charcoal",
            "dust_quartz",
            "dust_emerald",
            "dust_diamond",
            "dust_netherite",
            "dust_steel",
            "dust_sulfur",
            "dust_lithium",
            "dust_refined_obsidian",
            "dust_obsidian",
            "dust_fluorite",
            // Their ingots (`:206-210`) and nuggets (`:212-215`).
            "ingot_bronze",
            "ingot_refined_obsidian",
            "ingot_refined_glowstone",
            "ingot_steel",
            "nugget_refined_obsidian",
            "nugget_bronze",
            "nugget_refined_glowstone",
            "nugget_steel",
            // Tools and the elytra (`:218-268`).
            "atomic_disassembler",
            "electric_bow",
            "flamethrower",
            "meka_tool",
            "free_runners",
            "free_runners_armored",
            "scuba_mask",
            "scuba_tank",
            "jetpack",
            "jetpack_armored",
            "hdpe_elytra",
            // `PROCESSED_RESOURCES` (`:289-297`).
            "shard_iron",
            "shard_gold",
            "shard_osmium",
            "shard_copper",
            "shard_tin",
            "shard_lead",
            "shard_uranium",
            "crystal_iron",
            "crystal_gold",
            "crystal_osmium",
            "crystal_copper",
            "crystal_tin",
            "crystal_lead",
            "crystal_uranium",
            "dust_iron",
            "dust_gold",
            "dust_osmium",
            "dust_copper",
            "dust_tin",
            "dust_lead",
            "dust_uranium",
            "dirty_dust_iron",
            "dirty_dust_gold",
            "dirty_dust_osmium",
            "dirty_dust_copper",
            "dirty_dust_tin",
            "dirty_dust_lead",
            "dirty_dust_uranium",
            "clump_iron",
            "clump_gold",
            "clump_osmium",
            "clump_copper",
            "clump_tin",
            "clump_lead",
            "clump_uranium",
            "ingot_osmium",
            "ingot_tin",
            "ingot_lead",
            "ingot_uranium",
            "raw_osmium",
            "raw_tin",
            "raw_lead",
            "raw_uranium",
            "nugget_osmium",
            "nugget_tin",
            "nugget_lead",
            "nugget_uranium",
            // The fluid's own bucket (`FluidDeferredRegister.java:139`).
            "nutritional_paste_bucket",
        ];
        let expected: Vec<String> = expected.iter().map(|id| format!("mekanism:{id}")).collect();
        assert_eq!(ids(), expected);
    }

    /// `IResource.modifyProperties` (`PrimaryResource.java:92-97`, `MiscResource.java:49-58`): an
    /// ingot provides its metal's trim material and nothing else does, and refined obsidian's items
    /// survive fire.
    #[test]
    fn a_resource_item_carries_only_its_own_resources_properties() {
        let trim_material = |id: &str| {
            by_id(id)
                .components
                .into_iter()
                .find(|(component, _)| component == PROVIDES_TRIM_MATERIAL)
                .and_then(|(_, value)| value)
        };
        let fire_resistant = |id: &str| {
            by_id(id)
                .components
                .into_iter()
                .any(|(component, _)| component == DAMAGE_RESISTANT)
        };
        assert_eq!(
            trim_material("mekanism:ingot_osmium"),
            Some(Tag::String("mekanism:osmium".into())),
            "`PrimaryResource.OSMIUM`'s ingot provides its trim material"
        );
        assert_eq!(
            trim_material("mekanism:dust_osmium"),
            None,
            "only the ingot form provides it"
        );
        assert_eq!(
            trim_material("mekanism:fluorite_gem"),
            Some(Tag::String("mekanism:fluorite".into())),
            "`MiscResource.FLUORITE`'s own item provides it (`MekanismItems.java:187`)"
        );
        assert!(
            fire_resistant("mekanism:dust_refined_obsidian"),
            "`MiscResource.REFINED_OBSIDIAN`'s items are fire resistant in every form"
        );
        assert!(
            fire_resistant("mekanism:enriched_refined_obsidian"),
            "…and in the enriched form too"
        );
        assert!(
            !fire_resistant("mekanism:dust_obsidian"),
            "plain obsidian's are not"
        );
        assert!(
            fire_resistant("mekanism:dirty_netherite_scrap"),
            "`MekanismItems.java:189` declares it fire resistant"
        );
    }

    /// `registerQIODrive` (`MekanismItems.java:311-315`): one stack, an empty contents component
    /// and the drive's own capacity. The four rows' numbers are the Java helper's arguments
    /// (`:116-119`).
    #[test]
    fn a_qio_drive_is_one_stack_with_its_own_capacity() {
        for (id, count, types) in [
            ("mekanism:qio_drive_base", 16_000_i64, 128_i32),
            ("mekanism:qio_drive_hyper_dense", 128_000, 256),
            ("mekanism:qio_drive_time_dilating", 1_024_000, 1_024),
            ("mekanism:qio_drive_supermassive", 16_000_000_000, 8_192),
        ] {
            let drive = by_id(id);
            assert_eq!(drive.max_stack_size, Some(1), "{id} stacks to one");
            let component = |name: &str| {
                drive
                    .components
                    .iter()
                    .find(|(component, _)| component == name)
                    .and_then(|(_, value)| value.clone())
                    .unwrap_or_else(|| panic!("{id} carries {name}"))
            };
            let capacity = DriveCapacity::new(count, types).expect("a capacity");
            assert_eq!(
                component(descriptors::DRIVE_METADATA.id()),
                descriptors::DRIVE_METADATA
                    .encode(DriveMetadata::new(0, 0, capacity).expect("an empty drive")),
                "{id}'s capacity"
            );
            assert_eq!(
                component(descriptors::DRIVE_CONTENTS.id()),
                descriptors::DRIVE_CONTENTS.encode(DriveContents::EMPTY),
                "{id} starts empty"
            );
        }
    }

    /// `registerAlloy` (`MekanismItems.java:307-309`) names each alloy's rarity, and
    /// `registerInstaller` (`:302-304`) pairs each installer with the tier it upgrades from and to.
    #[test]
    fn the_alloys_and_installers_carry_their_tier() {
        assert_eq!(
            by_id("mekanism:alloy_infused").rarity,
            Some(Rarity::Uncommon)
        );
        assert_eq!(
            by_id("mekanism:alloy_reinforced").rarity,
            Some(Rarity::Rare)
        );
        assert_eq!(by_id("mekanism:alloy_atomic").rarity, Some(Rarity::Epic));
        // The four pairings are `registerInstaller`'s arguments: none→basic, basic→advanced,
        // advanced→elite, elite→ultimate.
        for (id, from, to) in [
            ("basic_tier_installer", None, BaseTier::Basic),
            (
                "advanced_tier_installer",
                Some(BaseTier::Basic),
                BaseTier::Advanced,
            ),
            (
                "elite_tier_installer",
                Some(BaseTier::Advanced),
                BaseTier::Elite,
            ),
            (
                "ultimate_tier_installer",
                Some(BaseTier::Elite),
                BaseTier::Ultimate,
            ),
        ] {
            assert_eq!(
                by_id(&format!("mekanism:{id}")),
                mekanism_items::ItemTierInstaller::new(from, to)
                    .declaration(&format!("mekanism:{id}")),
                "{id}"
            );
        }
    }

    /// `ItemDeferredRegister.java:58-67` colours `minecraft:item_name` for the entries that took
    /// one, and `ItemDeferredRegister.setNameColor` is what each row uses: the configurator's
    /// `EnumColor.AQUA` (`MekanismItems.java:86-93`), the pellets' own `EnumColor`s (`:176-178`),
    /// the installers' target tier (`:302-304`) and the drives' tier (`:311-315`). The plain hex
    /// numbers are those enums' `getTextColor()` defaults (`mekanism.api.color.EnumColor`,
    /// `mekanism.api.tier.BaseTier`).
    #[test]
    fn exactly_the_coloured_items_carry_their_enum_colour() {
        let colors: Vec<(String, u32)> = name_colored_entries()
            .into_iter()
            .filter_map(|entry| entry.name_color().map(|rgb| (entry.id_string(), rgb)))
            .collect();
        let expected: &[(&str, u32)] = &[
            ("configurator", 0x30_FF_F9),
            ("pellet_antimatter", 0xA4_60_D9),
            ("pellet_plutonium", 0xCF_CF_CF),
            ("pellet_polonium", 0x55_9E_FF),
            ("basic_tier_installer", 0x5F_FF_B8),
            ("advanced_tier_installer", 0xFF_80_6A),
            ("elite_tier_installer", 0x4B_F8_FF),
            ("ultimate_tier_installer", 0xF7_87_FF),
            ("qio_drive_base", 0x5F_FF_B8),
            ("qio_drive_hyper_dense", 0xFF_80_6A),
            ("qio_drive_time_dilating", 0x4B_F8_FF),
            ("qio_drive_supermassive", 0xF7_87_FF),
        ];
        let expected: Vec<(String, u32)> = expected
            .iter()
            .map(|(id, rgb)| (format!("mekanism:{id}"), *rgb))
            .collect();
        assert_eq!(colors, expected);
        // Every entry the list names is one this table declares: a rename here that missed the
        // table would silently colour nothing.
        let declared: Vec<String> = ids();
        for (id, _) in &colors {
            assert!(declared.contains(id), "{id} is declared");
        }
    }
}
