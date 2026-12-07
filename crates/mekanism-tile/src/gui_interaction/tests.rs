// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The base tile's GUI arms and the registry the payloads reach a tile through.
//!
//! The ordinals are `PacketGuiInteract.GuiInteraction`'s declaration order (Java's
//! `common/network/to_server/PacketGuiInteract.java:85-363`): the enum there has no explicit
//! numbering, so an arm's number is its position in the list.

use super::*;
use crate::redstone::RedstoneControl;
use mekanism_components::side_config::TransmissionType;
use mod_api::prelude::BlockEntitiesHost;
use mod_api::testing::FakeHost;
use std::sync::atomic::{AtomicI32, Ordering};

/// A host with a tile at a position no other test uses, and the handle the registry is keyed by.
///
/// The handler registry is one process-wide map, and the tests run in parallel: two fake hosts
/// with a tile at the same place mint equal handles, so each test takes its own position.
fn tile_host() -> (FakeHost, BlockEntityRef, [i32; 3]) {
    static NEXT_X: AtomicI32 = AtomicI32::new(0);
    let pos = [NEXT_X.fetch_add(1, Ordering::Relaxed), 64, 0];
    let mut host = FakeHost::default();
    host.level.block_entity(pos).of_type("mekanism:energy_cube");
    let level = host.level.level();
    let entity = host
        .block_entity(level, pos)
        .expect("the block entity is standing");
    (host, entity, pos)
}

/// A base interaction whose host is detached, with the redstone flag set, and its ejector.
fn interaction(state: SharedState) -> (TileInteraction, Arc<TileComponentEjector>) {
    let host: Arc<dyn ComponentHost> = Arc::new(crate::component::host::DetachedHost::default());
    let facts = TileFacts {
        supports_redstone: true,
        ..TileFacts::default()
    };
    let config = Arc::new(TileComponentConfig::new(
        Arc::clone(&host),
        &[TransmissionType::Energy],
    ));
    let ejector = Arc::new(TileComponentEjector::new(Arc::clone(&host)));
    (
        TileInteraction::new(host, facts, state, config, Arc::clone(&ejector)),
        ejector,
    )
}

/// `tile.setControlType(tile.getControlType().getNext(tile::supportsMode))`: a machine without
/// `PULSE` steps `DISABLED -> HIGH -> LOW -> DISABLED`, because `ITileRedstone.supportsMode`
/// refuses only `PULSE` (`tile/interfaces.rs`'s `default_supports_mode`).
#[test]
fn the_redstone_arms_step_the_mode_and_skip_pulse() {
    let (mut host, entity, _) = tile_host();
    let state = SharedState::empty();
    let (tile, _) = interaction(state.clone_handle());
    install(entity, Arc::new(tile));

    let step = |host: &mut FakeHost, arm: u16| {
        let outcome = dispatch(host, entity, arm, 0);
        let mode = state.lock().redstone.control_type();
        (mode, outcome)
    };
    assert_eq!(
        step(&mut host, ordinal::NEXT_REDSTONE_CONTROL),
        (RedstoneControl::High, InteractionOutcome::Handled)
    );
    assert_eq!(
        step(&mut host, ordinal::NEXT_REDSTONE_CONTROL),
        (RedstoneControl::Low, InteractionOutcome::Handled)
    );
    // LOW's next is PULSE, which the tile does not run, so the step wraps to DISABLED.
    assert_eq!(
        step(&mut host, ordinal::NEXT_REDSTONE_CONTROL),
        (RedstoneControl::Disabled, InteractionOutcome::Handled)
    );
    assert_eq!(
        step(&mut host, ordinal::PREVIOUS_REDSTONE_CONTROL),
        (RedstoneControl::Low, InteractionOutcome::Handled)
    );
    assert_eq!(
        step(&mut host, ordinal::PREVIOUS_REDSTONE_CONTROL),
        (RedstoneControl::High, InteractionOutcome::Handled)
    );
    remove(entity);
}

/// `STRICT_INPUT` is the ejector's (`sideConfiguration.getEjector().setStrictInput(!hasStrictInput())`),
/// and every arm the base tile does not own is Java's failed `instanceof`: ignored, not a panic.
#[test]
fn strict_input_toggles_the_ejector_and_the_other_arms_are_ignored() {
    let (mut host, entity, _) = tile_host();
    let (tile, ejector) = interaction(SharedState::empty());
    install(entity, Arc::new(tile));

    assert!(!ejector.strict_input());
    assert_eq!(
        dispatch(&mut host, entity, ordinal::STRICT_INPUT, 0),
        InteractionOutcome::Handled
    );
    assert!(ejector.strict_input());
    assert_eq!(
        dispatch(&mut host, entity, ordinal::STRICT_INPUT, 0),
        InteractionOutcome::Handled
    );
    assert!(!ejector.strict_input());

    // 51 is `ENERGY_USAGE` (the resistive heater's), which a bare tile does not own.
    assert_eq!(
        dispatch(&mut host, entity, 51, 0),
        InteractionOutcome::Ignored
    );
    remove(entity);
}

/// The payload's `pos` becomes a [`BlockEntityRef`]; a tile that never installed a handler (a
/// block entity of another mod, or one whose load hook has not run) is refused rather than run.
#[test]
fn a_position_with_no_installed_tile_is_ignored() {
    let (mut host, entity, _) = tile_host();
    remove(entity);
    assert_eq!(
        dispatch(&mut host, entity, ordinal::NEXT_REDSTONE_CONTROL, 0),
        InteractionOutcome::Ignored
    );
}

/// A removed or replaced block entity is a new handle, so its old handler is never reached and
/// `remove` gives the tile back for teardown.
#[test]
fn a_replacement_handle_is_not_the_old_tile() {
    let (mut host, entity, pos) = tile_host();
    let (tile, _) = interaction(SharedState::empty());
    install(entity, Arc::new(tile));
    // The same position after a reload is a new generation: `remove_block_entity` then
    // `block_entity` mints one.
    host.level.remove_block_entity(pos);
    host.level.block_entity(pos).of_type("mekanism:energy_cube");
    let level = host.level.level();
    let replacement = host
        .block_entity(level, pos)
        .expect("the replacement is standing");
    assert_ne!(replacement, entity);
    assert_eq!(
        dispatch(&mut host, replacement, ordinal::NEXT_REDSTONE_CONTROL, 0),
        InteractionOutcome::Ignored
    );
    assert!(remove(entity).is_some());
    assert!(remove(replacement).is_none());
}

/// The side-configuration and frequency payloads read the components the machine installed, not a
/// copy: the same instance answers `getConfig`/`getEjector`/`getFrequencyHandler`.
#[test]
fn the_components_are_the_ones_the_machine_built() {
    let (tile, ejector) = interaction(SharedState::empty());
    let config = tile.side_config().expect("the tile has a side config");
    assert_eq!(
        config.transmissions(),
        &[TransmissionType::Energy],
        "the config is the one the machine built"
    );
    assert!(std::ptr::eq(
        tile.ejector().expect("the tile has an ejector"),
        ejector.as_ref()
    ));
    assert!(
        tile.frequency().is_none(),
        "a machine without a frequency component answers None, as Java's null handler"
    );
}
