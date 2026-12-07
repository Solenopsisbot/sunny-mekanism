// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Scripted advancement definitions and custom trigger evaluation for [`TestHost`].
//!
//! Mirrors Sunrise's `ServerGame::player_trigger_criterion`
//! (`crates/sunrise-gameplay/src/game/modding/native_criteria.rs:50-165`) and
//! `sunrise_sim::advancements::triggers::is_builtin_trigger` so sandbox tests can load carried
//! Mekanism advancement JSONs and assert live `PlayerRef::advancement_progress` without a running
//! game instance.

use mod_api::{
    AdvancementError, AdvancementProgress, CriterionContext, CriterionProgress, CriterionTest,
    CriterionTestError, EntityTypeKey, Host, Identifier, ItemStack, PlayerRef,
    TriggerCriterionError, prelude::*, serde_json::Value,
};
use std::collections::{HashMap, HashSet};

use crate::TestHost;

/// One criterion parsed from an advancement JSON file.
#[derive(Clone, Debug)]
pub struct TestCriterion {
    pub name: String,
    pub trigger: String,
    pub conditions: Value,
}

/// One loaded advancement definition for [`TestHost`].
#[derive(Clone, Debug)]
pub struct TestAdvancement {
    pub id: Identifier,
    pub criteria: Vec<TestCriterion>,
    pub requirements: Vec<Vec<String>>,
}

impl TestAdvancement {
    /// Parses a vanilla/Mekanism advancement JSON object into a [`TestAdvancement`].
    pub fn from_json(id: &str, json: &Value) -> Result<Self, String> {
        let id =
            Identifier::parse(id).map_err(|err| format!("invalid advancement id {id}: {err}"))?;
        let criteria_obj = json
            .get("criteria")
            .and_then(Value::as_object)
            .ok_or_else(|| format!("advancement {id} has no criteria object"))?;
        let mut criteria = Vec::with_capacity(criteria_obj.len());
        for (name, def) in criteria_obj {
            let trigger = def
                .get("trigger")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("advancement {id} criterion {name} has no trigger"))?
                .to_owned();
            let conditions = def.get("conditions").cloned().unwrap_or(Value::Null);
            criteria.push(TestCriterion {
                name: name.clone(),
                trigger,
                conditions,
            });
        }
        let requirements = match json.get("requirements") {
            Some(Value::Array(groups)) => {
                let mut parsed = Vec::with_capacity(groups.len());
                for group in groups {
                    let items = group.as_array().ok_or_else(|| {
                        format!("advancement {id} requirement group is not array")
                    })?;
                    let mut names = Vec::with_capacity(items.len());
                    for item in items {
                        let name = item
                            .as_str()
                            .ok_or_else(|| format!("advancement {id} requirement is not string"))?;
                        names.push(name.to_owned());
                    }
                    parsed.push(names);
                }
                parsed
            }
            None => criteria.iter().map(|c| vec![c.name.clone()]).collect(),
            Some(_) => return Err(format!("advancement {id} requirements is not an array")),
        };
        Ok(Self {
            id,
            criteria,
            requirements,
        })
    }

    pub(crate) fn progress(&self, granted: Option<&HashSet<String>>) -> AdvancementProgress {
        let criteria: Vec<CriterionProgress> = self
            .criteria
            .iter()
            .map(|c| {
                let obtained_at = granted
                    .is_some_and(|set| set.contains(&c.name))
                    .then(|| "2026-12-06 00:00:00 +0000".to_owned());
                CriterionProgress::new(c.name.clone(), obtained_at)
            })
            .collect();
        let completed_requirements = self
            .requirements
            .iter()
            .filter(|group| granted.is_some_and(|set| group.iter().any(|name| set.contains(name))))
            .count() as u32;
        let done = !self.requirements.is_empty()
            && completed_requirements as usize == self.requirements.len();
        AdvancementProgress::new(
            criteria,
            self.requirements.clone(),
            completed_requirements,
            done,
        )
    }

    pub(crate) fn is_done(&self, granted: Option<&HashSet<String>>) -> bool {
        !self.requirements.is_empty()
            && self
                .requirements
                .iter()
                .all(|group| granted.is_some_and(|set| group.iter().any(|name| set.contains(name))))
    }
}

/// Vanilla built-in trigger ids refused by `PlayerRef::trigger_criterion`
/// (`sunrise-sim/src/advancements/triggers.rs:5-70`).
pub(crate) fn is_builtin_trigger(id: &str) -> bool {
    let Some(path) = id.strip_prefix("minecraft:") else {
        return false;
    };
    matches!(
        path,
        "allay_drop_item_on_block"
            | "any_block_use"
            | "avoid_vibration"
            | "bee_nest_destroyed"
            | "bred_animals"
            | "brewed_potion"
            | "changed_dimension"
            | "channeled_lightning"
            | "construct_beacon"
            | "consume_item"
            | "crafter_recipe_crafted"
            | "cured_zombie_villager"
            | "default_block_use"
            | "effects_changed"
            | "enchanted_item"
            | "enter_block"
            | "entity_hurt_player"
            | "entity_killed_player"
            | "fall_after_explosion"
            | "fall_from_height"
            | "filled_bucket"
            | "fishing_rod_hooked"
            | "hero_of_the_village"
            | "impossible"
            | "inventory_changed"
            | "item_durability_changed"
            | "item_used_on_block"
            | "killed_by_arrow"
            | "kill_mob_near_sculk_catalyst"
            | "levitation"
            | "lightning_strike"
            | "location"
            | "nether_travel"
            | "placed_block"
            | "player_generates_container_loot"
            | "player_hurt_entity"
            | "player_interacted_with_entity"
            | "player_killed_entity"
            | "player_sheared_equipment"
            | "recipe_crafted"
            | "recipe_unlocked"
            | "ride_entity_in_lava"
            | "shot_crossbow"
            | "slept_in_bed"
            | "slide_down_block"
            | "spear_mobs"
            | "started_riding"
            | "summoned_entity"
            | "tame_animal"
            | "target_hit"
            | "thrown_item_picked_up_by_entity"
            | "thrown_item_picked_up_by_player"
            | "tick"
            | "used_ender_eye"
            | "used_totem"
            | "using_item"
            | "villager_trade"
            | "voluntary_exile"
    )
}

pub(crate) fn live_player(host: &TestHost, player: PlayerRef) -> bool {
    host.fake
        .player(player.uuid())
        .is_some_and(|live| live == player)
}

struct TestCriterionContext<'a> {
    conditions: &'a Value,
    host: &'a TestHost,
}

impl CriterionContext for TestCriterionContext<'_> {
    fn conditions(&self) -> &Value {
        self.conditions
    }

    fn item(&self, key: &str, stack: &ItemStack) -> Result<bool, CriterionTestError> {
        let Some(predicate) = self.conditions.get(key) else {
            return Ok(true);
        };
        if predicate.is_null() {
            return Ok(true);
        }
        let Some(id) = stack.item().id(self.host) else {
            return Err(CriterionTestError::Refused(
                "unregistered item key in criterion test".into(),
            ));
        };
        let Some(items) = predicate.get("items") else {
            return Ok(true);
        };
        Ok(matches_id_or_list(items, id, None))
    }

    fn entity_type(&self, key: &str, kind: EntityTypeKey) -> Result<bool, CriterionTestError> {
        let Some(id) = kind.id(self.host) else {
            return Err(CriterionTestError::Refused(
                "the game has no registered entity type for this key".into(),
            ));
        };
        let Some(predicate) = self.conditions.get(key) else {
            return Ok(true);
        };
        if predicate.is_null() {
            return Ok(true);
        }
        Ok(matches_id_or_list(
            predicate,
            id.as_str(),
            Some(&self.host.entity_type_tags),
        ))
    }
}

fn matches_id_or_list(
    predicate: &Value,
    actual_id: &str,
    tags: Option<&HashMap<String, HashSet<String>>>,
) -> bool {
    match predicate {
        Value::String(spec) => {
            if let Some(tag) = spec.strip_prefix('#') {
                let normalized = Identifier::parse(tag)
                    .map(|id| id.to_string())
                    .unwrap_or_else(|_| tag.to_owned());
                tags.and_then(|map| map.get(&normalized).or_else(|| map.get(tag)))
                    .is_some_and(|members| members.contains(actual_id))
            } else {
                Identifier::parse(spec)
                    .ok()
                    .zip(Identifier::parse(actual_id).ok())
                    .is_some_and(|(expected, actual)| expected == actual)
            }
        }
        Value::Array(items) => items
            .iter()
            .any(|item| matches_id_or_list(item, actual_id, tags)),
        _ => false,
    }
}

pub(crate) fn award(
    host: &mut TestHost,
    player: PlayerRef,
    id: &Identifier,
    criterion: Option<&str>,
) -> Result<bool, AdvancementError> {
    if host.is_client_side() {
        return Err(AdvancementError::NotServer);
    }
    if !live_player(host, player) {
        return Err(AdvancementError::PlayerUnavailable);
    }
    let Some(adv) = host.advancements.get(id).cloned() else {
        return Err(AdvancementError::UnknownAdvancement);
    };
    let set = host
        .advancement_grants
        .entry((player.uuid(), id.clone()))
        .or_default();
    match criterion {
        Some(name) => {
            if !adv.criteria.iter().any(|c| c.name == name) {
                return Err(AdvancementError::UnknownCriterion);
            }
            Ok(set.insert(name.to_owned()))
        }
        None => {
            if adv.is_done(Some(set)) {
                return Ok(false);
            }
            let mut changed = false;
            for c in &adv.criteria {
                if set.insert(c.name.clone()) {
                    changed = true;
                }
            }
            Ok(changed)
        }
    }
}

pub(crate) fn revoke(
    host: &mut TestHost,
    player: PlayerRef,
    id: &Identifier,
    criterion: Option<&str>,
) -> Result<bool, AdvancementError> {
    if host.is_client_side() {
        return Err(AdvancementError::NotServer);
    }
    if !live_player(host, player) {
        return Err(AdvancementError::PlayerUnavailable);
    }
    let Some(adv) = host.advancements.get(id) else {
        return Err(AdvancementError::UnknownAdvancement);
    };
    if let Some(name) = criterion
        && !adv.criteria.iter().any(|c| c.name == name)
    {
        return Err(AdvancementError::UnknownCriterion);
    }
    let Some(set) = host
        .advancement_grants
        .get_mut(&(player.uuid(), id.clone()))
    else {
        return Ok(false);
    };
    match criterion {
        Some(name) => Ok(set.remove(name)),
        None => {
            let had_any = !set.is_empty();
            set.clear();
            Ok(had_any)
        }
    }
}

pub(crate) fn trigger_criterion(
    host: &mut TestHost,
    player: PlayerRef,
    trigger: &Identifier,
    test: &mut dyn CriterionTest,
) -> Result<(), TriggerCriterionError> {
    if trigger.namespace().is_empty() || trigger.path().is_empty() {
        return Err(TriggerCriterionError::InvalidTrigger);
    }
    let trigger_id = trigger.as_str();
    if is_builtin_trigger(trigger_id) {
        return Err(TriggerCriterionError::BuiltinTrigger);
    }
    if host.is_client_side() {
        return Err(TriggerCriterionError::NotServer);
    }
    if !live_player(host, player) {
        return Err(TriggerCriterionError::PlayerUnavailable);
    }
    host.triggered_criteria
        .push((player.uuid(), trigger.clone()));
    let open: Vec<(Identifier, String, Value)> = host
        .advancements
        .values()
        .filter(|adv| {
            let granted = host
                .advancement_grants
                .get(&(player.uuid(), adv.id.clone()));
            !adv.is_done(granted)
        })
        .flat_map(|adv| {
            let granted = host
                .advancement_grants
                .get(&(player.uuid(), adv.id.clone()));
            adv.criteria
                .iter()
                .filter(move |c| {
                    c.trigger == trigger_id && !granted.is_some_and(|set| set.contains(&c.name))
                })
                .map(|c| (adv.id.clone(), c.name.clone(), c.conditions.clone()))
        })
        .collect();
    for (adv_id, criterion_name, conditions) in open {
        let matched = {
            let context = TestCriterionContext {
                conditions: &conditions,
                host: &*host,
            };
            test.test(&context).map_err(TriggerCriterionError::Test)?
        };
        if matched {
            host.advancement_grants
                .entry((player.uuid(), adv_id))
                .or_default()
                .insert(criterion_name);
        }
    }
    Ok(())
}
