// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The itemless companion block and the resident machine that owns each of its cells.

use mekanism_blocks::attribute::bounding::AttributeHasBounding;
use mekanism_blocks::content::blocktype::parts::{BOUNDING_BLOCK, BoundingBlockKey};
use mekanism_registration::{BlockEntityRegister, BlockEntry};
use mekanism_standalone::bounding_block::BoundingBlockState;
use mod_api::{
    AttachmentDescriptor, AttachmentKey, BlockClick, BlockEntityPartState, BlockEntityRef,
    BlockEntityTypeKey, BlockKey, BlockPart, BlockPos, BlockState, Compound, Host, HostSide,
    HostTransaction, InteractionResult, LevelRef, Registrar, ServerHost,
};
use std::{collections::HashMap, sync::Arc};

const ENTRY: BlockEntry = BlockEntry::mekanism_block_only("bounding_block");

fn declaration() -> mod_api::Block {
    let mut block = ENTRY.declaration("minecraft:stone");
    block.properties.hardness = Some(3.5);
    block.properties.explosion_resistance = Some(4.8);
    block.properties.requires_tool = Some(true);
    block.properties.occludes = Some(false);
    block.properties.push_reaction = Some(mod_api::PushReaction::Immoveable);
    block.properties.render_shape = Some(mod_api::RenderShape::Invisible);
    block
}

pub fn register_blocks(event: &mut mod_api::BlocksEvent<'_>) {
    if let Err(error) = event.register(declaration()) {
        log::error!("declaring {BOUNDING_BLOCK}: {error:?}");
    }
}

#[derive(Clone, Copy)]
struct OwnerType {
    kind: BlockEntityTypeKey,
    bounds: &'static AttributeHasBounding,
}

#[derive(Clone)]
struct Proxy {
    block: BlockKey,
    kind: BlockEntityTypeKey,
    owners: Arc<HashMap<BlockKey, OwnerType>>,
    resident: Resident,
}

#[derive(Clone)]
struct Resident(AttachmentKey<Option<BlockEntityRef>>);

pub fn register(registrar: &mut dyn Registrar) {
    let key = match registrar
        .register_attachment_type(AttachmentDescriptor::new("mekanism:bounding_owner", || {
            None
        })) {
        Ok(key) => key,
        Err(error) => {
            log::error!("registering bounding owner: {error}");
            return;
        }
    };
    let resident = Resident(key);
    let kind = match BlockEntityRegister::for_block(registrar, ENTRY)
        .part_with_state(resident.clone())
        .build()
    {
        Ok(resolved) => resolved.key(),
        Err(error) => {
            log::error!("registering {BOUNDING_BLOCK}: {error:?}");
            return;
        }
    };
    let block = registrar.block_key(BOUNDING_BLOCK);
    let mut owners = HashMap::new();
    let machines = mekanism_blocks::content::blocktype::types::all().map(|ty| (ty, false));
    let standalone = crate::standalone::STANDALONE_BLOCKS
        .into_iter()
        .filter_map(crate::standalone::block_type)
        .map(|ty| (ty, true));
    for (ty, standalone) in machines.chain(standalone) {
        let Some(bounds) = ty.attributes().bounding() else {
            continue;
        };
        let owner = registrar.block_key(ty.id());
        owners.insert(
            owner,
            OwnerType {
                kind: registrar.block_entity_type_key(ty.id()),
                bounds,
            },
        );
        if standalone {
            // The machine prefab already makes this call in set_placed_by.
            registrar.block_part(owner, PlaceBounds(bounds, BoundingBlockKey::new(block)));
        }
        registrar.block_part(
            owner,
            RemoveBounds {
                bounds,
                block,
                kind,
            },
        );
    }
    registrar.block_part(
        block,
        Proxy {
            block,
            kind,
            owners: Arc::new(owners),
            resident,
        },
    );
}

struct PlaceBounds(&'static AttributeHasBounding, BoundingBlockKey);

#[mod_api::sunrise_part]
impl BlockPart for PlaceBounds {
    fn set_placed_by(&self, host: &mut dyn ServerHost, event: &mut mod_api::SetPlacedByEvent<'_>) {
        let [x, y, z] = event.pos;
        self.0.place_bounding_blocks(
            host,
            event.level,
            BlockPos::new(x, y, z),
            event.state,
            &self.1,
        );
    }
}

#[mod_api::sunrise_part]
impl BlockPart for Resident {}

impl BlockEntityPartState for Resident {
    type Data = Option<BlockEntityRef>;
    fn state_key(&self) -> &AttachmentKey<Self::Data> {
        &self.0
    }
}

#[mod_api::sunrise_part]
impl mod_api::BlockEntityPart for Resident {
    fn block_entity_save_additional(
        &self,
        _: &dyn mod_api::LevelHost,
        event: &mut mod_api::BlockEntitySaveAdditionalEvent<'_>,
    ) {
        read_state(event.tag).write(event.tag);
    }
    fn block_entity_update_tag(
        &self,
        _host: &dyn mod_api::Host,
        event: &mut mod_api::BlockEntityUpdateTagEvent<'_>,
    ) -> Option<Compound> {
        let state = read_state(event.entity.nbt());
        let mut tag = Compound::new();
        state.write(&mut tag);
        Some(tag)
    }
}

fn read_state(data: &Compound) -> BoundingBlockState {
    let mut state = BoundingBlockState::new();
    state.read(data);
    state
}

struct Main {
    pos: [i32; 3],
    state: BlockState,
    entity: BlockEntityRef,
    bounds: &'static AttributeHasBounding,
}

impl Proxy {
    fn main(
        &self,
        host: &dyn Host,
        level: LevelRef,
        cell: [i32; 3],
    ) -> Option<(BlockEntityRef, Main)> {
        if level.block_state(host, cell)?.block() != self.block {
            return None;
        }
        let satellite = host.block_entity(level, cell)?;
        if satellite.kind(host)? != self.kind {
            return None;
        }
        let pos = read_state(&satellite.data(host)?).main_pos(cell)?;
        let state = level.block_state(host, pos)?;
        let owner = self.owners.get(&state.block())?;
        let entity = host.block_entity(level, pos)?;
        if entity.kind(host)? != owner.kind {
            return None;
        }
        let [x, y, z] = pos;
        let mut member = false;
        owner
            .bounds
            .all_cells(host, BlockPos::new(x, y, z), state, |_, p| {
                member = [p.x, p.y, p.z] == cell;
                !member
            });
        if !member {
            return None;
        }
        Some((
            satellite,
            Main {
                pos,
                state,
                entity,
                bounds: owner.bounds,
            },
        ))
    }

    fn target(&self, host: &mut HostSide<'_>, level: LevelRef, cell: [i32; 3]) -> Option<Main> {
        let (satellite, main) = match host {
            HostSide::Server(server) => self.main(&**server, level, cell)?,
            HostSide::Client(client) => {
                return self.main(&**client, level, cell).map(|(_, main)| main);
            }
        };
        let HostSide::Server(server) = host else {
            unreachable!()
        };
        match self.resident.state(&**server, satellite, |bound| *bound) {
            Ok(Some(bound)) => (bound == main.entity).then_some(main),
            Ok(None) => match self
                .resident
                .edit_state(&mut **server, satellite, |_, _, bound| {
                    *bound = Some(main.entity);
                }) {
                Ok(()) => Some(main),
                Err(error) => {
                    log::error!("binding bounding cell {cell:?}: {error}");
                    None
                }
            },
            Err(error) => {
                log::error!("reading bounding cell {cell:?}: {error}");
                None
            }
        }
    }

    fn click<'a>(
        &self,
        host: &mut HostSide<'_>,
        click: &BlockClick<'a>,
    ) -> Option<(Main, BlockClick<'a>)> {
        let read: &dyn Host = match host {
            HostSide::Client(h) => &**h,
            HostSide::Server(h) => &**h,
        };
        let level = read.player(click.player)?.level(read)?;
        let main = self.target(host, level, click.pos)?;
        let mut click = *click;
        click.pos = main.pos;
        click.hit.point = std::array::from_fn(|i| {
            f64::from(main.pos[i]) + 0.5 + f64::from(click.hit.face[i]) * 0.5
        });
        Some((main, click))
    }
}

#[mod_api::sunrise_part]
impl BlockPart for Proxy {
    fn use_item_on(
        &self,
        mut host: HostSide<'_>,
        event: &mut mod_api::UseItemOnEvent<'_>,
    ) -> Option<InteractionResult> {
        let Some((main, click)) = self.click(&mut host, event.click) else {
            return Some(InteractionResult::Fail);
        };
        let mut result = None;
        mod_api::dispatch_use_item_on(host, main.state, &click, &mut result);
        Some(result.unwrap_or(InteractionResult::TryWithEmptyHand))
    }
    fn use_without_item(
        &self,
        mut host: HostSide<'_>,
        event: &mut mod_api::UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let Some((main, click)) = self.click(&mut host, event.click) else {
            return Some(InteractionResult::Fail);
        };
        let mut result = None;
        mod_api::dispatch_use_without_item(host.reborrow(), main.state, &click, &mut result);
        if result.is_some() {
            return result;
        }
        // Standalones use Sunrise's declared container for their block.
        let HostSide::Server(server) = host else {
            return Some(InteractionResult::Success);
        };
        let player = server.player(click.player)?;
        let level = player.level(server)?;
        let [x, y, z] = main.pos;
        if !mekanism_security::security::block::can_access(
            server,
            player,
            level,
            BlockPos::new(x, y, z),
        ) {
            return Some(InteractionResult::Fail);
        }
        Some(match player.open_menu(server, main.entity) {
            Ok(true) => InteractionResult::Consume,
            Ok(false) => InteractionResult::Pass,
            Err(error) => {
                log::error!("opening bounding owner at {:?}: {error:?}", main.pos);
                InteractionResult::Fail
            }
        })
    }

    fn on_destroyed_by_player(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::OnDestroyedByPlayerEvent<'_>,
    ) -> Option<bool> {
        let player = host.player(event.player)?;
        let body = player.body(host)?;
        let level = player.level(host)?;
        let main = self.target(&mut HostSide::Server(host), level, event.pos)?;
        let cleanup = RemoveBounds {
            bounds: main.bounds,
            block: self.block,
            kind: self.kind,
        };
        let result = host.transaction(|host, _| {
            if host.block_entity(level, main.pos) != Some(main.entity) {
                return Err("owner changed");
            }
            cleanup.cells(host, level, main.pos, main.state)?;
            if event.will_harvest {
                match level.drop_resources(host, main.pos, event.tool, Some(body.entity()), false) {
                    Ok(Some(_)) => {}
                    Ok(None) => return Err("owner drops refused"),
                    Err(error) => {
                        log::error!("harvesting bounding owner: {error:?}");
                        return Err("invalid owner drops");
                    }
                }
            }
            level
                .remove_block(host, main.pos, false)
                .then_some(())
                .ok_or("owner removal refused")
        });
        Some(match result {
            Ok(()) => true,
            Err(error) => {
                log::error!("breaking bounding cell {:?}: {error:?}", event.pos);
                false
            }
        })
    }
}

struct RemoveBounds {
    bounds: &'static AttributeHasBounding,
    block: BlockKey,
    kind: BlockEntityTypeKey,
}

impl RemoveBounds {
    fn cells(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        state: BlockState,
    ) -> Result<(), &'static str> {
        let [x, y, z] = pos;
        for cell in self.bounds.cells(host, BlockPos::new(x, y, z), state) {
            let cell = [cell.x, cell.y, cell.z];
            if level
                .block_state(host, cell)
                .is_none_or(|state| state.block() != self.block)
            {
                continue;
            }
            let Some(entity) = host.block_entity(level, cell) else {
                continue;
            };
            if entity.kind(host) != Some(self.kind)
                || entity
                    .data(host)
                    .and_then(|nbt| read_state(&nbt).main_pos(cell))
                    != Some(pos)
            {
                continue;
            }
            // Detach the proxy before changing its block, as in AttributeHasBounding.java:43.
            entity.remove(host).map_err(|_| "satellite was replaced")?;
            if !level.remove_block(host, cell, false) {
                return Err("satellite removal refused");
            }
        }
        Ok(())
    }
}

#[mod_api::sunrise_part]
impl BlockPart for RemoveBounds {
    fn on_destroyed_by_player(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::OnDestroyedByPlayerEvent<'_>,
    ) -> Option<bool> {
        let level = host.player(event.player)?.level(host)?;
        match host.transaction(|host, _| self.cells(host, level, event.pos, event.state)) {
            Ok(()) => None,
            Err(error) => {
                log::error!("removing companions at {:?}: {error:?}", event.pos);
                Some(false)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_test_host::TestHost;
    use mod_api::prelude::BlockEntitiesHost;
    use mod_api::{BlockUpdateFlags, LogicalSide, Tag};
    use std::sync::Mutex;

    const STATION: &str = "mekanism:modification_station";
    const MINER: &str = "mekanism:digital_miner";

    struct TouchMain;
    #[mod_api::sunrise_part]
    impl BlockPart for TouchMain {
        fn use_without_item(
            &self,
            host: HostSide<'_>,
            event: &mut mod_api::UseWithoutItemEvent<'_>,
        ) -> Option<InteractionResult> {
            let HostSide::Server(host) = host else {
                return None;
            };
            // BlockBounding.java:150–156 centers the hit on the main block's selected face.
            assert_eq!(event.click.hit.point, [-15.0, 64.5, 16.5]);
            let level = host.level("minecraft:overworld")?;
            let tile = host.block_entity(level, event.click.pos)?;
            assert_eq!(tile.set_data_slot(host, 0, 9), Ok(true));
            Some(InteractionResult::Consume)
        }
    }

    struct Fixture(Arc<Mutex<Option<[BlockKey; 3]>>>);
    #[mod_api::__subscriptions]
    impl mod_api::Hooks for Fixture {
        fn register(&self, r: &mut dyn Registrar, _: &mod_api::RegistrationContext) {
            register(r);
            let keys = [BOUNDING_BLOCK, MINER, STATION].map(|id| r.block_key(id));
            r.block_part(keys[2], TouchMain);
            let parts = mekanism_blocks::MachineParts::request(r);
            r.block_part(
                keys[1],
                mekanism_blocks::machine_part(
                    mekanism_blocks::block_type(MINER).unwrap(),
                    &parts,
                    Arc::new(mekanism_blocks::tile::NoTile),
                ),
            );
            *self.0.lock().unwrap() = Some(keys);
        }
    }

    fn installed(run: impl FnOnce(&mut TestHost, [BlockState; 3])) {
        let keys = Arc::new(Mutex::new(None));
        let entries = || {
            vec![mod_api::ModEntry::new(
                "mekanism",
                Box::new(Fixture(keys.clone())),
            )]
        };
        mod_api::testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            // Startup registers Parts first, then the resource load publishes dispatch
            // tables for the completed block and block-entity registries.
            let ids: Vec<_> = mekanism_blocks::content::blocktype::types::all()
                .chain(
                    crate::standalone::STANDALONE_BLOCKS
                        .into_iter()
                        .filter_map(crate::standalone::block_type),
                )
                .filter(|ty| ty.attributes().bounding().is_some())
                .map(|ty| ty.id())
                .chain([BOUNDING_BLOCK])
                .collect();
            mod_api::__private::resolve_block_entity_types(ids.iter().copied(), |id| {
                ids.contains(&id).then_some(())
            })
            .unwrap();
            mekanism_test_host::resolve_block_parts(&ids, &[]);
            let keys = keys.lock().unwrap().unwrap();
            let mut host = TestHost::default();
            host.block_entity_templates.extend(keys.into_iter().zip([
                BOUNDING_BLOCK,
                MINER,
                STATION,
            ]));
            let states = keys.map(|key| mod_api::__private::block_state_from_ordinal(key, 0));
            let level = host.fake.level.level();
            host.fake.players.join(7, 41, level);
            run(&mut host, states);
        });
    }

    fn place(host: &mut TestHost, pos: [i32; 3], state: BlockState) {
        let level = host.fake.level.level();
        assert_eq!(
            level.set_block(host, pos, state, BlockUpdateFlags::CLIENTS),
            Ok(true)
        );
        mod_api::dispatch_set_placed_by(host, level, pos, state, None, None);
    }

    #[test]
    fn miner_and_rotated_station_place_exactly_the_java_cells() {
        // MekanismBlockTypes.java:351–368,560–580. Looking north, the station's
        // right is west. Looking east it is north.
        installed(|host, [cell, miner, station]| {
            assert!(!declaration().item);
            let level = host.fake.level.level();
            place(host, [0, 64, 0], miner);
            let mut offsets: Vec<_> = host
                .block_states_at
                .iter()
                .filter_map(|((_, p), s)| (*s == cell).then_some([p[0], p[1] - 64, p[2]]))
                .collect();
            offsets.sort();
            assert_eq!(
                offsets,
                [
                    [-1, 0, -1],
                    [-1, 0, 0],
                    [-1, 0, 1],
                    [-1, 1, -1],
                    [-1, 1, 0],
                    [-1, 1, 1],
                    [0, 0, -1],
                    [0, 0, 1],
                    [0, 1, -1],
                    [0, 1, 0],
                    [0, 1, 1],
                    [1, 0, -1],
                    [1, 0, 0],
                    [1, 0, 1],
                    [1, 1, -1],
                    [1, 1, 0],
                    [1, 1, 1],
                ]
            );
            for (facing, x, side) in [("north", 20, [-1, 0]), ("east", 40, [0, -1])] {
                host.state_properties
                    .entry(station)
                    .or_default()
                    .insert("facing".into(), facing.into());
                place(host, [x, 64, 0], station);
                let mut cells: Vec<_> = host
                    .block_states_at
                    .iter()
                    .filter_map(|((_, p), s)| {
                        (*s == cell && (x - 1..=x + 1).contains(&p[0])).then_some(*p)
                    })
                    .collect();
                let mut expected = [
                    [x, 65, 0],
                    [x + side[0], 64, side[1]],
                    [x + side[0], 65, side[1]],
                ];
                cells.sort();
                expected.sort();
                assert_eq!(cells, expected);
                for p in cells {
                    let tile = host.block_entity(level, p).unwrap();
                    let data = tile.data(host).unwrap();
                    assert_eq!(
                        data.get(&"offset".into()),
                        Some(&Tag::IntArray(vec![x - p[0], 64 - p[1], -p[2]]))
                    );
                }
            }
        });
    }

    fn touch(host: &mut TestHost, cell: BlockState, pos: [i32; 3]) -> Option<InteractionResult> {
        let click = mod_api::__private::parts_installation::block_click(
            LogicalSide::Server,
            mod_api::LevelDimension::Overworld,
            pos,
            mod_api::BlockHit::new([0.0; 3], [1, 0, 0], false),
            mod_api::Hand::Main,
            None,
            (7, 41),
            false,
        );
        let mut result = None;
        mod_api::dispatch_use_without_item(HostSide::Server(host), cell, &click, &mut result);
        result
    }

    #[test]
    fn reloaded_satellite_operates_on_the_main_and_breaking_it_clears_the_footprint() {
        // TileEntityBoundingBlock.java:67–85,89–100,182–195 and AttributeHasBounding.java:35–51.
        installed(|host, [cell, _, station]| {
            let level = host.fake.level.level();
            let main = [-16, 64, 16];
            let satellite = [-17, 65, 16];
            host.state_properties
                .entry(station)
                .or_default()
                .insert("facing".into(), "north".into());
            place(host, main, station);
            host.fake.level.block_entity(main).with_data(&[0]);
            let owner = host.block_entity(level, main).unwrap();
            let first = host.block_entity(level, satellite).unwrap();
            let mut saved = first.data(host).unwrap();
            mod_api::dispatch_block_entity_save_additional(
                &host.fake,
                first.kind(host).unwrap(),
                first,
                satellite,
                level,
                &mut saved,
            );
            assert_eq!(saved.get(&"redstone".into()), Some(&Tag::Int(0)));
            assert_eq!(
                saved.get(&"offset".into()),
                Some(&Tag::IntArray(vec![1, -1, 0]))
            );
            first.remove(host).unwrap();
            host.fake
                .level
                .block_entity(satellite)
                .of_type(BOUNDING_BLOCK);
            let reloaded = host.block_entity(level, satellite).unwrap();
            assert_ne!(first, reloaded);
            host.block_entity_nbt.insert(reloaded, saved);
            host.index_attachments(mod_api::AttachmentHolder::BlockEntity(reloaded));
            assert_eq!(
                touch(host, cell, satellite),
                Some(InteractionResult::Consume)
            );
            assert_eq!(owner.data_slots(host), Some(vec![9]));
            assert_eq!(reloaded.data_slots(host), Some(vec![]));
            let mut destroyed = None;
            mod_api::dispatch_on_destroyed_by_player(
                host,
                7,
                satellite,
                cell,
                None,
                false,
                &mut destroyed,
            );
            assert_eq!(destroyed, Some(true));
            for pos in [main, satellite, [-16, 65, 16], [-17, 64, 16]] {
                assert!(host.block_entity(level, pos).is_none());
                assert!(level.block_state(host, pos).is_none());
            }
        });
    }

    #[test]
    fn a_missing_or_replaced_owner_refuses_the_satellite_click() {
        installed(|host, [cell, _, station]| {
            let level = host.fake.level.level();
            let main = [-16, 64, 16];
            let satellite = [-17, 65, 16];
            host.state_properties
                .entry(station)
                .or_default()
                .insert("facing".into(), "north".into());
            place(host, main, station);
            host.fake.level.block_entity(main).with_data(&[0]);
            let owner = host.block_entity(level, main).unwrap();
            host.index_attachments(mod_api::AttachmentHolder::BlockEntity(
                host.block_entity(level, satellite).unwrap(),
            ));
            assert_eq!(
                touch(host, cell, satellite),
                Some(InteractionResult::Consume)
            );
            owner.remove(host).unwrap();
            assert_eq!(touch(host, cell, satellite), Some(InteractionResult::Fail));
            host.fake
                .level
                .block_entity(main)
                .of_type(STATION)
                .with_data(&[0]);
            let replacement = host.block_entity(level, main).unwrap();
            assert_ne!(replacement, owner);
            assert_eq!(touch(host, cell, satellite), Some(InteractionResult::Fail));
            assert_eq!(replacement.data_slots(host), Some(vec![0]));
        });
    }
}
