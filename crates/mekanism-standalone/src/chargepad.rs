// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The chargepad (`TileEntityChargepad`): a pressure plate that spends its buffer charging
//! whatever stands on it.
//!
//! Java's tick (`TileEntityChargepad.java:58-92`), once the base has run:
//!
//! 1. If the buffer is empty, nothing happens at all (`!energyContainer.isEmpty()`).
//! 2. Every living entity whose box overlaps `[x, x+1] × [y, y+0.4] × [z, z+1]` and that is not a
//!    spectator and is a player or a robit is a target. The 0.4 is deliberate: it catches an entity
//!    standing on the pad's back pane.
//! 3. Each target gets up to `energyPerTick` energy — **per target**, not shared. A player is
//!    charged through their `ENTITY_ITEMS` inventory slots via scoped `ItemPlace`s (main, armour,
//!    offhand), stopping after the first item that accepts energy; one item per player per tick.
//!    A robit is charged through its `ENTITY_ENERGY` capability.
//! 4. If anything took energy the transaction commits and the pad is active; if the buffer runs
//!    out the loop stops early.
//!
//! The pad plays the stone pressure plate click on a change, at pitch 0.8 when it turns on and
//! 0.7 when it turns off (`TileEntityChargepad.java:114-130`).

use std::ops::ControlFlow;
use std::sync::Arc;

use mekanism_api::energy::EnergyContainer;
use mekanism_api::preconditions::PreconditionError;
use mekanism_api::{AutomationType, RelativeSide};
use mekanism_capabilities::energy::{
    EnergyAttribute, MachineEnergyAttribute, MachineEnergyContainer, MachineEnergyTile,
    UpgradeAwareTile,
};
use mekanism_capabilities::holder::single::{BasicSingleHolder, SingleContainerHolder};
use mekanism_capabilities::proxy::{AutomatedEnergyHandler, ProxyEnergyHandler};
use mekanism_config::MekanismConfig;
use mod_api::{
    Direction, ENTITY_ENERGY, ENTITY_ITEMS, EnergyHandler, EntityRef, HostTransaction, ItemPlace,
    LevelReadError, LevelRef, Overanswered, PlayerRef, ServerHost, SoundSource, Tag,
    TransactionContext, TransactionError,
};

/// The height of the charge box above the pad's base (`AABB`'s `y + 0.4`).
pub const CHARGE_BOX_HEIGHT: f64 = 0.4;

/// Pitch of the click when the pad becomes active (`0.8F`, `TileEntityChargepad.java:123`).
pub const SOUND_PITCH_ON: f32 = 0.8;
/// Pitch of the click when the pad goes inactive (`0.7F`, `TileEntityChargepad.java:126`).
pub const SOUND_PITCH_OFF: f32 = 0.7;
/// Volume of the chargepad activation click (`0.3F`, `TileEntityChargepad.java:128`).
pub const SOUND_VOLUME: f32 = 0.3;
/// Vanilla sound event played when the pad becomes active (`SoundEvents.STONE_PRESSURE_PLATE_CLICK_ON`).
pub const SOUND_CLICK_ON: &str = "minecraft:block.stone_pressure_plate.click_on";
/// Vanilla sound event played when the pad becomes inactive (`SoundEvents.STONE_PRESSURE_PLATE_CLICK_OFF`).
pub const SOUND_CLICK_OFF: &str = "minecraft:block.stone_pressure_plate.click_off";

/// Entity type id of Mekanism's Robit (`MekanismEntityTypes.ROBIT`).
pub const ROBIT_ENTITY_ID: &str = "mekanism:robit";

/// Number of main player inventory slots (`0..36`, matching Sunrise's `PlayerItems` / `Inventory`).
const PLAYER_MAIN_SLOTS: usize = 36;
/// Exclusive upper bound of player armour slots (`36..40` → `100..=103`).
const PLAYER_ARMOUR_END: usize = 40;
/// Player offhand index in `ENTITY_ITEMS` (`40` → `-106`).
const PLAYER_OFF_HAND_INDEX: usize = 40;

/// Relative sides on which the chargepad accepts external energy
/// (`TileEntityChargepad.java:54`: `Set.of(RelativeSide.BACK, RelativeSide.BOTTOM)`).
pub const INPUT_SIDES: [RelativeSide; 2] = [RelativeSide::Back, RelativeSide::Bottom];

/// What an entity on the pad is, as far as the pad's predicate cares
/// (`entity instanceof Player || entity instanceof EntityRobit`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadEntity {
    /// A player: charged through their inventory (`ENTITY_ITEMS`).
    Player,
    /// A robit: charged through its energy handler (`ENTITY_ENERGY`).
    Robit,
    /// Anything else: never charged.
    Other,
}

/// Whether `entity` is a target of the pad (`CHARGE_PREDICATE`, `TileEntityChargepad.java:40`).
pub const fn can_charge(entity: PadEntity, is_spectator: bool) -> bool {
    !is_spectator && matches!(entity, PadEntity::Player | PadEntity::Robit)
}

/// The pad's charge box in the level, as `[min_x, min_y, min_z, max_x, max_y, max_z]`.
pub fn charge_box(pos: [i32; 3]) -> [f64; 6] {
    let [x, y, z] = [f64::from(pos[0]), f64::from(pos[1]), f64::from(pos[2])];
    [x, y, z, x + 1.0, y + CHARGE_BOX_HEIGHT, z + 1.0]
}

/// What a target's charge attempt did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChargeOutcome {
    /// The target took energy.
    Charged,
    /// The target could not take any (no item that accepts energy, a full buffer, no capability).
    #[default]
    Refused,
}

/// The pad's per-tick plan (`onUpdateServer`'s loop).
///
/// Java's loop takes the container's stored energy and its per-tick usage, and gives each target
/// `energyPerTick` while the buffer lasts; the moment the buffer empties the remaining targets
/// are skipped. That is a state machine over the target list, so it is one here: [`Self::next_target`]
/// answers the budget for the next target, and [`Self::spent`] takes what it used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChargeBudget {
    remaining: i64,
    per_target: i64,
}

impl ChargeBudget {
    /// A budget of `stored` energy, `energy_per_tick` a target (`energyContainer.getEnergyPerTick`).
    pub fn new(stored: i64, energy_per_tick: i32) -> Self {
        Self {
            remaining: stored,
            per_target: i64::from(energy_per_tick),
        }
    }

    /// The pad's stored energy and per-tick usage, the usage from `usage.chargepad` (the 1,024
    /// J/tick a `MachineEnergyContainer` built over the tile reports).
    pub fn from_config(stored: i64) -> Self {
        Self::new(
            stored,
            MekanismConfig::usage().charge_pad.get_or_default().max(0),
        )
    }

    /// The energy the next target may take: `energyPerTick`, or whatever is left when that is
    /// less. `None` when the buffer is empty, which stops the loop (Java's `break`).
    pub fn next_target(&self) -> Option<i64> {
        if self.remaining <= 0 {
            return None;
        }
        Some(self.per_target.min(self.remaining))
    }

    /// Records that a target took `amount`.
    pub fn spent(&mut self, amount: i64) {
        self.remaining = (self.remaining - amount).max(0);
    }

    /// Energy still in the buffer.
    pub const fn remaining(&self) -> i64 {
        self.remaining
    }
}

/// The sound a change of state plays (`setActive`): the click with its pitch, or nothing when the
/// state did not change.
pub fn activation_sound(was_active: bool, active: bool) -> Option<f32> {
    if was_active == active {
        None
    } else if active {
        Some(SOUND_PITCH_ON)
    } else {
        Some(SOUND_PITCH_OFF)
    }
}

/// Plays the stone pressure-plate click when the pad's active state transitions
/// (`TileEntityChargepad.setActive`, `TileEntityChargepad.java:114-129`).
pub fn play_activation_sound(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    was_active: bool,
    active: bool,
) -> bool {
    let Some(pitch) = activation_sound(was_active, active) else {
        return false;
    };
    let sound = if active {
        SOUND_CLICK_ON
    } else {
        SOUND_CLICK_OFF
    };
    let at = [
        f64::from(pos[0]) + 0.5,
        f64::from(pos[1]) + 0.1,
        f64::from(pos[2]) + 0.5,
    ];
    level.play_sound(
        host,
        sound,
        at,
        SoundSource::Blocks,
        SOUND_VOLUME,
        pitch,
        None,
    )
}

/// `MachineEnergyTile` adapter for [`TileEntityChargepad`] backed by `MekanismConfig.usage.chargePad`
/// (`MekanismBlockTypes.CHARGEPAD`, default 1,024 J/tick usage, 4,096 J buffer).
pub struct ChargepadEnergyTile {
    attribute: EnergyAttribute,
}

impl ChargepadEnergyTile {
    /// Builds the chargepad energy tile backed by live `MekanismConfig::usage().charge_pad`.
    pub fn new() -> Self {
        Self {
            attribute: EnergyAttribute::new(
                || MekanismConfig::usage().charge_pad.get_or_default().max(0),
                || 1,
            ),
        }
    }

    /// Builds a chargepad energy tile with a fixed per-tick usage (for deterministic tests).
    pub fn with_usage(usage_per_tick: i32) -> Self {
        Self {
            attribute: EnergyAttribute::constant(usage_per_tick.max(0), 1),
        }
    }
}

impl Default for ChargepadEnergyTile {
    fn default() -> Self {
        Self::new()
    }
}

impl UpgradeAwareTile for ChargepadEnergyTile {
    fn supports_upgrade(&self, _upgrade_id: &str) -> bool {
        false
    }

    fn installed_upgrades(&self, _upgrade_id: &str) -> u32 {
        0
    }
}

impl MachineEnergyTile for ChargepadEnergyTile {
    fn energy_attribute(&self) -> &dyn MachineEnergyAttribute {
        &self.attribute
    }
}

/// The chargepad's input energy container (`MachineEnergyContainer.input(this, listener)`,
/// `TileEntityChargepad.java:53`).
pub type ChargepadEnergyContainer = MachineEnergyContainer<ChargepadEnergyTile>;

/// Constructs a chargepad's live `MachineEnergyContainer` (`TileEntityChargepad.java:53`).
pub fn create_energy_container() -> Result<ChargepadEnergyContainer, PreconditionError> {
    MachineEnergyContainer::input(Arc::new(ChargepadEnergyTile::new()), None)
}

/// Builds the sided `ENERGY` capability handler for a chargepad facing `facing` queried on `side`
/// (`TileEntityChargepad.java:54`: `BasicSingleHolder<>(energyContainer, facingSupplier, Set.of(BACK, BOTTOM))`).
///
/// Returns `None` when `side` is a disallowed face (front, top, left, right); an unsided (`None`)
/// query yields a read-only proxy matching Mekanism's `ProxyEnergyHandler`.
pub fn energy_handler(
    container: Arc<ChargepadEnergyContainer>,
    facing: Direction,
    side: Option<Direction>,
) -> Option<ProxyEnergyHandler> {
    let container_dyn: Arc<dyn EnergyContainer> = container;
    let holder: Arc<dyn SingleContainerHolder<Arc<dyn EnergyContainer>>> = Arc::new(
        BasicSingleHolder::with_sides(container_dyn, Arc::new(move || facing), &INPUT_SIDES),
    );
    holder.container(side)?;
    Some(ProxyEnergyHandler::new(side, holder))
}

/// An eligible entity standing in the chargepad's box (`CHARGE_PREDICATE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChargeTarget {
    /// A non-spectator player (`entity instanceof Player && !entity.isSpectator()`).
    Player {
        entity: EntityRef,
        player: PlayerRef,
    },
    /// A living Robit (`entity instanceof EntityRobit && !entity.isSpectator()`).
    Robit { entity: EntityRef },
}

/// Error returned when a chargepad server tick fails at an engine or transaction boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChargepadTickError {
    /// `LevelRef::visit_entities_in` refused the box query.
    EntityQuery(LevelReadError),
    /// An energy transfer transaction failed (e.g. an overanswering handler or invalid context).
    Transfer(TransactionError<Overanswered>),
}

/// Error returned when loading a chargepad's saved energy component fails validation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChargepadLoadError {
    /// The `mekanism:energy` component tag was not a `Tag::Long`.
    InvalidTagType,
    /// The stored energy value was negative.
    NegativeEnergy(i64),
    /// The container rejected the value.
    ContainerRefused,
}

/// Encodes the chargepad's stored energy for `components.mekanism:energy` (`None` when empty).
pub fn energy_component(container: &dyn EnergyContainer) -> Option<Tag> {
    let stored = container.amount_as_long();
    (stored != 0).then(|| Tag::Long(stored))
}

/// Validates and loads `mekanism:energy` into `container`, leaving prior stored energy untouched
/// on any rejected tag.
pub fn try_read_energy(
    container: &dyn EnergyContainer,
    tag: &Tag,
) -> Result<(), ChargepadLoadError> {
    let Tag::Long(stored) = tag else {
        return Err(ChargepadLoadError::InvalidTagType);
    };
    if *stored < 0 {
        return Err(ChargepadLoadError::NegativeEnergy(*stored));
    }
    let capacity = container.capacity_as_long();
    container
        .set_energy((*stored).clamp(0, capacity), None)
        .map_err(|_| ChargepadLoadError::ContainerRefused)
}

/// Maps an `ENTITY_ITEMS` slot index of `player` to its scoped [`ItemPlace`]
/// (`PlayerItems::slot`: `0..36` main/hotbar, `36..40` armour `100..=103`, `40` offhand `-106`;
/// any extra mod-provided slots fall back to [`ItemPlace::EntitySlot`]).
pub fn player_item_place(entity: EntityRef, player_uuid: u128, index: usize) -> ItemPlace {
    let slot = match index {
        0..PLAYER_MAIN_SLOTS => index as i32,
        PLAYER_MAIN_SLOTS..PLAYER_ARMOUR_END => 100 + (index - PLAYER_MAIN_SLOTS) as i32,
        PLAYER_OFF_HAND_INDEX => -106,
        _ => {
            return ItemPlace::EntitySlot {
                entity: entity.id().get(),
                slot: index,
            };
        }
    };
    ItemPlace::PlayerSlot {
        player: player_uuid,
        slot,
    }
}

/// Collects every eligible entity whose bounding box intersects `charge_box(pos)`
/// (`TileEntityChargepad.java:63-64`). Sunrise exposes no combined visit order, so visit
/// players first and preserve level order within each group.
pub fn collect_charge_targets(
    host: &dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
) -> Result<Vec<ChargeTarget>, LevelReadError> {
    let [min_x, min_y, min_z, max_x, max_y, max_z] = charge_box(pos);
    let min = [min_x, min_y, min_z];
    let max = [max_x, max_y, max_z];
    let mut targets = Vec::new();
    // The spatial entity query excludes player bodies.
    let _ = level.visit_online_players(host, &mut |player| {
        let Some(body) = player.body(host) else {
            return ControlFlow::Continue(());
        };
        let entity = body.entity();
        if let Some([low, high]) = entity.bounding_box(host)
            && (0..3).all(|axis| low[axis] < max[axis] && high[axis] > min[axis])
            && entity.is_alive(host) != Some(false)
            && can_charge(
                PadEntity::Player,
                player.is_spectator(host).unwrap_or(false),
            )
        {
            targets.push(ChargeTarget::Player { entity, player });
        }
        ControlFlow::Continue(())
    })?;
    let _ = level.visit_entities_in(host, min, max, &mut |entity| {
        if entity.is_alive(host) != Some(false)
            && entity
                .kind(host)
                .and_then(|kind| kind.id(host))
                .is_some_and(|name| name.as_str() == ROBIT_ENTITY_ID)
            && can_charge(PadEntity::Robit, false)
        {
            targets.push(ChargeTarget::Robit { entity });
        }
        ControlFlow::Continue(())
    })?;
    Ok(targets)
}

/// Charges at most one energy-capable item in `player`'s `ENTITY_ITEMS` inventory
/// (`TileEntityChargepad.chargeHandler`, `TileEntityChargepad.java:94-107`).
fn charge_player_inventory(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    charge_from: &dyn EnergyHandler,
    entity: EntityRef,
    player: PlayerRef,
    energy_to_give: u32,
) -> Result<bool, TransactionError<Overanswered>> {
    let Some(item_handler) = entity.capability(host, &ENTITY_ITEMS, ()) else {
        return Ok(false);
    };
    let slots = item_handler.size(host);
    drop(item_handler);
    let uuid = player.uuid();
    for slot in 0..slots {
        let place = player_item_place(entity, uuid, slot);
        // Non-strict place allows stacked items to move to an empty slot when charged
        // (`TileEntityChargepad.java:98-99`).
        let inserted = mekanism_util::energy::charge_item_place(
            host,
            tx,
            charge_from,
            &place,
            energy_to_give,
        )?;
        if inserted > 0 {
            // Only allow charging one item per player each check of the chargepad
            // (`TileEntityChargepad.java:101-102`).
            return Ok(true);
        }
    }
    Ok(false)
}

/// Charges an entity exposing `ENTITY_ENERGY` (Robit, `TileEntityChargepad.provideEnergy`,
/// `TileEntityChargepad.java:109-111`).
fn charge_entity_energy(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    charge_from: &dyn EnergyHandler,
    entity: EntityRef,
    energy_to_give: u32,
) -> Result<bool, TransactionError<Overanswered>> {
    let Some(energy_handler) = entity.capability(host, &ENTITY_ENERGY, None) else {
        return Ok(false);
    };
    let inserted =
        mekanism_util::energy::charge(host, tx, charge_from, &energy_handler, energy_to_give)?;
    Ok(inserted > 0)
}

/// Internal abort discriminant for [`tick_chargepad`]: distinguishes a clean no-op abort (nothing
/// took energy) from a real transfer failure.
enum ChargeTxAbort {
    NoCharge,
    Transfer(TransactionError<Overanswered>),
}

/// Runs `TileEntityChargepad.onUpdateServer` (`TileEntityChargepad.java:58-91`) against the live
/// level, returning whether the pad charged at least one entity this tick (`active`).
pub fn tick_chargepad(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    container: &ChargepadEnergyContainer,
) -> Result<bool, ChargepadTickError> {
    if container.is_empty() {
        return Ok(false);
    }
    let targets =
        collect_charge_targets(host, level, pos).map_err(ChargepadTickError::EntityQuery)?;
    if targets.is_empty() {
        return Ok(false);
    }
    let energy_to_give = container.energy_per_tick().max(0) as u32;
    if energy_to_give == 0 {
        return Ok(false);
    }
    let internal_handler =
        AutomatedEnergyHandler::wrap(container.clone(), AutomationType::Internal);
    match host.transaction(|host, tx| {
        let mut active = false;
        for &target in &targets {
            if container.is_empty() {
                // Stop checking remaining entities once the buffer empties
                // (`TileEntityChargepad.java:70-72`).
                break;
            }
            match target {
                ChargeTarget::Player { entity, player } => {
                    let charged = charge_player_inventory(
                        host,
                        tx,
                        &internal_handler,
                        entity,
                        player,
                        energy_to_give,
                    )
                    .map_err(ChargeTxAbort::Transfer)?;
                    if charged {
                        active = true;
                    }
                    // GAP(B12: Curios): `TileEntityChargepad.java:76` falls back to
                    // `Mekanism.hooks.getCuriosInventory(entity)` when nothing in the player's
                    // inventory took energy. Curios is a third-party optional mod (B12) with no
                    // Sunrise counterpart yet.
                }
                ChargeTarget::Robit { entity } => {
                    let charged =
                        charge_entity_energy(host, tx, &internal_handler, entity, energy_to_give)
                            .map_err(ChargeTxAbort::Transfer)?;
                    if charged {
                        active = true;
                    }
                }
            }
        }
        if active {
            Ok(true)
        } else {
            Err(ChargeTxAbort::NoCharge)
        }
    }) {
        Ok(active) => Ok(active),
        Err(TransactionError::Aborted(ChargeTxAbort::NoCharge)) => Ok(false),
        Err(TransactionError::Aborted(ChargeTxAbort::Transfer(err))) => {
            Err(ChargepadTickError::Transfer(err))
        }
        Err(TransactionError::InvalidContext) => Err(ChargepadTickError::Transfer(
            TransactionError::InvalidContext,
        )),
        Err(TransactionError::Unavailable) => {
            Err(ChargepadTickError::Transfer(TransactionError::Unavailable))
        }
        Err(TransactionError::CommitRefused) => Err(ChargepadTickError::Transfer(
            TransactionError::CommitRefused,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    use mekanism_capabilities::energy::BasicEnergyContainer;
    use mod_api::__private::game::BackendMutRefOf;
    use mod_api::prelude::{EntitiesHost, ItemsHost, LevelEntitiesBackend, PlayersHost};
    use mod_api::testing::{FakeHost, FakeJournal};
    use mod_api::{
        Backend, BackendMut, BackendMutRef, BackendRef, Component, EntityTypeKey, GameMode, Hooks,
        Host, ITEM_ENERGY, Identifier, ItemStack, LevelRef, ModEntry, Registrar,
        RegistrationContext, TransactionScopeError, testing,
    };

    /// Keep player bodies separate from the spatial query, as Sunrise does, while
    /// exercising real inventory and energy capability dispatch through FakeHost.
    struct PadTestHost {
        fake: FakeHost,
        online_players: Vec<PlayerRef>,
        player_boxes: HashMap<EntityRef, [[f64; 3]; 2]>,
        positions: HashMap<EntityRef, [f64; 3]>,
    }

    impl PadTestHost {
        fn new() -> Self {
            Self {
                fake: FakeHost::new(),
                online_players: Vec::new(),
                player_boxes: HashMap::new(),
                positions: HashMap::new(),
            }
        }
    }

    impl Host for PadTestHost {
        fn is_client_side(&self) -> bool {
            false
        }
        fn backend(&self) -> Option<BackendRef<'_>> {
            Some(mod_api::__private::backend_ref(self))
        }
    }
    impl Backend for PadTestHost {}
    impl BackendMut for PadTestHost {}
    mod_api::impl_host_areas!(PadTestHost, except(entities, items, keys, players));
    mod_api::impl_backend_areas!(
        PadTestHost,
        except(
            entities,
            entity_identity,
            entity_lifetime,
            entity_physics,
            items,
            keys,
            level_entities,
            player_inventory,
            player_modes
        )
    );
    mod_api::impl_server_host_areas!(PadTestHost, except(services));
    mod_api::impl_backend_mut_areas!(PadTestHost, except(entity_identity, items, level_effects));

    impl mod_api::prelude::EntityIdentityBackendMut for PadTestHost {
        fn entity_uuid(&mut self, entity: EntityRef) -> Option<u128> {
            <FakeHost as mod_api::prelude::EntityIdentityBackendMut>::entity_uuid(
                &mut self.fake,
                entity,
            )
        }
    }

    impl mod_api::prelude::KeysHost for PadTestHost {}
    impl mod_api::prelude::KeysBackend for PadTestHost {
        fn entity_type_key_id(&self, key: EntityTypeKey) -> Option<mod_api::RegistryName> {
            key.id(&self.fake)
        }
    }
    impl mod_api::prelude::EntitiesBackend for PadTestHost {
        fn player_body(&self, player: PlayerRef) -> Option<mod_api::PlayerBodyRef> {
            player.body(&self.fake)
        }
    }
    impl EntitiesHost for PadTestHost {
        fn entity(&self, id: u32) -> Option<EntityRef> {
            self.fake.entity(id)
        }
        fn level(&self, dimension: &str) -> Option<LevelRef> {
            self.fake.level(dimension)
        }
    }
    impl PlayersHost for PadTestHost {
        fn item_cooldown_group(&self, stack: &ItemStack) -> String {
            self.fake.item_cooldown_group(stack)
        }
        fn player(&self, uuid: u128) -> Option<PlayerRef> {
            self.fake.player(uuid)
        }
    }
    impl ItemsHost for PadTestHost {
        fn item_key(&self, id: &Identifier) -> Option<mod_api::ItemKey> {
            self.fake.item_key(id)
        }
        fn max_stack_size(&self, key: mod_api::ItemKey) -> Option<u32> {
            self.fake.max_stack_size(key)
        }
    }
    impl mod_api::prelude::ServicesServerHost for PadTestHost {
        fn players(&self) -> &dyn mod_api::Players {
            self.fake.players()
        }
        fn commands(&mut self) -> &mut dyn mod_api::Commands {
            self.fake.commands()
        }
        fn messages(&self) -> &dyn mod_api::Messages {
            self.fake.messages()
        }
    }
    impl mod_api::prelude::EntityPhysicsBackend for PadTestHost {
        fn entity_bounding_box(&self, entity: EntityRef) -> Option<[[f64; 3]; 2]> {
            self.player_boxes.get(&entity).copied()
        }
    }
    impl mod_api::prelude::EntityLifetimeBackend for PadTestHost {
        fn entity_is_alive(&self, _entity: EntityRef) -> Option<bool> {
            Some(true)
        }
    }
    impl mod_api::prelude::EntityIdentityBackend for PadTestHost {
        fn entity_kind(&self, entity: EntityRef) -> Option<EntityTypeKey> {
            entity.kind(&self.fake)
        }
        fn entity_level(&self, entity: EntityRef) -> Option<LevelRef> {
            entity.level(&self.fake)
        }
    }
    impl mod_api::prelude::PlayerInventoryBackend for PadTestHost {
        fn player_selected_slot(&self, player: PlayerRef) -> Option<usize> {
            player.selected_slot(&self.fake)
        }
        fn player_inventory_slots(
            &self,
            player: PlayerRef,
            read: &mut dyn for<'a> FnMut(mod_api::InventoryView<'a>),
        ) -> Option<()> {
            <FakeHost as mod_api::prelude::PlayerInventoryBackend>::player_inventory_slots(
                &self.fake, player, read,
            )
        }
    }
    impl mod_api::prelude::PlayerModesBackend for PadTestHost {
        fn player_game_mode(&self, player: PlayerRef) -> Option<GameMode> {
            player.game_mode(&self.fake)
        }
        fn player_is_spectator(&self, player: PlayerRef) -> Option<bool> {
            player
                .game_mode(&self.fake)
                .map(|mode| mode == GameMode::Spectator)
        }
    }
    impl mod_api::prelude::ItemsBackend for PadTestHost {}
    impl mod_api::prelude::ItemsBackendMut for PadTestHost {
        fn game_stack(
            &mut self,
            place: &ItemPlace,
            read: &mut dyn for<'a> FnMut(mod_api::ItemStackView<'a>),
        ) -> Option<()> {
            <FakeHost as mod_api::prelude::ItemsBackendMut>::game_stack(&mut self.fake, place, read)
        }
        fn game_edit_stack(
            &mut self,
            place: &ItemPlace,
            tx: &TransactionContext,
            edit: &mut dyn for<'a> FnMut(&mut mod_api::ItemComponentEditor<'a>),
        ) -> Result<(), mod_api::ItemPlaceEditError> {
            <FakeHost as mod_api::prelude::ItemsBackendMut>::game_edit_stack(
                &mut self.fake,
                place,
                tx,
                edit,
            )
        }
        fn game_insert(
            &mut self,
            place: &ItemPlace,
            resource: &mod_api::ItemResource,
            amount: u32,
            tx: &TransactionContext,
        ) -> Result<u32, mod_api::StackWriteError> {
            <FakeHost as mod_api::prelude::ItemsBackendMut>::game_insert(
                &mut self.fake,
                place,
                resource,
                amount,
                tx,
            )
        }
        fn game_extract(
            &mut self,
            place: &ItemPlace,
            resource: &mod_api::ItemResource,
            amount: u32,
            tx: &TransactionContext,
        ) -> Result<u32, mod_api::StackWriteError> {
            <FakeHost as mod_api::prelude::ItemsBackendMut>::game_extract(
                &mut self.fake,
                place,
                resource,
                amount,
                tx,
            )
        }
    }
    impl mod_api::prelude::LevelEffectsBackendMut for PadTestHost {
        fn level_play_sound(
            &mut self,
            level: LevelRef,
            sound: &str,
            at: [f64; 3],
            source: SoundSource,
            volume: f32,
            pitch: f32,
            except: Option<PlayerRef>,
        ) -> bool {
            level.play_sound(&mut self.fake, sound, at, source, volume, pitch, except)
        }
    }
    impl LevelEntitiesBackend for PadTestHost {
        fn level_visit_online_players(
            &self,
            level: LevelRef,
            visit: &mut dyn FnMut(PlayerRef) -> ControlFlow<()>,
        ) -> Result<ControlFlow<()>, LevelReadError> {
            if level != self.fake.level.level() {
                return Err(LevelReadError::Stale);
            }
            Ok(self.online_players.iter().copied().try_for_each(visit))
        }
        fn level_visit_entities_in(
            &self,
            level: LevelRef,
            min: [f64; 3],
            max: [f64; 3],
            visit: &mut dyn FnMut(EntityRef) -> ControlFlow<()>,
        ) -> Result<ControlFlow<()>, LevelReadError> {
            if level != self.fake.level.level() {
                return Err(LevelReadError::Stale);
            }
            let mut entries: Vec<(u32, EntityRef, [f64; 3])> = self
                .positions
                .iter()
                .map(|(&entity, &pos)| (entity.id().get(), entity, pos))
                .collect();
            entries.sort_unstable_by_key(|(id, _, _)| *id);
            for (_, entity, pos) in entries {
                if (0..3).all(|axis| pos[axis] >= min[axis] && pos[axis] <= max[axis])
                    && visit(entity).is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
            }
            Ok(ControlFlow::Continue(()))
        }
    }
    impl ServerHost for PadTestHost {
        fn backend_mut(&mut self) -> Option<BackendMutRef<'_>> {
            Some(BackendMutRef::of(self))
        }
        fn with_current_transaction_scope(
            &mut self,
            callback: &mut dyn for<'loan> FnMut(
                &'loan mut dyn ServerHost,
                &'loan TransactionContext,
            ),
        ) -> Result<(), mod_api::TransactionUnavailable> {
            FakeJournal::with_current_scope(self, |host| &host.fake.journal, callback)
        }
        fn with_transaction_scope(
            &mut self,
            callback: &mut dyn for<'loan> FnMut(
                &'loan mut dyn ServerHost,
                &'loan TransactionContext,
            ) -> bool,
        ) -> Result<bool, TransactionScopeError> {
            FakeJournal::with_scope(
                self,
                |host| &mut host.fake.journal,
                |host| {
                    (
                        host.fake.players.clone(),
                        host.fake.level.clone(),
                        host.fake.menus.clone(),
                        host.fake.payloads.clone(),
                        host.fake.attachments.clone(),
                        host.fake.level_attachments.clone(),
                    )
                },
                |host, (players, level, menus, payloads, attachments, level_attachments)| {
                    host.fake.players = players;
                    host.fake.level = level;
                    host.fake.payloads = payloads;
                    host.fake.menus = menus;
                    host.fake.attachments.replace_contents(attachments);
                    host.fake.level_attachments = level_attachments;
                },
                callback,
            )
        }
        fn transaction_matches(&self, tx: Option<&TransactionContext>) -> bool {
            self.fake.transaction_matches(tx)
        }
        fn enlist_snapshot_journal(
            &mut self,
            tx: &TransactionContext,
            id: mod_api::__private::SnapshotJournalId,
            capture: &mut dyn FnMut() -> mod_api::__private::SnapshotEntry,
        ) -> Result<(), mod_api::InvalidTransactionContext> {
            self.fake.enlist_snapshot_journal(tx, id, capture)
        }
    }

    const TEST_BATTERY_ITEM: &str = "mekanism:energy_tablet";

    struct TestEnergyComp;

    impl Component for TestEnergyComp {
        type Value = i64;
        fn id(&self) -> &str {
            "mekanism:energy"
        }
        fn decode(&self, value: &Tag) -> Option<Self::Value> {
            match value {
                Tag::Long(v) => Some(*v),
                _ => None,
            }
        }
        fn encode(&self, value: Self::Value) -> Tag {
            Tag::Long(value)
        }
    }

    /// `EnergyHandler` adapter over a shared `Arc<BasicEnergyContainer>` for Robit entity tests.
    struct SharedEnergyHandler(Arc<BasicEnergyContainer>);

    impl EnergyHandler for SharedEnergyHandler {
        fn amount(&self, _host: &mut dyn ServerHost) -> i64 {
            self.0.amount_as_long()
        }
        fn capacity(&self, _host: &mut dyn ServerHost) -> i64 {
            self.0.capacity_as_long()
        }
        fn insert(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            amount: u32,
        ) -> Result<u32, TransactionError<Overanswered>> {
            self.0
                .insert_energy(
                    amount.min(i32::MAX as u32) as i32,
                    host,
                    tx,
                    AutomationType::External,
                )
                .map(|accepted| accepted.max(0) as u32)
                .map_err(|err| err.into_transaction_error())
        }
        fn extract(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            amount: u32,
        ) -> Result<u32, TransactionError<Overanswered>> {
            self.0
                .extract_energy(
                    amount.min(i32::MAX as u32) as i32,
                    host,
                    tx,
                    AutomationType::External,
                )
                .map(|extracted| extracted.max(0) as u32)
                .map_err(|err| err.into_transaction_error())
        }
    }

    /// Component-backed `ITEM_ENERGY` handler over `ItemPlace::edit` for tests.
    struct ComponentItemEnergy {
        place: ItemPlace,
        capacity: i64,
    }

    impl ComponentItemEnergy {
        fn read_stored(&self, host: &mut dyn ServerHost) -> i64 {
            self.place
                .with_stack(host, |stack| match stack.get(&TestEnergyComp) {
                    Some(v) if v > 0 => v,
                    _ => 0,
                })
                .unwrap_or(0)
        }
    }

    impl EnergyHandler for ComponentItemEnergy {
        fn amount(&self, host: &mut dyn ServerHost) -> i64 {
            self.read_stored(host)
        }
        fn capacity(&self, _host: &mut dyn ServerHost) -> i64 {
            self.capacity
        }
        fn insert(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            amount: u32,
        ) -> Result<u32, TransactionError<Overanswered>> {
            if !host.transaction_matches(Some(tx)) {
                return Err(TransactionError::InvalidContext);
            }
            let current = self.read_stored(host);
            let room = self
                .capacity
                .saturating_sub(current)
                .clamp(0, i64::from(amount)) as u32;
            if room == 0 {
                return Ok(0);
            }
            let next = current + i64::from(room);
            self.place
                .edit(host, tx, |editor| {
                    editor
                        .set(&TestEnergyComp, next)
                        .expect("setting test energy component");
                })
                .map_err(|_| TransactionError::InvalidContext)?;
            Ok(room)
        }
        fn extract(
            &self,
            _host: &mut dyn ServerHost,
            _tx: &TransactionContext,
            _amount: u32,
        ) -> Result<u32, TransactionError<Overanswered>> {
            Ok(0)
        }
    }

    /// Overanswering `EnergyHandler` used to verify atomic rollback on transaction failure.
    struct OveransweringEnergy;

    impl EnergyHandler for OveransweringEnergy {
        fn amount(&self, _host: &mut dyn ServerHost) -> i64 {
            0
        }
        fn capacity(&self, _host: &mut dyn ServerHost) -> i64 {
            10_000
        }
        fn insert(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            amount: u32,
        ) -> Result<u32, TransactionError<Overanswered>> {
            if !host.transaction_matches(Some(tx)) {
                return Err(TransactionError::InvalidContext);
            }
            // Deliberately claim more energy than offered to trigger Sunrise's overanswer guard.
            Ok(amount.saturating_add(1))
        }
        fn extract(
            &self,
            _host: &mut dyn ServerHost,
            _tx: &TransactionContext,
            _amount: u32,
        ) -> Result<u32, TransactionError<Overanswered>> {
            Ok(0)
        }
    }

    #[test]
    fn only_players_and_robits_that_are_not_spectators_are_charged() {
        assert!(can_charge(PadEntity::Player, false));
        assert!(can_charge(PadEntity::Robit, false));
        assert!(!can_charge(PadEntity::Other, false));
        assert!(!can_charge(PadEntity::Player, true));
        assert!(!can_charge(PadEntity::Robit, true));
    }

    #[test]
    fn the_charge_box_catches_an_entity_on_the_back_pane() {
        let [min_x, min_y, min_z, max_x, max_y, max_z] = charge_box([10, 64, -3]);
        assert_eq!([min_x, min_y, min_z], [10.0, 64.0, -3.0]);
        assert_eq!([max_x, max_y, max_z], [11.0, 64.4, -2.0]);
    }

    #[test]
    fn every_target_gets_the_full_per_tick_budget_until_the_buffer_runs_out() {
        let mut budget = ChargeBudget::new(1_000, 300);
        let mut given = Vec::new();
        for _ in 0..10 {
            let Some(amount) = budget.next_target() else {
                break;
            };
            given.push(amount);
            budget.spent(amount);
        }
        assert_eq!(given, [300, 300, 300, 100]);
        assert_eq!(budget.remaining(), 0);
        assert_eq!(budget.next_target(), None);
    }

    #[test]
    fn a_pad_with_energy_but_nothing_taken_spends_nothing() {
        let mut budget = ChargeBudget::new(500, 300);
        assert_eq!(budget.next_target(), Some(300));
        assert_eq!(budget.remaining(), 500);
        assert_eq!(budget.next_target(), Some(300));
        budget.spent(0);
        assert_eq!(budget.remaining(), 500);
    }

    #[test]
    fn the_pad_clicks_once_per_change_with_mekanisms_pitches() {
        assert_eq!(activation_sound(false, true), Some(0.8));
        assert_eq!(activation_sound(true, false), Some(0.7));
        assert_eq!(activation_sound(true, true), None);
        assert_eq!(activation_sound(false, false), None);
    }

    /// `TileEntityChargepad.java:53-54`: buffer is `4 * usage.chargePad` (4,096 J), and external
    /// input is allowed only on `BACK` and `BOTTOM`.
    #[test]
    fn chargepad_container_uses_config_capacity_and_restricts_sides_to_back_and_bottom() {
        let container = Arc::new(create_energy_container().expect("chargepad container"));
        assert_eq!(container.energy_per_tick(), 1_024);
        assert_eq!(container.capacity_as_long(), 4_096);

        // Facing North: BACK = South, BOTTOM = Down.
        assert!(
            energy_handler(
                Arc::clone(&container),
                Direction::North,
                Some(Direction::South)
            )
            .is_some()
        );
        assert!(
            energy_handler(
                Arc::clone(&container),
                Direction::North,
                Some(Direction::Down)
            )
            .is_some()
        );
        assert!(
            energy_handler(
                Arc::clone(&container),
                Direction::North,
                Some(Direction::North)
            )
            .is_none()
        );
        assert!(
            energy_handler(
                Arc::clone(&container),
                Direction::North,
                Some(Direction::Up)
            )
            .is_none()
        );
        assert!(
            energy_handler(
                Arc::clone(&container),
                Direction::North,
                Some(Direction::East)
            )
            .is_none()
        );
        assert!(
            energy_handler(
                Arc::clone(&container),
                Direction::North,
                Some(Direction::West)
            )
            .is_none()
        );

        let handler = energy_handler(
            Arc::clone(&container),
            Direction::North,
            Some(Direction::South),
        )
        .expect("back side accepts energy");
        let mut host = FakeHost::new();
        let inserted = host
            .transaction(|host, tx| handler.insert(host, tx, 2_000))
            .expect("insert commits");
        assert_eq!(inserted, 2_000);
        assert_eq!(container.amount_as_long(), 2_000);
    }

    /// `TileEntityChargepad.java:58-107`: charges one item per player per tick through real
    /// `ENTITY_ITEMS` + `ITEM_ENERGY` capabilities across main and armour (`100..=103`) slots,
    /// charges a standing Robit through `ENTITY_ENERGY`, skips spectators/non-targets/entities
    /// above `y + 0.4`, and stops when the buffer empties.
    #[test]
    fn tick_charges_one_item_per_player_and_robit_atomically() {
        let robit_containers: Arc<Mutex<HashMap<u32, Arc<BasicEnergyContainer>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let robit_map = Arc::clone(&robit_containers);

        struct CapMod {
            robits: Arc<Mutex<HashMap<u32, Arc<BasicEnergyContainer>>>>,
        }
        #[mod_api::__subscriptions]
        impl Hooks for CapMod {
            fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
                r.item_capability(&ITEM_ENERGY, TEST_BATTERY_ITEM, |_, place| {
                    Some(Box::new(ComponentItemEnergy {
                        place: place.clone(),
                        capacity: 5_000,
                    }))
                });
                let robits = Arc::clone(&self.robits);
                r.entity_capability(&ENTITY_ENERGY, ROBIT_ENTITY_ID, move |_, entity, _side| {
                    let container = robits.lock().unwrap().get(&entity.id().get()).cloned()?;
                    Some(Box::new(SharedEnergyHandler(container)))
                });
            }
        }

        let entries = || {
            vec![ModEntry::new(
                "mekanism",
                Box::new(CapMod {
                    robits: Arc::clone(&robit_map),
                }),
            )]
        };
        testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();

            let mut host = PadTestHost::new();
            let tablet_id = Identifier::parse(TEST_BATTERY_ITEM).unwrap();
            host.fake
                .registries
                .resolve_items([tablet_id.clone()])
                .unwrap();
            let tablet_key = host.fake.item_key(&tablet_id).unwrap();
            let level = host.fake.level.level();
            let pos = [4, 64, 8];

            // Standing player with two uncharged tablets (slot 2 and chest armour slot 102).
            let player_uuid = 0xAA_u128;
            let player = host.fake.players.join(player_uuid, 10, level);
            player
                .slots
                .insert(2, ItemStack::new(tablet_key, 1).unwrap());
            player
                .slots
                .insert(102, ItemStack::new(tablet_key, 1).unwrap());
            let player_ref = host.fake.player(player_uuid).unwrap();
            let player_entity = player_ref.body(&host.fake).unwrap().entity();
            host.online_players.push(player_ref);
            host.player_boxes
                .insert(player_entity, [[4.9, 64.2, 8.2], [5.5, 66.0, 8.8]]);

            // Spectator player on the pad: must be skipped.
            let spec_uuid = 0xBB_u128;
            let spec = host.fake.players.join(spec_uuid, 11, level);
            spec.set_game_mode(GameMode::Spectator);
            spec.slots.insert(0, ItemStack::new(tablet_key, 1).unwrap());
            let spec_ref = host.fake.player(spec_uuid).unwrap();
            let spec_entity = spec_ref.body(&host.fake).unwrap().entity();
            host.online_players.push(spec_ref);
            host.player_boxes
                .insert(spec_entity, [[4.2, 64.1, 8.2], [4.8, 65.9, 8.8]]);

            // Standing Robit on the pad: charged through ENTITY_ENERGY.
            host.fake.level.entity(20, ROBIT_ENTITY_ID);
            let robit = host.fake.entity(20).unwrap();
            host.positions.insert(robit, [4.3, 64.1, 8.7]);
            let robit_energy =
                Arc::new(BasicEnergyContainer::create(100_000, |_| true, |_| true, None).unwrap());
            robit_containers
                .lock()
                .unwrap()
                .insert(20, Arc::clone(&robit_energy));

            // Cow on the pad & Robit above y + 0.4: both ignored.
            host.fake.level.entity(21, "minecraft:cow");
            let cow = host.fake.entity(21).unwrap();
            host.positions.insert(cow, [4.5, 64.1, 8.5]);
            host.fake.level.entity(22, ROBIT_ENTITY_ID);
            let high_robit = host.fake.entity(22).unwrap();
            host.positions.insert(high_robit, [4.5, 64.5, 8.5]);
            host.fake.resolve_entity_types().unwrap();
            let high_energy =
                Arc::new(BasicEnergyContainer::create(100_000, |_| true, |_| true, None).unwrap());
            robit_containers
                .lock()
                .unwrap()
                .insert(22, Arc::clone(&high_energy));

            // The player's centre is outside the pad but their body overlaps its edge.
            assert_eq!(
                collect_charge_targets(&host, level, pos).unwrap(),
                [
                    ChargeTarget::Player {
                        entity: player_entity,
                        player: player_ref
                    },
                    ChargeTarget::Robit { entity: robit },
                ]
            );

            let container = create_energy_container().expect("container");
            container.set_energy(1_500, None).expect("seed energy");

            let active = tick_chargepad(&mut host, level, pos, &container).expect("tick ok");
            assert!(active);

            let p = host.fake.players.get(player_uuid).unwrap();
            assert_eq!(
                p.slots[&2].get(&TestEnergyComp),
                Some(1_024),
                "player's first rechargeable slot takes up to energyPerTick"
            );
            assert_eq!(
                p.slots[&102].get(&TestEnergyComp),
                None,
                "at most one item per player per tick"
            );
            let s = host.fake.players.get(spec_uuid).unwrap();
            assert_eq!(
                s.slots[&0].get(&TestEnergyComp),
                None,
                "spectator is never charged"
            );
            assert_eq!(
                robit_energy.amount_as_long(),
                476,
                "standing Robit receives the remaining 476 J"
            );
            assert_eq!(
                high_energy.amount_as_long(),
                0,
                "entity above y + 0.4 is outside the charge box"
            );
            assert_eq!(container.amount_as_long(), 0);

            // Move the player until the boxes only touch. Only the Robit may draw power.
            host.player_boxes
                .insert(player_entity, [[5.0, 64.2, 8.2], [5.6, 66.0, 8.8]]);
            container.set_energy(1_500, None).unwrap();
            assert!(tick_chargepad(&mut host, level, pos, &container).unwrap());
            let p = host.fake.players.get(player_uuid).unwrap();
            assert_eq!(p.slots[&2].get(&TestEnergyComp), Some(1_024));
            assert_eq!(p.slots[&102].get(&TestEnergyComp), None);
            assert_eq!(
                host.fake.players.get(spec_uuid).unwrap().slots[&0].get(&TestEnergyComp),
                None
            );
            assert_eq!(robit_energy.amount_as_long(), 1_500);
            assert_eq!(high_energy.amount_as_long(), 0);
            assert_eq!(container.amount_as_long(), 476);
        });
    }

    /// An error mid-tick rolls back the entire transaction: neither the pad nor earlier targets
    /// lose/gain energy.
    #[test]
    fn overanswering_target_rolls_back_entire_chargepad_tick() {
        let first_robit =
            Arc::new(BasicEnergyContainer::create(100_000, |_| true, |_| true, None).unwrap());
        let first_clone = Arc::clone(&first_robit);

        struct OverMod {
            first: Arc<BasicEnergyContainer>,
        }
        #[mod_api::__subscriptions]
        impl Hooks for OverMod {
            fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
                let first = Arc::clone(&self.first);
                r.entity_capability(&ENTITY_ENERGY, ROBIT_ENTITY_ID, move |_, entity, _side| {
                    if entity.id().get() == 1 {
                        Some(Box::new(SharedEnergyHandler(Arc::clone(&first))))
                    } else if entity.id().get() == 2 {
                        Some(Box::new(OveransweringEnergy))
                    } else {
                        None
                    }
                });
            }
        }

        let entries = || {
            vec![ModEntry::new(
                "mekanism",
                Box::new(OverMod {
                    first: Arc::clone(&first_clone),
                }),
            )]
        };
        testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();

            let mut host = PadTestHost::new();
            let level = host.fake.level.level();
            let pos = [0, 64, 0];

            host.fake.level.entity(1, ROBIT_ENTITY_ID);
            host.fake.level.entity(2, ROBIT_ENTITY_ID);
            host.fake.resolve_entity_types().unwrap();
            let robit1 = host.fake.entity(1).unwrap();
            let robit2 = host.fake.entity(2).unwrap();
            host.positions.insert(robit1, [0.5, 64.1, 0.5]);
            host.positions.insert(robit2, [0.5, 64.1, 0.5]);

            let container = create_energy_container().expect("container");
            container.set_energy(3_000, None).expect("seed energy");

            let err = tick_chargepad(&mut host, level, pos, &container)
                .expect_err("overanswer aborts transaction");
            assert!(matches!(err, ChargepadTickError::Transfer(_)));
            assert_eq!(container.amount_as_long(), 3_000, "pad energy rolled back");
            assert_eq!(first_robit.amount_as_long(), 0, "first robit rolled back");
        });
    }

    #[test]
    fn rejected_energy_load_retains_previous_stored_energy() {
        let container = create_energy_container().expect("container");
        container.set_energy(1_234, None).expect("seed");
        assert_eq!(
            try_read_energy(&container, &Tag::String("bad".into())),
            Err(ChargepadLoadError::InvalidTagType)
        );
        assert_eq!(container.amount_as_long(), 1_234);
        assert_eq!(
            try_read_energy(&container, &Tag::Long(-50)),
            Err(ChargepadLoadError::NegativeEnergy(-50))
        );
        assert_eq!(container.amount_as_long(), 1_234);
    }

    #[test]
    fn activation_sound_plays_at_java_coordinates_and_pitches() {
        let mut host = FakeHost::new();
        let level = host.level.level();
        assert!(play_activation_sound(
            &mut host,
            level,
            [2, 64, -4],
            false,
            true
        ));
        assert!(!play_activation_sound(
            &mut host,
            level,
            [2, 64, -4],
            true,
            true
        ));
        assert!(play_activation_sound(
            &mut host,
            level,
            [2, 64, -4],
            true,
            false
        ));
        assert_eq!(host.sounds.len(), 2);
        assert_eq!(host.sounds[0].sound, SOUND_CLICK_ON);
        assert_eq!(host.sounds[0].at, [2.5, 64.1, -3.5]);
        assert_eq!(host.sounds[0].volume, SOUND_VOLUME);
        assert_eq!(host.sounds[0].pitch, SOUND_PITCH_ON);
        assert_eq!(host.sounds[1].sound, SOUND_CLICK_OFF);
        assert_eq!(host.sounds[1].pitch, SOUND_PITCH_OFF);
    }
}
