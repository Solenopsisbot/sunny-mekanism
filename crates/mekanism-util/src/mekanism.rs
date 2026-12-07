// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Core miscellaneous Mekanism helpers (`mekanism.common.util.MekanismUtils`).
//!
//! Method groups mapped onto Sunrise's `mod_api`:
//! - Constants & log formatting (`ONE_OVER_ROOT_TWO`, `TICKS_PER_HALF_SECOND`, `log_format`)
//! - Direction/arm helpers (`get_left`, `get_right`, `rotate`, `is_right_arm`)
//! - Client/server tick & option queries (`is_ticking_normally_*`, `try_get_client_player`,
//!   `try_get_advanced_tooltips`, `get_mod_id`, `get_burn_time`, `get_last_known_username`)
//! - Gauge scale smoothing (`get_scale`, `get_scale_counts`, `scale_changed`)
//! - Fluid/block predicates (`lighter_than_air_gas`, `is_liquid_block`, `get_fluids_in`)
//! - Redstone comparator calculation (`redstone_level_from_contents`)
//! - Player game-mode helpers (`is_playing_mode`, `get_game_type`)
//! - Wrench decision logic (`can_use_as_wrench_with`), list & JSON parameter helpers
//! - Vein-mining orchestration (`vein_mine_area`)
//!
//! Items deferred to later packages or blocked on mod API gaps are documented in `PORTING.md` and
//! `docs/gaps/port-a6.md`.

use crate::unit_display;
use mekanism_api::lang::MekanismLang;

use mekanism_api::energy::EnergyContainer;
use mekanism_api::item_abilities;
use mekanism_api::resource::ResourceContainer;
use mekanism_api::tags;
use mekanism_api::temperature::TemperatureUnit;
use mekanism_api::text::{EnumColor, LangEntry, TextArg};
use mekanism_config::MekanismConfig;
use mod_api::{
    BlockPos, BlockState, ChunkPos, ClientHost, Direction, EffectKey, EnergyHandler, EntityRef,
    FluidKey, FluidState, GameMode, Hand, Host, HostBlockStates, HostFluidStates, HostTransaction,
    Identifier, ItemKey, ItemResource, LevelRef, MainHand, PlayerRef, ProfileResolution,
    ServerHost, StatType, Text,
};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::f32::consts::SQRT_2;

/// `1 / sqrt(2)` (`MekanismUtils.ONE_OVER_ROOT_TWO`).
pub const ONE_OVER_ROOT_TWO: f32 = 1.0 / SQRT_2;

/// Half a vanilla second in game ticks (`SharedConstants.TICKS_PER_SECOND / 2` = `10`).
pub const TICKS_PER_HALF_SECOND: i32 = 10;

/// Minimum redstone comparator signal (`Redstone.SIGNAL_NONE`).
pub const REDSTONE_SIGNAL_NONE: i32 = 0;

/// Maximum redstone comparator signal (`Redstone.SIGNAL_MAX`).
pub const REDSTONE_SIGNAL_MAX: i32 = 15;

/// Formats a message with Mekanism's `[Mekanism] <message>` prefix in gray
/// (`MekanismUtils.logFormat(Object)`).
pub fn log_format(message: TextArg) -> Text {
    log_format_colored(EnumColor::Gray, message)
}

/// Formats a message with Mekanism's `[Mekanism] <message>` prefix in `message_color`
/// (`MekanismUtils.logFormat(EnumColor, Object)`).
pub fn log_format_colored(message_color: EnumColor, message: TextArg) -> Text {
    MekanismLang::LogFormat.translate_colored_args(
        EnumColor::DarkBlue,
        &[
            TextArg::from(MekanismLang::Mekanism),
            TextArg::EnumColor(message_color),
            message,
        ],
    )
}

/// Whether the logical server is ticking normally (not frozen via `/tick freeze`)
/// (`MekanismUtils.isTickingNormally`, server side).
pub fn is_ticking_normally_server(host: &dyn ServerHost) -> bool {
    !host.tick_rate_is_frozen().unwrap_or(false)
}

/// Whether the client level is ticking normally (not frozen)
/// (`MekanismUtils.isTickingNormally`, client side).
pub fn is_ticking_normally_client(host: &dyn ClientHost) -> bool {
    host.tick_rate().is_none_or(|r| !r.frozen)
}

/// Returns the local client player if logged in (`MekanismUtils.tryGetClientPlayer`).
pub fn try_get_client_player(host: &dyn ClientHost) -> Option<PlayerRef> {
    host.local_player()
}

/// Returns whether vanilla Advanced Tooltips (`F3+H`) are enabled on the client
/// (`MekanismUtils.tryGetAdvancedTooltips`).
pub fn try_get_advanced_tooltips(host: &dyn ClientHost) -> bool {
    host.gui_options().advanced_item_tooltips
}

/// Resolves the creator mod ID of `resource` (`MekanismUtils.getModId`).
///
/// Queries Sunrise's `ItemResource::creator_mod_id` (which runs the `creator_mod_id` hook and
/// falls back to the item's namespace), returning `""` if unavailable.
pub fn get_mod_id(host: &dyn Host, resource: &ItemResource) -> String {
    resource.creator_mod_id(host).unwrap_or_else(|| {
        // MekanismUtils.java:184–192 logs an unresolved creator before returning the empty ID.
        log::error!("Missing creator mod ID for {:?}", resource.item());
        String::new()
    })
}

/// Whether `hand` corresponds to the entity's right arm given `main_hand` (`MekanismUtils.isRightArm`).
pub const fn is_right_arm(main_hand: MainHand, hand: Hand) -> bool {
    matches!(main_hand, MainHand::Right) == matches!(hand, Hand::Main)
}

/// Queries whether `hand` is `entity`'s right arm via `EntityRef::main_arm`
/// (`MekanismUtils.isRightArm(LivingEntity, InteractionHand)`).
pub fn entity_is_right_arm(host: &dyn Host, entity: EntityRef, hand: Hand) -> Option<bool> {
    Some(is_right_arm(entity.main_arm(host)?, hand))
}

/// Returns the horizontal clockwise neighbor of `orientation` (`Direction#getClockWise`,
/// `MekanismUtils.getLeft`). `Up`/`Down` return themselves.
pub const fn get_left(orientation: Direction) -> Direction {
    match orientation {
        Direction::North => Direction::East,
        Direction::East => Direction::South,
        Direction::South => Direction::West,
        Direction::West => Direction::North,
        other => other,
    }
}

/// Returns the horizontal counter-clockwise neighbor of `orientation`
/// (`Direction#getCounterClockWise`, `MekanismUtils.getRight`). `Up`/`Down` return themselves.
pub const fn get_right(orientation: Direction) -> Direction {
    match orientation {
        Direction::North => Direction::West,
        Direction::West => Direction::South,
        Direction::South => Direction::East,
        Direction::East => Direction::North,
        other => other,
    }
}

/// Rotates `orientation` by one step (`MekanismUtils.rotate`).
///
/// When `support_y` is `true`, cycles `Up -> North -> East -> Down -> South -> West -> Up`.
/// When `false`, rotates clockwise horizontally (`get_left`).
pub const fn rotate(orientation: Direction, support_y: bool) -> Direction {
    if support_y {
        match orientation {
            Direction::Up => Direction::North,
            Direction::Down => Direction::South,
            Direction::North => Direction::East,
            Direction::South => Direction::West,
            Direction::West => Direction::Up,
            Direction::East => Direction::Down,
        }
    } else {
        get_left(orientation)
    }
}

/// Computes the smoothed render fill scale (`0.0..=1.0`) from stored/capacity counts
/// (`MekanismUtils.getScale(float, long, long, boolean)`).
pub fn get_scale_counts(prev_scale: f32, stored: i64, capacity: i64, empty: bool) -> f32 {
    let target = if capacity <= 0 {
        0.0
    } else {
        (stored as f64 / capacity as f64) as f32
    };
    get_scale(prev_scale, target, empty, stored == capacity)
}

/// Smooths a gauge scale value toward `target_scale` (`MekanismUtils.getScale(float, float, boolean, boolean)`).
pub fn get_scale(prev_scale: f32, target_scale: f32, empty: bool, full: bool) -> f32 {
    let difference = (prev_scale - target_scale).abs();
    if difference > 0.01 {
        return (9.0 * prev_scale + target_scale) / 10.0;
    } else if !empty && ((full && difference > 0.0) || prev_scale == 0.0) {
        return target_scale;
    }
    if empty && prev_scale < 0.01 {
        return 0.0;
    }
    prev_scale
}

/// Smooths a gauge scale value toward an energy container's fill
/// (`MekanismUtils.getScale(float, IEnergyContainer)`).
pub fn get_scale_of_energy(prev_scale: f32, container: &dyn EnergyContainer) -> f32 {
    let stored = container.amount_as_long();
    let capacity = container.capacity_as_long();
    let target = if capacity <= 0 {
        0.0
    } else {
        (stored as f64 / capacity as f64) as f32
    };
    get_scale(prev_scale, target, container.is_empty(), stored == capacity)
}

/// Smooths a gauge scale value toward a resource container's fill
/// (`MekanismUtils.getScale(float, IResourceContainer)`).
pub fn get_scale_of_resource<R: Clone + PartialEq + Send + Sync + 'static>(
    prev_scale: f32,
    host: &dyn Host,
    container: &dyn ResourceContainer<R>,
) -> f32 {
    let stored = container.amount_as_long();
    let resource = container.resource();
    let capacity = container.capacity_as_long(host, resource.as_ref());
    get_scale_counts(prev_scale, stored, capacity, container.is_empty())
}

/// Returns `true` if `scale` changed enough from `prev_scale` to warrant syncing to clients
/// (`MekanismUtils.scaleChanged`).
pub fn scale_changed(scale: f32, prev_scale: f32) -> bool {
    if (prev_scale - scale).abs() < 1.0e-5_f32 {
        if scale == prev_scale {
            return false;
        }
        return scale == 0.0 || scale == 1.0 || prev_scale == 1.0 || prev_scale == 0.0;
    }
    true
}

/// Returns `true` if `fluid` is in `#c:gaseous` and has negative density (lighter than air)
/// (`MekanismUtils.lighterThanAirGas`).
pub fn lighter_than_air_gas(host: &dyn Host, fluid: FluidKey) -> bool {
    let gaseous_id = Identifier::parse("c:gaseous").expect("valid tag id");
    let is_gaseous = host
        .tags()
        .key(&gaseous_id)
        .and_then(|key| fluid.is_in_tag(host.tags(), key.typed()))
        .unwrap_or(false);
    is_gaseous
        && host
            .fluid_states()
            .type_properties(fluid)
            .is_some_and(|props| props.density < 0)
}

/// Returns `true` if `state` is a liquid block or bubble column (`MekanismUtils.isLiquidBlock`).
///
/// Sunrise's `BlockClass` does not yet have a `Liquid` / `BubbleColumn` variant (see
/// `docs/gaps/port-a6.md`); this checks `"minecraft:bubble_column"` and whether `state` equals the
/// legacy world block of its own non-empty fluid state.
pub fn is_liquid_block(host: &dyn Host, state: BlockState) -> bool {
    if state.block().id(host) == Some("minecraft:bubble_column") {
        return true;
    }
    let states = host.block_states();
    let Some(fluid_state) = state.fluid_state(&states) else {
        return false;
    };
    if fluid_state.is_empty() {
        return false;
    }
    host.fluid_states()
        .legacy_block(fluid_state)
        .is_some_and(|legacy| legacy.block() == state.block())
}

/// Converts `temp` from `input_unit` to Kelvin and formats it in `display_unit` with 2 decimal
/// places (`MekanismUtils.getTemperatureDisplay`).
///
/// Takes `display_unit` from config (`MekanismConfig.local.tempUnit`).
pub fn get_temperature_display(temp: f64, input_unit: TemperatureUnit, shift: bool) -> Text {
    let temp_kelvin = input_unit.convert_to_k(temp, true);
    let display_unit = MekanismConfig::local().temp_unit.get();
    unit_display::get_temperature_display(temp_kelvin, display_unit, shift, 2)
}

/// Decision logic of `MekanismUtils.canUseAsWrench`, parameterized by `can_perform` because
/// Sunrise does not yet expose a host query for `ItemPart::can_perform_action` on an arbitrary
/// stack (see `docs/gaps/port-a6.md`).
pub fn can_use_as_wrench_with(
    is_empty: bool,
    in_configurators_tag: bool,
    can_perform: impl Fn(&str) -> bool,
) -> bool {
    if is_empty {
        return false;
    }
    if can_perform(item_abilities::WRENCH_DISMANTLE) {
        return true;
    }
    if in_configurators_tag {
        return !can_perform(item_abilities::WRENCH_ROTATE)
            && !can_perform(item_abilities::WRENCH_EMPTY)
            && !can_perform(item_abilities::WRENCH_CONFIGURE);
    }
    false
}

/// Formats a `u128` UUID in canonical lowercase hyphenated form (`8-4-4-4-12`).
pub fn format_uuid(uuid: u128) -> String {
    let bytes = uuid.to_be_bytes();
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15],
    )
}

/// Resolves the last known username for `uuid` on the server (`MekanismUtils.getLastKnownUsername`).
///
/// Returns `"<???>"` for `None`, the cached/resolved profile name if known, or `"<uuid>"`.
pub fn get_last_known_username(host: &dyn ServerHost, uuid: Option<u128>) -> String {
    let Some(uuid) = uuid else {
        return "<???>".to_owned();
    };
    if let Some(profile) = host.players().profile_by_uuid(uuid) {
        return profile.name.to_owned();
    }
    if let ProfileResolution::Done(Some(account)) = host.profiles().resolve_id(uuid) {
        return account.name;
    }
    format!("<{}>", format_uuid(uuid))
}

/// Checks whether a mob effect is eligible for Mekanism's speed-up (not in
/// `#mekanism:speed_up_blacklist`, `MekanismUtils.shouldSpeedUpEffect`).
pub fn should_speed_up_effect(host: &dyn Host, effect: EffectKey) -> bool {
    let Some(effect_id) = effect.id(host) else {
        return true;
    };
    let Some(entry) = host.registry_entry("minecraft:mob_effect", effect_id) else {
        return true;
    };
    !host
        .registry_entry_in_tag(&entry, tags::mob_effects::SPEED_UP_BLACKLIST.id())
        .unwrap_or(false)
}

/// Returns an item's furnace cooking-fuel burn time in ticks, or `0` if not a fuel
/// (`MekanismUtils.getBurnTime`).
pub fn get_burn_time(host: &dyn Host, item: ItemKey) -> i32 {
    host.item_burn_time(item).unwrap_or(0)
}

/// Computes a redstone comparator output (`0..=15`) from stored/capacity counts using vanilla's
/// `Mth.lerpDiscrete` (`MekanismUtils.redstoneLevelFromContents(long, long)`).
pub fn redstone_level_from_contents(amount: i64, capacity: i64) -> i32 {
    let fraction_full = if capacity <= 0 {
        0.0_f32
    } else {
        (amount as f64 / capacity as f64) as f32
    };
    mth_lerp_discrete(fraction_full, REDSTONE_SIGNAL_NONE, REDSTONE_SIGNAL_MAX)
}

/// Computes a redstone comparator output (`0..=15`) from an energy container
/// (`MekanismUtils.redstoneLevelFromContents(IEnergyContainer)`).
pub fn redstone_level_from_energy(container: &dyn EnergyContainer) -> i32 {
    redstone_level_from_contents(container.amount_as_long(), container.capacity_as_long())
}

/// Exact vanilla `Mth.lerpDiscrete(float delta, int start, int end)`.
fn mth_lerp_discrete(delta: f32, start: i32, end: i32) -> i32 {
    let i = end - start;
    start
        + (delta.clamp(0.0, 1.0) * f32::from((i - 1) as i16)).floor() as i32
        + if delta > 0.0 { 1 } else { 0 }
}

/// Returns `true` if `player` is in Survival or Adventure mode (`GameType#isSurvival`,
/// `MekanismUtils.isPlayingMode`).
pub fn is_playing_mode(host: &dyn Host, player: PlayerRef) -> bool {
    matches!(
        player.game_mode(host),
        Some(GameMode::Survival | GameMode::Adventure)
    )
}

/// Returns `player`'s [`GameMode`], defaulting to [`GameMode::Survival`] (`MekanismUtils.getGameType`).
pub fn get_game_type(host: &dyn Host, player: PlayerRef) -> GameMode {
    player.game_mode(host).unwrap_or(GameMode::Survival)
}

/// Appends every element of `to_add` except the first onto `list` (`MekanismUtils.appendAllButFirst`).
pub fn append_all_but_first<T: Clone>(list: &mut Vec<T>, to_add: &[T]) {
    if let Some((_, rest)) = to_add.split_first() {
        list.extend_from_slice(rest);
    }
}

/// Reads parameter names from Mekanism's annotation-processor JSON metadata
/// (`MekanismUtils.getParameterNames`).
pub fn get_parameter_names(
    class_methods: Option<&Map<String, Value>>,
    method: &str,
    signature: &str,
) -> Vec<String> {
    let Some(class_methods) = class_methods else {
        return Vec::new();
    };
    let Some(signatures) = class_methods.get(method).and_then(Value::as_object) else {
        return Vec::new();
    };
    let Some(params) = signatures.get(signature) else {
        return Vec::new();
    };
    if let Some(arr) = params.as_array() {
        arr.iter()
            .filter_map(Value::as_str)
            .map(ToOwned::to_owned)
            .collect()
    } else if let Some(single) = params.as_str() {
        vec![single.to_owned()]
    } else {
        Vec::new()
    }
}

/// Per-fluid intersection details returned by [`get_fluids_in`] (`MekanismUtils.FluidInDetails`).
#[derive(Clone, Debug, Default)]
pub struct FluidInDetails {
    positions: HashMap<BlockPos, FluidState>,
    heights: HashMap<i64, f64>,
}

impl FluidInDetails {
    pub fn positions(&self) -> &HashMap<BlockPos, FluidState> {
        &self.positions
    }

    pub fn max_height(&self) -> f64 {
        self.heights.values().copied().fold(0.0_f64, f64::max)
    }
}

/// Finds all fluids intersecting a modified version of `entity`'s deflated bounding box
/// (`MekanismUtils.getFluidsIn`).
pub fn get_fluids_in(
    host: &dyn ServerHost,
    level: LevelRef,
    entity: EntityRef,
    data: f64,
    modify_bounding_box: impl FnOnce([f64; 6], f64) -> [f64; 6],
) -> HashMap<FluidKey, FluidInDetails> {
    let Some([[min_x, min_y, min_z], [max_x, max_y, max_z]]) = entity.bounding_box(host) else {
        return HashMap::new();
    };
    let deflated = [
        min_x + 0.001,
        min_y + 0.001,
        min_z + 0.001,
        max_x - 0.001,
        max_y - 0.001,
        max_z - 0.001,
    ];
    let bb = modify_bounding_box(deflated, data);
    let x_min = bb[0].floor() as i32;
    let x_max = bb[3].ceil() as i32;
    let y_min = bb[1].floor() as i32;
    let y_max = bb[4].ceil() as i32;
    let z_min = bb[2].floor() as i32;
    let z_max = bb[5].ceil() as i32;

    if !level.is_loaded(host, [x_min, y_min, z_min])
        || !level.is_loaded(host, [x_max, y_max, z_max])
    {
        return HashMap::new();
    }

    let mut fluids_in: HashMap<FluidKey, FluidInDetails> = HashMap::new();
    for x in x_min..x_max {
        for y in y_min..y_max {
            for z in z_min..z_max {
                let pos = [x, y, z];
                let Some(fluid_state) = level.fluid_state(host, pos) else {
                    continue;
                };
                if fluid_state.is_empty() {
                    continue;
                }
                let Some(height) = level.fluid_height(host, pos) else {
                    continue;
                };
                let height = f64::from(height);
                let fluid_y = f64::from(y) + height;
                if bb[1] <= fluid_y {
                    let details = fluids_in.entry(fluid_state.fluid).or_default();
                    details
                        .positions
                        .insert(BlockPos::new(x, y, z), fluid_state);
                    let actual_height = if fluid_y > bb[4] {
                        bb[4] - bb[1].max(f64::from(y))
                    } else {
                        fluid_y - bb[1].max(f64::from(y))
                    };
                    let col_key = ChunkPos::new(x, z).pack();
                    *details.heights.entry(col_key).or_insert(0.0) += actual_height;
                }
            }
        }
    }
    fluids_in
}

/// Parameters for [`vein_mine_area`] (`MekanismUtils.veinMineArea`).
pub struct VeinMineParams<'a> {
    pub level: LevelRef,
    pub origin: BlockPos,
    pub player: PlayerRef,
    pub used_tool_id: &'a str,
    pub base_energy: u32,
    pub silk_energy: u32,
    pub energy_usage_chance: f64,
}

/// Vein-mines every `(BlockPos, distance)` entry in `found` (skipping `origin`), charging
/// `energy_handler` inside per-block nested transactions and delegating block breaking to
/// `PlayerRef::destroy_block` (`MekanismUtils.veinMineArea`).
#[allow(clippy::too_many_arguments)]
pub fn vein_mine_area(
    host: &mut dyn ServerHost,
    energy_handler: &dyn EnergyHandler,
    params: &VeinMineParams<'_>,
    found: &[(BlockPos, i32)],
    mut next_random_double: impl FnMut(&mut dyn ServerHost) -> f64,
    mut blast_energy: impl FnMut(u32, f32) -> u32,
    mut vein_energy: impl FnMut(u32, f32, i32, BlockState) -> u32,
) {
    for &(found_pos, distance) in found {
        if found_pos == params.origin {
            continue;
        }
        let pos_arr = [found_pos.x, found_pos.y, found_pos.z];
        let Some(target_state) = params.level.block_state(&*host, pos_arr) else {
            continue;
        };
        if host.block_states().is_air(target_state).unwrap_or(true) {
            continue;
        }
        let Some(hardness) = host.block_states().destroy_speed(target_state) else {
            continue;
        };
        if hardness < 0.0 {
            // Indestructible block (Block.INDESTRUCTIBLE == -1.0f)
            continue;
        }

        let consume_energy = params.energy_usage_chance >= 1.0
            || (params.energy_usage_chance > 0.0
                && next_random_double(host) < params.energy_usage_chance);
        let destroy_energy = if consume_energy {
            if distance == 0 {
                blast_energy(params.base_energy, hardness)
            } else {
                vein_energy(params.base_energy, hardness, distance, target_state)
            }
        } else {
            0
        };

        let silk_energy = params.silk_energy;
        let player = params.player;
        let used_tool_id = params.used_tool_id;

        #[derive(Debug)]
        enum StepAbort {
            Energy(mod_api::TransactionError<mod_api::Overanswered>),
            OutOfSilkEnergy,
            SkipBlock,
        }

        let outcome = host.transaction(|host, sub_tx| {
            if silk_energy > 0 {
                let extracted = energy_handler
                    .extract(host, sub_tx, silk_energy)
                    .map_err(StepAbort::Energy)?;
                if extracted < silk_energy {
                    return Err(StepAbort::OutOfSilkEnergy);
                }
            }
            if destroy_energy > 0 {
                let extracted = energy_handler
                    .extract(host, sub_tx, destroy_energy)
                    .map_err(StepAbort::Energy)?;
                if extracted < destroy_energy {
                    return Err(StepAbort::SkipBlock);
                }
            }
            if player.break_canceled(host, pos_arr).unwrap_or(true) {
                return Err(StepAbort::SkipBlock);
            }
            if !player.destroy_block(host, pos_arr, false) {
                return Err(StepAbort::SkipBlock);
            }
            player.award_stat(host, StatType::Used, used_tool_id, 1);
            Ok(())
        });

        match outcome {
            Ok(()) | Err(mod_api::TransactionError::Aborted(StepAbort::SkipBlock)) => {}
            Err(mod_api::TransactionError::Aborted(StepAbort::OutOfSilkEnergy)) => break,
            Err(mod_api::TransactionError::Aborted(StepAbort::Energy(error))) => {
                log::error!("Vein mining energy extraction at {pos_arr:?} failed: {error:?}");
                break;
            }
            Err(error) => {
                log::error!("Vein mining transaction at {pos_arr:?} failed: {error:?}");
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn direction_and_arm_helpers_match_mekanism() {
        assert_eq!(get_left(Direction::North), Direction::East);
        assert_eq!(get_right(Direction::North), Direction::West);
        assert_eq!(rotate(Direction::North, false), Direction::East);
        assert_eq!(rotate(Direction::Up, true), Direction::North);
        assert_eq!(rotate(Direction::North, true), Direction::East);
        assert_eq!(rotate(Direction::East, true), Direction::Down);
        assert_eq!(rotate(Direction::Down, true), Direction::South);
        assert_eq!(rotate(Direction::South, true), Direction::West);
        assert_eq!(rotate(Direction::West, true), Direction::Up);

        assert!(is_right_arm(MainHand::Right, Hand::Main));
        assert!(!is_right_arm(MainHand::Right, Hand::Off));
        assert!(is_right_arm(MainHand::Left, Hand::Off));
        assert!(!is_right_arm(MainHand::Left, Hand::Main));
    }

    #[test]
    fn scale_smoothing_and_change_detection() {
        // Large delta (> 0.01) blends 90% prev + 10% target
        assert!((get_scale(0.0, 1.0, false, true) - 0.1).abs() < 1e-6);
        // Full with small delta (< 0.01) snaps to 1.0
        assert_eq!(get_scale(0.995, 1.0, false, true), 1.0);
        // Non-empty from 0 with tiny target (< 0.01) snaps to target so it renders
        assert_eq!(get_scale(0.0, 0.005, false, false), 0.005);
        // Empty below 0.01 snaps to 0.0
        assert_eq!(get_scale(0.005, 0.0, true, false), 0.0);

        assert!(!scale_changed(0.5, 0.5));
        assert!(!scale_changed(0.5, 0.500_001));
        assert!(scale_changed(0.0, 0.000_001));
        assert!(scale_changed(1.0, 0.999_999));
        assert!(scale_changed(0.5, 0.6));
    }

    #[test]
    fn redstone_level_matches_vanilla_lerp_discrete() {
        assert_eq!(redstone_level_from_contents(0, 100), 0);
        assert_eq!(redstone_level_from_contents(1, 100), 1);
        assert_eq!(redstone_level_from_contents(50, 100), 8);
        assert_eq!(redstone_level_from_contents(100, 100), 15);
        assert_eq!(redstone_level_from_contents(10, 0), 0);
    }

    #[test]
    fn wrench_decision_and_parameter_names_and_uuid() {
        assert!(!can_use_as_wrench_with(true, true, |_| true));
        assert!(can_use_as_wrench_with(false, false, |a| a == item_abilities::WRENCH_DISMANTLE));
        assert!(can_use_as_wrench_with(false, true, |_| false));
        assert!(!can_use_as_wrench_with(false, true, |a| a == item_abilities::WRENCH_ROTATE));

        let mut list = vec![1, 2];
        append_all_but_first(&mut list, &[10, 20, 30]);
        assert_eq!(list, vec![1, 2, 20, 30]);

        let json_obj = json!({
            "setMode": {
                "(I)V": "mode",
                "(II)V": ["side", "mode"]
            }
        });
        let map = json_obj.as_object();
        assert_eq!(get_parameter_names(map, "setMode", "(I)V"), vec!["mode"]);
        assert_eq!(
            get_parameter_names(map, "setMode", "(II)V"),
            vec!["side", "mode"]
        );
        assert!(get_parameter_names(map, "missing", "()V").is_empty());

        assert_eq!(
            format_uuid(0x0123_4567_89ab_cdef_fedc_ba98_7654_3210),
            "01234567-89ab-cdef-fedc-ba9876543210"
        );
    }
}
