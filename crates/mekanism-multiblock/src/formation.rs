// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Formation (`FormationProtocol`, `FormationResult`, `explore`).
//!
//! Formation is the one moment a multiblock's blocks are checked. It runs when the structure was
//! marked for update by a block change (never on a plain tick), and it is two steps:
//!
//! 1. the structure's plane maps are read into a cuboid
//!    ([`crate::validator::StructureHelper::fetch_cuboid`]), which is what bounds the structure;
//! 2. [`StructureValidator::validate`] walks every block of that cuboid once, checking frames,
//!    valves and inner blocks, and [`StructureValidator::postcheck`] checks what the walk found
//!    (the boiler's dispersers, the matrix's cells, the tank's controller, …).
//!
//! When it succeeds the multiblock's data takes the block positions, the caches the found blocks
//! remembered are merged into one, saved contents are applied, and the manager files the cache
//! under a fresh inventory id.
//!
//! # Failure reasons
//!
//! A failure carries the line the player sees, exactly as Java builds it: gray text, the position
//! in indigo, and for an invalid inner block the block's name in white. The keys are
//! [`MekanismLang::MultiblockInvalidFrame`] and [`MekanismLang::MultiblockInvalidInner`]; a
//! concrete validator adds its own (`MekanismLang::MultiblockInvalidNoController`, …).

use crate::cache::{MultiblockCache, RejectContents};
use crate::data::SharedData;
use crate::manager::{MultiblockKind, MultiblockManager};
use crate::structure::{MAX_SIZE, Structure};
use crate::valve::ValveData;
use crate::world::{MultiblockType, NodeInfo, StructureWorld, offset};
use mekanism_api::MekanismLang;
use mekanism_api::text::{EnumColor, LangEntry, TextArg};
use mod_api::Text;
use mod_api::{BlockPos, Direction, ServerHost, TransactionContext};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

/// How formation went (`FormationProtocol.FormationResult`).
///
/// Java's `noIgnore` flag is kept: a failure a validator raises with it is not ignored even at a
/// position the structure requirement says to ignore (the evaporation plant's tower corners).
#[derive(Clone, Debug, PartialEq)]
pub struct FormationResult {
    formed: bool,
    text: Option<Text>,
    no_ignore: bool,
}

impl FormationResult {
    /// The structure formed (`FormationResult.SUCCESS`).
    pub const SUCCESS: Self = Self {
        formed: true,
        text: None,
        no_ignore: false,
    };

    /// A failure with no message (`FormationResult.FAIL`).
    pub const FAIL: Self = Self {
        formed: false,
        text: None,
        no_ignore: false,
    };

    /// A failure that shows `text` (`FormationResult.fail(Component)`).
    pub fn fail_text(text: Text) -> Self {
        Self {
            formed: false,
            text: Some(text),
            no_ignore: false,
        }
    }

    /// A failure that shows `text` and is not ignored (`FormationResult.fail(Component, noIgnore)`).
    pub fn fail_text_no_ignore(text: Text) -> Self {
        Self {
            formed: false,
            text: Some(text),
            no_ignore: true,
        }
    }

    /// A failure that shows `entry` in gray (`FormationResult.fail(ILangEntry)`).
    pub fn fail_entry(entry: MekanismLang) -> Self {
        Self::fail_text(entry.translate_colored(EnumColor::Gray))
    }

    /// A failure that shows `entry` in gray with the position in indigo
    /// (`FormationResult.fail(ILangEntry, BlockPos)`).
    pub fn fail_entry_pos(entry: MekanismLang, pos: BlockPos) -> Self {
        Self::fail_text(entry.translate_colored_args(
            EnumColor::Gray,
            &[EnumColor::Indigo.into(), text_of_pos(pos).into()],
        ))
    }

    /// [`fail_entry_pos`](Self::fail_entry_pos) with `no_ignore` (`FormationResult.fail(ILangEntry,
    /// BlockPos, noIgnore)`).
    pub fn fail_entry_pos_no_ignore(entry: MekanismLang, pos: BlockPos) -> Self {
        Self::fail_text_no_ignore(entry.translate_colored_args(
            EnumColor::Gray,
            &[EnumColor::Indigo.into(), text_of_pos(pos).into()],
        ))
    }

    /// A failure that shows `entry` in gray with the position in indigo and the block's name in
    /// white (`FormationResult.fail(ILangEntry, BlockPos, BlockState)`).
    pub fn fail_entry_pos_state(entry: MekanismLang, pos: BlockPos, state_name: Text) -> Self {
        Self::fail_text(entry.translate_colored_args(
            EnumColor::Gray,
            &[
                EnumColor::Indigo.into(),
                text_of_pos(pos).into(),
                EnumColor::White.into(),
                state_name.into(),
            ],
        ))
    }

    /// Whether the structure formed (`isFormed`).
    pub const fn is_formed(&self) -> bool {
        self.formed
    }

    /// Whether a validator said this failure must not be ignored (`isNoIgnore`).
    pub const fn is_no_ignore(&self) -> bool {
        self.no_ignore
    }

    /// The line to show the player (`getResultText`).
    pub fn text(&self) -> Option<&Text> {
        self.text.as_ref()
    }
}

/// `FormationProtocol.text(pos)`: the position in parentheses.
pub fn text_of_pos(pos: BlockPos) -> Text {
    MekanismLang::GenericParenthesis.translate_args(&[TextArg::Text(Box::new(
        MekanismLang::GenericBlockPos.translate_args(&[
            TextArg::from(pos.x),
            TextArg::from(pos.y),
            TextArg::from(pos.z),
        ]),
    ))])
}

/// What one validation walk may fill and read: Java's `FormationProtocol<T>` as a validator sees
/// it.
///
/// The sets are the walk's own; the caches are the manager's, read to find a frame block's saved
/// multiblock (`idsFound`).
pub struct FormationContext<'a> {
    /// The level and its block entities.
    pub world: &'a dyn StructureWorld,
    /// The factories of the multiblock type being formed.
    pub kind: &'a dyn MultiblockKind,
    /// The structure being formed, as its plane maps say it is.
    pub structure: &'a Structure,
    /// The block that asked for formation.
    pub pointer: BlockPos,
    /// The multiblock type.
    pub multiblock_type: MultiblockType,
    /// The frame blocks found so far.
    pub locations: &'a mut HashSet<BlockPos>,
    /// The non-air inner blocks found so far.
    pub internal_locations: &'a mut HashSet<BlockPos>,
    /// The valves found so far.
    pub valves: &'a mut HashMap<BlockPos, ValveData>,
    /// The caches of the frame blocks that remember one (`idsFound`).
    pub ids_found: &'a mut HashMap<u128, Arc<Mutex<dyn MultiblockCache>>>,
    /// The manager's caches, by inventory id (`MultiblockManager.getCache`).
    pub manager: &'a MultiblockManager,
    /// The block entities that named a cache the manager no longer has, so they must forget it
    /// (`multiblockTile.resetCache()`).
    pub stale_cache_ids: Vec<BlockPos>,
}

impl FormationContext<'_> {
    /// The saved cache with `id`, if the manager still has it (`manager.getCache(uuid)`).
    pub fn cache(&self, id: u128) -> Option<Arc<Mutex<dyn MultiblockCache>>> {
        self.manager.get_cache(Some(id))
    }
}

/// How a formation run ended: the result, and what the store must apply.
pub struct FormationOutcome {
    /// The result, with its message.
    pub result: FormationResult,
    /// The multiblock's data when it formed.
    pub data: Option<SharedData>,
    /// Items, fluids and chemicals a merged cache could not take. Java drops the items at the
    /// nearest player and vents the chemicals; the caller does that, because it has the host calls
    /// this crate does not use.
    pub rejected: RejectContents,
    /// The block that asked for formation.
    pub pointer: BlockPos,
    /// Block entities whose remembered cache id was stale.
    pub stale_caches: Vec<BlockPos>,
}

impl FormationOutcome {
    fn failed(result: FormationResult, pointer: BlockPos) -> Self {
        Self {
            result,
            data: None,
            rejected: RejectContents::new(),
            pointer,
            stale_caches: Vec::new(),
        }
    }
}

/// One formation run (`FormationProtocol<T>`).
pub struct FormationProtocol<'a> {
    world: &'a dyn StructureWorld,
    kind: &'a dyn MultiblockKind,
    structure: &'a Structure,
    pointer: BlockPos,
    multiblock_type: MultiblockType,
    /// The frame blocks found so far (`locations`).
    pub locations: HashSet<BlockPos>,
    /// The inner blocks found so far (`internalLocations`).
    pub internal_locations: HashSet<BlockPos>,
    /// The valves found so far (`valves`).
    pub valves: HashMap<BlockPos, ValveData>,
    /// The caches the frame blocks remembered (`idsFound`).
    pub ids_found: HashMap<u128, Arc<Mutex<dyn MultiblockCache>>>,
}

impl<'a> FormationProtocol<'a> {
    /// A run for the structure `structure`, asked for by `pointer`.
    pub fn new(
        world: &'a dyn StructureWorld,
        kind: &'a dyn MultiblockKind,
        structure: &'a Structure,
        pointer: BlockPos,
    ) -> Self {
        Self {
            world,
            kind,
            structure,
            pointer,
            multiblock_type: kind.multiblock_type(),
            locations: HashSet::new(),
            internal_locations: HashSet::new(),
            valves: HashMap::new(),
            ids_found: HashMap::new(),
        }
    }

    /// Read and validate the structure before borrowing the host for cache writes.
    pub fn validate(&mut self, manager: &MultiblockManager) -> FormationOutcome {
        let pointer = self.pointer;
        let mut validator = self.kind.create_validator();
        if !validator.precheck(self.structure) {
            return FormationOutcome::failed(FormationResult::FAIL, pointer);
        }
        let data = self.kind.create_data();
        if !data
            .lock()
            .expect("multiblock lock")
            .base_mut()
            .set_shape(validator.shape())
        {
            return FormationOutcome::failed(FormationResult::FAIL, pointer);
        }
        let stale_caches;
        let result = {
            let mut context = FormationContext {
                world: self.world,
                kind: self.kind,
                structure: self.structure,
                pointer,
                multiblock_type: self.multiblock_type,
                locations: &mut self.locations,
                internal_locations: &mut self.internal_locations,
                valves: &mut self.valves,
                ids_found: &mut self.ids_found,
                manager,
                stale_cache_ids: Vec::new(),
            };
            let result = validator.validate(&mut context);
            stale_caches = context.stale_cache_ids;
            result
        };
        if !result.is_formed() {
            let mut outcome = FormationOutcome::failed(result, pointer);
            outcome.stale_caches = stale_caches;
            return outcome;
        }
        let result = {
            let mut guard = data.lock().expect("multiblock lock");
            guard.base_mut().adopt(
                self.locations.clone(),
                self.internal_locations.clone(),
                crate::valve::Valves::with(self.valves.clone()),
            );
            validator.postcheck(&mut *guard, self.world)
        };
        if !result.is_formed() {
            let mut outcome = FormationOutcome::failed(result, pointer);
            outcome.stale_caches = stale_caches;
            return outcome;
        }
        FormationOutcome {
            result: FormationResult::SUCCESS,
            data: Some(data),
            rejected: RejectContents::new(),
            pointer,
            stale_caches,
        }
    }
}

impl FormationOutcome {
    pub(crate) fn apply_caches(
        &mut self,
        kind: &dyn MultiblockKind,
        found: &HashMap<u128, Arc<Mutex<dyn MultiblockCache>>>,
        id: u128,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> crate::cache::CacheResult<Option<Arc<Mutex<dyn MultiblockCache>>>> {
        let Some(shared) = &self.data else {
            return Ok(None);
        };

        let cache = kind.create_cache();
        {
            let mut cache_guard = cache.lock().expect("cache lock");
            let mut caches = found.values();
            // Copy the first cache verbatim: merging it into an empty cache would apply
            // insertion limits and change the concrete type's scalar merge rules.
            if let Some(first) = caches.next() {
                let tag = first.lock().expect("cache lock").save(host)?;
                cache_guard.load(host, &tag)?;
            }
            for source in caches {
                cache_guard.merge(
                    &*source.lock().expect("cache lock"),
                    &mut self.rejected,
                    host,
                    tx,
                )?;
            }
            let mut guard = shared.lock().expect("multiblock lock");
            guard.base_mut().inventory_id = Some(id);
            cache_guard.apply(&*guard, host, tx)?;
            guard.on_created();
            crate::data::clamp_contents(&mut *guard, host, tx)?;
            if found.is_empty() {
                // A fresh cache must be synced back so it is not saved empty.
                cache_guard.sync(&*guard, host, tx)?;
            }
        }
        Ok(Some(cache))
    }
}

/// Java's `FormationProtocol.explore`: a flood fill of positions one `check` away.
///
/// `check(world, start, node, to_check)` decides whether a position is part of the walk; the walk
/// starts at `start` and only continues from positions `check` accepted. Returns how many
/// positions it visited.
pub fn explore<N, F>(
    world: &dyn StructureWorld,
    start: BlockPos,
    node: &N,
    max_count: usize,
    mut check: F,
) -> usize
where
    F: FnMut(&dyn StructureWorld, BlockPos, &N, BlockPos) -> bool,
{
    if !check(world, start, node, start) {
        return 0;
    }
    let mut open: VecDeque<BlockPos> = VecDeque::new();
    let mut traversed: HashSet<BlockPos> = HashSet::new();
    open.push_back(start);
    traversed.insert(start);
    while let Some(ptr) = open.pop_front() {
        if traversed.len() >= max_count {
            return traversed.len();
        }
        for direction in Direction::ALL {
            let candidate = offset(ptr, direction);
            if traversed.contains(&candidate) {
                continue;
            }
            if check(world, start, node, candidate) {
                open.push_back(candidate);
                traversed.insert(candidate);
            }
        }
    }
    traversed.len()
}

/// [`explore`] with Java's default cap of `MAX_SIZE³` positions.
pub fn explore_default<N, F>(
    world: &dyn StructureWorld,
    start: BlockPos,
    node: &N,
    check: F,
) -> usize
where
    F: FnMut(&dyn StructureWorld, BlockPos, &N, BlockPos) -> bool,
{
    explore(
        world,
        start,
        node,
        (MAX_SIZE * MAX_SIZE * MAX_SIZE) as usize,
        check,
    )
}

/// The nodes adjacent to `pos` that are multiblock nodes merging with `node`.
///
/// Java's `Structure.isCompatible` for the merge phase; the port keeps it here so a validator's own
/// `explore` can use it (the boiler's superheating elements walk).
pub fn is_merge_neighbour(world: &dyn StructureWorld, node: &NodeInfo, pos: BlockPos) -> bool {
    world.node(pos).is_some_and(
        |other| match (node.multiblock_type, other.multiblock_type) {
            (Some(a), Some(b)) => a == b,
            (None, None) => true,
            _ => false,
        },
    )
}
