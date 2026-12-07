// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The module's single data component, `mekanismtools:hp`, and the durability tooltip it adds
//! (`mekanism.tools.common.registries.ToolsDataComponents`).
//!
//! Java registers `DISPLAY_HP` as a unit component and `registerComponentAppenderBefore(DISPLAY_HP,
//! DataComponents.UNBREAKABLE, …)`: a tooltip line `tooltip.mekanismtools.hp` holding the item's
//! remaining hit points, just before vanilla's unbreakable line, when
//! `tools-client.toml`'s `displayDurabilityTooltips` is on and the stack is damageable.

use crate::config::ToolsConfigs;
use crate::lang;
use mekanism_components::registry::UnitComponent;
use mod_api::{ClientHost, ItemStack, Text, TooltipAppendContext, TooltipAppender};

/// `ToolsDataComponents.DISPLAY_HP`: `mekanismtools:hp`, a unit.
pub const HP: UnitComponent = UnitComponent("mekanismtools:hp");

/// The `mekanismtools:hp` tooltip appender (`ToolsDataComponents.registerTooltipAppenders`).
#[derive(Clone, Copy, Debug, Default)]
pub struct HpTooltip;

impl HpTooltip {
    /// The line for a stack whose maximum durability is `max_damage` and which has taken
    /// `damage`: `tooltip.mekanismtools.hp` with the remaining hit points.
    pub fn line(max_damage: u32, damage: u32) -> Text {
        Text::translate(
            lang::HP,
            vec![Text::literal(max_damage.saturating_sub(damage).to_string())],
        )
    }
}

impl TooltipAppender for HpTooltip {
    /// `stack.isDamageableItem()` and the client config's toggle, then the line.
    fn append(
        &self,
        host: &dyn ClientHost,
        stack: &ItemStack,
        _context: &TooltipAppendContext,
        lines: &mut Vec<(Text, u32)>,
    ) {
        if !ToolsConfigs::client().display_durability_tooltips.get() {
            return;
        }
        let Some(max_damage) = host.max_damage(stack.item()) else {
            return;
        };
        lines.push((Self::line(max_damage, stack.damage()), u32::MAX));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_component_is_mekanismtools_hp() {
        // `DataComponentDeferredRegister(MekanismTools.MODID).registerUnit("hp")`.
        assert_eq!(mod_api::Component::id(&HP), "mekanismtools:hp");
    }

    #[test]
    fn the_line_shows_remaining_hit_points() {
        // `stack.getMaxDamage() - stack.getDamageValue()`.
        assert_eq!(
            HpTooltip::line(1_024, 24),
            Text::translate("tooltip.mekanismtools.hp", vec![Text::literal("1000")])
        );
        // A stack at or past its limit shows zero rather than wrapping.
        assert_eq!(
            HpTooltip::line(10, 12),
            Text::translate("tooltip.mekanismtools.hp", vec![Text::literal("0")])
        );
    }
}
