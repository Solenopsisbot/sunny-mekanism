// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Retrogen's queue (`mekanism.common.world.QueuedRegenLevelData`).
//!
//! Retrogen re-places Mekanism's ores and salt in chunks that were generated before the ore config
//! changed: a chunk loaded with an older generation version is queued, and each level tick takes
//! chunks off the queue while a 16 ms budget and the server's remaining tick time allow
//! (`QueuedRegenLevelData.tickLevel`).
//!
use crate::resource::{OreType, vein_name};
use mekanism_api::serialization_constants::VERSION;
use mekanism_config::WorldConfig;
use mod_api::{
    AttachmentCodec, AttachmentDescriptor, AttachmentError, AttachmentKey, ChunkPos, ChunkRef,
    Compound, Holder, Identifier, JavaString, LevelRef, PackType, PackageKind, PlaceFeatureRefusal,
    PlacedFeaturePlacement, Registrar, ReloadContext, ServerHost, Tag, TagsUpdateCause,
    WorldgenRandom,
};
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

/// The per-tick share of a level tick retrogen may take (`QueuedRegenLevelData`'s
/// `maximumDeltaTimeNanoSecs`, `Duration.ofMillis(16)`).
pub const MAXIMUM_DELTA_TIME_NANOS: u64 = 16_000_000;

/// A level's chunks waiting to be retrogen'd, in the order they were queued
/// (`QueuedRegenLevelData`'s `chunksToGen`).
#[derive(Clone, Debug, Default)]
pub struct RegenQueue {
    chunks: VecDeque<ChunkPos>,
    pending: HashSet<ChunkPos>,
}

impl RegenQueue {
    /// An empty queue.
    pub fn new() -> Self {
        Self::default()
    }

    /// Queues `chunk` unless it is queued already (`addRegenChunk`).
    pub fn add(&mut self, chunk: ChunkPos) {
        if self.pending.insert(chunk) {
            self.chunks.push_back(chunk);
        }
    }

    /// The chunks still to retrogen, in queue order.
    pub fn chunks(&self) -> &VecDeque<ChunkPos> {
        &self.chunks
    }

    /// How many chunks are waiting.
    pub fn len(&self) -> usize {
        self.chunks.len()
    }

    /// Whether nothing is waiting.
    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    fn pop(&mut self) -> Option<ChunkPos> {
        let next = self.chunks.pop_front()?;
        self.pending.remove(&next);
        Some(next)
    }

    pub fn drain(
        &mut self,
        start_nanos: u64,
        mut now_nanos: impl FnMut() -> u64,
        respect_available_time: bool,
        has_time: impl Fn() -> bool,
        mut regen: impl FnMut(ChunkPos) -> bool,
    ) -> usize {
        let count = self.len();
        drain_budget(
            self,
            count,
            || Duration::from_nanos(now_nanos().saturating_sub(start_nanos)),
            |_| !respect_available_time || has_time(),
            |queue| {
                regen(queue.pop().expect("queued chunk"));
                Ok::<_, std::convert::Infallible>(())
            },
        )
        .unwrap()
    }

    /// The budget as a [`Duration`], for a caller that measures with one.
    pub fn budget() -> Duration {
        Duration::from_nanos(MAXIMUM_DELTA_TIME_NANOS)
    }
}

type LevelQueue = Arc<Mutex<RegenQueue>>;

#[derive(Clone)]
struct Keys {
    version: AttachmentKey<i32>,
    queue: AttachmentKey<LevelQueue>,
}

static KEYS: RwLock<Option<Keys>> = RwLock::new(None);

fn keys() -> Result<Keys, AttachmentError> {
    KEYS.read()
        .expect("retrogen keys")
        .clone()
        .ok_or(AttachmentError::StaleKey)
}

// MekanismAttachmentTypes.java:44–48. Only a positive version survives a save.
fn version_codec() -> AttachmentCodec<i32> {
    AttachmentCodec::new(
        |value, _| {
            Ok((*value > 0)
                .then(|| Compound::from([(JavaString::from(VERSION), Tag::Int(*value))])))
        },
        |data, _| match data.get(&JavaString::from(VERSION)) {
            Some(Tag::Int(value)) if *value >= 0 => Ok(*value),
            _ => Err(AttachmentError::Decode),
        },
    )
}

pub fn register(registrar: &mut dyn Registrar) {
    let version = registrar.register_attachment_type(
        AttachmentDescriptor::new("mekanism:chunk_version", || 0).serialize(version_codec()),
    );
    let queue = registrar.register_attachment_type(AttachmentDescriptor::new(
        "mekanism:queued_regen_chunks",
        LevelQueue::default,
    ));
    *KEYS.write().expect("retrogen keys") = match (version, queue) {
        (Ok(version), Ok(queue)) => Some(Keys { version, queue }),
        other => {
            log::error!("Mekanism retrogen attachment registration failed: {other:?}");
            None
        }
    };
}

/// The command and the chunk-load hook append to the same transient level attachment.
pub fn enqueue(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: ChunkPos,
) -> Result<(), AttachmentError> {
    level.get_attachment(host, &keys()?.queue, |queue| {
        queue.lock().expect("retrogen queue").add(pos)
    })
}

pub fn chunk_load(
    host: &mut dyn ServerHost,
    chunk: ChunkRef,
    new: bool,
    config: &WorldConfig,
) -> Result<(), AttachmentError> {
    let current = config.user_gen_version.get_or_default();
    if current <= 0 || (!new && !config.enable_regeneration.get_or_default()) {
        return Ok(());
    }
    let holder = Holder::Chunk(chunk.pos());
    if needs_regeneration(host, &keys()?.version, holder, current, new)? {
        let [x, z] = chunk.pos();
        enqueue(host, chunk.level(), ChunkPos::new(x, z))?;
    }
    Ok(())
}

/// Reads the chunk's persisted `mekanism:chunk_version` attachment, if present.
pub fn chunk_version(
    host: &mut dyn ServerHost,
    pos: [i32; 2],
) -> Result<Option<i32>, AttachmentError> {
    keys()?
        .version
        .get_existing(host, Holder::Chunk(pos), |saved| saved.copied())
}

/// Snapshots the chunks currently waiting in `level`'s transient retrogen queue, in FIFO order.
pub fn queued_chunks(
    host: &mut dyn ServerHost,
    level: LevelRef,
) -> Result<Vec<ChunkPos>, AttachmentError> {
    level.get_existing_attachment(host, &keys()?.queue, |queue| {
        queue
            .map(|q| {
                q.lock()
                    .expect("retrogen queue")
                    .chunks()
                    .iter()
                    .copied()
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    })
}

fn needs_regeneration(
    host: &mut dyn ServerHost,
    version: &AttachmentKey<i32>,
    holder: Holder,
    current: i32,
    new: bool,
) -> Result<bool, AttachmentError> {
    if new {
        version.set(host, holder, current)?;
        Ok(false)
    } else {
        version.get_existing(host, holder, |saved| saved.copied().unwrap_or(0) < current)
    }
}

// GenHandler.java:65 uses UNDERGROUND_ORES.ordinal() - 1. In 26.3 this
// is STRONGHOLDS. The shipped biome modifier adds the base ores to step 6.
const DECORATION_STEP: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplayRefusal {
    /// The generator's sorted feature index cannot be established from the published data.
    UnknownFeatureIndex,
    DataUnavailable,
}

type Pairs = Arc<[(String, String)]>;
static FEATURES: RwLock<Result<Pairs, ReplayRefusal>> =
    RwLock::new(Err(ReplayRefusal::DataUnavailable));
static KNOWN_CODE: AtomicBool = AtomicBool::new(false);

pub fn server_started(host: &dyn ServerHost) {
    // Code-declared biome modifiers do not appear in the resource list.
    let known = host.mods().iter().all(|package| {
        package.kind() == PackageKind::Content
            || matches!(
                package.id(),
                "mekanism" | "mekanismadditions" | "mekanismgenerators" | "mekanismtools"
            )
    });
    KNOWN_CODE.store(known, Ordering::Release);
    if !known {
        log::debug!(
            "Mekanism retrogen cannot verify code-declared biome modifiers in this installation"
        );
    }
}

pub fn server_stopped() {
    *FEATURES.write().expect("retrogen features") = Err(ReplayRefusal::DataUnavailable);
    KNOWN_CODE.store(false, Ordering::Release);
}

fn feature_pairs() -> Result<Pairs, ReplayRefusal> {
    if !KNOWN_CODE.load(Ordering::Acquire) {
        return Err(ReplayRefusal::UnknownFeatureIndex);
    }
    FEATURES.read().expect("retrogen features").clone()
}

/// Refuse a forced pass before queuing work when the pack needs a live feature index.
pub fn check_replay() -> Result<(), ReplayRefusal> {
    feature_pairs().map(|_| ())
}

/// The currently validated `(base, retrogen_twin)` feature pairs, or the active replay refusal.
pub fn replay_pairs() -> Result<Vec<(String, String)>, ReplayRefusal> {
    feature_pairs().map(|pairs| pairs.to_vec())
}

pub fn tags_updated(context: &dyn ReloadContext, cause: TagsUpdateCause) {
    if matches!(cause, TagsUpdateCause::ServerDataLoad { .. }) {
        let pairs = read_features(context);
        if let Err(error) = pairs {
            log::debug!("Mekanism retrogen replay unavailable: {error:?}");
        }
        *FEATURES.write().expect("retrogen features") = pairs;
    }
}

fn read_features(context: &dyn ReloadContext) -> Result<Pairs, ReplayRefusal> {
    let pack = PackType::ServerData;
    let placed: HashSet<_> = context
        .list_resources(pack, "worldgen/placed_feature", ".json")
        .into_iter()
        .filter(|id| id.namespace() == "mekanism")
        .filter_map(|id| {
            Some(
                id.path()
                    .strip_prefix("worldgen/placed_feature/")?
                    .strip_suffix(".json")?
                    .to_owned(),
            )
        })
        .collect();
    // GAP(B1): `ResizableDiskFeature.java:49` and `salt.json` embed `BlockStateProvider` and
    // `BlockPredicate`, which Sunrise's feature schema does not decode yet. Keep salt withheld
    // from retrogen replay independently of `mekanism:block_salt` until `mekanism:disk` lands.
    if placed.contains("salt") || placed.contains("salt_retrogen") {
        log::debug!(
            "Mekanism retrogen withholding unsupported salt disk feature under B1 \
             (ResizableDiskFeature codec unavailable)"
        );
    }
    let pairs: Pairs = OreType::ALL
        .into_iter()
        .flat_map(OreType::veins)
        .map(vein_name)
        .filter_map(|base| {
            let twin = format!("{base}_retrogen");
            (placed.contains(&base) && placed.contains(&twin))
                .then(|| (format!("mekanism:{base}"), format!("mekanism:{twin}")))
        })
        .collect();

    // Verify absence, never infer a sorted index from file or registry order.
    // A tag at this step can include one of the base features.
    let parse = |id: &Identifier| -> Result<serde_json::Value, ReplayRefusal> {
        let reader = context
            .open_resource(pack, id)
            .map_err(|_| ReplayRefusal::DataUnavailable)?
            .ok_or(ReplayRefusal::DataUnavailable)?;
        serde_json::from_reader(reader).map_err(|_| ReplayRefusal::DataUnavailable)
    };
    let biomes = context.list_resources(pack, "worldgen/biome", ".json");
    if biomes.is_empty() {
        return Err(ReplayRefusal::DataUnavailable);
    }
    for id in biomes {
        let biome = parse(&id)?;
        let steps = biome["features"]
            .as_array()
            .ok_or(ReplayRefusal::DataUnavailable)?;
        if let Some(features) = steps.get(DECORATION_STEP) {
            verify_absent(features, &pairs)?;
        }
    }
    for folder in ["neoforge/biome_modifier", "forge/biome_modifier"] {
        for id in context.list_resources(pack, folder, ".json") {
            let modifier = parse(&id)?;
            match modifier["type"].as_str() {
                Some("neoforge:add_features") => match modifier["step"].as_str() {
                    Some("strongholds") => verify_absent(&modifier["features"], &pairs)?,
                    Some(_) => {}
                    None => return Err(ReplayRefusal::DataUnavailable),
                },
                Some(
                    "neoforge:none"
                    | "neoforge:remove_features"
                    | "neoforge:add_spawns"
                    | "neoforge:remove_spawns"
                    | "sunrise:add_spawns_from",
                ) => {}
                // An unknown modifier codec could inject a replay base into step 5 (`strongholds`).
                _ => return Err(ReplayRefusal::UnknownFeatureIndex),
            }
        }
    }
    Ok(pairs)
}

fn verify_absent(
    features: &serde_json::Value,
    pairs: &[(String, String)],
) -> Result<(), ReplayRefusal> {
    let known_other = |feature: &serde_json::Value| {
        feature.as_str().is_some_and(|name| {
            !name.starts_with('#') && !pairs.iter().any(|(base, _)| base == name)
        })
    };
    if features.as_array().map_or_else(
        || known_other(features),
        |list| list.iter().all(known_other),
    ) {
        Ok(())
    } else {
        Err(ReplayRefusal::UnknownFeatureIndex)
    }
}

fn generate(
    seed: i64,
    min_y: i32,
    pos: ChunkPos,
    pairs: &[(String, String)],
    mut place: impl FnMut(
        &str,
        [i32; 3],
        PlacedFeaturePlacement<'_>,
    ) -> Result<bool, PlaceFeatureRefusal>,
) -> Result<bool, PlaceFeatureRefusal> {
    let origin = [pos.x << 4, (min_y >> 4) << 4, pos.z << 4];
    let mut random = WorldgenRandom::unique();
    let decoration = random.set_decoration_seed(seed, origin[0], origin[2]);
    let mut generated = false;
    let mut attempted = 0usize;
    for (base, twin) in pairs {
        // Util.createIndexIdentityLookup returns -1 for a missing identity.
        random.set_feature_seed(decoration, -1, DECORATION_STEP as i32);
        match place(
            twin,
            origin,
            PlacedFeaturePlacement::new(Some(&mut random), Some(base)),
        ) {
            Ok(placed) => {
                attempted += 1;
                generated |= placed;
            }
            Err(PlaceFeatureRefusal::UnknownFeature) => continue, // missing registry pair
            Err(error) => return Err(error),
        }
    }
    if !pairs.is_empty() && attempted == 0 {
        // None of the expected retrogen twins existed in the placed-feature registry: refuse
        // instead of falsely marking the chunk upgraded.
        return Err(PlaceFeatureRefusal::UnknownFeature);
    }
    Ok(generated)
}

fn drain_budget<C: ?Sized, E>(
    context: &mut C,
    count: usize,
    mut elapsed: impl FnMut() -> Duration,
    has_time: impl Fn(&C) -> bool,
    mut process: impl FnMut(&mut C) -> Result<(), E>,
) -> Result<usize, E> {
    let mut done = 0;
    while done < count && elapsed() < RegenQueue::budget() && has_time(context) {
        process(context)?;
        done += 1;
    }
    Ok(done)
}

pub fn level_tick_post(
    host: &mut dyn ServerHost,
    level: LevelRef,
    config: &WorldConfig,
) -> Result<(), AttachmentError> {
    if !config.enable_regeneration.get_or_default() {
        return Ok(());
    }
    let keys = keys()?;
    let Some(queue) = level.get_existing_attachment(host, &keys.queue, |q| q.cloned())? else {
        return Ok(());
    };
    let count = queue.lock().expect("retrogen queue").len();
    if count == 0 {
        return Ok(());
    }
    let start = Instant::now();
    let respect_time = config.retrogen_respect_available_time.get_or_default();
    let (Ok(pairs), Some(seed), Some((min_y, _))) =
        (feature_pairs(), level.seed(host), level.height(host))
    else {
        return Ok(());
    };
    let version = config.user_gen_version.get_or_default();
    drain_budget(
        host,
        count,
        || start.elapsed(),
        |host| !respect_time || host.server_has_time(),
        |host| -> Result<(), AttachmentError> {
            // Release the attachment's lock before calling placement, which can run other mods.
            let Some(pos) = queue.lock().expect("retrogen queue").pop() else {
                return Ok(());
            };
            let chunk = [pos.x, pos.z];
            if host.chunk(level, chunk).is_none() {
                return Ok(());
            }
            match generate(seed, min_y, pos, &pairs, |id, origin, placement| {
                level.place_placed_feature(host, id, origin, placement)
            }) {
                Ok(generated) => {
                    if generated {
                        log::info!("Regenerating ores and salt at chunk [{}, {}]", pos.x, pos.z);
                    }
                    // Only mark the chunk upgraded after actual replay completes without refusal.
                    keys.version.set(host, Holder::Chunk(chunk), version)?;
                }
                Err(PlaceFeatureRefusal::NotLoaded | PlaceFeatureRefusal::NotInPlace) => {
                    // Sunrise requires the neighbourhood to be resident and the level in place.
                    // Keep the old version untouched and try again on a later tick.
                    queue.lock().expect("retrogen queue").add(pos);
                }
                Err(error) => log::warn!("Mekanism retrogen at {chunk:?} refused: {error}"),
            }
            Ok(())
        },
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // QueuedRegenLevelData.java:37–54 and MekanismAttachmentTypes.java:45–48.
    #[test]
    fn new_chunks_save_the_version_and_old_chunks_keep_theirs_until_processed() {
        let mut host = mod_api::testing::FakeHost::new();
        let version = mod_api::testing::install_attachment_fixture(
            "mekanism",
            AttachmentDescriptor::new("mekanism:chunk_version", || 0).serialize(version_codec()),
        );
        let holder = Holder::Chunk([-2, 3]);
        assert!(needs_regeneration(&mut host, &version, holder, 2, false).unwrap());
        assert!(!version.has(&mut host, holder).unwrap());
        assert!(!needs_regeneration(&mut host, &version, holder, 2, true).unwrap());
        assert!(!needs_regeneration(&mut host, &version, holder, 2, false).unwrap());
        assert!(needs_regeneration(&mut host, &version, holder, 3, false).unwrap());
        let saved = version
            .get_existing(&mut host, holder, |v| v.copied())
            .unwrap()
            .unwrap();
        let codec = version_codec();
        let context = mod_api::CodecContext::empty();
        let record = Compound::from([("version".into(), Tag::Int(2))]);
        assert_eq!(
            (codec.encode)(&saved, &context).unwrap(),
            Some(record.clone())
        );
        assert_eq!((codec.decode)(&record, &context), Ok(2));
        assert_eq!((codec.encode)(&0, &context), Ok(None));
    }

    // GenHandler.java:57–97, with the stream sampled directly from the 26.3 server jar.
    #[test]
    fn each_twin_replays_the_seed_for_its_base_at_the_min_section_origin() {
        let pairs = ["upper", "middle", "small"].map(|suffix| {
            let base = format!("mekanism:ore_osmium_{suffix}");
            (base.clone(), format!("{base}_retrogen"))
        });
        let mut calls = Vec::new();
        let generated = generate(
            1234,
            -64,
            ChunkPos::new(-2, 3),
            &pairs,
            |id, pos, placement| {
                assert_eq!(pos, [-32, -64, 48]);
                let base = placement.top_feature.unwrap();
                assert_eq!(id, format!("{base}_retrogen"));
                let random = placement.random.unwrap();
                assert_eq!(random.next_long(), -3_233_827_557_282_871_705);
                assert_eq!(random.next_int_bound(16), 10);
                calls.push(base.to_owned());
                Ok(calls.len() == 1)
            },
        )
        .unwrap();
        assert!(generated);
        assert_eq!(
            calls,
            [
                "mekanism:ore_osmium_upper",
                "mekanism:ore_osmium_middle",
                "mekanism:ore_osmium_small"
            ]
        );
    }

    #[test]
    fn a_pack_that_can_put_the_base_in_strongholds_requires_its_sorted_index() {
        let pairs = [(
            "mekanism:ore_osmium_upper".to_owned(),
            "mekanism:ore_osmium_upper_retrogen".to_owned(),
        )];
        assert_eq!(
            verify_absent(&serde_json::json!(["minecraft:ore_dirt"]), &pairs),
            Ok(())
        );
        for step in [
            serde_json::json!(["mekanism:ore_osmium_upper"]),
            serde_json::json!("#custom:ores"),
        ] {
            assert_eq!(
                verify_absent(&step, &pairs),
                Err(ReplayRefusal::UnknownFeatureIndex)
            );
        }
    }

    /// `addRegenChunk` keeps the first queue order and drops a repeat.
    #[test]
    fn a_chunk_is_queued_once_in_the_order_it_arrived() {
        let mut queue = RegenQueue::new();
        for (x, z) in [(1, 2), (3, 4), (1, 2), (-5, 6), (3, 4)] {
            queue.add(ChunkPos::new(x, z));
        }
        assert_eq!(
            queue.chunks(),
            &[
                ChunkPos::new(1, 2),
                ChunkPos::new(3, 4),
                ChunkPos::new(-5, 6)
            ]
        );
        assert_eq!(queue.len(), 3);
    }

    /// The tick takes what fits in 16 ms: with a clock that advances a millisecond a look, sixteen
    /// chunks go and the rest wait.
    #[test]
    fn the_tick_takes_what_fits_in_its_budget() {
        let mut queue = RegenQueue::new();
        for x in 0..20 {
            queue.add(ChunkPos::new(x, 0));
        }
        // The clock reads the elapsed value it is asked for (`Util.getNanos` at the check).
        let mut now = 0;
        let mut seen = Vec::new();
        let drained = queue.drain(
            0,
            || {
                let elapsed = now;
                now += 1_000_000;
                elapsed
            },
            true,
            || true,
            |chunk| {
                seen.push(chunk);
                true
            },
        );
        assert_eq!(drained, 16);
        assert_eq!(seen.first(), Some(&ChunkPos::new(0, 0)));
        assert_eq!(seen.last(), Some(&ChunkPos::new(15, 0)));
        assert_eq!(
            queue.chunks(),
            &[
                ChunkPos::new(16, 0),
                ChunkPos::new(17, 0),
                ChunkPos::new(18, 0),
                ChunkPos::new(19, 0)
            ]
        );
    }

    /// A server out of time keeps its queue, and the chunk is not consumed by the check.
    #[test]
    fn no_time_left_leaves_the_queue_untouched() {
        let mut queue = RegenQueue::new();
        queue.add(ChunkPos::new(7, 7));
        let mut now = 0;
        let drained = queue.drain(
            0,
            || {
                now += 1_000;
                now
            },
            true,
            || false,
            |_| panic!("no chunk is retrogen'd without time"),
        );
        assert_eq!(drained, 0);
        assert_eq!(queue.chunks(), &[ChunkPos::new(7, 7)]);
    }

    /// With `retrogenRespectAvailableTime` off, the budget alone decides.
    #[test]
    fn the_time_check_can_be_switched_off() {
        let mut queue = RegenQueue::new();
        queue.add(ChunkPos::new(7, 7));
        let drained = queue.drain(0, || 0, false, || false, |_| true);
        assert_eq!(drained, 1);
        assert!(queue.is_empty());
    }

    static RETROGEN_TEST_LOCK: Mutex<()> = Mutex::new(());

    struct TestPack {
        placed_features: Vec<String>,
        biomes: Vec<(String, String)>,
        modifiers: Vec<(String, String)>,
    }

    impl TestPack {
        fn all_ores_plus_salt() -> Self {
            let mut placed_features = Vec::new();
            for ore in OreType::ALL {
                for vein in ore.veins() {
                    let base = vein_name(vein);
                    placed_features.push(format!("mekanism:worldgen/placed_feature/{base}.json"));
                    placed_features.push(format!(
                        "mekanism:worldgen/placed_feature/{base}_retrogen.json"
                    ));
                }
            }
            // Deliberately include salt & salt_retrogen to prove B1 withholds them.
            placed_features.push("mekanism:worldgen/placed_feature/salt.json".into());
            placed_features.push("mekanism:worldgen/placed_feature/salt_retrogen.json".into());
            Self {
                placed_features,
                biomes: vec![(
                    "minecraft:worldgen/biome/plains.json".into(),
                    r#"{"features":[[],[],[],[],[],["minecraft:ore_dirt"]]}"#.into(),
                )],
                modifiers: vec![
                    (
                        "mekanism:neoforge/biome_modifier/tin.json".into(),
                        r##"{"type":"neoforge:add_features","biomes":"#mekanism:spawn_ores","features":["mekanism:ore_tin_small","mekanism:ore_tin_large"],"step":"underground_ores"}"##.into(),
                    ),
                    (
                        "mekanism:neoforge/biome_modifier/lead.json".into(),
                        r##"{"type":"neoforge:add_features","biomes":"#mekanism:spawn_ores","features":"mekanism:ore_lead_normal","step":"underground_ores"}"##.into(),
                    ),
                    (
                        "mekanismadditions:neoforge/biome_modifier/baby_skeleton.json".into(),
                        r##"{"type":"sunrise:add_spawns_from","biomes":"#minecraft:is_overworld","source":"minecraft:skeleton","spawners":[]}"##.into(),
                    ),
                ],
            }
        }
    }

    impl mod_api::Host for TestPack {}
    mod_api::impl_host_areas!(TestPack, except(resources));
    impl mod_api::prelude::ResourcesHost for TestPack {
        fn list_resources(&self, pack: PackType, prefix: &str, suffix: &str) -> Vec<Identifier> {
            if pack != PackType::ServerData || suffix != ".json" {
                return Vec::new();
            }
            match prefix {
                "worldgen/placed_feature" => self
                    .placed_features
                    .iter()
                    .map(|id| Identifier::parse(id).unwrap())
                    .collect(),
                "worldgen/biome" => self
                    .biomes
                    .iter()
                    .map(|(id, _)| Identifier::parse(id).unwrap())
                    .collect(),
                "neoforge/biome_modifier" => self
                    .modifiers
                    .iter()
                    .map(|(id, _)| Identifier::parse(id).unwrap())
                    .collect(),
                _ => Vec::new(),
            }
        }

        fn open_resource(
            &self,
            pack: PackType,
            id: &Identifier,
        ) -> Result<Option<Box<dyn std::io::Read + '_>>, mod_api::ResourceOpenError> {
            if pack != PackType::ServerData {
                return Ok(None);
            }
            for (entry, body) in self.biomes.iter().chain(&self.modifiers) {
                if id.as_str() == entry {
                    return Ok(Some(Box::new(std::io::Cursor::new(body.as_bytes()))));
                }
            }
            Ok(None)
        }
    }
    impl ReloadContext for TestPack {}

    #[derive(Clone, Copy, Debug)]
    enum PlaceMode {
        Succeed(bool),
        AllUnknown,
        NotLoaded,
        NotInPlace,
        BiomeFilter,
        FirstUnknownRestSucceed,
    }

    struct RetrogenTestHost {
        fake: mod_api::testing::FakeHost,
        seed: Option<i64>,
        has_time: bool,
        loaded_chunks: HashSet<[i32; 2]>,
        place_mode: PlaceMode,
        calls: Vec<(String, [i32; 3], String, i64)>,
    }

    impl RetrogenTestHost {
        fn new(seed: i64) -> Self {
            Self {
                fake: mod_api::testing::FakeHost::new(),
                seed: Some(seed),
                has_time: true,
                loaded_chunks: HashSet::new(),
                place_mode: PlaceMode::Succeed(true),
                calls: Vec::new(),
            }
        }
    }

    impl mod_api::Host for RetrogenTestHost {
        fn backend(&self) -> Option<mod_api::BackendRef<'_>> {
            Some(mod_api::__private::backend_ref(self))
        }
    }
    impl mod_api::ServerHost for RetrogenTestHost {
        fn backend_mut(&mut self) -> Option<mod_api::BackendMutRef<'_>> {
            Some(mod_api::__private::game::BackendMutRefOf::of(self))
        }
    }
    impl mod_api::Backend for RetrogenTestHost {}
    impl mod_api::BackendMut for RetrogenTestHost {}
    mod_api::impl_host_areas!(RetrogenTestHost, except(config, levels, mod_state));
    mod_api::impl_backend_areas!(
        RetrogenTestHost,
        except(level_chunks, level_dimension, level_worldgen)
    );
    mod_api::impl_server_host_areas!(RetrogenTestHost);
    mod_api::impl_backend_mut_areas!(RetrogenTestHost, except(level_worldgen, mod_state));

    impl mod_api::prelude::ConfigHost for RetrogenTestHost {
        fn server_has_time(&self) -> bool {
            self.has_time
        }
        fn mods(&self) -> mod_api::LoadedMods {
            mod_api::prelude::ConfigHost::mods(&self.fake)
        }
    }

    impl mod_api::prelude::LevelsHost for RetrogenTestHost {
        fn chunk(&self, level: LevelRef, pos: [i32; 2]) -> Option<ChunkRef> {
            (level == self.fake.level.level() && self.loaded_chunks.contains(&pos))
                .then(|| ChunkRef::new(level, pos))
        }
    }

    impl mod_api::prelude::LevelChunksBackend for RetrogenTestHost {
        fn level_chunk_ref(&self, level: LevelRef, pos: [i32; 2]) -> Option<ChunkRef> {
            mod_api::prelude::LevelsHost::chunk(self, level, pos)
        }
        fn level_is_loaded(&self, level: LevelRef, pos: [i32; 3]) -> bool {
            level == self.fake.level.level()
                && self.loaded_chunks.contains(&[pos[0] >> 4, pos[2] >> 4])
        }
    }

    impl mod_api::prelude::LevelDimensionBackend for RetrogenTestHost {
        fn level_height(&self, level: LevelRef) -> Option<(i32, i32)> {
            level.height(&self.fake)
        }
    }

    impl mod_api::prelude::ModStateHost for RetrogenTestHost {
        fn attachments(&mut self) -> &mut dyn mod_api::AttachmentStore {
            mod_api::prelude::ModStateHost::attachments(&mut self.fake)
        }
        fn attachments_read(&self) -> &dyn mod_api::AttachmentStoreRead {
            mod_api::prelude::ModStateHost::attachments_read(&self.fake)
        }
    }

    impl mod_api::prelude::ModStateBackendMut for RetrogenTestHost {
        fn level_attachments(
            &mut self,
            level: LevelRef,
            visit: &mut dyn FnMut(&mut dyn mod_api::AttachmentStore),
        ) -> Result<(), AttachmentError> {
            mod_api::prelude::ModStateBackendMut::level_attachments(&mut self.fake, level, visit)
        }
    }

    impl mod_api::prelude::LevelWorldgenBackend for RetrogenTestHost {
        fn level_seed(&self, level: LevelRef) -> Option<i64> {
            (level == self.fake.level.level())
                .then_some(self.seed)
                .flatten()
        }
    }

    impl mod_api::prelude::LevelWorldgenBackendMut for RetrogenTestHost {
        fn level_place_placed_feature(
            &mut self,
            _level: LevelRef,
            placed_feature: &str,
            pos: [i32; 3],
            placement: PlacedFeaturePlacement<'_>,
        ) -> Result<bool, PlaceFeatureRefusal> {
            let draw = placement
                .random
                .expect("retrogen supplies a seeded random")
                .next_long();
            let top = placement
                .top_feature
                .expect("retrogen supplies the base top feature")
                .to_owned();
            let index = self.calls.len();
            self.calls.push((placed_feature.to_owned(), pos, top, draw));
            match self.place_mode {
                PlaceMode::Succeed(placed) => Ok(placed),
                PlaceMode::AllUnknown => Err(PlaceFeatureRefusal::UnknownFeature),
                PlaceMode::NotLoaded => Err(PlaceFeatureRefusal::NotLoaded),
                PlaceMode::NotInPlace => Err(PlaceFeatureRefusal::NotInPlace),
                PlaceMode::BiomeFilter => Err(PlaceFeatureRefusal::BiomeFilter),
                PlaceMode::FirstUnknownRestSucceed => {
                    if index == 0 {
                        Err(PlaceFeatureRefusal::UnknownFeature)
                    } else {
                        Ok(index == 1)
                    }
                }
            }
        }
    }

    /// B1 (`ResizableDiskFeature.java:49`): salt stays explicitly withheld from retrogen replay
    /// even if `salt.json` and `salt_retrogen.json` appear in `worldgen/placed_feature/`, while
    /// all 10 ore vein pairs (tin×2, osmium×3, uranium×2, fluorite×2, lead×1) are admitted.
    #[test]
    fn salt_disk_feature_stays_withheld_under_b1_even_if_present_in_pack() {
        let pack = TestPack::all_ores_plus_salt();
        let pairs = read_features(&pack).expect("all 10 ore veins decode cleanly");
        assert_eq!(pairs.len(), 10);
        let bases: Vec<&str> = pairs.iter().map(|(base, _)| base.as_str()).collect();
        assert_eq!(
            bases,
            [
                "mekanism:ore_tin_small",
                "mekanism:ore_tin_large",
                "mekanism:ore_osmium_upper",
                "mekanism:ore_osmium_middle",
                "mekanism:ore_osmium_small",
                "mekanism:ore_uranium_small",
                "mekanism:ore_uranium_buried",
                "mekanism:ore_fluorite_normal",
                "mekanism:ore_fluorite_buried",
                "mekanism:ore_lead_normal",
            ]
        );
        assert!(
            !pairs
                .iter()
                .any(|(base, twin)| base.contains("salt") || twin.contains("salt")),
            "salt worldgen must remain withheld under B1"
        );
    }

    /// `GenHandler.java:65-97` & B1: any step-5 (`strongholds`) base/tag reference or unknown
    /// custom biome modifier yields `ReplayRefusal::UnknownFeatureIndex`.
    #[test]
    fn biome_modifier_audit_refuses_step_5_conflicts_and_unknown_modifiers() {
        let mut step5_conflict = TestPack::all_ores_plus_salt();
        step5_conflict.modifiers.push((
            "custom:neoforge/biome_modifier/conflict.json".into(),
            r##"{"type":"neoforge:add_features","biomes":"#minecraft:is_overworld","features":"mekanism:ore_tin_small","step":"strongholds"}"##.into(),
        ));
        assert_eq!(
            read_features(&step5_conflict),
            Err(ReplayRefusal::UnknownFeatureIndex)
        );

        let mut custom_modifier = TestPack::all_ores_plus_salt();
        custom_modifier.modifiers.push((
            "custom:neoforge/biome_modifier/mystery.json".into(),
            r##"{"type":"thirdparty:inject_step5","biomes":"#minecraft:is_overworld"}"##.into(),
        ));
        assert_eq!(
            read_features(&custom_modifier),
            Err(ReplayRefusal::UnknownFeatureIndex)
        );
    }

    /// `generate` refuses with `UnknownFeature` when every expected pair is absent from the live
    /// registry (never returning a false `Ok(false)`), while tolerating individual missing pairs.
    #[test]
    fn generate_refuses_when_every_expected_pair_is_missing_from_registry() {
        let pairs = [
            (
                "mekanism:ore_tin_small".to_owned(),
                "mekanism:ore_tin_small_retrogen".to_owned(),
            ),
            (
                "mekanism:ore_lead_normal".to_owned(),
                "mekanism:ore_lead_normal_retrogen".to_owned(),
            ),
        ];
        assert_eq!(
            generate(1234, -64, ChunkPos::new(0, 0), &pairs, |_, _, _| {
                Err(PlaceFeatureRefusal::UnknownFeature)
            }),
            Err(PlaceFeatureRefusal::UnknownFeature)
        );
        let mut seen = 0usize;
        assert_eq!(
            generate(1234, -64, ChunkPos::new(0, 0), &pairs, |_, _, _| {
                seen += 1;
                if seen == 1 {
                    Err(PlaceFeatureRefusal::UnknownFeature)
                } else {
                    Ok(false)
                }
            }),
            Ok(false)
        );
    }

    /// End-to-end `chunk_load` + `level_tick_post` lifecycle against `QueuedRegenLevelData.java`
    /// and `GenHandler.java:65-97`:
    /// - fresh new chunk gets stamped and is never queued;
    /// - disabled retrogen or up-to-date chunk leaves chunk untouched and unqueued;
    /// - older chunk queues without pre-marking its version;
    /// - `ReplayRefusal::UnknownFeatureIndex` (step-5 conflict or unknown code mod) preserves
    ///   both the queue AND the old version;
    /// - `PlaceFeatureRefusal::NotLoaded` / `NotInPlace` re-queues and preserves old version;
    /// - `UnknownFeature` / `BiomeFilter` preserves old version (never marks upgraded on refusal);
    /// - only actual successful replay drains the queue and upgrades the chunk version.
    #[test]
    fn level_tick_post_preserves_queue_and_old_version_on_refusals_and_upgrades_only_after_replay()
    {
        let _guard = RETROGEN_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        struct RegMod;
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for RegMod {
            fn register(&self, r: &mut dyn Registrar, _: &mod_api::RegistrationContext) {
                register(r);
            }
        }
        let mods: mod_api::Mods = vec![mod_api::ModEntry::new("mekanism", Box::new(RegMod))].into();
        let mekanism_only = vec![mod_api::PackageInfo::new(
            "mekanism".into(),
            "10.8.0".into(),
            PackageKind::Code,
            mod_api::Side::Both,
            vec!["mekanism".into()],
            vec![],
        )];
        let with_third_party_code = vec![
            mekanism_only[0].clone(),
            mod_api::PackageInfo::new(
                "thirdparty".into(),
                "1.0.0".into(),
                PackageKind::Code,
                mod_api::Side::Both,
                vec!["thirdparty".into()],
                vec![],
            ),
        ];

        mod_api::__private::with_test_package_inventory(mekanism_only.clone(), || {
            mod_api::testing::with_mods(mods.clone(), || {
                mod_api::__private::part_tests::install_parts_fixture(&mods).unwrap();

                let mut host = RetrogenTestHost::new(1234);
                let level = host.fake.level.level();
                let pos = [-2, 3];
                host.loaded_chunks.insert(pos);
                let chunk = ChunkRef::new(level, pos);

                let config = WorldConfig::new();
                config.user_gen_version.set(3);
                config.enable_regeneration.set(false);

                // 1. Fresh new chunk is stamped with current version (3) and not queued.
                chunk_load(&mut host, chunk, true, &config).unwrap();
                assert_eq!(chunk_version(&mut host, pos).unwrap(), Some(3));
                assert!(queued_chunks(&mut host, level).unwrap().is_empty());

                // 2. Existing chunk at current version (3) with retrogen on is left unqueued.
                config.enable_regeneration.set(true);
                chunk_load(&mut host, chunk, false, &config).unwrap();
                assert!(queued_chunks(&mut host, level).unwrap().is_empty());

                // 3. Existing older chunk (version 1 < 3) with retrogen disabled stays untouched.
                keys()
                    .unwrap()
                    .version
                    .set(&mut host, Holder::Chunk(pos), 1)
                    .unwrap();
                config.enable_regeneration.set(false);
                chunk_load(&mut host, chunk, false, &config).unwrap();
                assert_eq!(chunk_version(&mut host, pos).unwrap(), Some(1));
                assert!(queued_chunks(&mut host, level).unwrap().is_empty());

                // 4. Existing older chunk (version 1 < 3) with retrogen enabled queues without pre-marking.
                config.enable_regeneration.set(true);
                chunk_load(&mut host, chunk, false, &config).unwrap();
                assert_eq!(chunk_version(&mut host, pos).unwrap(), Some(1));
                assert_eq!(
                    queued_chunks(&mut host, level).unwrap(),
                    vec![ChunkPos::new(-2, 3)]
                );

                // 5. UnknownFeatureIndex via step-5 biome conflict keeps queue AND old version.
                server_started(&host);
                let mut bad_pack = TestPack::all_ores_plus_salt();
                bad_pack.biomes[0].1 =
                    r#"{"features":[[],[],[],[],[],["mekanism:ore_osmium_upper"]]}"#.into();
                tags_updated(&bad_pack, TagsUpdateCause::ServerDataLoad { reload: false });
                assert_eq!(check_replay(), Err(ReplayRefusal::UnknownFeatureIndex));
                level_tick_post(&mut host, level, &config).unwrap();
                assert_eq!(chunk_version(&mut host, pos).unwrap(), Some(1));
                assert_eq!(
                    queued_chunks(&mut host, level).unwrap(),
                    vec![ChunkPos::new(-2, 3)]
                );
                assert!(host.calls.is_empty());

                // 6. Valid pack + third-party code mod -> UnknownFeatureIndex keeps queue & old version.
                let good_pack = TestPack::all_ores_plus_salt();
                tags_updated(
                    &good_pack,
                    TagsUpdateCause::ServerDataLoad { reload: false },
                );
                mod_api::__private::with_test_package_inventory(with_third_party_code, || {
                    server_started(&host);
                    assert_eq!(check_replay(), Err(ReplayRefusal::UnknownFeatureIndex));
                    level_tick_post(&mut host, level, &config).unwrap();
                    assert_eq!(chunk_version(&mut host, pos).unwrap(), Some(1));
                    assert_eq!(
                        queued_chunks(&mut host, level).unwrap(),
                        vec![ChunkPos::new(-2, 3)]
                    );
                });

                // Restore known-only mod set: all 10 ore pairs valid, salt withheld.
                server_started(&host);
                assert_eq!(replay_pairs().unwrap().len(), 10);

                // 7. NotLoaded & NotInPlace re-queue chunk and preserve old version.
                for mode in [PlaceMode::NotLoaded, PlaceMode::NotInPlace] {
                    host.place_mode = mode;
                    host.calls.clear();
                    level_tick_post(&mut host, level, &config).unwrap();
                    assert_eq!(chunk_version(&mut host, pos).unwrap(), Some(1));
                    assert_eq!(
                        queued_chunks(&mut host, level).unwrap(),
                        vec![ChunkPos::new(-2, 3)]
                    );
                }

                // 8. All-UnknownFeature & BiomeFilter refuse without marking chunk upgraded.
                for mode in [PlaceMode::AllUnknown, PlaceMode::BiomeFilter] {
                    host.place_mode = mode;
                    host.calls.clear();
                    enqueue(&mut host, level, ChunkPos::new(-2, 3)).unwrap();
                    level_tick_post(&mut host, level, &config).unwrap();
                    assert_eq!(chunk_version(&mut host, pos).unwrap(), Some(1));
                }

                // 9. Successful replay (even with first pair missing) upgrades chunk to version 3.
                host.place_mode = PlaceMode::FirstUnknownRestSucceed;
                host.calls.clear();
                enqueue(&mut host, level, ChunkPos::new(-2, 3)).unwrap();
                level_tick_post(&mut host, level, &config).unwrap();
                assert_eq!(chunk_version(&mut host, pos).unwrap(), Some(3));
                assert!(queued_chunks(&mut host, level).unwrap().is_empty());
                assert_eq!(host.calls.len(), 10);
                // Every call targeted chunk (-2, 3) min section origin [-32, -64, 48] with Java's exact draw.
                for (twin, origin, top, draw) in &host.calls {
                    assert_eq!(*origin, [-32, -64, 48]);
                    assert_eq!(*twin, format!("{top}_retrogen"));
                    assert_eq!(*draw, -3_233_827_557_282_871_705);
                }

                server_stopped();
            });
        });
    }
}
