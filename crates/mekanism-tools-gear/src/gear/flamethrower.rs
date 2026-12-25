// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ItemFlamethrower` and its three modes (`common/item/gear/ItemFlamethrower.java`).
//!
//! It holds hydrogen as a chemical (`mekanism:hydrogen`, capacity `gear.flamethrowerCapacity`) and,
//! while the use key is held, extracts 1 mB per tick (committed only in survival/adventure, never
//! in creative) to spawn a [`FlameEntity`](super::flame::FlameEntity) in the direction the holder
//! looks. Each mode is a different flame: combat sets fire to what it hits, heat smelts what it
//! touches, inferno burns entities and lights blocks.

use crate::declar::declare;
use crate::gear::flame::{FlameHandles, FlameSpawnOutcome};
use crate::gear::special_armor::ChemicalArmor;
use crate::lang;
use mekanism_api::chemical::{ChemicalResource, ChemicalResourceCodec};
use mekanism_api::text::EnumColor;
use mekanism_api::transaction::manual_bypass_rate_limit;
use mekanism_api::{AutomationType, IncrementalEnum};
use mekanism_components::containers::ComponentBackedAccess;
use mekanism_components::containers::resource::{
    AttachedResources, ComponentBackedResourceContainer, ComponentBackedResourceHandler,
};
use mekanism_components::registry::descriptors;
use mekanism_config::MekanismConfig;
use mekanism_items::interfaces::mode::ModeComponent;
use mekanism_items::{ChemicalItem, DisplayChange, HudProvider, ModeChange, ModeItem};
use mod_api::{
    ComponentId, EquipmentSlot, Host, HostSide, HostTransaction, Identifier, InteractionResult,
    Item, ItemBarEvent, ItemPart, ItemPlace, ItemStack, ItemStackView, OnUseTickEvent, PlayerRef,
    Rarity, ResourceHandler, ServerHost, StatType, Text, TransactionContext, TransactionError,
    UseDurationEvent, UseItemEvent, UseOnEvent,
};
use std::sync::Arc;

/// The item's full registry identifier (`MekanismItems.FLAMETHROWER`, `MekanismItems.java:226`).
pub const FLAMETHROWER_ID: &str = "mekanism:flamethrower";

/// `Item.APPROXIMATELY_INFINITE_USE_DURATION` (`ItemFlamethrower.java:71`): 72,000 ticks.
pub const APPROXIMATELY_INFINITE_USE_DURATION: i32 = 72_000;

/// The component a flamethrower's mode lives in (`MekanismDataComponents.FLAMETHROWER_MODE`).
pub const FLAMETHROWER_MODE: ModeComponent<FlamethrowerMode> =
    ModeComponent::new("mekanism:flamethrower_mode");

/// The chemical it burns (`getChemicalType`): hydrogen.
pub const CHEMICAL: &str = "mekanism:hydrogen";

/// A flamethrower's mode (`ItemFlamethrower.FlamethrowerMode`), in ordinal order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FlamethrowerMode {
    /// `COMBAT`: sets fire to what it hits.
    Combat = 0,
    /// `HEAT`: smelts what it touches.
    Heat = 1,
    /// `INFERNO`: both.
    Inferno = 2,
}

impl FlamethrowerMode {
    /// All three modes in ordinal order (`VALUES`).
    pub const ALL: [Self; 3] = [Self::Combat, Self::Heat, Self::Inferno];

    /// The mode a new stack starts in (`getDefaultMode`): combat.
    pub const DEFAULT: Self = Self::Combat;

    /// The mode's serialized name (`getSerializedName`).
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Combat => "combat",
            Self::Heat => "heat",
            Self::Inferno => "inferno",
        }
    }

    /// Parses [`Self::serialized_name`].
    pub fn from_serialized_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.serialized_name() == name)
    }

    /// The mode's name key (`MekanismLang.FLAMETHROWER_*`).
    pub const fn lang_key(self) -> &'static str {
        match self {
            Self::Combat => lang::FLAMETHROWER_COMBAT,
            Self::Heat => lang::FLAMETHROWER_HEAT,
            Self::Inferno => lang::FLAMETHROWER_INFERNO,
        }
    }

    /// The mode's colour (`EnumColor.YELLOW`, `ORANGE`, `DARK_RED`).
    pub const fn color(self) -> EnumColor {
        match self {
            Self::Combat => EnumColor::Yellow,
            Self::Heat => EnumColor::Orange,
            Self::Inferno => EnumColor::DarkRed,
        }
    }

    /// The mode's display text (`getTextComponent`): its name in its own colour.
    pub fn text(self) -> Text {
        crate::declar::colored(Text::translate(self.lang_key(), Vec::new()), self.color())
    }
}

impl mekanism_items::interfaces::mode::SerializedMode for FlamethrowerMode {
    fn serialized_name(&self) -> &'static str {
        FlamethrowerMode::serialized_name(*self)
    }

    fn from_serialized_name(name: &str) -> Option<Self> {
        FlamethrowerMode::from_serialized_name(name)
    }
}

impl IncrementalEnum for FlamethrowerMode {
    fn value_count() -> usize {
        Self::ALL.len()
    }

    fn by_index(index: usize) -> Self {
        // `ByIdMap.continuous(..., OutOfBoundsStrategy.ZERO)`: out of range reads as combat.
        Self::ALL.get(index).copied().unwrap_or(Self::Combat)
    }

    fn ordinal(self) -> usize {
        self as usize
    }
}

/// `ItemFlamethrower`: a hydrogen flamethrower.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flamethrower;

impl Flamethrower {
    /// The tank's capacity in mB (`gear.flamethrowerCapacity`, 24 buckets).
    pub fn capacity() -> i64 {
        MekanismConfig::gear().flamethrower_capacity.get()
    }

    /// The fill rate the creative-tab variant uses (`gear.flamethrowerFillRate`).
    pub fn fill_rate() -> i32 {
        MekanismConfig::gear().flamethrower_fill_rate.get()
    }

    /// Whether a flame destroys the items it passes (`gear.flamethrowerDestroyItems`).
    pub fn destroys_items() -> bool {
        MekanismConfig::gear().flamethrower_destroy_items.get()
    }

    /// The item declaration: one item, rare, holding hydrogen, mode combat.
    pub fn declaration(&self) -> Item {
        declare(
            "mekanism:flamethrower",
            "minecraft:stick",
            Some(1),
            Some(Rarity::Rare),
            vec![(
                "mekanism:flamethrower_mode".to_owned(),
                Some(mod_api::Tag::String(mod_api::JavaString::from(
                    FlamethrowerMode::Combat.serialized_name(),
                ))),
            )],
        )
    }

    /// The stack's mode (`getMode`).
    pub fn mode(stack: &mod_api::ItemStackView<'_>) -> FlamethrowerMode {
        stack
            .get(&FLAMETHROWER_MODE)
            .unwrap_or(FlamethrowerMode::Combat)
    }

    /// Whether the stack holds hydrogen (`IChemicalItem.hasChemical`, `ItemFlamethrower.java:77,86`).
    ///
    /// `use` / `useOn` start a use only when the tank holds at least 1 mB of `mekanism:hydrogen`;
    /// `onUseTick` then extracts 1 mB per tick and releases use once the tank runs dry.
    pub fn has_fuel(stack: &ItemStack) -> bool {
        stack
            .get(&descriptors::ATTACHED_CHEMICALS)
            .is_some_and(|tanks| {
                tanks.get(0).is_some_and(|tank| {
                    tank.amount() > 0
                        && tank
                            .resource()
                            .is_some_and(|res| res.id().as_str() == CHEMICAL)
                })
            })
    }

    /// Server-side `IChemicalItem.hasChemical(ItemAccess)` check against `place`'s registered
    /// `ITEM_CHEMICALS` handler, falling back to [`Self::has_fuel`] only if no capability is
    /// installed on a bare fixture stack.
    pub fn has_fuel_in_place(
        host: &mut dyn ServerHost,
        place: &ItemPlace,
        stack: &ItemStack,
    ) -> bool {
        let Some(hydrogen) =
            ChemicalResource::of(Identifier::parse(CHEMICAL).expect("mekanism:hydrogen is valid"))
        else {
            return false;
        };
        if place
            .capability(host, &mekanism_api::chemical::ITEM_CHEMICALS)
            .is_some()
        {
            mekanism_util::chemical::has_chemical_of_type(host, place, &hydrogen)
        } else {
            Self::has_fuel(stack)
        }
    }

    /// Builds the flamethrower's component-backed hydrogen tank (`MekanismItems.java:226–230`):
    /// internal storage (external fill up to `flamethrowerFillRate`, no external extraction),
    /// capacity `flamethrowerCapacity`, accepting only `mekanism:hydrogen`.
    ///
    /// Pass `AutomationType::External` for the `ITEM_CHEMICALS` item capability and
    /// `AutomationType::Manual` for held firing (`ItemFlamethrower.java:107`'s
    /// `AutomatedResourceHandler.manual(...)`).
    pub fn chemical_handler(
        place: ItemPlace,
        automation: AutomationType,
    ) -> ComponentBackedResourceHandler<ChemicalResource> {
        let access = ComponentBackedAccess::new(place, None);
        ComponentBackedResourceHandler::new(access, 1, move |place, index| {
            Arc::new(ComponentBackedResourceContainer::new(
                place,
                ComponentId::new("mekanism:chemicals").expect("valid component id"),
                Arc::new(ChemicalResourceCodec),
                Arc::new(|_| Some(AttachedResources::with_empty_slots(1))),
                index,
                // `ChemicalTanksBuilder.addInternalStorage`: external machines may fill, never drain.
                Arc::new(|_, auto| !auto.is_external()),
                Arc::new(|_, _| true),
                Arc::new(|_, chem: &ChemicalResource| chem.id().as_str() == CHEMICAL),
                Arc::new(|_| Self::capacity()),
                Some(Box::new(manual_bypass_rate_limit(|| 0, Self::fill_rate))),
                None,
            ))
        })
        .with_automation_type(automation)
    }

    /// Whether a use starts (`use`): the tank has fuel.
    pub const fn starts_use(has_fuel: bool) -> bool {
        has_fuel
    }

    /// Whether a tick of use keeps the flame going (`onUseTick`): a unit of fuel was taken.
    pub const fn keeps_burning(extracted: i32) -> bool {
        extracted > 0
    }
}

/// Outcome of one server `on_use_tick` fuel-and-spawn step (`ItemFlamethrower.java:95–136`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlamethrowerTickOutcome {
    /// Tank ran out of hydrogen, fuel is unregistered, or user is not a player; use released.
    ReleasedNoFuel,
    /// Flame spawned (or hit a wall on spawn); `gas_spent` is `true` in survival/adventure and
    /// `false` in creative.
    Fired {
        outcome: FlameSpawnOutcome,
        gas_spent: bool,
    },
    /// Flame spawn failed (e.g. unloaded chunk); any tentative fuel debit was rolled back.
    SpawnAborted,
}

/// The flamethrower's [`ItemPart`]: hydrogen bar, infinite hold duration, right-click use, and
/// per-tick flame spawning with transactional gas debit (`ItemFlamethrower.java:69–151`).
#[derive(Clone, Debug)]
pub struct FlamethrowerPart {
    /// The tank's capacity in mB.
    pub capacity: i64,
    /// Resolved `mekanism:flame` handles used to spawn flames during `on_use_tick`.
    pub flame: Option<FlameHandles>,
}

impl FlamethrowerPart {
    /// Builds a flamethrower Part with `capacity` and resolved `flame` handles.
    pub const fn new(capacity: i64, flame: FlameHandles) -> Self {
        Self {
            capacity,
            flame: Some(flame),
        }
    }

    /// Runs `ItemFlamethrower.onUseTick` on the server (`ItemFlamethrower.java:95–136`).
    pub fn server_use_tick(
        &self,
        host: &mut dyn ServerHost,
        stack: &ItemStack,
        entity_id: Option<i32>,
        remaining: i32,
    ) -> FlamethrowerTickOutcome {
        let entity = entity_id
            .and_then(|raw| (raw >= 0).then_some(raw as u32))
            .and_then(|id| host.entity(id));
        let living = entity.and_then(|e| host.living(e));

        let release = |host: &mut dyn ServerHost, living: Option<mod_api::LivingRef>| {
            if let Some(living) = living {
                // Release bool reports whether an active use was stopped.
                let _ = living.release_using_item(host);
            }
            FlamethrowerTickOutcome::ReleasedNoFuel
        };

        if remaining < 0 {
            return release(host, living);
        }
        let (Some(entity), Some(living)) = (entity, living) else {
            return release(host, living);
        };
        let Some(player) = living.player(host) else {
            return release(host, Some(living));
        };
        let Some(level) = entity.level(host) else {
            return release(host, Some(living));
        };
        let Some(hand) = living.used_item_hand(host) else {
            return release(host, Some(living));
        };
        let Some(flame_handles) = &self.flame else {
            log::error!("mekanism: flamethrower used before flame handles were registered");
            return release(host, Some(living));
        };

        let hydrogen_id = Identifier::parse(CHEMICAL).expect("mekanism:hydrogen is valid");
        let fuel = match mekanism_util::chemical::get_resource(host, level, &hydrogen_id) {
            Ok(Some(resource)) => resource,
            Ok(None) => return release(host, Some(living)),
            Err(error) => {
                log::error!("mekanism: flamethrower hydrogen datapack lookup failed: {error:?}");
                return release(host, Some(living));
            }
        };

        let place = ItemPlace::PlayerHand {
            player: player.uuid(),
            hand,
        };
        let handler = Flamethrower::chemical_handler(place, AutomationType::Manual);
        let mode = Flamethrower::mode(&ItemStackView::from_stack(stack));
        let playing = mekanism_util::mekanism::is_playing_mode(host, player);

        if playing {
            #[derive(Debug)]
            enum Abort {
                NoFuel,
                SpawnFailed,
            }
            match host.transaction(|host, tx| {
                let extracted = match handler.extract(host, tx, &fuel, 1) {
                    Ok(n) => n,
                    Err(error) => {
                        log::error!("mekanism: flamethrower gas extract failed: {error:?}");
                        return Err(Abort::NoFuel);
                    }
                };
                if extracted == 0 {
                    return Err(Abort::NoFuel);
                }
                let Some(outcome) = flame_handles.spawn_from_owner(host, level, entity, hand, mode)
                else {
                    return Err(Abort::SpawnFailed);
                };
                Ok(outcome)
            }) {
                Ok(outcome) => FlamethrowerTickOutcome::Fired {
                    outcome,
                    gas_spent: true,
                },
                Err(TransactionError::Aborted(Abort::NoFuel)) => release(host, Some(living)),
                Err(TransactionError::Aborted(Abort::SpawnFailed)) => {
                    FlamethrowerTickOutcome::SpawnAborted
                }
                Err(error) => {
                    log::error!("mekanism: flamethrower transaction failed: {error:?}");
                    FlamethrowerTickOutcome::SpawnAborted
                }
            }
        } else {
            // `ItemFlamethrower.java:114–126`: creative still requires at least 1 mB hydrogen
            // in the tank (simulated extraction), spawns the flame, and does NOT commit the debit.
            let has_unit = match host.transaction(|host, tx| -> Result<(), u32> {
                let extracted = match handler.extract(host, tx, &fuel, 1) {
                    Ok(n) => n,
                    Err(error) => {
                        log::error!(
                            "mekanism: flamethrower simulated gas extract failed: {error:?}"
                        );
                        0
                    }
                };
                Err(extracted)
            }) {
                Err(TransactionError::Aborted(n)) => n > 0,
                Err(error) => {
                    log::error!("mekanism: flamethrower simulated transaction failed: {error:?}");
                    false
                }
                Ok(()) => false,
            };
            if !has_unit {
                return release(host, Some(living));
            }
            match host.transaction(|host, _tx| {
                flame_handles
                    .spawn_from_owner(host, level, entity, hand, mode)
                    .ok_or(())
            }) {
                Ok(outcome) => FlamethrowerTickOutcome::Fired {
                    outcome,
                    gas_spent: false,
                },
                Err(TransactionError::Aborted(())) => FlamethrowerTickOutcome::SpawnAborted,
                Err(error) => {
                    log::error!(
                        "mekanism: creative flamethrower spawn transaction failed: {error:?}"
                    );
                    FlamethrowerTickOutcome::SpawnAborted
                }
            }
        }
    }
}

#[mod_api::sunrise_part]
impl ItemPart for FlamethrowerPart {
    fn item_bar(&self, host: &dyn mod_api::ClientHost, event: &mut ItemBarEvent<'_>) {
        *event.bar = ChemicalArmor::stack_bar(host, event.stack, self.capacity);
    }

    fn use_duration(&self, _host: &dyn Host, event: &mut UseDurationEvent<'_>) {
        // `ItemFlamethrower.java:70–72`: APPROXIMATELY_INFINITE_USE_DURATION (72000).
        // Returning 0 when empty prevents Sunrise's generic `start_mod_use` fallback from starting
        // a use after `use_item` returns `Pass`.
        if Flamethrower::has_fuel(event.stack) {
            event.duration = APPROXIMATELY_INFINITE_USE_DURATION;
        }
    }

    fn use_on(&self, side: HostSide<'_>, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        match side {
            HostSide::Server(host) => {
                let Some(player) = host.player(event.player) else {
                    return Some(InteractionResult::Pass);
                };
                let place = ItemPlace::PlayerHand {
                    player: player.uuid(),
                    hand: event.hand,
                };
                if Flamethrower::has_fuel_in_place(host, &place, event.stack) {
                    let Some(living) = player
                        .body(host)
                        .and_then(|body| host.living(body.entity()))
                    else {
                        return Some(InteractionResult::Pass);
                    };
                    // Start-use bool reports whether the entity began using the item.
                    let _ = living.start_using_item(host, event.hand);
                    Some(InteractionResult::Consume)
                } else {
                    Some(InteractionResult::Pass)
                }
            }
            HostSide::Client(_) => {
                if Flamethrower::has_fuel(event.stack) {
                    Some(InteractionResult::Consume)
                } else {
                    Some(InteractionResult::Pass)
                }
            }
        }
    }

    fn use_item(
        &self,
        side: HostSide<'_>,
        event: &mut UseItemEvent<'_>,
    ) -> Option<InteractionResult> {
        match side {
            HostSide::Server(host) => {
                let Some(player) = host.player(event.player) else {
                    return Some(InteractionResult::Pass);
                };
                let place = ItemPlace::PlayerHand {
                    player: player.uuid(),
                    hand: event.hand,
                };
                if Flamethrower::has_fuel_in_place(host, &place, event.stack) {
                    let Some(living) = player
                        .body(host)
                        .and_then(|body| host.living(body.entity()))
                    else {
                        return Some(InteractionResult::Pass);
                    };
                    // Stat bool reports whether the player's counter could be updated.
                    let _ = player.award_stat(host, StatType::Used, FLAMETHROWER_ID, 1);
                    // Start-use bool reports whether the entity began using the item.
                    let _ = living.start_using_item(host, event.hand);
                    Some(InteractionResult::Success)
                } else {
                    Some(InteractionResult::Pass)
                }
            }
            HostSide::Client(_) => {
                if Flamethrower::has_fuel(event.stack) {
                    Some(InteractionResult::Success)
                } else {
                    Some(InteractionResult::Pass)
                }
            }
        }
    }

    fn on_use_tick(&self, side: HostSide<'_>, event: &mut OnUseTickEvent<'_>) {
        if let HostSide::Server(host) = side {
            // Outcome enum is inspected by callers/tests; engine hook has no return value.
            let _outcome = self.server_use_tick(host, event.stack, event.entity, event.remaining);
        }
    }
}

impl ChemicalItem for Flamethrower {
    fn chemical_type(&self) -> &'static str {
        CHEMICAL
    }
}

impl HudProvider for Flamethrower {
    /// `addHUDStrings`: the stored fuel (or "no chemical") and the mode.
    fn add_hud_strings(&self, lines: &mut Vec<Text>, stack: &ItemStack, _slot: EquipmentSlot) {
        let stored = ChemicalArmor::stored(stack);
        if stored > 0 {
            lines.push(stored_line(stored));
        } else {
            lines.push(crate::declar::colored(
                Text::translate(
                    lang::FLAMETHROWER_STORED,
                    vec![Text::translate(lang::NO_CHEMICAL, Vec::new())],
                ),
                EnumColor::Gray,
            ));
        }
        lines.push(mode_line(Self::mode(&mod_api::ItemStackView::from_stack(
            stack,
        ))));
    }
}

/// `MekanismLang.FLAMETHROWER_STORED` with the amount, orange on grey.
pub fn stored_line(stored: i64) -> Text {
    crate::declar::colored(
        Text::translate(
            lang::FLAMETHROWER_STORED,
            vec![crate::declar::colored(
                Text::literal(stored.to_string()),
                EnumColor::Orange,
            )],
        ),
        EnumColor::Gray,
    )
}

/// `MekanismLang.MODE` with the mode's own text.
pub fn mode_line(mode: FlamethrowerMode) -> Text {
    Text::translate(lang::MODE, vec![mode.text()])
}

impl ModeItem for Flamethrower {
    fn mode_component(&self) -> &'static str {
        "mekanism:flamethrower_mode"
    }
}

impl ModeChange for Flamethrower {
    /// `changeMode`: step the mode and write it.
    fn change_mode(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        place: &ItemPlace,
        _player: PlayerRef,
        shift: i32,
        _display: DisplayChange,
    ) -> Result<(), mod_api::ItemPlaceEditError> {
        let Some(current) = place.with_stack(host, |stack| Flamethrower::mode(&stack)) else {
            return Ok(());
        };
        let new_mode = current.adjust(shift as isize);
        if new_mode == current {
            return Ok(());
        }
        mekanism_items::interfaces::mode::set_held_mode(
            host,
            tx,
            place,
            &FLAMETHROWER_MODE,
            new_mode,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_are_mekanisms_three_and_step_in_order() {
        assert_eq!(FlamethrowerMode::ALL.len(), 3);
        assert_eq!(FlamethrowerMode::Combat.serialized_name(), "combat");
        assert_eq!(FlamethrowerMode::Heat.serialized_name(), "heat");
        assert_eq!(FlamethrowerMode::Inferno.serialized_name(), "inferno");
        assert_eq!(FlamethrowerMode::Combat.adjust(1), FlamethrowerMode::Heat);
        assert_eq!(
            FlamethrowerMode::Inferno.adjust(1),
            FlamethrowerMode::Combat
        );
        assert_eq!(
            FlamethrowerMode::Combat.adjust(-1),
            FlamethrowerMode::Inferno
        );
    }

    #[test]
    fn a_use_needs_fuel_and_a_tick_needs_a_unit() {
        assert!(Flamethrower::starts_use(true));
        assert!(!Flamethrower::starts_use(false));
        assert!(Flamethrower::keeps_burning(1));
        assert!(!Flamethrower::keeps_burning(0));
        assert_eq!(
            MekanismConfig::gear().flamethrower_capacity.default_value(),
            24_000
        );
    }
}
