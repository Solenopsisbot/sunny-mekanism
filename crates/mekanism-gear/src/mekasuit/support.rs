// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The modules that feed the wearer and the suit: charge distribution, electrolytic breathing,
//! nutritional injection, vision enhancement, and the laser dissipation marker.

use crate::mekasuit::config;
use mekanism_api::chemical::{ChemicalInstance, ITEM_CHEMICALS, ids as chemical_ids};
use mekanism_api::gear::{AnyModule, CustomModule, HudElement};
use mekanism_api::math::multiply_clamped_i64;
use mekanism_config::MekanismConfig;
use mod_api::{
    FluidResource, Hand, Host, HostTransaction, ITEM_ENERGY, ITEM_FLUIDS, Identifier, ItemPlace,
    ItemStack, PlayerRef, ServerHost, TransactionContext, TransactionError,
};
use std::ops::ControlFlow;
use std::sync::LazyLock;

/// `ModuleChargeDistributionUnit`: keeps the worn pieces and the inventory charged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChargeDistributionUnit {
    /// `charge_suit`: balance energy across the worn pieces.
    pub charge_suit: bool,
    /// `charge_inventory`: charge held items from the suit.
    pub charge_inventory: bool,
}

impl ChargeDistributionUnit {
    /// Builds the module from its configs.
    pub fn new(module: &dyn AnyModule) -> Self {
        Self {
            charge_suit: module.boolean_config_or_false(&config::id(config::CHARGE_SUIT)),
            charge_inventory: module.boolean_config_or_false(&config::id(config::CHARGE_INVENTORY)),
        }
    }

    /// The most energy the unit moves into the inventory per tick
    /// (`mekaSuitInventoryChargeRate`).
    pub fn inventory_charge_rate() -> i32 {
        MekanismConfig::gear().meka_suit_inventory_charge_rate.get()
    }

    /// How much energy one tick takes from the suit: as much as it has, capped at the rate
    /// (`Math.min(energyHandler.getAmountAsInt(), mekaSuitInventoryChargeRate)`).
    pub fn inventory_charge_available(stored: u32) -> u32 {
        stored.min(Self::inventory_charge_rate().max(0) as u32)
    }

    /// Whether the suit itself should be balanced (`chargeSuit`).
    pub const fn charges_suit(&self) -> bool {
        self.charge_suit
    }

    /// Whether the inventory should be charged (`chargeInventory`).
    pub const fn charges_inventory(&self) -> bool {
        self.charge_inventory
    }

    /// Computes fair water-filled target energy per armor piece (`EmitUtils.sendToAcceptors` over
    /// `EnergySaveTarget`, `ModuleChargeDistributionUnit.java:70-84`).
    pub fn distribute_suit_targets(capacities: &[u64], total_energy: u64) -> Vec<u64> {
        let mut targets = vec![0_u64; capacities.len()];
        let mut remaining = total_energy;
        let mut active = Vec::with_capacity(capacities.len());
        while remaining > 0 {
            active.clear();
            for (i, &cap) in capacities.iter().enumerate() {
                if targets[i] < cap {
                    active.push(i);
                }
            }
            if active.is_empty() {
                break;
            }
            let count = active.len() as u64;
            let share = remaining / count;
            let extra = remaining % count;
            let mut progress = 0_u64;
            for (pos, &i) in active.iter().enumerate() {
                let want = share + u64::from((pos as u64) < extra);
                let add = want.min(capacities[i] - targets[i]);
                targets[i] += add;
                remaining -= add;
                progress += add;
            }
            if progress == 0 {
                break;
            }
        }
        targets
    }

    fn charge_inventory(
        handler: &dyn mod_api::EnergyHandler,
        player: PlayerRef,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) {
        // ModuleChargeDistributionUnit.java:87-111
        let stored = handler.amount(host).clamp(0, i64::from(u32::MAX)) as u32;
        let mut available = Self::inventory_charge_available(stored);
        if available == 0 {
            return;
        }
        available = match host.transaction(|host, sim_tx| {
            let extracted = handler.extract(host, sim_tx, available).map_err(Err)?;
            Err::<(), _>(Ok(extracted))
        }) {
            Err(TransactionError::Aborted(Ok(extracted))) => extracted,
            Err(TransactionError::Aborted(Err(error))) => {
                log::warn!("charge distribution inventory simulation failed: {error:?}");
                return;
            }
            Err(error) => {
                log::warn!("charge distribution inventory simulation failed: {error:?}");
                return;
            }
            Ok(()) => 0,
        };
        if available == 0 {
            return;
        }
        let uuid = player.uuid();
        let hands = [
            ItemPlace::PlayerHand {
                player: uuid,
                hand: Hand::Main,
            },
            ItemPlace::PlayerHand {
                player: uuid,
                hand: Hand::Off,
            },
        ];
        match mekanism_util::energy::charge_contents(
            host,
            tx,
            handler,
            hands.len(),
            |i| hands[i].clone(),
            available,
            None,
        ) {
            Ok(charged) => available = available.saturating_sub(charged),
            Err(error) => {
                log::warn!("charge distribution hand charging failed: {error:?}");
                return;
            }
        }
        if available > 0 {
            let selected = player.selected_slot(host);
            if let Err(error) = mekanism_util::energy::charge_contents(
                host,
                tx,
                handler,
                36,
                |slot| ItemPlace::PlayerSlot {
                    player: uuid,
                    slot: slot as i32,
                },
                available,
                selected,
            ) {
                log::warn!("charge distribution main-inventory charging failed: {error:?}");
            }
        }
    }

    fn charge_suit(player: PlayerRef, host: &mut dyn ServerHost, tx: &TransactionContext) {
        // ModuleChargeDistributionUnit.java:53-85
        if !host.transaction_matches(Some(tx)) {
            log::error!("invalid parent transaction for charge distribution suit balance");
            return;
        }
        let uuid = player.uuid();
        let mut handlers = Vec::with_capacity(4);
        let mut currents = Vec::with_capacity(4);
        let mut capacities = Vec::with_capacity(4);
        let mut total_energy = 0_u64;
        for slot in 100_i32..=103 {
            let place = ItemPlace::PlayerSlot { player: uuid, slot };
            if let Some(handler) = place.capability(host, &ITEM_ENERGY) {
                let (Ok(amount), Ok(cap)) = (
                    u64::try_from(handler.amount(host)),
                    u64::try_from(handler.capacity(host)),
                ) else {
                    log::warn!("Cannot balance worn armor with negative energy or capacity.");
                    return;
                };
                match total_energy.checked_add(amount) {
                    Some(sum) => total_energy = sum,
                    None => {
                        log::warn!(
                            "Failed to distribute energy across worn armor due to u64 overflow."
                        );
                        return;
                    }
                }
                handlers.push(handler);
                currents.push(amount);
                capacities.push(cap);
            }
        }
        if handlers.len() <= 1 || total_energy == 0 {
            return;
        }
        let targets = Self::distribute_suit_targets(&capacities, total_energy);
        if currents == targets {
            return;
        }
        let expected_move: u64 = currents
            .iter()
            .zip(targets.iter())
            .filter_map(|(&cur, &target)| cur.checked_sub(target))
            .sum();
        if expected_move == 0 {
            return;
        }
        let result = host.transaction(|host, sub_tx| {
            let mut extracted_total = 0_u64;
            for (i, (&cur, &target)) in currents.iter().zip(targets.iter()).enumerate() {
                if cur > target {
                    let mut left = cur - target;
                    while left > 0 {
                        let chunk = left.min(u64::from(u32::MAX)) as u32;
                        let got = handlers[i].extract(host, sub_tx, chunk).map_err(|err| {
                            format!("extract failed on armor slot {i}: {err:?}")
                        })?;
                        if got == 0 {
                            break;
                        }
                        extracted_total += u64::from(got);
                        left -= u64::from(got);
                    }
                }
            }
            let mut inserted_total = 0_u64;
            for (i, (&cur, &target)) in currents.iter().zip(targets.iter()).enumerate() {
                if target > cur {
                    let mut left = target - cur;
                    while left > 0 {
                        let chunk = left.min(u64::from(u32::MAX)) as u32;
                        let put = handlers[i].insert(host, sub_tx, chunk).map_err(|err| {
                            format!("insert failed on armor slot {i}: {err:?}")
                        })?;
                        if put == 0 {
                            break;
                        }
                        inserted_total += u64::from(put);
                        left -= u64::from(put);
                    }
                }
            }
            if extracted_total == expected_move && inserted_total == expected_move {
                Ok(())
            } else {
                Err(format!(
                    "expected to redistribute {expected_move}, extracted {extracted_total}, inserted {inserted_total}"
                ))
            }
        });
        if let Err(error) = result {
            log::warn!(
                "Failed to distribute {} energy across {} pieces of armor: {:?}",
                total_energy,
                handlers.len(),
                error
            );
        }
    }
}

impl CustomModule for ChargeDistributionUnit {
    fn tick_server(
        &self,
        module: &dyn AnyModule,
        item_place: &ItemPlace,
        player: PlayerRef,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) {
        // ModuleChargeDistributionUnit.java:38-51
        if self.charge_inventory
            && let Some(handler) = module.energy_handler(host, item_place, true)
        {
            Self::charge_inventory(&handler, player, host, tx);
        }
        if self.charge_suit {
            Self::charge_suit(player, host, tx);
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// `ModuleElectrolyticBreathingUnit`: turns hydrogen back into air.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ElectrolyticBreathingUnit {
    /// `breathing.held`: also fill a held item's hydrogen tank.
    pub fill_held: bool,
}

impl ElectrolyticBreathingUnit {
    /// Builds the module from its configs.
    pub fn new(module: &dyn AnyModule) -> Self {
        Self {
            fill_held: module.boolean_config_or_false(&config::id(config::FILL_HELD)),
        }
    }

    /// The air the unit restores per tick at `installed` units (`(int) Math.pow(2, installed)`).
    pub fn max_rate(installed: u32) -> i32 {
        let rate = mod_api::java_math::pow(2.0, f64::from(installed));
        mekanism_api::math::clamp_to_int(rate)
    }

    /// The rate while it rains instead of being submerged: half (`getMaxRate(module) / 2`).
    pub fn rain_rate(installed: u32) -> i32 {
        Self::max_rate(installed) / 2
    }

    /// The `0.11` water height the mask's bottom has to reach
    /// (`entry.getValue().getMaxHeight() >= 0.11`).
    pub const MIN_WATER_HEIGHT: f64 = 0.11;

    /// The hydrogen a tick spends for `used` air: two units per air, i.e.
    /// `multiplyClamped(2, hydrogen.fuelEnergyDensity)` per air point through the energy rate.
    pub fn hydrogen_per_air() -> i32 {
        2
    }

    /// `Math.max(Mth.ceil(hydrogenUsed / 2D), oxygenUsed)`: the air restored for the hydrogen
    /// burned.
    pub fn air_restored(hydrogen_used: u32, oxygen_used: i32) -> i32 {
        crate::ceil_f64(f64::from(hydrogen_used) / 2.0)
            .max(0)
            .max(oxygen_used)
    }

    /// The air the wearer is missing (`player.getMaxAirSupply() - player.getAirSupply()`).
    pub fn missing_air(max_air: i32, air: i32) -> i32 {
        (max_air - air).max(0)
    }

    fn check_chest_plate(host: &mut dyn ServerHost, place: &ItemPlace) -> bool {
        // ModuleElectrolyticBreathingUnit.java:104-109
        static JETPACK_UNIT: LazyLock<Identifier> = LazyLock::new(|| {
            Identifier::parse(crate::item::mekasuit::JETPACK_UNIT).expect("static id")
        });
        let Some(stack) = place.with_stack(host, |view| view.project()).flatten() else {
            return false;
        };
        if let Some(container) =
            crate::component::ModuleContainerCodec.read_from_stack(host, &stack)
        {
            container.has(&JETPACK_UNIT)
        } else {
            true
        }
    }

    fn mask_submerged_in_water(host: &dyn Host, entity: mod_api::EntityRef) -> bool {
        // ModuleElectrolyticBreathingUnit.java:48-59
        if entity.is_under_water(host) == Some(true) {
            return true;
        }
        let mut water_height = 0.0_f64;
        let visited = entity.visit_fluid_heights(host, &mut |fluid, height| {
            if fluid == "minecraft:water" {
                water_height = water_height.max(height);
            }
            ControlFlow::Continue(())
        });
        if visited.is_err() || water_height <= 0.0 {
            return false;
        }
        match (entity.position(host), entity.eye_position(host)) {
            (Some(pos), Some(eye)) => {
                let eye_height = (eye[1] - pos[1]).max(0.0);
                let mask_bottom = (eye_height - 0.27).max(0.0);
                let submerged = (water_height - mask_bottom).clamp(0.0, 0.13);
                submerged >= Self::MIN_WATER_HEIGHT
            }
            _ => water_height >= Self::MIN_WATER_HEIGHT,
        }
    }
}

impl CustomModule for ElectrolyticBreathingUnit {
    fn tick_server(
        &self,
        module: &dyn AnyModule,
        item_place: &ItemPlace,
        player: PlayerRef,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) {
        // ModuleElectrolyticBreathingUnit.java:43-97
        let Some(body) = player.body(host) else {
            return;
        };
        let entity = body.entity();
        let Some(level) = player.level(host) else {
            return;
        };
        let installed = module.installed_count();
        let production_rate = if Self::mask_submerged_in_water(host, entity) {
            Self::max_rate(installed)
        } else if entity.position(host).is_some_and(|pos| {
            let block_pos = [
                pos[0].floor() as i32,
                pos[1].floor() as i32,
                pos[2].floor() as i32,
            ];
            level.is_raining_at(host, block_pos) == Some(true)
        }) {
            Self::rain_rate(installed)
        } else {
            0
        };
        if production_rate <= 0 {
            return;
        }
        static HYDROGEN_ID: LazyLock<Identifier> =
            LazyLock::new(|| Identifier::parse(chemical_ids::HYDROGEN).expect("static id"));
        let hydrogen = match mekanism_util::chemical::get_resource(host, level, &HYDROGEN_ID) {
            Ok(Some(res)) => res,
            Ok(None) => return,
            Err(error) => {
                log::warn!("electrolytic breathing failed to resolve hydrogen resource: {error:?}");
                return;
            }
        };
        let usage = multiply_clamped_i64(2, i64::from(hydrogen.fuel_energy_density(host)))
            .clamp(0, i64::from(u32::MAX)) as u32;
        let wearer = crate::damage::living_of(host, entity);
        let max_rate = module.energy_rate_limit(
            host,
            wearer,
            item_place,
            usage,
            production_rate as u32,
            Some(tx),
            true,
        ) as i32;
        if max_rate <= 0 {
            return;
        }
        let available_hydrogen = (2_i64 * i64::from(max_rate)).min(i64::from(u32::MAX)) as u32;
        let uuid = player.uuid();
        let chest_place = ItemPlace::PlayerSlot {
            player: uuid,
            slot: crate::item::mekasuit::MekaSuitPart::Chestplate.inventory_slot(),
        };
        let fill_held = self.fill_held;
        let result = host.transaction(|host, sub_tx| {
            let mut hydrogen_used = 0_u32;
            if Self::check_chest_plate(host, &chest_place)
                && let Some(cap) = chest_place.capability(host, &ITEM_CHEMICALS)
            {
                hydrogen_used = cap
                    .insert(host, sub_tx, &hydrogen, available_hydrogen)
                    .map_err(|err| format!("chestplate hydrogen insert failed: {err:?}"))?;
            }
            if fill_held && hydrogen_used < available_hydrogen {
                let hand_place = ItemPlace::PlayerHand {
                    player: uuid,
                    hand: Hand::Main,
                };
                if let Some(cap) = hand_place.capability(host, &ITEM_CHEMICALS) {
                    hydrogen_used += cap
                        .insert(host, sub_tx, &hydrogen, available_hydrogen - hydrogen_used)
                        .map_err(|err| format!("held hydrogen insert failed: {err:?}"))?;
                }
            }
            let (air, max_air) = match (entity.air_supply(host), entity.max_air_supply(host)) {
                (Some(air), Some(max_air)) => (air, max_air),
                _ => (0, 0),
            };
            let oxygen_used = max_rate.min(Self::missing_air(max_air, air));
            let used = Self::air_restored(hydrogen_used, oxygen_used);
            if used <= 0 {
                return Err(String::new());
            }
            let total_energy = multiply_clamped_i64(i64::from(usage), i64::from(used))
                .clamp(0, i64::from(u32::MAX)) as u32;
            if module.use_all_energy(host, wearer, item_place, total_energy, Some(sub_tx), true) {
                if oxygen_used > 0 {
                    // `set_air_supply` returns a changed/no-op bool.
                    let _changed = entity.set_air_supply(host, air + oxygen_used);
                }
                Ok(())
            } else {
                Err(String::new())
            }
        });
        if let Err(TransactionError::Aborted(msg)) = result {
            if !msg.is_empty() {
                log::warn!("electrolytic breathing tick aborted: {msg}");
            }
        } else if let Err(error) = result {
            log::warn!("electrolytic breathing tick failed: {error:?}");
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// `ModuleNutritionalInjectionUnit`: feeds the wearer from the helmet's paste tank.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NutritionalInjectionUnit;

impl NutritionalInjectionUnit {
    /// Vanilla's `FoodConstants.MAX_FOOD` (`20`).
    pub const MAX_FOOD: i32 = 20;

    /// The HUD icon (`mekanism:hud/nutritional_injection_unit`).
    pub const ICON: &'static str = "mekanism:hud/nutritional_injection_unit";

    /// The energy one point of food costs (`mekaSuitEnergyUsageNutritionalInjection`).
    pub fn energy_per_food() -> i32 {
        MekanismConfig::gear()
            .meka_suit_energy_usage_nutritional_injection
            .get()
    }

    /// The paste one point of food costs (`general.nutritionalPasteMBPerFood`).
    pub fn paste_per_food() -> i32 {
        MekanismConfig::general()
            .nutritional_paste_mb_per_food
            .get()
    }

    /// How much food the tank can fill (`missingFood * pastePerFood` paste extracted, then divided
    /// back down).
    pub fn food_to_fill(food_level: i32, paste_extracted: i32) -> i32 {
        let missing = (Self::MAX_FOOD - food_level).max(0);
        let per_food = Self::paste_per_food().max(1);
        let wanted = missing.saturating_mul(per_food);
        let used = paste_extracted.min(wanted);
        used / per_food
    }

    /// The saturation modifier the paste's consumption component declares
    /// (`general.nutritionalPasteSaturation`).
    pub fn saturation() -> f32 {
        MekanismConfig::general().nutritional_paste_saturation.get()
    }

    /// The paste fluid id (`MekanismFluids.NUTRITIONAL_PASTE`).
    pub const PASTE: &'static str = "mekanism:nutritional_paste";

    /// The ratio the HUD shows: the paste filled against the helmet's max storage.
    pub fn hud_ratio(stored: i64) -> f64 {
        let max = MekanismConfig::gear()
            .meka_suit_nutritional_max_storage
            .get();
        mekanism_api::math::divide_to_level(stored as f64, max as f64)
    }
}

impl CustomModule for NutritionalInjectionUnit {
    fn tick_server(
        &self,
        module: &dyn AnyModule,
        item_place: &ItemPlace,
        player: PlayerRef,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) {
        // ModuleNutritionalInjectionUnit.java:34-64
        if !mekanism_util::mekanism::is_playing_mode(host, player)
            || player.can_eat(host, false) != Some(true)
        {
            return;
        }
        let Some(fluid_handler) = item_place.capability(host, &ITEM_FLUIDS) else {
            return;
        };
        let Some(food) = player.food(host) else {
            return;
        };
        let missing_food = (Self::MAX_FOOD - food.level).max(0);
        if missing_food <= 0 {
            return;
        }
        let paste_per_food = Self::paste_per_food().max(1);
        let energy_usage = Self::energy_per_food().max(0) as u32;
        let fluid = match host.fluid_key(Self::PASTE) {
            Some(key) => mod_api::FluidIdentity::Resolved(key),
            None => mod_api::FluidIdentity::of_name(Self::PASTE).expect("static fluid id"),
        };
        let paste = FluidResource::of(&mod_api::FluidStack {
            fluid,
            amount: 1,
            components: None,
        });
        let Some(body) = player.body(host) else {
            return;
        };
        let wearer = crate::damage::living_of(host, body.entity());
        let wanted_paste = missing_food.saturating_mul(paste_per_food) as u32;
        let food_to_fill = match host.transaction(|host, sim_tx| {
            let extracted = fluid_handler
                .extract(host, sim_tx, &paste, wanted_paste)
                .map_err(|err| Err(format!("paste simulation failed: {err:?}")))?;
            let by_paste = extracted / (paste_per_food as u32);
            let limited = module.energy_rate_limit(
                host,
                wearer,
                item_place,
                energy_usage,
                by_paste,
                Some(sim_tx),
                true,
            );
            Err::<(), _>(Ok::<u32, String>(limited))
        }) {
            Err(TransactionError::Aborted(Ok(food_to_fill))) => food_to_fill,
            Err(TransactionError::Aborted(Err(msg))) => {
                log::warn!("nutritional injection simulation failed: {msg}");
                return;
            }
            Err(error) => {
                log::warn!("nutritional injection simulation failed: {error:?}");
                return;
            }
            Ok(()) => 0,
        };
        if food_to_fill == 0 {
            return;
        }
        if !host.transaction_matches(Some(tx)) {
            log::error!("invalid parent transaction for nutritional injection");
            return;
        }
        let paste_to_use = food_to_fill.saturating_mul(paste_per_food as u32);
        let energy_to_use = food_to_fill.saturating_mul(energy_usage);
        let result = host.transaction(|host, sub_tx| {
            let extracted = fluid_handler
                .extract(host, sub_tx, &paste, paste_to_use)
                .map_err(|err| format!("paste extract failed: {err:?}"))?;
            if extracted == paste_to_use
                && module.use_all_energy(
                    host,
                    wearer,
                    item_place,
                    energy_to_use,
                    Some(sub_tx),
                    true,
                )
            {
                // `feed` returns a changed/no-op bool.
                let _fed = player.feed(host, food_to_fill as i32, Self::saturation());
                Ok(())
            } else {
                Err(String::new())
            }
        });
        if let Err(TransactionError::Aborted(msg)) = result {
            if !msg.is_empty() {
                log::warn!("nutritional injection tick aborted: {msg}");
            }
        } else if let Err(error) = result {
            log::warn!("nutritional injection tick failed: {error:?}");
        }
    }

    fn add_hud_elements(
        &self,
        module: &dyn AnyModule,
        _container: &dyn mekanism_api::gear::ModuleContainer,
        _stack: &ItemStack,
        _player: PlayerRef,
        _host: &dyn Host,
        out: &mut Vec<Box<dyn HudElement>>,
    ) {
        if !module.is_enabled() {
            return;
        }
        // The stored paste is the helmet's fluid tank (A9's component); the fluid read is the
        // HUD pass's, which knows the item.
        out.push(Box::new(mekanism_api::gear::BasicHudElement::new(
            mod_api::Identifier::parse(Self::ICON).expect("static id"),
            mekanism_api::text::translate(crate::lang::MODULE_NUTRITIONAL_INJECTION),
            crate::mekasuit::hud_color_argb(mekanism_api::gear::HudColor::Regular),
        )));
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// `ModuleVisionEnhancementUnit`: pays energy for night vision, and toggles on a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VisionEnhancementUnit;

impl VisionEnhancementUnit {
    /// The energy one tick costs (`mekaSuitEnergyUsageVisionEnhancement`).
    pub fn energy_usage() -> i32 {
        MekanismConfig::gear()
            .meka_suit_energy_usage_vision_enhancement
            .get()
    }

    /// The HUD icon (`mekanism:hud/vision_enhancement_unit`).
    pub const ICON: &'static str = "mekanism:hud/vision_enhancement_unit";
}

impl CustomModule for VisionEnhancementUnit {
    fn tick_server(
        &self,
        module: &dyn AnyModule,
        item_place: &ItemPlace,
        player: PlayerRef,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) {
        let usage = Self::energy_usage().max(0) as u32;
        let Some(body) = player.body(host) else {
            return;
        };
        let wearer = crate::damage::living_of(host, body.entity());
        // Java's tick only pays the energy: night vision itself is a client effect it never
        // applies ("evaluate making the night vision module properly server side declarative").
        module.use_all_energy(host, wearer, item_place, usage, Some(tx), true);
    }

    fn can_change_mode_when_disabled(&self, _: &dyn AnyModule) -> bool {
        true
    }

    fn change_mode(
        &self,
        module: &dyn AnyModule,
        player: PlayerRef,
        item_place: &ItemPlace,
        _shift: i32,
        _display_change_message: bool,
        host: &mut dyn ServerHost,
        tx: Option<&TransactionContext>,
    ) {
        module.toggle_enabled(
            host,
            item_place,
            player,
            mekanism_api::text::translate(crate::lang::MODULE_VISION_ENHANCEMENT),
            tx,
        );
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// `ModuleLaserDissipationUnit`: a marker whose presence gives the piece its laser-dissipation
/// capability.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LaserDissipationUnit;

impl CustomModule for LaserDissipationUnit {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
