// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What a logistical transporter asks of a destination that its item handler cannot answer.
//!
//! Mekanism reads two tile-shaped facts before it routes a stack into a block, and both live in
//! this crate rather than in the transporter logic:
//!
//! - **A face's strict input colour.** `InventoryNetwork.calculateAcceptors` skips an acceptor
//!   whose `ISideConfiguration.getEjector()` has a strict input colour for the face that is not the
//!   stack's (`InventoryNetwork.java:81-89`), and `TransporterUtils.canInsert` refuses the same
//!   face when the stack has already reached it (`TransporterUtils.java:91-97`). The colour is
//!   [`TileComponentEjector::input_color`] of
//!   `RelativeSide.fromDirections(config.getDirection(), acceptor_face)`
//!   (`TileComponentEjector.java:344-347`, `:384-388`), where `acceptor_face` is the acceptor's
//!   own face (`side` in `InventoryNetwork.java:84`, `side.getOpposite()` in
//!   `TransporterUtils.java:93`).
//! - **A sorter as an ejector.** A stack whose destination is its own home goes through
//!   `IAdvancedTransportEjector.sendHome`/`canSendHome` when the block is one
//!   (`TransporterUtils.java:88-89`, `TransitRequest.java:100-102`). Only the logistical sorter
//!   implements it (`TileEntityLogisticalSorter.java:269-282`), and its home is the inventory
//!   behind it.
//!
//! [`TransportProbe`] answers both through [`crate::sorter`] and the machine tile's
//! `GuiInteraction`, and [`install`] hands it to `mekanism-transporter`, which reads it from every
//! path search and delivery.

use mekanism_api::RelativeSide;
use mekanism_api::text::EnumColor;
use mekanism_inventory::transit::AdvancedTransportEjector;
use mekanism_tile::gui_interaction;
use mekanism_transporter::AcceptorProbe;
use mod_api::{BlockPos, Direction, LevelRef, ServerHost};

/// The one probe (`TransporterUtils`' tile-shaped reads).
struct TransportProbe;

/// It, for the `'static` the transporter crate keeps.
static PROBE: TransportProbe = TransportProbe;

impl AcceptorProbe for TransportProbe {
    /// `ISideConfiguration.getEjector()`'s strict input colour on the face `side` of the block at
    /// `pos`, when it has one (`TransporterUtils.java:91-97`).
    fn strict_input_colour(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: i64,
        side: Direction,
    ) -> Option<EnumColor> {
        let at = BlockPos::unpack(pos);
        let entity = host.block_entity(level, [at.x, at.y, at.z])?;
        let handler = gui_interaction::handler(entity)?;
        if !handler.ejector()?.strict_input() {
            return None;
        }
        let facing = handler.side_config()?.facing();
        handler
            .ejector()?
            .input_color(RelativeSide::from_directions(facing, side))
    }

    /// The block at `pos` as an `IAdvancedTransportEjector`, when it is the logistical sorter
    /// (`WorldUtils.getTileEntity(level, pos) instanceof IAdvancedTransportEjector`).
    ///
    /// [`crate::sorter::ejector_at`] answers the sorter's own ejector and nothing else: the pair it
    /// reads is keyed by the resident and written only by `SorterTile`'s tick, so no block entity
    /// type has to be named here — and none is cached process-wide, which a key resolved at startup
    /// would have to be.
    fn ejector(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: i64,
    ) -> Option<Box<dyn AdvancedTransportEjector>> {
        let at = BlockPos::unpack(pos);
        crate::sorter::ejector_at(&*host, level, [at.x, at.y, at.z])
    }
}

/// Installs the probe, once, at startup (`Hooks::register`).
pub fn install() {
    if !mekanism_transporter::install_acceptor_probe(&PROBE) {
        log::error!("{} transport probe refused", crate::LOG_TAG);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::machine_value;
    use mekanism_components::side_config::TransmissionType;
    use mekanism_test_host::TestHost;
    use mekanism_tile::TileFacts;
    use mekanism_tile::component::host::{ComponentHost, DetachedHost};
    use mekanism_tile::component::{TileComponentConfig, TileComponentEjector};
    use mekanism_tile::gui_interaction::TileInteraction;
    use mekanism_tile::state::SharedState;
    use mod_api::LevelHost;
    use mod_api::prelude::{BlockEntitiesHost, ItemsHost};
    use mod_api::testing::{FakeHost, with_mods};
    use mod_api::{BlockEntityRef, ItemResource, ItemStack, ModEntry, Mods};
    use std::sync::Arc;

    /// A fixture that requests the sorter's block entity type: `of_type` resolves only the types a
    /// load asked for, so without this the sorter's resident has no kind.
    struct SorterType;

    #[mod_api::__subscriptions]
    impl mod_api::Hooks for SorterType {
        fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
            r.block_entity_type_key(crate::sorter::ID);
        }
    }

    /// A position no other test of this binary uses: the handler registry is one process-wide map
    /// keyed by the block entity handle, and two fake hosts with a tile at the same place mint
    /// equal handles.
    const POS: [i32; 3] = [17, 64, 3];
    /// The inventory behind a sorter whose block state carries no facing: Java reads NORTH then
    /// (`TileEntityMekanism.java:1027-1047`), so the sorter's back is to the south
    /// (`TileEntityLogisticalSorter.java:236-240`).
    const BACK: [i32; 3] = [17, 64, 4];

    /// The sorter's resident, ticked once so it has a handler and its connection pair.
    fn standing_sorter(host: &mut TestHost) -> ItemResource {
        let level = host.fake.level.level();
        host.fake.level.set_block(BACK, "minecraft:chest");
        host.fake.level.block_entity(BACK).with_items(1);
        host.fake
            .level
            .block_entity(BACK)
            .items
            .as_mut()
            .unwrap()
            .limit = 64;
        // The fake's item table is fixed by the first `resolve_items` of the process, so the whole
        // crate's list goes in (`crate::test_items`), as every other test here does.
        crate::test_items::resolve(&mut host.fake);
        let stone = mod_api::Identifier::parse("minecraft:stone").expect("a valid id");
        let key = host.fake.item_key(&stone).expect("a resolved item");
        let item = ItemResource::of(&ItemStack::new(key, 1).unwrap());
        host.fake
            .level
            .block_entity(BACK)
            .items
            .as_mut()
            .unwrap()
            .slots[0] = Some(ItemStack::new(key, 2).unwrap());
        host.fake.level.block_entity(POS).of_type(crate::sorter::ID);
        let state = LevelHost::block_state(&host.fake, POS).expect("a block state");
        host.block_states_at.insert((level, POS), state);
        host.state_properties
            .insert(state, [("active".to_owned(), "false".to_owned())].into());
        let mut tile = machine_value(host, crate::sorter::ID, POS, None).expect("the sorter value");
        tile.tick_server(host, level, POS, state);
        item
    }

    /// The base interaction the machine's load hook installs for a resident
    /// (`MachinePart::block_entity_on_load` → `base_interaction` + `install_interaction`,
    /// `crates/mekanism/src/content/mod.rs`), over the sorter's own facing.
    ///
    /// A crate test cannot dispatch that hook: the event's scope lends an engine-owned
    /// `BlockEntityAccess`, which the game supplies. So the test builds the same production value
    /// the hook builds — a [`TileInteraction`] over a [`DetachedHost`], a side configuration and
    /// the ejector — and installs it through the same [`gui_interaction::install`] the hook uses.
    fn install_base_interaction(
        entity: BlockEntityRef,
        facing: Direction,
    ) -> Arc<TileComponentEjector> {
        let host: Arc<dyn ComponentHost> = Arc::new(DetachedHost::facing(facing));
        let types = [TransmissionType::Item];
        let config = Arc::new(TileComponentConfig::new(Arc::clone(&host), &types));
        let ejector =
            Arc::new(TileComponentEjector::new(Arc::clone(&host)).set_output_data(&config, &types));
        let tile = TileInteraction::new(
            host,
            TileFacts::default(),
            SharedState::empty(),
            Arc::clone(&config),
            Arc::clone(&ejector),
        );
        gui_interaction::install(entity, Arc::new(tile));
        ejector
    }

    #[test]
    fn the_probe_reads_the_strict_input_colour_and_the_sorters_home() {
        // `TransporterUtils.java:91-97` reads `getEjector().hasStrictInput()` and
        // `getInputColor(RelativeSide.fromDirections(getDirection(), side.getOpposite()))`; the
        // sorter is the block that answers `IAdvancedTransportEjector`
        // (`TileEntityLogisticalSorter.java:269-282`).
        let mods: Mods = vec![ModEntry::new(crate::MODID, Box::new(SorterType))].into();
        with_mods(mods.clone(), || {
            mod_api::__private::part_tests::install_parts_fixture(&mods)
                .expect("the sorter's type is requested");
            let mut host = TestHost::from(FakeHost::new());
            let level = host.fake.level.level();
            let item = standing_sorter(&mut host);
            let entity = host
                .block_entity(level, POS)
                .expect("the sorter is standing");
            let at = BlockPos::new(POS[0], POS[1], POS[2]).pack();

            // The sorter is the probe's one ejector, and its home is the chest behind it.
            let ejector = TransportProbe
                .ejector(&mut host, level, at)
                .expect("the sorter answers as an ejector");
            assert!(ejector.can_send_home(&mut host, &item, 1), "room behind it");
            host.fake
                .level
                .block_entity(BACK)
                .items
                .as_mut()
                .unwrap()
                .slots[0] = Some(ItemStack::new(item.to_stack(1).unwrap().item(), 64).unwrap());
            assert!(
                !ejector.can_send_home(&mut host, &item, 1),
                "a full home takes nothing"
            );

            // A face with a strict input colour refuses the others; a face without one, or with
            // strict input off, takes any colour.
            let component = install_base_interaction(entity, Direction::North);
            assert!(
                gui_interaction::handler(entity).is_some(),
                "the resident answers its GUI interaction"
            );
            assert_eq!(
                TransportProbe.strict_input_colour(&mut host, level, at, Direction::South),
                None,
                "strict input is off by default (`DEFAULT_STRICT_INPUT`)"
            );
            component.set_strict_input(true);
            assert_eq!(
                TransportProbe.strict_input_colour(&mut host, level, at, Direction::South),
                None,
                "strict input with no colour on the face takes any stack"
            );
            // `side` is the acceptor's own face: for a block facing north (`Direction::North`),
            // its back is south, its front is north, and its right is west (`RelativeSide.java:89`).
            component.set_input_color(RelativeSide::Back, Some(EnumColor::Red));
            component.set_input_color(RelativeSide::Right, Some(EnumColor::DarkBlue));
            assert_eq!(
                TransportProbe.strict_input_colour(&mut host, level, at, Direction::South),
                Some(EnumColor::Red)
            );
            assert_eq!(
                TransportProbe.strict_input_colour(&mut host, level, at, Direction::West),
                Some(EnumColor::DarkBlue)
            );
            assert_eq!(
                TransportProbe.strict_input_colour(&mut host, level, at, Direction::North),
                None,
                "another face has no colour"
            );
        });
    }
}
