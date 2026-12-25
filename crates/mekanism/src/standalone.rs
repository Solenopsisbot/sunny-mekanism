// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The core mod's half of E17's standalone tiles: the blocks, their block entity types and the
//! Part that runs each tile (`MekanismBlocks`' E17 rows and `MekanismTileEntityTypes`' matching
//! half, package W19 of the port's core wiring).
//!
//! | Upstream | Here |
//! |---|---|
//! | `MekanismBlocks`' bin, energy cube, tank, barrel, chargepad, alarm, desk, storage, cardboard box and laser rows | [`register_blocks`] over [`block_type`] |
//! | `MekanismTileEntityTypes`' same rows | [`register`] (`BlockEntityRegister` + `mekanism_standalone::part::StandalonePart`) |
//! | `Capabilities.ENERGY`/`CHEMICAL`/`FLUID` on those tiles | [`register`]'s capability providers over the tile's containers |
//!
//! Secured placement and frequency state live in the standalone crate. The station Part also
//! binds the core station's inventory to the resident engine slots.

use crate::ReportError as _;
use crate::station::Station;
use mekanism_api::energy::EnergyContainer;
use mekanism_standalone::part::lock_tile;
use mod_api::{
    AttachmentKey, BlockEntityPart, BlockEntityRef, BlockPos, BlockState, Host, ServerHost,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};

use mekanism_api::tier::BaseTier;
use mekanism_blocks::attribute::bounding::AttributeHasBounding;
use mekanism_blocks::attribute::features::{
    AttributeRedstone, AttributeSecurity, AttributeSideConfig, transmission,
};
use mekanism_blocks::attribute::state::{AttributeStateFacing, FacePlacementType};
use mekanism_blocks::attribute::types::{
    AttributeCustomResistance, AttributeCustomShape, AttributeEnergy, AttributeEnergyStorage,
    AttributeGui, AttributeSound, AttributeStateActive, AttributeTier, AttributeUpgradeable,
};
use mekanism_blocks::content::blocktype::BlockType;
use mekanism_blocks::content::blocktype::block_shapes;
use mekanism_registration::BlockEntityRegister;
use mekanism_standalone::part::{
    STANDALONE_STATE_ATTACHMENT, SecuredPlacement, StandaloneHandle, StandaloneKind,
    StandalonePart, kind_of,
};
use mod_api::{BlockEntityPartState, Registrar, RegistrationContext, SoundEventKey};

/// The vanilla block a standalone tile copies; every fact it differs in is declared on top
/// (`BlockType::declare`), exactly as a machine block is declared over [`crate::content`]'s
/// template.
pub const TEMPLATE: &str = "minecraft:stone";

/// Every standalone block this table declares, in `MekanismBlocks`' order.
const STATION: &str = "mekanism:modification_station";

pub const STANDALONE_BLOCKS: [&str; 31] = [
    "mekanism:basic_bin",
    "mekanism:advanced_bin",
    "mekanism:elite_bin",
    "mekanism:ultimate_bin",
    "mekanism:creative_bin",
    "mekanism:radioactive_waste_barrel",
    "mekanism:industrial_alarm",
    "mekanism:personal_barrel",
    "mekanism:personal_chest",
    "mekanism:chargepad",
    "mekanism:basic_fluid_tank",
    "mekanism:advanced_fluid_tank",
    "mekanism:elite_fluid_tank",
    "mekanism:ultimate_fluid_tank",
    "mekanism:creative_fluid_tank",
    "mekanism:laser",
    "mekanism:laser_amplifier",
    "mekanism:laser_tractor_beam",
    "mekanism:basic_energy_cube",
    "mekanism:advanced_energy_cube",
    "mekanism:elite_energy_cube",
    "mekanism:ultimate_energy_cube",
    "mekanism:creative_energy_cube",
    "mekanism:basic_chemical_tank",
    "mekanism:advanced_chemical_tank",
    "mekanism:elite_chemical_tank",
    "mekanism:ultimate_chemical_tank",
    "mekanism:creative_chemical_tank",
    "mekanism:security_desk",
    STATION,
    "mekanism:cardboard_box",
];

/// The block type declared as `id`, or `None` for a block this table does not declare.
pub fn block_type(id: &str) -> Option<&'static BlockType> {
    table().iter().find(|block| block.id() == id)
}

/// Every declaration, built once.
fn table() -> &'static [BlockType] {
    static TABLE: LazyLock<Vec<BlockType>> =
        LazyLock::new(|| STANDALONE_BLOCKS.iter().map(|id| declare(id)).collect());
    &TABLE
}

/// The description key of a block id (`description.mekanism.<name>`).
fn description(id: &str) -> &'static str {
    match id {
        "mekanism:basic_bin"
        | "mekanism:advanced_bin"
        | "mekanism:elite_bin"
        | "mekanism:ultimate_bin"
        | "mekanism:creative_bin" => "description.mekanism.bin",
        "mekanism:basic_energy_cube"
        | "mekanism:advanced_energy_cube"
        | "mekanism:elite_energy_cube"
        | "mekanism:ultimate_energy_cube"
        | "mekanism:creative_energy_cube" => "description.mekanism.energy_cube",
        "mekanism:basic_chemical_tank"
        | "mekanism:advanced_chemical_tank"
        | "mekanism:elite_chemical_tank"
        | "mekanism:ultimate_chemical_tank"
        | "mekanism:creative_chemical_tank" => "description.mekanism.chemical_tank",
        "mekanism:basic_fluid_tank"
        | "mekanism:advanced_fluid_tank"
        | "mekanism:elite_fluid_tank"
        | "mekanism:ultimate_fluid_tank"
        | "mekanism:creative_fluid_tank" => "description.mekanism.fluid_tank",
        "mekanism:radioactive_waste_barrel" => "description.mekanism.radioactive_waste_barrel",
        "mekanism:industrial_alarm" => "description.mekanism.industrial_alarm",
        "mekanism:personal_barrel" => "description.mekanism.personal_barrel",
        "mekanism:personal_chest" => "description.mekanism.personal_chest",
        "mekanism:chargepad" => "description.mekanism.chargepad",
        "mekanism:laser" => "description.mekanism.laser",
        "mekanism:laser_amplifier" => "description.mekanism.laser_amplifier",
        "mekanism:laser_tractor_beam" => "description.mekanism.laser_tractor_beam",
        STATION => "description.mekanism.modification_station",
        "mekanism:security_desk" => "description.mekanism.security_desk",
        "mekanism:cardboard_box" => "description.mekanism.cardboard_box",
        _ => "description.mekanism.unknown",
    }
}

/// A block's own sound (`withSound(MekanismSounds.X)`): `mekanism:tile.machine.<name>`.
fn sound(name: &'static str) -> AttributeSound {
    AttributeSound {
        sound: SoundEventKey::parse(&format!("mekanism:tile.machine.{name}"))
            .expect("a valid sound id"),
    }
}

/// A machine's energy use from a config value (`withEnergyUsage(MekanismConfig.usage.X)`), with
/// the default one-tick operation.
fn energy(usage: fn() -> i32) -> AttributeEnergy {
    AttributeEnergy::new(Arc::new(move || i64::from(usage())), Arc::new(|| 1))
}

/// A block's custom shape from the shape table (`withCustomShape(BlockShapes.X)`).
fn shape(
    table: fn() -> &'static [(mod_api::Direction, mod_api::VoxelShape)],
) -> AttributeCustomShape {
    AttributeCustomShape::LazyFacing(table)
}

/// The tier attribute a family member carries (`new AttributeTier<>(tier)`).
fn tier_attribute(kind: StandaloneKind, tier: BaseTier) -> AttributeTier {
    use mekanism_api::tier::Tier;
    let object: Arc<dyn Tier + Send + Sync> = match kind {
        StandaloneKind::Bin => Arc::new(crate::tier::BinTier::by_id(tier.ordinal())),
        StandaloneKind::EnergyCube => Arc::new(crate::tier::EnergyCubeTier::by_id(tier.ordinal())),
        StandaloneKind::ChemicalTank => {
            Arc::new(crate::tier::ChemicalTankTier::by_id(tier.ordinal()))
        }
        StandaloneKind::FluidTank => Arc::new(crate::tier::FluidTankTier::by_id(tier.ordinal())),
        _ => unreachable!("only the four tiered families carry a tier attribute"),
    };
    AttributeTier::new(object)
}

/// The block a tier upgrades into (`AttributeUpgradeable`): the next tier of the same family, or
/// none for the last one (`AttributeUpgradeable`'s `upgradeBlock`).
fn upgrade_block(kind: StandaloneKind, tier: BaseTier) -> Option<String> {
    let next = BaseTier::get_tier(tier.ordinal() + 1)?;
    let family = match kind {
        StandaloneKind::Bin => "bin",
        StandaloneKind::EnergyCube => "energy_cube",
        StandaloneKind::ChemicalTank => "chemical_tank",
        StandaloneKind::FluidTank => "fluid_tank",
        _ => return None,
    };
    Some(format!("mekanism:{}_{family}", next.serialized_name()))
}

/// One block's declaration: the class's defaults, then the facts `MekanismBlockTypes` adds and
/// removes for that kind.
fn declare(id: &'static str) -> BlockType {
    let (kind, tier) = kind_of(id).expect("STANDALONE_BLOCKS names a standalone kind");
    let description = description(id);
    let mut block = match kind {
        // `createBin`: a machine without particles, security or a redstone input.
        StandaloneKind::Bin => {
            let mut block = BlockType::machine(id, description);
            block.without_default_effects();
            block.remove::<AttributeSecurity>();
            block.remove::<AttributeRedstone>();
            block
        }
        // `createEnergyCube`: a machine with an energy/item side config and no active state.
        StandaloneKind::EnergyCube => {
            let mut block = BlockType::machine(id, description);
            block.without_default_effects();
            block.remove::<AttributeStateActive>();
            block.add(AttributeStateFacing::six_way_facing());
            block.add(AttributeGui::new("mekanism:energy_cube"));
            block.add(AttributeSideConfig::create([
                transmission::ENERGY,
                transmission::ITEM,
            ]));
            block
        }
        // `createChemicalTank`: the same, over chemicals and items.
        StandaloneKind::ChemicalTank => {
            let mut block = BlockType::machine(id, description);
            block.without_default_effects();
            block.remove::<AttributeStateActive>();
            block.add(AttributeGui::new("mekanism:chemical_tank"));
            block.add(AttributeSideConfig::create([
                transmission::CHEMICAL,
                transmission::ITEM,
            ]));
            block
        }
        // `createFluidTank`: a machine without particles, facing or a redstone input.
        StandaloneKind::FluidTank => {
            let mut block = BlockType::machine(id, description);
            block.without_default_effects();
            block.remove::<AttributeStateFacing>();
            block.remove::<AttributeRedstone>();
            block.add(AttributeGui::new("mekanism:fluid_tank"));
            block
        }
        StandaloneKind::WasteBarrel => {
            let mut block = BlockType::tile(id, description);
            block.add(mekanism_blocks::attribute::constants::ACTIVE_LIGHT);
            block.add(AttributeStateFacing::horizontal_facing());
            block.add(mekanism_blocks::attribute::constants::COMPARATOR);
            block.add(AttributeCustomShape::Single(
                (*block_shapes::radioactive_waste_barrel()).clone(),
            ));
            block
        }
        StandaloneKind::IndustrialAlarm => {
            let mut block = BlockType::tile(id, description);
            block.add(sound("industrial_alarm"));
            block.add(mekanism_blocks::attribute::constants::ACTIVE_FULL_LIGHT);
            block.add(
                AttributeStateFacing::six_way_facing()
                    .with_placement(FacePlacementType::SelectedFace),
            );
            block.add(mekanism_blocks::attribute::constants::REDSTONE);
            block.add(shape(block_shapes::industrial_alarm));
            block
        }
        StandaloneKind::Chargepad => {
            let mut block = BlockType::tile(id, description);
            block.add(energy(|| {
                mekanism_config::MekanismConfig::usage()
                    .charge_pad
                    .get_or_default()
            }));
            block.add(sound("chargepad"));
            block.add(mekanism_blocks::attribute::constants::ACTIVE_LIGHT);
            block.add(AttributeStateFacing::horizontal_facing());
            block.add(shape(block_shapes::chargepad));
            block
        }
        StandaloneKind::ModificationStation => {
            let mut block = BlockType::tile(id, description);
            block.add(AttributeGui::new(STATION));
            block.add(AttributeEnergy::new(
                Arc::new(|| {
                    i64::from(
                        mekanism_config::MekanismConfig::usage()
                            .modification_station
                            .get_or_default(),
                    )
                }),
                Arc::new(|| {
                    i64::from(mekanism_standalone::modification_station::BASE_TICKS_REQUIRED)
                }),
            ));
            block.add(mekanism_blocks::attribute::constants::INVENTORY);
            block.add(mekanism_blocks::attribute::constants::REDSTONE);
            block.add(mekanism_blocks::attribute::constants::SECURITY);
            block.add(AttributeStateFacing::horizontal_facing());
            block.add(shape(block_shapes::modification_station));
            block.add(mekanism_blocks::attribute::constants::CUSTOM_SELECTION_BOX_JSON);
            block.add(AttributeHasBounding::new(StationBounds));
            block
        }
        StandaloneKind::SecurityDesk => {
            let mut block = BlockType::tile(id, description);
            block.add(mekanism_blocks::attribute::constants::INVENTORY);
            block.add(AttributeStateFacing::horizontal_facing());
            block.add(AttributeCustomResistance { resistance: -1.0 });
            block.add(mekanism_blocks::attribute::constants::SECURITY);
            block.add(shape(block_shapes::security_desk));
            block.add(mekanism_blocks::attribute::constants::CUSTOM_SELECTION_BOX_JSON);
            block.add(AttributeHasBounding::above_only());
            block.add(AttributeGui::new("mekanism:security_desk"));
            block
        }
        StandaloneKind::PersonalBarrel => {
            let mut block = BlockType::tile(id, description);
            block.add(mekanism_blocks::attribute::constants::SECURITY);
            block.add(mekanism_blocks::attribute::constants::INVENTORY);
            block.add(mekanism_blocks::attribute::constants::OPEN);
            block.add(AttributeStateFacing::six_way_facing());
            block.add(AttributeCustomResistance { resistance: -1.0 });
            block.add(AttributeGui::new(
                crate::personal::PERSONAL_STORAGE_BLOCK_MENU,
            ));
            block
        }
        StandaloneKind::PersonalChest => {
            let mut block = BlockType::tile(id, description);
            block.add(mekanism_blocks::attribute::constants::SECURITY);
            block.add(mekanism_blocks::attribute::constants::INVENTORY);
            block.add(AttributeStateFacing::horizontal_facing());
            block.add(AttributeCustomResistance { resistance: -1.0 });
            block.add(shape(block_shapes::personal_chest));
            block.add(AttributeGui::new(
                crate::personal::PERSONAL_STORAGE_BLOCK_MENU,
            ));
            block
        }
        StandaloneKind::CardboardBox => BlockType::tile(id, description),
        StandaloneKind::Laser => {
            let mut block = BlockType::tile(id, description);
            block.add(energy(|| {
                mekanism_config::MekanismConfig::usage()
                    .laser
                    .get_or_default()
            }));
            block.add(sound("laser"));
            block.add(mekanism_blocks::attribute::constants::ACTIVE);
            block.add(
                AttributeStateFacing::six_way_facing()
                    .with_placement(FacePlacementType::SelectedFace),
            );
            block.add(mekanism_blocks::attribute::constants::SECURITY);
            block.add(shape(block_shapes::laser));
            block
        }
        StandaloneKind::LaserAmplifier => {
            let mut block = BlockType::tile(id, description);
            block.add(AttributeGui::new("mekanism:laser_amplifier"));
            block.add(AttributeEnergyStorage::new(Arc::new(|| {
                mekanism_config::MekanismConfig::storage()
                    .laser_amplifier
                    .get_or_default()
            })));
            block.add(
                AttributeStateFacing::six_way_facing()
                    .with_placement(FacePlacementType::SelectedFace),
            );
            block.add(mekanism_blocks::attribute::constants::REDSTONE);
            block.add(mekanism_blocks::attribute::constants::COMPARATOR);
            block.add(mekanism_blocks::attribute::constants::SECURITY);
            block.add(shape(block_shapes::laser_amplifier));
            block
        }
        StandaloneKind::LaserTractorBeam => {
            let mut block = BlockType::tile(id, description);
            block.add(AttributeGui::new("mekanism:laser_tractor_beam"));
            block.add(AttributeEnergyStorage::new(Arc::new(|| {
                mekanism_config::MekanismConfig::storage()
                    .laser_tractor_beam
                    .get_or_default()
            })));
            block.add(mekanism_blocks::attribute::constants::XP_CONTAINMENT_ONLY);
            block.add(
                AttributeStateFacing::six_way_facing()
                    .with_placement(FacePlacementType::SelectedFace),
            );
            block.add(mekanism_blocks::attribute::constants::COMPARATOR);
            block.add(mekanism_blocks::attribute::constants::SECURITY);
            block.add(mekanism_blocks::attribute::constants::INVENTORY);
            block.add(shape(block_shapes::laser_amplifier));
            block
        }
    };
    if matches!(
        kind,
        StandaloneKind::Bin
            | StandaloneKind::EnergyCube
            | StandaloneKind::ChemicalTank
            | StandaloneKind::FluidTank
    ) {
        block.add(tier_attribute(kind, tier));
        block.add(AttributeUpgradeable {
            upgrade_block: upgrade_block(kind, tier),
        });
    }
    // `BlockType::named`: the declaration's own id, which `tile`/`machine` leave empty (the
    // constructor takes the tile type, not the block's own id). `block_type(id)` and `entry()`
    // both read it.
    block.named(id)
}

struct StationBounds;

impl mekanism_blocks::attribute::bounding::HandleBoundingBlock for StationBounds {
    fn handle(
        &self,
        host: &dyn Host,
        pos: BlockPos,
        state: BlockState,
        visit: &mut dyn FnMut(&dyn Host, BlockPos) -> bool,
    ) -> bool {
        if !visit(host, pos.offset(0, 1, 0)) {
            return false;
        }
        let Some(facing) =
            block_type(STATION).and_then(|block| block.attributes().facing(host, state))
        else {
            return false;
        };
        let [x, y, z] = mekanism_util::mekanism::get_right(facing).normal();
        let right = pos.offset(x, y, z);
        visit(host, right) && visit(host, right.offset(0, 1, 0))
    }
}

/// A tiered family's block item components (`ItemBlockBin`'s, `ItemBlockEnergyCube`'s,
/// `ItemBlockFluidTank`'s and `registerChemicalTank`'s constructors): its tier, and the mode,
/// dump and side-configuration components the block item starts with.
fn item_components(id: &str) -> Vec<(String, Option<mod_api::Tag>)> {
    let Some((kind, tier)) = kind_of(id) else {
        return Vec::new();
    };
    use mekanism_blocks::item::block as item;
    match kind {
        StandaloneKind::Bin => item::bin_components(tier),
        StandaloneKind::EnergyCube => item::energy_cube_components(tier),
        StandaloneKind::ChemicalTank => item::chemical_tank_components(tier),
        StandaloneKind::FluidTank => item::fluid_tank_components(tier),
        StandaloneKind::CardboardBox => item::cardboard_box_components(),
        _ => Vec::new(),
    }
}

/// `Hooks::blocks`' standalone half: every block of [`STANDALONE_BLOCKS`], declared over
/// [`TEMPLATE`] with the block item components its declaration implies.
pub fn register_blocks(context: &RegistrationContext, event: &mut mod_api::BlocksEvent<'_>) {
    let _ = context;
    let mut blocks = mekanism_registration::BlockRegister::new(event);
    for block in table() {
        let defaults = block.item_defaults();
        let declared = blocks.register_mek(block.entry(), TEMPLATE, &defaults, |declaration| {
            block.declare(declaration);
            if kind_of(block.id()).is_some_and(|(kind, _)| kind == StandaloneKind::CardboardBox) {
                declaration
                    .state_properties
                    .insert("storage".to_owned(), mod_api::BlockStateProperty::Boolean);
                declaration
                    .default_state
                    .insert("storage".to_owned(), "false".to_owned());
            }
            declaration.components.extend(item_components(block.id()));
        });
        if let Err(error) = declared {
            log::error!(
                "{LOG_TAG} {} block refused: {error:?}",
                block.id(),
                LOG_TAG = crate::LOG_TAG
            );
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct StandaloneGuiPart(&'static BlockType);

#[mod_api::sunrise_part]
impl mod_api::BlockPart for StandaloneGuiPart {
    fn use_without_item(
        &self,
        host: mod_api::HostSide<'_>,
        event: &mut mod_api::UseWithoutItemEvent<'_>,
    ) -> Option<mod_api::InteractionResult> {
        use mod_api::InteractionResult;
        let mod_api::HostSide::Server(host) = host else {
            return Some(InteractionResult::Success);
        };
        let player = host.player(event.click.player)?;
        if player.is_secondary_use_active(host) != Some(false) {
            return Some(InteractionResult::TryWithEmptyHand);
        }
        let level = player.level(host)?;
        let pos = event.click.pos;
        let entity = host.block_entity(level, pos)?;
        let [x, y, z] = pos;
        if self
            .0
            .attributes()
            .has::<mekanism_blocks::attribute::features::AttributeSecurity>()
            && !mekanism_security::security::block::can_access(
                host,
                player,
                level,
                BlockPos::new(x, y, z),
            )
        {
            return Some(InteractionResult::Fail);
        }
        Some(match player.open_menu(host, entity) {
            Ok(true) => InteractionResult::Consume,
            Ok(false) => InteractionResult::Pass,
            Err(error) => {
                log::error!(
                    "{} opening {} at {pos:?}: {error:?}",
                    crate::LOG_TAG,
                    self.0.id()
                );
                InteractionResult::Fail
            }
        })
    }
}

/// `Hooks::register`'s standalone half: the tile attachment, one block entity type per row with
/// its Part, and the capability provider each container-publishing kind answers with.
fn register_row(
    registrar: &mut dyn Registrar,
    key: &mod_api::AttachmentKey<StandaloneHandle>,
    personal: Option<&crate::personal::PersonalRegistration>,
    block: &'static BlockType,
) {
    let id = block.id();
    let Some((kind, tier)) = kind_of(id) else {
        log::error!(
            "{LOG_TAG} {id} has no standalone kind",
            LOG_TAG = crate::LOG_TAG
        );
        return;
    };
    if kind == StandaloneKind::Chargepad {
        // `BlockChargepad.getCollisionShape` (BlockChargepad.java:26-30): entities other than
        // projectiles collide with the base only; the declared shape stays the outline and the
        // projectile shape.
        let block_key = registrar.block_key(id);
        registrar.block_part(block_key, mekanism_blocks::shapes::ChargepadCollision);
    }
    let part =
        StandalonePart::new(kind, tier, block, key.clone()).with_on_load(apply_standalone_upgrade);
    if matches!(
        kind,
        StandaloneKind::SecurityDesk | StandaloneKind::ModificationStation
    ) {
        let placement = SecuredPlacement(part.clone());
        let item = registrar.item_key(id);
        registrar.item_part(item, placement.clone());
        let block_key = registrar.block_key(id);
        registrar.block_part(block_key, placement);
    }
    if matches!(
        kind,
        StandaloneKind::EnergyCube
            | StandaloneKind::ChemicalTank
            | StandaloneKind::FluidTank
            | StandaloneKind::SecurityDesk
            | StandaloneKind::ModificationStation
    ) {
        let block_key = registrar.block_key(id);
        registrar.block_part(block_key, StandaloneGuiPart(block));
        if let Some((slots, menu)) = match kind {
            StandaloneKind::EnergyCube => Some((2, "mekanism:energy_cube")),
            StandaloneKind::ChemicalTank => Some((2, "mekanism:chemical_tank")),
            StandaloneKind::FluidTank => Some((2, "mekanism:fluid_tank")),
            StandaloneKind::SecurityDesk => Some((2, "mekanism:security_desk")),
            _ => None,
        } {
            registrar.block_container(
                &block_key,
                mod_api::ModContainer {
                    items_path: Vec::new(),
                    slots,
                    faces: std::array::from_fn(|_| Vec::new()),
                    inputs: Vec::new(),
                    outputs: Vec::new(),
                    insert_rules: Vec::new(),
                    menu: Some(menu.to_owned()),
                },
            );
        }
    }
    match kind {
        StandaloneKind::IndustrialAlarm => {
            let block_key = registrar.block_key(id);
            registrar.block_part(
                block_key,
                mekanism_standalone::industrial_alarm::IndustrialAlarmBlockPart(part.clone()),
            );
        }
        StandaloneKind::WasteBarrel => {
            let block_key = registrar.block_key(id);
            registrar.block_part(
                block_key,
                mekanism_standalone::waste_barrel::WasteBarrelBlockPart(part.clone()),
            );
        }
        StandaloneKind::CardboardBox => {
            let box_part = mekanism_standalone::cardboard_box::CardboardBoxPart::new(part.clone())
                .with_on_unbox(on_cardboard_unbox);
            let item_key = registrar.item_key(id);
            registrar.item_part(item_key, box_part.clone());
            let block_key = registrar.block_key(id);
            registrar.block_part(block_key, box_part);
        }
        _ => {}
    }
    if kind == StandaloneKind::ModificationStation {
        register_station(registrar, block, part);
        return;
    }
    if matches!(
        kind,
        StandaloneKind::PersonalBarrel | StandaloneKind::PersonalChest
    ) {
        crate::personal::register_block(registrar, block, part, personal);
        return;
    }
    if let Some(laser_kind) = crate::laser_hits::LaserKind::from_standalone(kind) {
        crate::laser_hits::register_tile(registrar, laser_kind, block, part);
        return;
    }
    let mut builder = BlockEntityRegister::for_block(registrar, block.entry())
        .server_ticker_only()
        .part_with_state(part.clone());
    match kind {
        StandaloneKind::SecurityDesk => {
            // MekanismTileEntityTypes.java:373–378 exposes the owner alone, so even a
            // trusted guest cannot edit the owner's desk under normal protection.
            builder = builder.with_capability(
                &mekanism_api::security::BLOCK_OWNER,
                move |level, _, _, entity, offer| {
                    if let Some(Some(desk)) = part
                        .state_existing_in(level, entity, |value| {
                            value.and_then(|value| {
                                mekanism_standalone::part::lock_tile(value)
                                    .security_desk()
                                    .cloned()
                            })
                        })
                        .reported("read desk owner")
                    {
                        offer.offer(|| Box::new(desk));
                    }
                },
            );
        }
        StandaloneKind::EnergyCube => {
            let tile = part.clone();
            builder = builder.with_capability(
                &mod_api::ENERGY,
                move |level, side, state, entity, offer| {
                    let _ = (side, state);
                    let Some(value) = tile
                        .state_in(level, entity, |value| value.clone())
                        .reported("read standalone machine capability")
                    else {
                        return;
                    };
                    let handler = mekanism_standalone::part::lock_tile(&value).energy_handler();
                    if let Some(handler) = handler {
                        offer.offer(|| Box::new(handler));
                    }
                },
            );
        }
        StandaloneKind::ChemicalTank => {
            let tile = part.clone();
            builder = builder.with_capability(
                &mekanism_capabilities::CHEMICALS,
                move |level, side, state, entity, offer| {
                    let _ = (side, state);
                    let Some(value) = tile
                        .state_in(level, entity, |value| value.clone())
                        .reported("read standalone machine capability")
                    else {
                        return;
                    };
                    let handler = mekanism_standalone::part::lock_tile(&value).chemical_handler();
                    if let Some(handler) = handler {
                        offer.offer(|| Box::new(handler));
                    }
                },
            );
        }
        StandaloneKind::FluidTank => {
            let tile = part.clone();
            builder = builder.with_capability(
                &mekanism_capabilities::FLUIDS,
                move |level, side, state, entity, offer| {
                    let _ = (side, state);
                    let Some(value) = tile
                        .state_in(level, entity, |value| value.clone())
                        .reported("read standalone machine capability")
                    else {
                        return;
                    };
                    let handler = mekanism_standalone::part::lock_tile(&value).fluid_handler();
                    if let Some(handler) = handler {
                        offer.offer(|| Box::new(handler));
                    }
                },
            );
        }
        StandaloneKind::Chargepad => {
            let tile = part.clone();
            builder = builder.with_capability(
                &mod_api::ENERGY,
                move |level, side, state, entity, offer| {
                    let Some(value) = tile
                        .state_in(level, entity, |value| value.clone())
                        .reported("read chargepad energy capability")
                    else {
                        return;
                    };
                    let facing = match state.property(&level.block_states(), "facing") {
                        Ok(Some("south")) => mod_api::Direction::South,
                        Ok(Some("west")) => mod_api::Direction::West,
                        Ok(Some("east")) => mod_api::Direction::East,
                        _ => mod_api::Direction::North,
                    };
                    let handler = mekanism_standalone::part::lock_tile(&value)
                        .chargepad_energy_handler(facing, side.side);
                    if let Some(handler) = handler {
                        offer.offer(|| Box::new(handler));
                    }
                },
            );
        }
        StandaloneKind::WasteBarrel => {
            let chem_tile = part.clone();
            let cfg_tile = part.clone();
            builder = builder
                .with_capability(
                    &mekanism_capabilities::CHEMICALS,
                    move |level, side, _state, entity, offer| {
                        let Some(value) = chem_tile
                            .state_in(level, entity, |value| value.clone())
                            .reported("read waste barrel chemical capability")
                        else {
                            return;
                        };
                        let handler =
                            mekanism_standalone::part::lock_tile(&value).waste_handler(side.side);
                        if let Some(handler) = handler {
                            offer.offer(|| Box::new(handler));
                        }
                    },
                )
                .with_capability(
                    &mekanism_api::CONFIGURABLE,
                    move |_level, side, _state, _entity, offer| {
                        let cfg = mekanism_standalone::waste_barrel::WasteBarrelConfigurable::new(
                            cfg_tile.clone(),
                            side.pos,
                        );
                        offer.offer(|| Box::new(cfg));
                    },
                );
        }
        _ => {}
    }
    if let Err(error) = builder.build() {
        log::error!(
            "{LOG_TAG} {id} block entity refused: {error:?}",
            LOG_TAG = crate::LOG_TAG
        );
    }
}

fn on_cardboard_unbox(host: &mut dyn mod_api::ServerHost, player: mod_api::PlayerRef) {
    if let Err(error) = crate::criteria::unbox_cardboard_box(host, player) {
        log::warn!(
            "{} unbox_cardboard_box criterion refused: {error:?}",
            crate::LOG_TAG
        );
    }
}

fn apply_standalone_upgrade(host: &mut dyn mod_api::ServerHost, entity: mod_api::BlockEntityRef) {
    if crate::upgrade::machine::apply_pending_standalone_upgrade(host, entity) {
        log::debug!(
            "{} applied pending standalone tier upgrade to {entity:?}",
            crate::LOG_TAG
        );
    }
}

/// `Hooks::register`'s standalone half.
pub fn register(registrar: &mut dyn Registrar, _context: &RegistrationContext) {
    let key = match registrar.register_attachment_type(mod_api::AttachmentDescriptor::new(
        STANDALONE_STATE_ATTACHMENT,
        mekanism_standalone::part::no_tile,
    )) {
        Ok(key) => key,
        Err(error) => {
            log::error!(
                "{LOG_TAG} {STANDALONE_STATE_ATTACHMENT} attachment refused: {error}",
                LOG_TAG = crate::LOG_TAG
            );
            return;
        }
    };
    *STANDALONE_KEY.lock().expect("standalone key poisoned") = Some(key.clone());
    crate::upgrade::machine::install_standalone_key(key.clone());
    crate::actions::install_standalone_key(key.clone());
    let personal = crate::personal::register_common(registrar);
    for block in table() {
        register_row(registrar, &key, personal.as_ref(), block);
    }
}

static STANDALONE_KEY: Mutex<Option<AttachmentKey<StandaloneHandle>>> = Mutex::new(None);

pub(crate) fn desk_of(
    host: &dyn Host,
    entity: BlockEntityRef,
) -> Option<mekanism_standalone::security_desk::SecurityDesk> {
    let key = STANDALONE_KEY
        .lock()
        .expect("standalone key poisoned")
        .clone()?;
    mod_api::read_state(host, entity, &key, |value| {
        value.and_then(|tile| lock_tile(tile).security_desk().cloned())
    })
    .reported("read security desk")
    .flatten()
}

struct ResidentStation {
    station: Station,
    dirty: Arc<AtomicBool>,
}

fn station_data(station: &Station, [security, control, power, previous]: [i32; 4]) -> [i32; 8] {
    let [high, low] = mekanism_menus::sync::split_long(station.energy().amount_as_long());
    let progress = station.state();
    [
        security,
        control,
        power,
        previous,
        high,
        low,
        progress.operating_ticks(),
        i32::from(progress.used_energy()),
    ]
}

type StationState = Option<Arc<ResidentStation>>;

#[derive(Clone, Debug)]
struct StationPart {
    base: StandalonePart,
    key: AttachmentKey<StationState>,
}

#[mod_api::sunrise_part]
impl mod_api::BlockPart for StationPart {}

impl BlockEntityPartState for StationPart {
    type Data = StationState;
    fn state_key(&self) -> &AttachmentKey<Self::Data> {
        &self.key
    }
}

#[mod_api::sunrise_part]
impl BlockEntityPart for StationPart {
    fn block_entity_on_load(&self, event: &mut mod_api::BlockEntityOnLoadEvent<'_>) {
        self.base.block_entity_on_load(event);
        let mod_api::BlockEntitySideScope::Server(scope) = &mut event.subject else {
            return;
        };
        let Some((entity, level, pos, saved, contents)) = scope.with_view(|view| {
            let contents = (0..view.item_slots() as u32)
                .map(|index| view.item_slot(index).and_then(|s| s.to_owned()))
                .collect::<Vec<_>>();
            (
                view.handle(),
                view.level(),
                view.position(),
                view.nbt().clone(),
                contents,
            )
        }) else {
            return;
        };
        let dirty = Arc::new(AtomicBool::new(false));
        let changed = dirty.clone();
        let Some(station) = Station::new(
            self.base.block_type(),
            Some(Arc::new(move || changed.store(true, Ordering::Relaxed))),
        )
        .reported("create modification station") else {
            return;
        };
        station.load_progress(&saved);
        mekanism_components::read_single_from_nbt(
            &saved,
            mekanism_api::serialization_constants::ENERGY_CONTAINER,
            Some(station.energy()),
            |e, t| e.deserialize_tag(t),
        );
        let Some(Some(tile)) = self
            .base
            .state_existing(scope.host(), entity, |tile| tile.cloned())
            .reported("restore station tile")
        else {
            return;
        };
        let powered = level.has_neighbor_signal(scope.host(), pos);
        let tile = lock_tile(&tile);
        if tile.owner().is_none() {
            return;
        }
        let (_, base) = tile.station_redstone(powered);
        drop(tile);
        // Opening the menu checks the data width even before the first server tick.
        scope.with_view(|mut view| view.set_data_slots(&station_data(&station, base)));
        dirty.store(false, Ordering::Relaxed);
        if station.bind(entity, &contents)
            && self
                .edit_state(scope.host(), entity, |_, _, value| {
                    *value = Some(Arc::new(ResidentStation { station, dirty }));
                })
                .reported("install modification station")
                .is_none()
        {
            crate::content::storage::remove_machine(entity);
        }
    }

    fn block_entity_tick(&self, event: &mut mod_api::BlockEntityTickEvent<'_>) {
        let Some((entity, level, pos)) = event
            .subject
            .with_view(|view| (view.handle(), view.level(), view.position()))
        else {
            return;
        };
        let host = event.subject.host();
        let Some(Some(resident)) = self
            .state_existing(host, entity, |state| state.cloned().flatten())
            .reported("read station resident")
        else {
            return;
        };
        let Some(tile) = self.base.value(host, entity) else {
            return;
        };
        let powered = level.has_neighbor_signal(host, pos);
        let (enabled, base) = lock_tile(&tile).station_redstone(powered);
        let station = &resident.station;
        let progress_changed = station.tick(host, enabled);
        if (resident.dirty.swap(false, Ordering::Relaxed) || progress_changed)
            && let Err(error) = entity.set_changed(host)
        {
            resident.dirty.store(true, Ordering::Relaxed);
            log::error!("mekanism: mark modification station changed: {error:?}");
        }
        event
            .subject
            .with_view(|mut view| view.set_data_slots(&station_data(station, base)));
        self.base.block_entity_tick(event);
    }

    fn block_entity_save_additional(
        &self,
        host: &dyn mod_api::LevelHost,
        event: &mut mod_api::BlockEntitySaveAdditionalEvent<'_>,
    ) {
        self.base.block_entity_save_additional(host, event);
        if host.block_entity(event.pos) != Some(event.entity) {
            return;
        }
        if let Err(error) = self.state_existing_in(host, event.entity, |state| {
            if let Some(resident) = state.and_then(Option::as_ref) {
                resident.station.state().write(event.tag);
                let key = mekanism_api::serialization_constants::ENERGY_CONTAINER;
                event.tag.remove(&key.into());
                mekanism_components::save_single_to_nbt(
                    event.tag,
                    key,
                    Some(resident.station.energy()),
                    |e, t| e.serialize_tag(t),
                );
            }
        }) {
            log::error!("mekanism: saving modification station: {error:?}");
        }
    }

    fn set_removed(
        &self,
        _: &mut dyn mod_api::LevelRandomHost,
        event: &mut mod_api::SetRemovedEvent,
    ) {
        crate::content::storage::remove_machine(event.block_entity);
    }

    fn on_chunk_unloaded(
        &self,
        _: mod_api::HostSide<'_>,
        event: &mut mod_api::OnChunkUnloadedEvent<'_>,
    ) {
        crate::content::storage::remove_machine(event.block_entity);
    }
}

#[derive(Clone)]
struct StationKeys {
    resident: AttachmentKey<StationState>,
    opening: AttachmentKey<Option<StationOpening>>,
}

static STATION_KEYS: Mutex<Option<StationKeys>> = Mutex::new(None);

fn register_station(
    registrar: &mut dyn Registrar,
    block: &'static BlockType,
    base: StandalonePart,
) {
    let keys = StationKeys {
        resident: registrar
            .register_attachment_type(mod_api::AttachmentDescriptor::new(
                "mekanism:modification_station",
                || None,
            ))
            .expect("station attachment"),
        opening: registrar
            .register_attachment_type(mod_api::AttachmentDescriptor::new(
                "mekanism:open_station",
                || None,
            ))
            .expect("open station attachment"),
    };
    crate::station::declare_container(registrar);
    let part = StationPart {
        base: base.clone(),
        key: keys.resident.clone(),
    };
    let owner = base.clone();
    let energy = part.clone();
    let result = BlockEntityRegister::for_block(registrar, block.entry())
        .server_ticker_only()
        .part_with_state(part)
        .with_capability(
            &mekanism_api::security::BLOCK_OWNER,
            move |level, _, _, entity, offer| {
                if let Some(Some(owner)) = owner
                    .state_existing_in(level, entity, |tile| {
                        tile.and_then(|tile| lock_tile(tile).owner().cloned())
                    })
                    .reported("read station security")
                {
                    offer.offer(|| Box::new(owner));
                }
            },
        )
        .with_capability(
            &mekanism_api::security::BLOCK_SECURITY,
            move |level, _, _, entity, offer| {
                if let Some(Some(owner)) = base
                    .state_existing_in(level, entity, |tile| {
                        tile.and_then(|tile| lock_tile(tile).owner().cloned())
                    })
                    .reported("read station security")
                {
                    offer.offer(|| Box::new(owner));
                }
            },
        )
        .with_capability(
            &mod_api::ENERGY,
            move |level, side, state, entity, offer| {
                let Some(facing) = block.attributes().facing_in(level, state) else {
                    return;
                };
                if side.side.is_some_and(|side| side != facing.opposite()) {
                    return;
                }
                if let Some(Some(resident)) = energy
                    .state_existing_in(level, entity, |state| state.cloned().flatten())
                    .reported("read station energy capability")
                {
                    offer.offer(|| {
                        let buffer: Arc<dyn EnergyContainer> = resident.station.energy().clone();
                        let holder =
                            mekanism_capabilities::holder::single::BasicSingleHolder::with_sides(
                                buffer,
                                Arc::new(move || facing),
                                &[mekanism_api::RelativeSide::Back],
                            );
                        Box::new(mekanism_capabilities::proxy::ProxyEnergyHandler::new(
                            side.side,
                            Arc::new(holder),
                        ))
                    });
                }
            },
        )
        .build();
    if let Err(error) = result {
        log::error!(
            "{} {} block entity refused: {error:?}",
            crate::LOG_TAG,
            STATION
        );
        return;
    }
    *STATION_KEYS.lock().expect("station keys poisoned") = Some(keys);
}

#[derive(Clone, Copy)]
struct StationOpening {
    entity: BlockEntityRef,
    level: mod_api::LevelRef,
    pos: BlockPos,
}

impl StationOpening {
    fn matches(self, host: &dyn Host, player: mod_api::PlayerRef, target: BlockEntityRef) -> bool {
        self.entity == target
            && player.level(host) == Some(self.level)
            && host.block_entity(self.level, [self.pos.x, self.pos.y, self.pos.z]) == Some(target)
    }
}

impl StationKeys {
    fn resident(&self, host: &dyn Host, entity: BlockEntityRef) -> Option<Arc<ResidentStation>> {
        mod_api::read_state(host, entity, &self.resident, |value| {
            value.cloned().flatten()
        })
        .reported("read modification station")
        .flatten()
    }

    fn bind_opening(
        &self,
        host: &mut dyn ServerHost,
        menu: mod_api::MenuRef,
        event: &mod_api::PlayerContainerOpenEvent<'_>,
    ) -> Option<()> {
        let level = host.level(event.dimension)?;
        let [x, y, z] = event.pos?;
        let pos = BlockPos::new(x, y, z);
        let entity = host.block_entity(level, [x, y, z])?;
        self.resident(host, entity)?;
        let player = host.player(event.player)?;
        if !mekanism_security::security::block::can_access(host, player, level, pos) {
            return None;
        }
        self.opening
            .set(
                host,
                menu.holder(),
                Some(StationOpening { entity, level, pos }),
            )
            .reported("bind modification station menu")
    }
}

/// Bind the player's opening to the station generation that supplied its slots.
pub(crate) fn bind_station_menu(
    host: &mut dyn ServerHost,
    menu: mod_api::MenuRef,
    event: &mod_api::PlayerContainerOpenEvent<'_>,
) -> bool {
    if event.menu_type != STATION {
        return true;
    }
    let keys = STATION_KEYS.lock().expect("station keys poisoned").clone();
    if keys
        .and_then(|keys| keys.bind_opening(host, menu, event))
        .is_none()
    {
        menu.close_container(host);
        return false;
    }
    true
}

pub fn remove_module(
    host: &mut dyn ServerHost,
    player: mod_api::PlayerRef,
    entity: BlockEntityRef,
    module: &mod_api::Identifier,
    all: bool,
) {
    let Some(keys) = STATION_KEYS.lock().expect("station keys poisoned").clone() else {
        return;
    };
    let Some(menu) = player.container_menu(host) else {
        return;
    };
    let Some(Some(opened)) = keys
        .opening
        .read(host, menu.holder(), |value| value.copied().flatten())
        .reported("read station opening")
    else {
        return;
    };
    if !opened.matches(host, player, entity) {
        return;
    }
    let Some(resident) = keys.resident(host, entity) else {
        return;
    };
    if mekanism_security::security::block::can_access(host, player, opened.level, opened.pos) {
        resident.station.remove_module(host, player, module, all);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_standalone::part::StandaloneTile;

    /// `MekanismBlocks` declares the standalone blocks, and each one's block entity type is the
    /// block's own id (`IHasTileEntity`'s one-type-per-block rule).
    #[test]
    fn the_table_names_java_standalone_blocks() {
        assert!(STANDALONE_BLOCKS.contains(&STATION));
        for id in STANDALONE_BLOCKS {
            let block = block_type(id).unwrap_or_else(|| panic!("{id} is not declared"));
            assert_eq!(block.tile_type(), Some(id), "{id}");
            assert!(kind_of(id).is_some(), "{id} has no standalone kind");
        }
        // Five tiers of each tiered family: `MekanismBlockTypes`' `createBin` and friends.
        for family in ["bin", "energy_cube", "chemical_tank", "fluid_tank"] {
            let suffix = format!("_{family}");
            let count = STANDALONE_BLOCKS
                .iter()
                .filter(|id| id.ends_with(&suffix))
                .count();
            assert_eq!(count, 5, "{family} has five tiers");
        }
    }

    #[test]
    fn a_station_opening_rejects_other_unloaded_and_replaced_tiles() {
        use mod_api::{
            prelude::{BlockEntitiesHost, PlayersHost},
            testing::FakeHost,
        };

        let mut host = FakeHost::new();
        host.join(7, 1);
        let player = host.player(7).unwrap();
        let level = player.level(&host).unwrap();
        let pos = [3, 64, -7];
        let other = [4, 64, -7];
        host.level.block_entity(pos);
        host.level.block_entity(other);
        let original = host.block_entity(level, pos).unwrap();
        let opening = StationOpening {
            entity: original,
            pos: BlockPos::new(3, 64, -7),
            level,
        };
        assert!(opening.matches(&host, player, original));
        assert!(!opening.matches(&host, player, host.block_entity(level, other).unwrap()));
        host.level.remove_block_entity(pos);
        assert!(!opening.matches(&host, player, original));
        host.level.block_entity(pos);
        let replacement = host.block_entity(level, pos).unwrap();
        assert!(!opening.matches(&host, player, replacement));
        assert!(!opening.matches(&host, player, original));
    }

    /// The tiered rows' block items carry the components their Java constructors set
    /// (`ItemBlockBin`'s tier and empty lock, `ItemBlockEnergyCube`'s tier and side config,
    /// `ItemBlockFluidTank`'s tier, bucket mode and edit mode, `registerChemicalTank`'s tier, both
    /// dump modes and side config). Without them a tank item offers no fluid container to the
    /// cauldron interaction or the gauge dropper.
    #[test]
    fn the_tiered_items_carry_their_familys_components() {
        let components = |id: &str| -> Vec<String> {
            item_components(id).into_iter().map(|(id, _)| id).collect()
        };
        assert_eq!(
            components("mekanism:basic_bin"),
            ["mekanism:tier/bin", "mekanism:lock"]
        );
        assert_eq!(
            components("mekanism:elite_energy_cube"),
            [
                "mekanism:tier/energy_cube",
                "mekanism:ejector",
                "mekanism:side_config"
            ]
        );
        assert_eq!(
            components("mekanism:ultimate_fluid_tank"),
            [
                "mekanism:tier/fluid_tank",
                "mekanism:bucket_mode",
                "mekanism:edit_mode"
            ]
        );
        assert_eq!(
            components("mekanism:creative_chemical_tank"),
            [
                "mekanism:tier/chemical_tank",
                "mekanism:dump_mode",
                "mekanism:secondary_dump_mode",
                "mekanism:ejector",
                "mekanism:side_config"
            ]
        );
        // The untiered rows take none, and the tier component names the row's own tier.
        assert!(components("mekanism:chargepad").is_empty());
        let tier = item_components("mekanism:advanced_fluid_tank")
            .into_iter()
            .find(|(id, _)| id == "mekanism:tier/fluid_tank")
            .and_then(|(_, value)| value);
        assert_eq!(
            tier,
            Some(mod_api::Tag::String("advanced".into())),
            "the tier's serialized name"
        );
    }

    /// Each tiered row carries its tier and upgrades into the next one; the creative tier has no
    /// upgrade, as `createBin(tier, tile, upgradeBlock)` passes `null` for it.
    #[test]
    fn a_tiered_row_carries_its_tier_and_the_next_ones_id() {
        let basic = block_type("mekanism:basic_energy_cube").expect("declared");
        assert_eq!(
            basic
                .get::<AttributeTier>()
                .expect("a tiered block")
                .base_tier(),
            BaseTier::Basic
        );
        assert_eq!(
            basic
                .get::<AttributeUpgradeable>()
                .expect("a basic cube upgrades")
                .upgrade_block
                .as_deref(),
            Some("mekanism:advanced_energy_cube")
        );
        assert_eq!(
            block_type("mekanism:creative_energy_cube")
                .expect("declared")
                .get::<AttributeUpgradeable>()
                .expect("the attribute is present")
                .upgrade_block,
            None,
            "the creative tier is the last one"
        );
    }

    /// Every row builds a tile of its own kind, with the container its family owns.
    #[test]
    fn every_row_builds_its_tiles_value() {
        for id in STANDALONE_BLOCKS {
            let block = block_type(id).expect("declared");
            let (kind, tier) = kind_of(id).expect("a standalone kind");
            let tile = StandaloneTile::isolated(kind, tier, block);
            assert_eq!(tile.kind(), kind, "{id}");
            assert_eq!(tile.tier(), tier, "{id}");
            match kind {
                StandaloneKind::Bin => assert!(tile.bin().is_some(), "{id}"),
                StandaloneKind::EnergyCube => assert!(tile.energy().is_some(), "{id}"),
                StandaloneKind::ChemicalTank => assert!(tile.chemical().is_some(), "{id}"),
                StandaloneKind::FluidTank => assert!(tile.fluid().is_some(), "{id}"),
                StandaloneKind::WasteBarrel => assert!(tile.waste().is_some(), "{id}"),
                _ => {}
            }
        }
    }
}
