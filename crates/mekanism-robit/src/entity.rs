// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What the Robit entity is, apart from its goals and its state: its attributes and defaults, the
//! rules for picking drops up, the item it drops, the home check that discards it, and the damage
//! rule that keeps it alive.
//!
//! Each of these is a decision Java's `EntityRobit` makes inside a method that also touches the
//! level, the entity data or a transaction. The decisions live here as plain functions so they can
//! be tested with Mekanism's own values; the wiring that calls them is
//! [`crate::state`]/[`crate::ai`] and the entity hooks installed by core.

use crate::skin::{BASE, DEFAULT_SECURITY_MODE};
use crate::state::RobitState;
use mekanism_api::security::SecurityMode;
use mekanism_components::registry::descriptors;
use mekanism_items::ItemRobit;
use mekanism_security::frequency::identity::{from_security_mode_name, to_security_mode_name};
use mod_api::{Component, GlobalPos, Host, ItemKey, ItemResource, ItemStack, RandomSource, Text};

/// `EntityRobit.getDefaultAttributes`: a Robit has one heart and walks at 0.3.
pub const MAX_HEALTH: f64 = 1.0;

/// `EntityRobit.getDefaultAttributes`: `Attributes.MOVEMENT_SPEED` 0.3.
pub const MOVEMENT_SPEED: f64 = 0.3_f32 as f64;

/// `EntityRobit.DEFAULT_FOLLOW`: a new Robit does not follow its owner.
pub const DEFAULT_FOLLOW: bool = false;

/// `EntityRobit.DEFAULT_DROP_PICKUP`: a new Robit does not pick drops up.
pub const DEFAULT_DROP_PICKUP: bool = false;

/// `RobitAIFollow`'s `minDist` (`new RobitAIFollow(this, 1, 4, 2)`): closer than four blocks, the
/// follow goal does not start.
pub const FOLLOW_MIN_DISTANCE: f32 = 4.0;

/// `RobitAIFollow`'s `maxDist` (`new RobitAIFollow(this, 1, 4, 2)`): it stops once it is within two
/// blocks.
pub const FOLLOW_MAX_DISTANCE: f32 = 2.0;

/// `RobitAIBase`'s teleport threshold: `distanceToSqr(target) >= 144.0` (twelve blocks), the same
/// check `TamableAnimal.shouldTryTeleportToOwner` makes.
pub const TELEPORT_DISTANCE_SQR: f64 = 144.0;

/// `EntityRobit.baseTick`'s travel-cost distance: the owner must be more than
/// `distanceToSqr > 4` away (two blocks) for the Robit to spend energy moving.
pub const TRAVEL_COST_DISTANCE_SQR: f64 = 4.0;

/// `EntityRobit.collectItems`' search box: `getBoundingBox().inflate(1.5, 1.5, 1.5)`.
pub const PICKUP_INFLATE: f64 = 1.5;

/// The pickup delay a dropped Robit item starts with (`new ItemEntity(level, x, y, z, stack)`:
/// vanilla's default ten ticks).
pub const DROP_PICKUP_DELAY: i32 = 10;

/// How often the Robit checks that its home is still a chargepad (`tickCount % TICKS_PER_SECOND`).
pub const HOME_CHECK_INTERVAL: u64 = 20;

/// `DamageTypes.GENERIC_KILL`: the damage type `/kill` deals, the one that really kills a Robit.
pub const GENERIC_KILL: &str = "minecraft:generic_kill";

/// The Robit's entity defaults (`EntityRobit`'s constants and `getDefaultAttributes`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RobitDefaults {
    /// Whether a new Robit follows its owner.
    pub follow: bool,
    /// Whether a new Robit picks drops up.
    pub drop_pickup: bool,
    /// The security mode a new Robit starts with.
    pub security_mode: SecurityMode,
    /// The skin a new Robit wears.
    pub skin: &'static str,
    /// `Attributes.MAX_HEALTH`.
    pub max_health: f64,
    /// `Attributes.MOVEMENT_SPEED`.
    pub movement_speed: f64,
}

impl Default for RobitDefaults {
    fn default() -> Self {
        Self {
            follow: DEFAULT_FOLLOW,
            drop_pickup: DEFAULT_DROP_PICKUP,
            security_mode: DEFAULT_SECURITY_MODE,
            skin: BASE,
            max_health: MAX_HEALTH,
            movement_speed: MOVEMENT_SPEED,
        }
    }
}

impl RobitDefaults {
    /// The attributes to declare for `mekanism:robit` (`getDefaultAttributes`':
    /// `createMobAttributes().add(MAX_HEALTH, 1.0).add(MOVEMENT_SPEED, 0.3F)`).
    pub fn attributes(&self) -> Vec<(String, f64)> {
        vec![
            (String::from("minecraft:max_health"), self.max_health),
            (
                String::from("minecraft:movement_speed"),
                self.movement_speed,
            ),
        ]
    }

    /// The three flags `EntityRobit`'s constructor sets beside the entity kind's own:
    /// `getNavigation().setCanFloat(false)`, `setPathfindingMalus(UNPASSABLE_RAIL, 0.0F)` and
    /// `setCustomNameVisible(true)`.
    pub fn navigation_setup(&self) -> RobitNavigationSetup {
        RobitNavigationSetup {
            can_float: false,
            unpassable_rail_malus: 0.0,
            custom_name_visible: true,
        }
    }
}

/// The navigation wishes `EntityRobit`'s constructor sets (`setCanFloat(false)`, the rail malus and
/// the always-visible name).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RobitNavigationSetup {
    /// `PathNavigation.setCanFloat`: a Robit never floats, it walks around water.
    pub can_float: bool,
    /// `Mob.setPathfindingMalus(PathType.UNPASSABLE_RAIL, ..)`: vanilla's default is `-1`, which
    /// makes rails impassable; a Robit may walk over them.
    pub unpassable_rail_malus: f32,
    /// `Entity.setCustomNameVisible(true)`: a renamed Robit shows its name.
    pub custom_name_visible: bool,
}

/// Whether a dropped item may be picked up (`EntityRobit.isItemValid`): it must be alive, not be
/// waiting out its pickup delay, and not be a Robit item — a Robit does not pick Robits up.
pub fn item_is_valid(is_alive: bool, has_pickup_delay: bool, is_robit_item: bool) -> bool {
    is_alive && !has_pickup_delay && !is_robit_item
}

/// Whether an item entity is a Robit item, from the stack it holds.
pub fn stack_is_robit_item(stack: &ItemStack, robit_item: ItemKey) -> bool {
    stack.item() == robit_item
}

/// The Robit's pickup search box: its own box inflated by
/// [`PICKUP_INFLATE`](self::PICKUP_INFLATE) (`getBoundingBox().inflate(1.5, 1.5, 1.5)`).
///
/// `[min, max]`, each `[x, y, z]`.
pub fn pickup_box(box_min: [f64; 3], box_max: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    (
        [
            box_min[0] - PICKUP_INFLATE,
            box_min[1] - PICKUP_INFLATE,
            box_min[2] - PICKUP_INFLATE,
        ],
        [
            box_max[0] + PICKUP_INFLATE,
            box_max[1] + PICKUP_INFLATE,
            box_max[2] + PICKUP_INFLATE,
        ],
    )
}

/// The sound pitch a pickup plays (`collectItems`):
/// `((random.nextFloat() - random.nextFloat()) * 0.7F + 1.0F) * 2.0F`, at volume `1`.
pub fn pickup_sound_pitch(random: &mut dyn RandomSource) -> f32 {
    let first = random.next_float();
    let second = random.next_float();
    ((first - second) * 0.7 + 1.0) * 2.0
}

/// Where the item a Robit drops appears: its own position with `y + 0.3` (`new ItemEntity(level,
/// getX(), getY() + 0.3, getZ(), getItemVariant())`).
pub fn drop_position(position: [f64; 3]) -> [f64; 3] {
    [position[0], position[1] + 0.3, position[2]]
}

/// The motion a dropped Robit item starts with (`setDeltaMovement(0, random.nextGaussian() * 0.05F
/// + 0.2F, 0)`), in blocks a tick.
pub fn drop_motion(random: &mut dyn RandomSource) -> [f64; 3] {
    [0.0, random.next_gaussian() * 0.05 + 0.2, 0.0]
}

/// Whether a hit leaves the Robit at full health (`actuallyHurt`): every damage type but
/// `generic_kill` is shrugged off, and the health is set back to its maximum.
pub fn refills_health(damage_type: &str) -> bool {
    damage_type != GENERIC_KILL
}

/// Whether the Robit can be pushed (`isPushable`): only while it holds energy. An empty Robit is
/// rooted where it stands until it charges.
pub fn is_pushable(energy_is_empty: bool) -> bool {
    !energy_is_empty
}

/// Whether this tick runs the home check (`tickCount % TICKS_PER_SECOND == 0`).
pub fn checks_home(tick_count: u64) -> bool {
    tick_count.is_multiple_of(HOME_CHECK_INTERVAL)
}

/// What the home check does this second (`EntityRobit.tick`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HomeCheck {
    /// It has no home at all: it is discarded where it stands, without dropping.
    DiscardNoHome,
    /// The home's chunk is loaded and no chargepad stands there any more: it drops its item and is
    /// discarded.
    DropAndDiscard,
    /// The home's chunk is not loaded yet, or a chargepad still stands there.
    Keep,
}

/// The home check, as `EntityRobit.tick` runs it once a second.
///
/// `home` is whether a home location is set; `home_loaded` whether the home's dimension is
/// available and the block is loaded (`WorldUtils.isBlockLoaded`); `chargepad` whether a
/// chargepad block entity stands at the home (`WorldUtils.getTileEntity(TileEntityChargepad)`).
pub fn home_check(has_home: bool, home_loaded: bool, chargepad: bool) -> HomeCheck {
    if !has_home {
        return HomeCheck::DiscardNoHome;
    }
    if home_loaded && !chargepad {
        return HomeCheck::DropAndDiscard;
    }
    HomeCheck::Keep
}

/// Read the item prototype and its patch, including an explicit removal.
pub fn item_component<C: Component>(
    host: &dyn Host,
    resource: &ItemResource,
    descriptor: &C,
) -> Option<C::Value> {
    let id = mod_api::ComponentId::new(descriptor.id())?;
    descriptor.decode(&resource.value(host, &id)?)
}

/// Transfer ItemRobit.useOn's saved values and the components carried through pickup.
/// The server resolves skin access after setting the owner and security mode.
pub fn placed_state(
    host: &dyn Host,
    resource: &ItemResource,
    home: GlobalPos,
    player: u128,
) -> RobitState {
    let stack = resource.as_stack();
    let mut patch = stack
        .components()
        .map(|c| c.as_nbt().clone())
        .unwrap_or_default();
    if let Some(damage) = stack.damage_component() {
        patch.insert(
            "minecraft:damage".into(),
            mod_api::Tag::Long(i64::from(damage)),
        );
    }
    for id in [
        descriptors::ATTACHED_ENERGY.id(),
        descriptors::OWNER.id(),
        descriptors::ROBIT_SKIN.id(),
        descriptors::SECURITY.id(),
        descriptors::DEFAULT_MANUALLY_SELECTED.id(),
        descriptors::ROBIT_NAME.id(),
    ] {
        patch.remove(&id.into());
    }
    RobitState {
        owner: Some(item_component(host, resource, &descriptors::OWNER).unwrap_or(player)),
        security_mode: from_security_mode_name(
            item_component(host, resource, &descriptors::SECURITY).unwrap_or_default(),
        ),
        home: Some(home),
        energy: item_component(host, resource, &descriptors::ATTACHED_ENERGY)
            .unwrap_or_default()
            .min(crate::RobitEnergyRules::from_config().capacity),
        default_skin_manually_selected: item_component(
            host,
            resource,
            &descriptors::DEFAULT_MANUALLY_SELECTED,
        )
        .unwrap_or(false),
        item_components: patch,
        ..Default::default()
    }
}

/// EntityRobit.getItemVariant rebuilds the item from the Robit's current state.
pub fn item_variant(
    robit_item: ItemKey,
    name: Option<Text>,
    state: &RobitState,
) -> Result<ItemStack, mod_api::StackError> {
    let mut stack = ItemStack::of(robit_item);
    stack.set_components(state.item_components.clone())?;
    if let Some(name) = name {
        stack.set(&descriptors::ROBIT_NAME, name)?;
    }
    if let Some(owner) = state.owner {
        stack.set(&descriptors::OWNER, owner)?;
    }
    stack.set(&descriptors::ATTACHED_ENERGY, state.energy)?;
    stack.set(
        &descriptors::SECURITY,
        to_security_mode_name(state.security_mode),
    )?;
    stack.set(
        &descriptors::DEFAULT_MANUALLY_SELECTED,
        state.default_skin_manually_selected,
    )?;
    stack.set(&descriptors::ROBIT_SKIN, state.skin.clone())?;
    Ok(stack)
}

/// The security a dropped Robit item carries (`ISecurityObject security`): the owner and the mode
/// `setOwnerUUID`/`setSecurityMode` write onto the item's security object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DropSecurity {
    /// The owner's UUID, or `None` for an unowned Robit.
    pub owner: Option<u128>,
    /// The Robit's security mode.
    pub mode: SecurityMode,
}

/// Whether shift-clicking a Robit with a configurator drops it (`mobInteract`): the player must be
/// sneaking and hold a configurator. A sneaking player without one gets `PASS`, and a player not
/// sneaking gets the menu.
pub fn configurator_drops(is_shift_down: bool, holding_configurator: bool) -> bool {
    is_shift_down && holding_configurator
}

/// What a player's click on a Robit does (`mobInteract`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RobitInteraction {
    /// The player may not use it (`canAccessOrDisplayError` failed).
    Refused,
    /// A configurator shift-click: drop the item and discard the entity.
    Drop,
    /// Sneaking with something else in hand: let the hand's own use happen.
    Pass,
    /// Open the Robit's main menu.
    OpenMenu,
}

/// `mobInteract`'s decision, without the entity.
pub fn interaction(
    can_access: bool,
    is_shift_down: bool,
    holding_configurator: bool,
    client_side: bool,
) -> RobitInteraction {
    if !can_access {
        return RobitInteraction::Refused;
    }
    if is_shift_down {
        return if holding_configurator {
            RobitInteraction::Drop
        } else {
            RobitInteraction::Pass
        };
    }
    if client_side {
        // The client answers SUCCESS without opening anything: the server opens the menu.
        return RobitInteraction::OpenMenu;
    }
    RobitInteraction::OpenMenu
}

/// Whether a Robit removes itself when the nearest player is far away (`removeWhenFarAway`): never.
pub const fn removes_when_far_away() -> bool {
    false
}

/// The item the Robit's spawn item becomes: `ItemRobit`'s own declaration is package E13's; this
/// only names the item id the drop and the pick-block result use.
pub fn robit_item_id() -> &'static str {
    "mekanism:robit"
}

/// Whether the stack is the Robit's spawn item (`stack.getItem() instanceof ItemRobit`).
pub fn is_item_robit(stack: &ItemStack, robit_item: ItemKey) -> bool {
    ItemRobit::consumes_on_spawn() && stack.item() == robit_item
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::LegacyRandomSource;

    #[test]
    fn the_defaults_are_mekanisms() {
        let defaults = RobitDefaults::default();
        assert!(!defaults.follow);
        assert!(!defaults.drop_pickup);
        assert_eq!(defaults.security_mode, SecurityMode::Public);
        assert_eq!(defaults.skin, "mekanism:robit");
        assert_eq!(defaults.max_health, 1.0);
        assert_eq!(defaults.movement_speed, f64::from(0.3_f32));
        // getDefaultAttributes adds exactly two.
        assert_eq!(
            defaults.attributes(),
            vec![
                (String::from("minecraft:max_health"), 1.0),
                (String::from("minecraft:movement_speed"), f64::from(0.3_f32)),
            ]
        );
        // The constructor's three navigation wishes.
        let setup = defaults.navigation_setup();
        assert!(!setup.can_float);
        assert_eq!(setup.unpassable_rail_malus, 0.0);
        assert!(setup.custom_name_visible);
    }

    #[test]
    fn a_robit_picks_up_live_items_but_never_another_robit() {
        // isItemValid: alive, no pickup delay, not an ItemRobit.
        assert!(item_is_valid(true, false, false));
        assert!(!item_is_valid(false, false, false), "a dead item entity");
        assert!(
            !item_is_valid(true, true, false),
            "still on its pickup delay"
        );
        assert!(!item_is_valid(true, false, true), "a Robit item");
        assert!(!item_is_valid(false, true, true));
    }

    #[test]
    fn the_search_box_is_the_robits_own_box_grown_by_one_and_a_half_blocks() {
        // getBoundingBox().inflate(1.5, 1.5, 1.5)
        let (min, max) = pickup_box([0.0, 0.0, 0.0], [0.6, 0.9, 0.6]);
        assert_eq!(min, [-1.5, -1.5, -1.5]);
        assert_eq!(max, [2.1, 2.4, 2.1]);
    }

    #[test]
    fn the_pickup_sound_pitch_is_the_two_draws_mekanism_uses() {
        // ((nextFloat() - nextFloat()) * 0.7F + 1.0F) * 2.0F, drawn in that order.
        let mut random = LegacyRandomSource::new(11);
        let first = random.next_float();
        let second = random.next_float();
        let mut replay = LegacyRandomSource::new(11);
        assert_eq!(
            pickup_sound_pitch(&mut replay),
            ((first - second) * 0.7 + 1.0) * 2.0
        );
        // Two draws of [0, 1) give a difference in (-1, 1), so the pitch is in (0.6, 3.4).
        for _ in 0..32 {
            let pitch = pickup_sound_pitch(&mut random);
            assert!(pitch > 0.6 && pitch < 3.4, "{pitch}");
        }
    }

    #[test]
    fn a_dropped_robit_appears_a_third_of_a_block_up() {
        assert_eq!(drop_position([10.0, 64.0, -5.0]), [10.0, 64.3, -5.0]);
    }

    #[test]
    fn a_dropped_robit_starts_moving_upwards() {
        // setDeltaMovement(0, nextGaussian() * 0.05F + 0.2F, 0)
        let mut random = LegacyRandomSource::new(3);
        let mut replay = LegacyRandomSource::new(3);
        let gaussian = replay.next_gaussian();
        let motion = drop_motion(&mut random);
        assert_eq!(motion[0], 0.0);
        assert_eq!(motion[2], 0.0);
        assert_eq!(motion[1], gaussian * 0.05 + 0.2);
        // The Robit's item starts with vanilla's ten-tick delay.
        assert_eq!(DROP_PICKUP_DELAY, 10);
    }

    #[test]
    fn only_the_kill_command_kills_a_robit() {
        assert!(refills_health("minecraft:generic"));
        assert!(refills_health("minecraft:player_attack"));
        assert!(!refills_health(GENERIC_KILL));
        assert_eq!(GENERIC_KILL, "minecraft:generic_kill");
    }

    #[test]
    fn an_empty_robit_is_rooted_but_a_charged_one_can_be_pushed() {
        assert!(!is_pushable(true));
        assert!(is_pushable(false));
    }

    #[test]
    fn the_home_check_runs_once_a_second_and_decides_whether_to_drop() {
        assert!(checks_home(0));
        assert!(checks_home(20));
        assert!(!checks_home(19));
        assert!(!checks_home(21));

        // No home at all: it is discarded where it stands.
        assert_eq!(home_check(false, false, false), HomeCheck::DiscardNoHome);
        // Home unloaded: keep it for another second.
        assert_eq!(home_check(true, false, false), HomeCheck::Keep);
        // Home loaded and the chargepad still there: stay.
        assert_eq!(home_check(true, true, true), HomeCheck::Keep);
        // Home loaded and the chargepad gone: drop the item and go.
        assert_eq!(home_check(true, true, false), HomeCheck::DropAndDiscard);
    }

    #[test]
    fn a_click_opens_the_menu_unless_a_configurator_shift_click_drops_it() {
        assert_eq!(
            interaction(false, false, false, false),
            RobitInteraction::Refused
        );
        assert_eq!(interaction(true, true, true, false), RobitInteraction::Drop);
        assert_eq!(
            interaction(true, true, false, false),
            RobitInteraction::Pass
        );
        assert_eq!(
            interaction(true, false, false, true),
            RobitInteraction::OpenMenu
        );
        assert!(configurator_drops(true, true));
        assert!(!configurator_drops(true, false));
        assert!(!configurator_drops(false, true));
        assert!(!removes_when_far_away());
    }

    #[test]
    fn a_robit_drop_reports_invalid_damage_in_its_saved_patch() {
        use mod_api::{Identifier, Tag, prelude::ItemsHost, testing::FakeHost};
        // EntityRobit.java:431–450 copies the entity components to the item before spawning it.
        let mut host = FakeHost::new();
        let id = Identifier::parse(crate::ROBIT_ENTITY_ID).unwrap();
        host.registries.resolve_items([id.clone()]).unwrap();
        let key = host.item_key(&id).unwrap();
        let mut state = RobitState::default();
        state
            .item_components
            .insert("minecraft:damage".into(), Tag::Int(-1));
        assert!(matches!(
            item_variant(key, None, &state),
            Err(mod_api::StackError::InvalidDamage)
        ));
    }

    #[test]
    fn the_dropped_item_carries_live_values_and_the_placed_stacks_patch() {
        // ItemRobit.java:76–97 and EntityRobit.java:431–446. The saved owner wins over
        // the placing player; pickup takes the current energy and the original cargo.
        use mod_api::prelude::ItemsHost;
        use mod_api::testing::FakeHost;
        use mod_api::{BlockPos, Identifier, Tag};
        let mut host = FakeHost::new();
        let id = Identifier::parse("mekanism:robit").unwrap();
        let _ = host.registries.resolve_items([id.clone()]);
        let key = host.item_key(&id).unwrap();
        let owner = 0xfedc_ba98_7654_3210_0123_4567_89ab_cdef;
        let skin = Identifier::parse("mekanism:pride").unwrap();
        let name = Text::literal("Sprocket");
        let cargo = Tag::compound([(
            "containers",
            Tag::List(vec![Tag::compound([
                (
                    "type",
                    Tag::compound([("id", Tag::String("minecraft:diamond".into()))]),
                ),
                ("amount", Tag::Long(3)),
            ])]),
        )]);
        let mut ticket = ItemStack::of(key);
        ticket
            .set_components(
                [
                    ("mekanism:items".into(), cargo.clone()),
                    ("other:calibration".into(), Tag::Long(37)),
                    (
                        "!minecraft:lore".into(),
                        Tag::compound([] as [(&str, Tag); 0]),
                    ),
                ]
                .into(),
            )
            .unwrap();
        ticket.set_damage(4);
        ticket.set(&descriptors::ATTACHED_ENERGY, 512).unwrap();
        ticket.set(&descriptors::OWNER, owner).unwrap();
        ticket.set(&descriptors::ROBIT_NAME, name.clone()).unwrap();
        ticket.set(&descriptors::ROBIT_SKIN, skin.clone()).unwrap();
        ticket
            .set(&descriptors::DEFAULT_MANUALLY_SELECTED, true)
            .unwrap();
        let home = GlobalPos::new(
            Identifier::parse("minecraft:the_nether").unwrap(),
            BlockPos::new(-8, 64, 9),
        );
        let resource = ItemResource::of(&ticket);
        let mut state = placed_state(&host, &resource, home.clone(), 42);
        assert_eq!(
            (state.owner, state.home.clone(), state.energy),
            (Some(owner), Some(home), 512)
        );
        state.skin = item_component(&host, &resource, &descriptors::ROBIT_SKIN).unwrap();
        state.energy = 128;
        let stored = RobitState::from_compound(&state.to_compound());
        let dropped = item_variant(
            key,
            item_component(&host, &resource, &descriptors::ROBIT_NAME),
            &stored,
        )
        .unwrap();
        assert_eq!(dropped.count(), 1);
        assert_eq!(dropped.get(&descriptors::OWNER), Some(owner));
        assert_eq!(dropped.get(&descriptors::ATTACHED_ENERGY), Some(128));
        assert_eq!(dropped.get(&descriptors::ROBIT_SKIN), Some(skin));
        assert_eq!(dropped.get(&descriptors::ROBIT_NAME), Some(name));
        assert_eq!(
            dropped.get(&descriptors::DEFAULT_MANUALLY_SELECTED),
            Some(true)
        );
        assert_eq!(dropped.damage(), 4);
        let patch = dropped.components().unwrap().as_nbt();
        assert_eq!(patch.get(&"mekanism:items".into()), Some(&cargo));
        assert_eq!(patch.get(&"other:calibration".into()), Some(&Tag::Long(37)));
        assert!(patch.contains_key(&"!minecraft:lore".into()));
    }
}
