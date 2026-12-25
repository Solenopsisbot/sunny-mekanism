// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `/mek build`: place a multiblock, or remove every Mekanism block touching the one looked at
//! (`BuildCommand`, `:36-125`).
use crate::command::mek::{OP_LEVEL, feedback, require_player};
use crate::lang::CmdLang;
use mekanism_api::text::{EnumColor, LangEntry, TextArg};
use mod_api::{
    BlockMetadata, BlockState, BlockUpdateFlags, Command, CommandArgumentValue, CommandInvocation,
    HostBlockStates, HostFluidStates, HostTransaction, LevelRef, RegisterCommandsEvent, ServerHost,
    Text, TransactionError,
};
use std::collections::{HashMap, VecDeque};

/// The five structures `Mekanism.registerCommands` adds, with the name each command uses and the
/// `MekanismLang` entry naming it (`Mekanism.java:313-317`).
pub const STRUCTURES: [(&str, CmdLang); 5] = [
    ("boiler", CmdLang::Boiler),
    ("matrix", CmdLang::Matrix),
    ("tank", CmdLang::DynamicTank),
    ("evaporation", CmdLang::EvaporationPlant),
    ("sps", CmdLang::Sps),
];

/// Vanilla's `Block.UPDATE_ALL` (`Block.UPDATE_NEIGHBORS | Block.UPDATE_CLIENTS`, the word 3).
const UPDATE_ALL: BlockUpdateFlags = BlockUpdateFlags::from_bits_retain(3);

/// Register `build`, `build remove` and the five structures with their `empty` variants
/// (`BuildCommand.COMMAND`, `:43-60`).
pub(crate) fn register(event: &mut RegisterCommandsEvent<'_>) {
    event.commands.push(
        Command::op("mek build remove", OP_LEVEL)
            .executes(|host, _, command| remove(host, command)),
    );
    for (name, label) in STRUCTURES {
        register_structure(event, name, label.translate(), move |world, empty| {
            build_core(world, name, empty)
        });
    }
}

/// Register a structure and its hollow variant. The builder runs inside the command's world
/// transaction. The optional position defaults to the block above the player's ray hit.
pub fn register_structure(
    event: &mut RegisterCommandsEvent<'_>,
    name: &str,
    label: Text,
    builder: impl Fn(&mut dyn StructureWriter, bool) -> Result<(), Box<Text>> + Send + Sync + 'static,
) {
    let builder = std::sync::Arc::new(builder);
    for (suffix, empty) in [("", false), (" empty", true)] {
        let usage = format!("mek build {name}{suffix} [start:block_pos]");
        let builder = builder.clone();
        let label = label.clone();
        event.commands.push(
            Command::op(&usage, OP_LEVEL).executes(move |host, _, command| {
                let player = require_player(command)?;
                let dim = command
                    .dimension
                    .id(&*host)
                    .ok_or_else(crate::command::dimension_unnamed)?;
                let level = host
                    .level(dim)
                    .ok_or_else(|| crate::command::level_not_open(dim))?;
                let start = match command.argument("start") {
                    Some(CommandArgumentValue::BlockPos(pos)) => {
                        if !level.is_loaded(host, *pos) {
                            return Err(Box::new(Text::translate("argument.pos.unloaded", vec![])));
                        }
                        if !level
                            .in_world_bounds(host, *pos)
                            .ok_or_else(|| build_failure(level))?
                        {
                            return Err(Box::new(Text::translate(
                                "argument.pos.outofworld",
                                vec![],
                            )));
                        }
                        *pos
                    }
                    Some(_) => return Err(crate::command::missing_argument("start")),
                    None => {
                        let hit = player
                            .entity()
                            .pick(host, 100.0, false)
                            .filter(|hit| !hit.miss)
                            .ok_or_else(|| Box::new(CmdLang::ErrorBuildMiss.translate()))?;
                        [hit.block[0], hit.block[1] + 1, hit.block[2]]
                    }
                };
                host.transaction(|host, _| {
                    builder(
                        &mut BuildWorld {
                            host,
                            level,
                            start,
                            states: HashMap::new(),
                        },
                        empty,
                    )
                })
                .map_err(|error| match error {
                    TransactionError::Aborted(text) => text,
                    error => build_failure(error),
                })?;
                let entry = if empty {
                    CmdLang::BuildBuiltEmpty
                } else {
                    CmdLang::BuildBuilt
                };
                feedback(
                    host,
                    entry.translate_colored_args(
                        EnumColor::Gray,
                        &[
                            TextArg::from(EnumColor::Indigo),
                            TextArg::from(label.clone()),
                        ],
                    ),
                    true,
                )?;
                Ok(1)
            }),
        );
    }
}

fn build_failure(error: impl std::fmt::Debug) -> Box<Text> {
    log::error!("/mek build: {error:?}");
    Box::new(Text::translate("command.failed", vec![]))
}

/// Writes positions relative to one structure's origin in its execution level.
struct BuildWorld<'a> {
    host: &'a mut dyn ServerHost,
    level: LevelRef,
    start: [i32; 3],
    states: HashMap<&'static str, BlockState>,
}

impl BuildWorld<'_> {
    fn position(&self, offset: [i32; 3]) -> [i32; 3] {
        std::array::from_fn(|i| self.start[i] + offset[i])
    }
}

impl StructureWriter for BuildWorld<'_> {
    fn set(&mut self, offset: [i32; 3], id: &'static str) -> Result<(), Box<Text>> {
        let state = match self.states.entry(id) {
            std::collections::hash_map::Entry::Occupied(entry) => *entry.get(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let key = self.host.block_key(id).ok_or_else(|| build_failure(id))?;
                *entry.insert(
                    self.host
                        .block_states()
                        .default_state(key)
                        .map_err(build_failure)?,
                )
            }
        };
        let pos = self.position(offset);
        let changed = self
            .level
            .set_block(self.host, pos, state, UPDATE_ALL)
            .map_err(build_failure)?;
        if !changed && self.level.block_state(self.host, pos) != Some(state) {
            return Err(build_failure(("block write refused", pos, id)));
        }
        Ok(())
    }

    /// Initialize the block entity immediately after placing its block.
    fn initialize(&mut self, offset: [i32; 3], init: InitializeBlock) -> Result<(), Box<Text>> {
        let pos = self.position(offset);
        init(self.host, self.level, pos)
    }
}

/// Callback for a placed block entity, inside the placement transaction.
pub type InitializeBlock = fn(&mut dyn ServerHost, LevelRef, [i32; 3]) -> Result<(), Box<Text>>;

/// StructureBuilder operations on offsets relative to the command's origin.
pub trait StructureWriter {
    fn set(&mut self, offset: [i32; 3], id: &'static str) -> Result<(), Box<Text>>;
    fn initialize(&mut self, offset: [i32; 3], init: InitializeBlock) -> Result<(), Box<Text>>;

    /// StructureBuilder.buildPartialFrame and buildWalls. The cutoff omits corners of the
    /// fusion and SPS frames. Walls exclude frame blocks, even where a partial frame has gaps.
    fn shell(
        &mut self,
        [width, height, depth]: [i32; 3],
        cutoff: i32,
        casing: &'static str,
        wall: &dyn Fn(i32) -> &'static str,
        roof: &'static str,
    ) -> Result<(), Box<Text>> {
        for x in cutoff + 1..width - 1 - cutoff {
            for y in [0, height - 1] {
                for z in [0, depth - 1] {
                    self.set([x, y, z], casing)?;
                }
            }
        }
        for y in cutoff + 1..height - 1 - cutoff {
            for x in [0, width - 1] {
                for z in [0, depth - 1] {
                    self.set([x, y, z], casing)?;
                }
            }
        }
        for z in cutoff + 1..depth - 1 - cutoff {
            for x in [0, width - 1] {
                for y in [0, height - 1] {
                    self.set([x, y, z], casing)?;
                }
            }
        }
        for x in 1..width - 1 {
            for z in 1..depth - 1 {
                self.set([x, 0, z], casing)?;
                self.set([x, height - 1, z], roof)?;
            }
        }
        for y in 1..height - 1 {
            for x in 1..width - 1 {
                self.set([x, y, 0], wall(y))?;
                self.set([x, y, depth - 1], wall(y))?;
            }
            for z in 1..depth - 1 {
                self.set([0, y, z], wall(y))?;
                self.set([width - 1, y, z], wall(y))?;
            }
        }
        Ok(())
    }

    /// Fill the interior of a square horizontal layer.
    fn layer(&mut self, width: i32, y: i32, id: &'static str) -> Result<(), Box<Text>> {
        for x in 1..width - 1 {
            for z in 1..width - 1 {
                self.set([x, y, z], id)?;
            }
        }
        Ok(())
    }
}

fn build_core(world: &mut dyn StructureWriter, name: &str, empty: bool) -> Result<(), Box<Text>> {
    const AIR: &str = "minecraft:air";
    const GLASS: &str = "mekanism:structural_glass";
    let (width, height, casing) = match name {
        "boiler" => (18, 18, "mekanism:boiler_casing"),
        "matrix" => (18, 18, "mekanism:induction_casing"),
        "tank" => (18, 18, "mekanism:dynamic_tank"),
        "evaporation" => (4, 18, "mekanism:thermal_evaporation_block"),
        "sps" => (7, 7, "mekanism:sps_casing"),
        _ => return Err(build_failure(name)),
    };
    world.shell(
        [width, height, width],
        if name == "sps" { 1 } else { -1 },
        casing,
        &|_| GLASS,
        GLASS,
    )?;
    // Builders.java (MatrixBuilder) uses sizeY - -3 for the inclusive cell limit.
    let top = match name {
        "matrix" if !empty => height + 3,
        "evaporation" => height - 1,
        _ => height - 2,
    };
    for y in 1..=top {
        let id = match (name, empty, y) {
            ("boiler", false, 1) => "mekanism:superheating_element",
            ("boiler", false, 15) => "mekanism:pressure_disperser",
            ("matrix", false, _) => "mekanism:ultimate_induction_cell",
            _ => AIR,
        };
        world.layer(width, y, id)?;
    }
    match name {
        "matrix" if !empty => {
            world.layer(width, height - 2, "mekanism:ultimate_induction_provider")?
        }
        "evaporation" => world.set([1, 1, 0], "mekanism:thermal_evaporation_controller")?,
        "sps" => {
            // SPSBuilder's parity predicate selects exactly one outermost coordinate.
            for x in [0, 1, 5, 6] {
                for y in [0, 1, 5, 6] {
                    for z in [0, 1, 5, 6] {
                        if [x, y, z].iter().filter(|&&v| v == 0 || v == 6).count() == 1 {
                            world.set([x, y, z], casing)?;
                        }
                    }
                }
            }
        }
        _ => {}
    }
    Ok(())
}

/// `/mek build remove`: delete the Mekanism blocks connected to the one the player looks at
/// (`BuildCommand.destroy`, `:92-124`).
fn remove(host: &mut dyn ServerHost, command: &CommandInvocation) -> Result<i32, Box<Text>> {
    let player = require_player(command)?;
    let Some(hit) = player.entity().pick(host, 100.0, false) else {
        return Err(Box::new(CmdLang::ErrorBuildMiss.translate()));
    };
    if hit.miss {
        return Err(Box::new(CmdLang::ErrorBuildMiss.translate()));
    }
    let Some(dimension) = command.dimension.id(&*host).map(str::to_owned) else {
        return Err(crate::command::dimension_unnamed());
    };
    let Some(level) = host.level(&dimension) else {
        return Err(crate::command::level_not_open(&dimension));
    };
    if !is_mekanism_block(host, level, hit.block) {
        return Err(Box::new(CmdLang::ErrorBuildMiss.translate()));
    }
    let mut traversed = std::collections::HashSet::new();
    let mut open = VecDeque::new();
    open.push_back(hit.block);
    traversed.insert(hit.block);
    while let Some(ptr) = open.pop_front() {
        if !is_mekanism_block(host, level, ptr) {
            continue;
        }
        let replacement = level
            .block_state(host, ptr)
            .and_then(|state| state.fluid_state(&host.block_states()))
            .and_then(|fluid| host.fluid_states().legacy_block(fluid))
            .ok_or_else(|| build_failure(("missing replacement fluid block", ptr)))?;
        // `Level.setBlock` answers whether the block changed; `BuildCommand.destroy` ignores it.
        let _changed = level
            .set_block(
                host,
                ptr,
                replacement,
                UPDATE_ALL
                    | BlockUpdateFlags::SUPPRESS_DROPS
                    | BlockUpdateFlags::SKIP_BLOCK_ENTITY_SIDE_EFFECTS,
            )
            .map_err(build_failure)?;
        for side in DIRECTIONS {
            let offset = [ptr[0] + side[0], ptr[1] + side[1], ptr[2] + side[2]];
            if traversed.insert(offset) {
                open.push_back(offset);
            }
        }
    }
    feedback(
        host,
        CmdLang::BuildRemoved.translate_colored(EnumColor::Gray),
        true,
    )?;
    Ok(1)
}

/// `EnumUtils.DIRECTIONS`: the six block faces in vanilla's order.
const DIRECTIONS: [[i32; 3]; 6] = [
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
];

/// `BuildCommand.isMekanismBlock`: the block's namespace starts with `mekanism`
/// (`Mekanism.MODID`), which covers Mekanism Additions, Generators and Tools too.
fn is_mekanism_block(host: &dyn ServerHost, level: mod_api::LevelRef, pos: [i32; 3]) -> bool {
    let Some(state) = level.block_state(host, pos) else {
        return false;
    };
    let Some(name) = host.block_state_string(state) else {
        return false;
    };
    name.starts_with("mekanism")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Blocks(HashMap<[i32; 3], &'static str>);

    impl StructureWriter for Blocks {
        fn set(&mut self, pos: [i32; 3], id: &'static str) -> Result<(), Box<Text>> {
            self.0.insert(pos, id);
            Ok(())
        }

        fn initialize(&mut self, _: [i32; 3], _: InitializeBlock) -> Result<(), Box<Text>> {
            panic!("boilers have no rotor to initialize");
        }
    }

    #[test]
    fn hollow_boiler_clears_the_entire_interior_and_preserves_the_shell() {
        // Builders.java:23–38 and StructureBuilder.java:24–99. Overlay the empty
        // recipe on a populated boiler so stale heating elements/dispersers are observable.
        let mut blocks = Blocks::default();
        build_core(&mut blocks, "boiler", false).unwrap();
        assert_eq!(blocks.0[&[8, 1, 8]], "mekanism:superheating_element");
        assert_eq!(blocks.0[&[8, 15, 8]], "mekanism:pressure_disperser");
        build_core(&mut blocks, "boiler", true).unwrap();
        assert_eq!(blocks.0.len(), 18_usize.pow(3));
        for ([x, y, z], id) in blocks.0 {
            let boundary = [x, y, z].into_iter().filter(|&v| v == 0 || v == 17).count();
            let want = if y == 0 || boundary >= 2 {
                "mekanism:boiler_casing"
            } else if boundary == 1 {
                "mekanism:structural_glass"
            } else {
                "minecraft:air"
            };
            assert_eq!(id, want, "{x} {y} {z}");
        }
    }

    #[test]
    fn the_five_structures_are_the_ones_mekanism_registers() {
        let names: Vec<&str> = STRUCTURES.iter().map(|(name, _)| *name).collect();
        // `Mekanism.java:313-317`.
        assert_eq!(names, ["boiler", "matrix", "tank", "evaporation", "sps"]);
    }

    #[test]
    fn update_all_is_neighbours_and_clients() {
        assert!(UPDATE_ALL.contains(BlockUpdateFlags::NEIGHBORS));
        assert!(UPDATE_ALL.contains(BlockUpdateFlags::CLIENTS));
        assert_eq!(UPDATE_ALL.bits(), 3, "Block.UPDATE_ALL is 3");
    }

    #[test]
    fn the_flood_fill_visits_the_six_faces_of_a_block() {
        // `EnumUtils.DIRECTIONS` is every `Direction`, each once.
        let mut seen = std::collections::HashSet::new();
        for side in DIRECTIONS {
            assert_eq!(
                side.iter().map(|axis| axis.abs()).sum::<i32>(),
                1,
                "a direction moves along exactly one axis"
            );
            assert!(seen.insert(side));
        }
        assert_eq!(seen.len(), 6);
    }

    #[test]
    fn core_structures_match_java_builders_geometry() {
        // Builders.java:43-140: tank (18x18x18), evaporation (4x18x4 + controller at (1,1,0)),
        // sps (7x7x7, cutoff 1 + 24 corner-ring casings), matrix (18x18x18 + provider at y=16).
        let mut tank = Blocks::default();
        build_core(&mut tank, "tank", false).unwrap();
        assert_eq!(tank.0.len(), 18_usize.pow(3));
        assert_eq!(tank.0[&[0, 0, 0]], "mekanism:dynamic_tank");
        assert_eq!(tank.0[&[9, 9, 9]], "minecraft:air");

        let mut evap = Blocks::default();
        build_core(&mut evap, "evaporation", false).unwrap();
        assert_eq!(evap.0.len(), 4 * 18 * 4);
        assert_eq!(
            evap.0[&[1, 1, 0]],
            "mekanism:thermal_evaporation_controller"
        );
        assert_eq!(evap.0[&[1, 17, 1]], "minecraft:air");

        let mut sps = Blocks::default();
        build_core(&mut sps, "sps", false).unwrap();
        assert_eq!(sps.0[&[1, 0, 1]], "mekanism:sps_casing");
        assert_eq!(sps.0[&[3, 3, 3]], "minecraft:air");
        assert!(!sps.0.contains_key(&[0, 0, 0]));

        let mut matrix = Blocks::default();
        build_core(&mut matrix, "matrix", false).unwrap();
        assert_eq!(
            matrix.0[&[2, 16, 2]],
            "mekanism:ultimate_induction_provider"
        );
        assert_eq!(matrix.0[&[2, 1, 2]], "mekanism:ultimate_induction_cell");
    }

    #[test]
    fn register_structure_rejects_out_of_world_and_raycast_miss_cleanly() {
        use mod_api::__private::game::BackendMutRefOf;
        use mod_api::prelude::*;
        use mod_api::testing::{FakeHost, with_mods};
        use mod_api::{
            Backend, BackendMut, BackendMutRef, BackendRef, ClipHit, CommandArgument,
            CommandArgumentValue, CommandInvocation, CommandSource, DimensionKey, EntityRef, Hooks,
            Host, ModEntry, PermissionLevel, RegisterCommandsEvent, ServerHost,
        };

        struct BuildHost(FakeHost);
        impl EntitySightBackend for BuildHost {
            fn entity_pick(&self, _: EntityRef, _: f64, _: bool) -> Option<ClipHit> {
                None
            }
        }
        impl LevelChunksBackend for BuildHost {
            fn level_is_loaded(&self, level: LevelRef, _: [i32; 3]) -> bool {
                level == self.0.level.level()
            }
        }
        impl LevelDimensionBackend for BuildHost {
            fn dimension_key_id(&self, key: DimensionKey) -> Option<&str> {
                LevelDimensionBackend::dimension_key_id(&self.0, key)
            }
            fn level_in_world_bounds(&self, level: LevelRef, pos: [i32; 3]) -> Option<bool> {
                if level != self.0.level.level() {
                    return None;
                }
                let in_x = (-30_000_000..30_000_000).contains(&pos[0]);
                let in_z = (-30_000_000..30_000_000).contains(&pos[2]);
                let in_y = (-64..320).contains(&pos[1]);
                Some(in_x && in_z && in_y)
            }
        }
        impl EntitiesHost for BuildHost {
            fn level(&self, dimension: &str) -> Option<LevelRef> {
                self.0.level(dimension)
            }
        }
        impl PlayersHost for BuildHost {
            fn player(&self, uuid: u128) -> Option<mod_api::PlayerRef> {
                self.0.player(uuid)
            }
        }
        impl ServicesServerHost for BuildHost {
            fn commands(&mut self) -> &mut dyn mod_api::Commands {
                &mut self.0.commands
            }
        }
        impl Backend for BuildHost {}
        impl BackendMut for BuildHost {}
        impl Host for BuildHost {
            fn backend(&self) -> Option<BackendRef<'_>> {
                Some(mod_api::__private::backend_ref(self))
            }
        }
        impl ServerHost for BuildHost {
            fn backend_mut(&mut self) -> Option<BackendMutRef<'_>> {
                Some(BackendMutRef::of(self))
            }
        }
        mod_api::impl_host_areas!(BuildHost, except(entities, players));
        mod_api::impl_server_host_areas!(BuildHost, except(services));
        mod_api::impl_backend_areas!(
            BuildHost,
            except(entity_sight, level_chunks, level_dimension)
        );
        mod_api::impl_backend_mut_areas!(BuildHost);

        struct BuildCommandFixture;
        #[mod_api::__subscriptions]
        impl Hooks for BuildCommandFixture {
            fn register_commands(
                &self,
                _host: &mut dyn ServerHost,
                event: &mut RegisterCommandsEvent<'_>,
            ) {
                register_structure(
                    event,
                    "turbine-mini",
                    Text::literal("Turbine"),
                    |world, _| {
                        world.set([0, 0, 0], "mekanismgenerators:turbine_rotor")?;
                        Ok(())
                    },
                );
            }
        }

        let mods = vec![ModEntry::new("mekanism", Box::new(BuildCommandFixture))].into();
        with_mods(mods, || {
            let mut host = BuildHost(FakeHost::new());
            let mut registered = Vec::new();
            mod_api::dispatch_register_commands(&mut host, &mut registered);
            assert_eq!(registered.len(), 2);
            let (cmd, exec) =
                mod_api::__private::split_command_registration(registered.remove(0).answer);
            assert_eq!(cmd.usage, "mek build turbine-mini [start:block_pos]");

            let level = host.0.level.level();
            host.0.players.join(1, 1, level);
            let player = host.player(1).unwrap();
            let body = player.body(&host.0).unwrap();
            let source = CommandSource::Player {
                player,
                permission: PermissionLevel::Gamemasters,
            };

            // No start argument and no raycast hit returns ErrorBuildMiss.
            let miss_inv = CommandInvocation::new(
                vec!["mek".into(), "build".into(), "turbine-mini".into()],
                Vec::new(),
                level.dimension(),
                [0.0, 64.0, 0.0],
                [0.0, 0.0],
            )
            .with_player(body);
            let err = exec(&mut host, &source, &miss_inv).unwrap_err();
            assert_eq!(*err, CmdLang::ErrorBuildMiss.translate());

            // Start outside vertical world bounds returns argument.pos.outofworld.
            let oob_inv = CommandInvocation::new(
                vec!["mek".into(), "build".into(), "turbine-mini".into()],
                vec![CommandArgument::new(
                    "start".into(),
                    CommandArgumentValue::BlockPos([0, 500, 0]),
                )],
                level.dimension(),
                [0.0, 64.0, 0.0],
                [0.0, 0.0],
            )
            .with_player(body);
            let err = exec(&mut host, &source, &oob_inv).unwrap_err();
            assert_eq!(*err, Text::translate("argument.pos.outofworld", vec![]));
            assert!(host.0.commands.feedback.is_empty());
        });
    }
}
