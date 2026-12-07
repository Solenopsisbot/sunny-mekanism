// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The digital miner's own GUI arms: `TileEntityDigitalMiner`'s half of
//! `PacketGuiInteract.GuiInteraction`.
//!
//! Java's chain has eleven arms for the miner
//! (`mekanism-src/.../network/to_server/PacketGuiInteract.java:153-222`), each one a one-line tile
//! call:
//!
//! | Arm | Java body |
//! |---|---|
//! | `AUTO_EJECT_BUTTON` | `toggleAutoEject()` (`TileEntityDigitalMiner.java:414-417`) |
//! | `AUTO_PULL_BUTTON` | `toggleAutoPull()` (`:419-422`) |
//! | `INVERSE_BUTTON` | `toggleInverse()` (`:397-400`) |
//! | `INVERSE_REQUIRES_REPLACEMENT_BUTTON` | `toggleInverseRequiresReplacement()` (`:402-405`) |
//! | `RESET_BUTTON` | `reset()` (`:802-813`) |
//! | `SILK_TOUCH_BUTTON` | `toggleSilkTouch()` (`:392-395`) |
//! | `START_BUTTON` | `start(ServerLevel)` (`:778-790`, the search over the block's place) |
//! | `STOP_BUTTON` | `stop()` (`:789-800`) |
//! | `SET_RADIUS` | `setRadiusFromPacket(extra)` (`:424-430`, clamped to `minerMaxRadius`) |
//! | `SET_MIN_Y` | `setMinYFromPacket(extra)` (`:443-458`, clamped to the level's floor) |
//! | `SET_MAX_Y` | `setMaxYFromPacket(extra)` (`:460-475`, clamped to the level's ceiling) |
//!
//! The last three read the tile's level and position, which Java's tile holds and the port's tile
//! learns from its tick: `MinerTile` keeps the place its tick reports ([`MinerTile::place`]). An
//! arm that arrives before the first tick — or with a level the host can no longer read — answers
//! `Ignored`.
//!
//! The core mod's handler runs these before the base tile's, as Java's subclass extended
//! `TileEntityMekanism` (`crates/mekanism/src/content/mod.rs`'s `MachineInteraction`).

use mekanism_tile::gui_interaction::{GuiArms, InteractionOutcome, ordinal};
use mod_api::ServerHost;

use crate::driver::MinerTile;

impl GuiArms for MinerTile {
    // GuiDigitalMinerConfig.java:87–97 checks block items at the client. The server takes
    // stack.getItem() as sent (PacketTileGuiInteractItem.java:52–55).
    fn consume_item(
        &mut self,
        host: &mut dyn ServerHost,
        interaction: u16,
        stack: Option<&mod_api::ItemStack>,
    ) -> InteractionOutcome {
        use mekanism_network::to_server::gui::GuiInteractionItem;
        if interaction != GuiInteractionItem::DigitalMinerInverseReplaceItem.tag() as u16 {
            return InteractionOutcome::Ignored;
        }
        if self.update_inverse_target(stack)
            && let Some((level, pos)) = self.place()
            && let Some(entity) = host.block_entity(level, pos)
            && let Err(e) = entity.set_changed(host)
        {
            log::error!("Marking miner at {pos:?} changed: {e:?}");
        }
        InteractionOutcome::Handled
    }

    fn consume(
        &mut self,
        host: &mut dyn ServerHost,
        interaction: u16,
        extra: i32,
    ) -> InteractionOutcome {
        match interaction {
            ordinal::AUTO_EJECT_BUTTON => self.miner_mut().toggle_auto_eject(),
            ordinal::AUTO_PULL_BUTTON => self.miner_mut().toggle_auto_pull(),
            ordinal::INVERSE_BUTTON => self.miner_mut().toggle_inverse(),
            ordinal::INVERSE_REQUIRES_REPLACEMENT_BUTTON => {
                self.miner_mut().toggle_inverse_requires_replacement();
            }
            ordinal::RESET_BUTTON => {
                // `reset()` interrupts the searcher and drops what it found; the port's search is
                // the tile's own (no thread, no chunk loader) and its reset reads no place.
                self.miner_mut().reset(None, [0, 0, 0]);
            }
            ordinal::SILK_TOUCH_BUTTON => self.miner_mut().toggle_silk_touch(),
            ordinal::START_BUTTON => {
                let Some((level, pos)) = self.place() else {
                    return InteractionOutcome::Ignored;
                };
                self.start(level, pos);
            }
            ordinal::STOP_BUTTON => self.miner_mut().stop(),
            ordinal::SET_RADIUS => self.miner_mut().set_radius_from_packet(extra, false, None),
            ordinal::SET_MIN_Y => {
                // `Math.clamp(newMinY, level.getMinY(), getMaxY())`.
                let Some((min_y, _)) = self.level_bounds(host) else {
                    return InteractionOutcome::Ignored;
                };
                self.miner_mut().set_min_y_from_packet(extra, min_y);
            }
            ordinal::SET_MAX_Y => {
                // `Math.clamp(newMaxY, getMinY(), level.getMaxY())`, where
                // `LevelHeightAccessor.getMaxY` is `getMinY() + getHeight() - 1`.
                let Some((min_y, height)) = self.level_bounds(host) else {
                    return InteractionOutcome::Ignored;
                };
                self.miner_mut()
                    .set_max_y_from_packet(extra, min_y + height - 1);
            }
            _ => return InteractionOutcome::Ignored,
        }
        // The toggles a player just flipped reach the menu's values on this tick's broadcast
        // (`SyncableBoolean`'s setter runs in `setRadius`/`toggleX` in Java): every value, scalar or
        // payload, reads live through the list's one reader.
        InteractionOutcome::Handled
    }
}

impl MinerTile {
    /// TileEntityDigitalMiner.java:407–411 marks for save only on a different item identity.
    fn update_inverse_target(&mut self, stack: Option<&mod_api::ItemStack>) -> bool {
        let item = stack.map(mod_api::ItemStack::item);
        if self.miner().inverse_replace_target().map(|old| old.item()) == item {
            return false;
        }
        self.miner_mut().set_inverse_replace_target(
            item.map(|key| mod_api::ItemResource::of(&mod_api::ItemStack::of(key))),
        );
        true
    }

    /// The level bounds the two Y arms clamp to (`LevelHeightAccessor.getMinY`/`getHeight`), read
    /// from the place the last tick reported: `None` before the first tick, and `None` for a
    /// level the host can no longer read (both answer `Ignored`).
    fn level_bounds(&self, host: &mut dyn ServerHost) -> Option<(i32, i32)> {
        let (level, _) = self.place()?;
        level.height(&*host)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SearchState;
    use mekanism_blocks::content::blocktype::block_type;
    use mekanism_capabilities::energy::EnergyAttribute;
    use mod_api::LevelHost;

    /// The miner's tile over its declared block type.
    fn miner_tile() -> MinerTile {
        let block = block_type("mekanism:digital_miner").expect("the miner's block type");
        MinerTile::new(
            block,
            EnergyAttribute::constant(1000, 10),
            std::sync::Arc::new(crate::test_support::NoConversions),
        )
        .expect("the miner's buffer")
    }

    #[test]
    fn inverse_target_changes_only_for_a_different_item() {
        let mut host = mod_api::testing::FakeHost::new();
        let item = crate::test_support::item(&mut host, "minecraft:stick");
        let mut tile = miner_tile();
        let stack = mod_api::ItemStack::new(item.item(), 4).unwrap();
        let arm =
            mekanism_network::to_server::gui::GuiInteractionItem::DigitalMinerInverseReplaceItem
                .tag() as u16;
        assert_eq!(
            tile.consume_item(&mut host, arm, Some(&stack)),
            InteractionOutcome::Handled
        );
        assert_eq!(tile.miner().inverse_replace_target(), Some(item));
        assert!(!tile.update_inverse_target(Some(&mod_api::ItemStack::of(stack.item()))));
    }

    #[test]
    fn an_empty_replacement_clears_once() {
        let mut host = mod_api::testing::FakeHost::new();
        let mut tile = miner_tile();
        tile.miner_mut()
            .set_inverse_replace_target(Some(crate::test_support::item(
                &mut host,
                "minecraft:stone",
            )));
        let arm =
            mekanism_network::to_server::gui::GuiInteractionItem::DigitalMinerInverseReplaceItem
                .tag() as u16;
        assert_eq!(
            tile.consume_item(&mut host, arm, None),
            InteractionOutcome::Handled
        );
        assert_eq!(tile.miner().inverse_replace_target(), None);
        assert!(!tile.update_inverse_target(None));
    }

    /// The miner's toggle arms flip the miner's own flags, and `SET_RADIUS` clamps to the config's
    /// maximum as `setRadiusFromPacket` does.
    ///
    /// Java: the four toggles are `inverse = !inverse`, `inverseRequiresReplacement = !…`,
    /// `doEject = !doEject` and `doPull = !doPull`, each marking the tile for save
    /// (`mekanism-src/.../tile/machine/TileEntityDigitalMiner.java:397-422`); the radius is
    /// `Math.clamp(newRadius, 0, MekanismConfig.general.minerMaxRadius.get())` (`:424-430`).
    #[test]
    fn the_miners_toggles_flip_its_flags() {
        let mut host = mod_api::testing::FakeHost::new();
        let mut tile = miner_tile();
        assert!(!tile.miner().inverse());
        assert!(!tile.miner().inverse_requires_replacement());
        assert!(!tile.miner().do_eject());
        assert!(!tile.miner().do_pull());
        assert!(!tile.miner().silk_touch());

        for arm in [
            ordinal::INVERSE_BUTTON,
            ordinal::INVERSE_REQUIRES_REPLACEMENT_BUTTON,
            ordinal::AUTO_EJECT_BUTTON,
            ordinal::AUTO_PULL_BUTTON,
        ] {
            assert_eq!(
                tile.consume(&mut host, arm, 0),
                InteractionOutcome::Handled,
                "arm {arm}"
            );
        }
        assert!(tile.miner().inverse());
        assert!(tile.miner().inverse_requires_replacement());
        assert!(tile.miner().do_eject());
        assert!(tile.miner().do_pull());

        assert_eq!(
            tile.consume(&mut host, ordinal::SILK_TOUCH_BUTTON, 0),
            InteractionOutcome::Handled
        );
        assert!(tile.miner().silk_touch(), "silk touch toggles on");

        // `minerMaxRadius`'s default is 32 (`GeneralConfig.java:210-211`), so a larger value clamps
        // to it and a negative one to zero.
        assert_eq!(
            tile.consume(&mut host, ordinal::SET_RADIUS, 500),
            InteractionOutcome::Handled
        );
        assert_eq!(tile.miner().radius(), 32);
        assert_eq!(
            tile.consume(&mut host, ordinal::SET_RADIUS, -5),
            InteractionOutcome::Handled
        );
        assert_eq!(tile.miner().radius(), 0);

        // Arms that need the tile's place answer nothing until a tick has reported one
        // (`docs/gaps/port-w40.md`).
        for arm in [
            ordinal::START_BUTTON,
            ordinal::SET_MIN_Y,
            ordinal::SET_MAX_Y,
        ] {
            assert_eq!(
                tile.consume(&mut host, arm, 0),
                InteractionOutcome::Ignored,
                "arm {arm} has no place yet"
            );
        }
        assert!(!tile.miner().is_running(), "a lost START starts nothing");
    }

    /// `START_BUTTON` starts the search over the place the tick reported: Java's `start()`
    /// (`TileEntityDigitalMiner.java:778-790`) sets `running = true` and, from `State.IDLE`,
    /// starts the search. With no enabled filters and no inverse mode the search itself finishes
    /// at once without walking the box (`ThreadMinerSearch.run`'s early `FINISHED`,
    /// `content/miner/ThreadMinerSearch.java:55-59`).
    #[test]
    fn the_start_arm_searches_from_the_place_the_tick_reports() {
        let mut host = mod_api::testing::FakeHost::new();
        let level = host.level.level();
        let mut tile = miner_tile();
        assert_eq!(tile.place(), None, "a fresh tile has no place");

        let state = host.block_state([7, 64, -3]).unwrap();
        tile.tick(&mut host, level, [7, 64, -3], state);
        assert_eq!(tile.place(), Some((level, [7, 64, -3])));

        assert_eq!(
            tile.consume(&mut host, ordinal::START_BUTTON, 0),
            InteractionOutcome::Handled,
            "the start arm has a place to read"
        );
        assert!(tile.miner().is_running(), "`running = true`");
        assert_eq!(
            tile.miner().search_state(),
            SearchState::Finished,
            "no filters and no inverse: the search finds nothing and finishes"
        );
    }

    /// Only an idle search starts a new walk (TileEntityDigitalMiner.java:778-790).
    #[test]
    fn a_second_start_button_preserves_the_search_underway() {
        let mut host = mod_api::testing::FakeHost::new();
        let pos = [7, 64, -3];
        let level = host.level.level();
        let state = host.block_state(pos).unwrap();
        let mut tile = miner_tile();
        tile.tick(&mut host, level, pos, state);
        for button in [ordinal::INVERSE_BUTTON, ordinal::START_BUTTON] {
            assert_eq!(
                tile.consume(&mut host, button, 0),
                InteractionOutcome::Handled
            );
        }
        tile.tick(&mut host, level, pos, state);
        assert_eq!(tile.miner().search_state(), SearchState::Searching);

        // With inverse off and no filters, a *new* walk would finish immediately
        // (ThreadMinerSearch.java:55-59).
        for button in [ordinal::INVERSE_BUTTON, ordinal::START_BUTTON] {
            assert_eq!(
                tile.consume(&mut host, button, 0),
                InteractionOutcome::Handled
            );
        }
        assert_eq!(tile.miner().search_state(), SearchState::Searching);
        assert!(tile.miner().is_running());
    }

    /// TileEntityDigitalMiner.java:443-475 clamps each packet between its level boundary
    /// and the opposite endpoint. The fake Overworld spans -64 through 319 inclusive.
    #[test]
    fn the_y_buttons_clamp_to_the_level_and_each_other() {
        let mut host = mod_api::testing::FakeHost::new();
        let pos = [7, 64, -3];
        let level = host.level.level();
        let state = host.block_state(pos).unwrap();
        let mut tile = miner_tile();
        tile.tick(&mut host, level, pos, state);

        for (button, value, expected) in [
            (ordinal::SET_MIN_Y, -1000, (-64, 60)),
            (ordinal::SET_MAX_Y, 1000, (-64, 319)),
            (ordinal::SET_MAX_Y, 100, (-64, 100)),
            (ordinal::SET_MIN_Y, 101, (100, 100)),
            (ordinal::SET_MIN_Y, -20, (-20, 100)),
            (ordinal::SET_MAX_Y, -21, (-20, -20)),
        ] {
            assert_eq!(
                tile.consume(&mut host, button, value),
                InteractionOutcome::Handled
            );
            assert_eq!((tile.miner().min_y(), tile.miner().max_y()), expected);
        }
    }
}
