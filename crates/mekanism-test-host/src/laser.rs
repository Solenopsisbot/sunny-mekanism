// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Laser-specific level rule and damage invulnerability hooks for [`TestHost`].
//!
//! Shared entity/collision/item/living backends live in [`super::entities`].

use super::*;

impl LevelRulesBackend for TestHost {
    fn level_is_hardcore(&self, level: LevelRef) -> Option<bool> {
        self.is_open_level(level)
            .then(|| self.hardcore_levels.contains(&level))
    }

    fn level_game_rule_bool(&self, level: LevelRef, key: BoolGameRuleKey) -> Option<bool> {
        <FakeHost as LevelRulesBackend>::level_game_rule_bool(&self.fake, level, key)
    }

    fn level_game_rule_int(&self, level: LevelRef, key: IntGameRuleKey) -> Option<i32> {
        <FakeHost as LevelRulesBackend>::level_game_rule_int(&self.fake, level, key)
    }

    fn level_game_rule(
        &self,
        level: LevelRef,
        rule: &str,
    ) -> Result<Option<GameRuleValue>, LevelReadError> {
        <FakeHost as LevelRulesBackend>::level_game_rule(&self.fake, level, rule)
    }
}

impl EntityDamageBackend for TestHost {
    fn entity_invulnerable_to_damage(&self, entity: EntityRef, _damage_type: &str) -> Option<bool> {
        if self.sim.discarded.contains(&entity) || self.discarded_entities.contains(&entity) {
            return None;
        }
        Some(self.invulnerable_entities.contains(&entity))
    }
}
