// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! P25's observer: records the thermal contacts of Mekanism's fluids on players, items and mobs,
//! and replays Sunrise #7737's fixed 1,1,0 sweep witness.
//!
//! Java gives every fluid one `MekanismFluid` for its source form and one for its flowing form,
//! and both call the same `entityInside` (`MekanismFluid.java:21-32`): 1300 K or hotter clears the
//! freeze, ignites as lava does and runs `Entity::lavaHurt` after it; 273 K or colder freezes.
//! Sunrise dispatches one part per *declared* fluid id for both forms, so the three temperature
//! classes are production fluids: `mekanism:uranium_oxide` (3138 K, hot),
//! `mekanismgenerators:deuterium` (24 K, cold, `GeneratorsFluids.java:23`) and
//! `mekanismgenerators:bioethanol` (300 K, neutral, `GeneratorsFluids.java:22`).
//!
//! A fluid part is told once per swept cell whose fluid shape the entity touches, for source and
//! flowing states alike, and only the local player's predicting client also hears it. This
//! observer therefore keeps the server's cells apart from the client's and from each entity kind.
//! It also attaches a block part to the liquid block of each fluid: the player's block sweep
//! visits that cell in the same tick whether or not the fluid shape reaches the entity, which is
//! how "#7737's witness" is checked — inside the fluid shape one contact, above its surface but
//! still inside the block cell none.
//!
//! The server cannot read the swept cell's fluid state: the view the game passes a contact hook
//! (`HitLevel`) implements `LevelHost` without `fluid_state`, and the trait's default body panics
//! (`SERVER_FLUID_STATE_GAP`). This observer therefore reads no form or amount on the server and
//! writes that gap into the marker instead of claiming a check it cannot make; the predicting
//! client's view does answer, so its log is complete.
//!
//! The contact log is written beside the runner's marker so the Python case can inspect the exact
//! per-tick record after the process exits; the markers are written only once the checks below
//! hold, so the runner's two-process protocol covers a reopen too.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

use mod_api::{
    BlockPart, FluidEntityInsideEvent, FluidPart, Hooks, InsideEffect, LevelRandomHost,
    LevelRandomSide, Registrar, RegistrationContext,
};

/// `MekanismFluids.URANIUM_OXIDE`'s liquid, 3138 K (`MekanismFluids.java`, `ChemicalConstants`).
const HOT: &str = "mekanism:uranium_oxide";
/// `GeneratorsFluids.DEUTERIUM`, 24 K after `FluidDeferredRegister.java:90-98`'s rounding.
const COLD: &str = "mekanismgenerators:deuterium";
/// `GeneratorsFluids.BIOETHANOL`, the shared template's 300 K.
const NEUTRAL: &str = "mekanismgenerators:bioethanol";

/// The three thermal classes, in the order the case places them.
const FLUIDS: [&str; 3] = [HOT, COLD, NEUTRAL];

/// The engine gap this case is held on: the view the game passes a contact hook on the server
/// (`HitLevel`) implements `LevelHost` without `fluid_state`
/// (`crates/sunrise-gameplay-common/src/game/modding/mod_api_host.rs:814`), and the trait's
/// default body panics (`crates/sunrise-mod-vocab/src/world/types.rs:2096-2098`). A part cannot
/// read the swept cell's fluid state there — its form (`FluidState.isSource`) or its amount
/// (`FluidState.getAmount`, which sizes the surface) — inside `fluid_entity_inside` or
/// `entity_inside`. The client's view (`FrictionView`) answers both.
const SERVER_FLUID_STATE_GAP: &str = "FAILED: held on a Sunrise gap: the server contact view \
(HitLevel) implements LevelHost without fluid_state \
(crates/sunrise-gameplay-common/src/game/modding/mod_api_host.rs:814; the default panics at \
crates/sunrise-mod-vocab/src/world/types.rs:2096), so a part cannot read the swept cell's fluid \
state (source or flowing, and the amount the surface is sized from) in fluid_entity_inside or \
entity_inside: the witness, the six form measurements, the item and the mob forms are \
unchecked";

/// Which simulation saw a contact: each swept entity runs on the server, and only the locally
/// controlled player also runs on the predicting client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Server,
    Client,
}

/// Which form of the fluid the contact cell held (`MekanismFluid.Source`/`Flowing`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Form {
    Source,
    Flowing,
}

impl Form {
    fn of(state: mod_api::FluidState) -> Option<Self> {
        if state.is_empty() {
            None
        } else if state.is_source() {
            Some(Self::Source)
        } else {
            Some(Self::Flowing)
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Source => "source",
            Self::Flowing => "flowing",
        }
    }
}

/// One `fluid_entity_inside` call.
struct Contact {
    side: Side,
    tick: i64,
    fluid: String,
    form: Option<Form>,
    pos: [i32; 3],
    entity: u32,
    kind: String,
    /// Read at flush, after `LavaIgnite` ran: `MekanismFluid.java:25`'s hot path is the only one
    /// that sets fire, so this separates hot from cold and neutral in game.
    on_fire: Option<bool>,
}

/// One block contact with a liquid block's cell, whichever form the fluid there has.
struct Cell {
    tick: i64,
    pos: [i32; 3],
    /// The swept entity's feet at flush (`InsideEntityView::position`).
    feet: f64,
    /// The fluid state's own amount at the cell: 8 at rest, `8 - level` for a flowing form.
    /// `None` when the server view cannot answer its fluid state (`SERVER_FLUID_STATE_GAP`).
    amount: Option<u8>,
    entity: u32,
    kind: String,
}

#[derive(Default)]
struct Recorder {
    server_tick: i64,
    client_tick: i64,
    contacts: Vec<Contact>,
    cells: Vec<Cell>,
    server_marker: bool,
    client_marker: bool,
    /// A check failed and its reason is in the marker; do not rewrite it every tick.
    reported_failure: bool,
}

static RECORDER: OnceLock<Mutex<Recorder>> = OnceLock::new();

fn recorder() -> MutexGuard<'static, Recorder> {
    RECORDER
        .get_or_init(|| Mutex::new(Recorder::default()))
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}

fn result_path(suffix: Option<&str>) -> Option<PathBuf> {
    let marker = std::env::var_os("PA_RESULT")?;
    let mut path = PathBuf::from(marker);
    if let Some(suffix) = suffix {
        path = path.with_extension(suffix);
    }
    Some(path)
}

/// Rewrite the contact log. Failures are logged, never dropped: a missing log is what the case
/// reports, and the marker it writes below still says the checks passed.
fn write_log(side: Side) {
    let suffix = match side {
        Side::Server => "contacts-server",
        Side::Client => "contacts-client",
    };
    let Some(path) = result_path(Some(suffix)) else {
        return;
    };
    let log = {
        let recorder = recorder();
        let mut log = String::new();
        for contact in &recorder.contacts {
            if contact.side != side {
                continue;
            }
            writeln!(
                log,
                "S {} {} {} {} {} {} {} {} {}",
                contact.tick,
                contact.fluid,
                contact.form.map_or("unknown", Form::name),
                contact.pos[0],
                contact.pos[1],
                contact.pos[2],
                contact.entity,
                contact.kind,
                contact
                    .on_fire
                    .map_or("-", |on| if on { "fire" } else { "cool" }),
            )
            .expect("writing to a String cannot fail");
        }
        if side == Side::Server {
            for cell in &recorder.cells {
                // `-` is the unread amount of `SERVER_FLUID_STATE_GAP`; the case's log rule
                // refuses a witness built on it rather than reading it as a height.
                let amount = cell
                    .amount
                    .map_or_else(|| "-".to_owned(), |amount| amount.to_string());
                writeln!(
                    log,
                    "B {} {} {} {} {} {} {} {}",
                    cell.tick,
                    cell.pos[0],
                    cell.pos[1],
                    cell.pos[2],
                    cell.feet,
                    amount,
                    cell.entity,
                    cell.kind,
                )
                .expect("writing to a String cannot fail");
            }
        }
        log
    };
    if let Err(error) = std::fs::write(&path, log) {
        eprintln!("[P25] writing {}: {error}", path.display());
    }
}

fn write_marker(suffix: Option<&str>, text: &str) {
    let Some(path) = result_path(suffix) else {
        return;
    };
    if let Err(error) = std::fs::write(&path, text) {
        eprintln!("[P25] writing {}: {error}", path.display());
    }
}

/// The fluid's form at `pos`, which distinguishes a source from a flowing state for the same
/// declared fluid id. The predicting client's view answers `fluid_state`; the server's does not
/// (`SERVER_FLUID_STATE_GAP`), so only the client branch below reads one.
fn client_form_at(host: &dyn mod_api::LevelHost, pos: [i32; 3]) -> Option<Form> {
    host.fluid_state(pos).and_then(Form::of)
}

/// The fluid-contact probe, attached to each of the three production fluids under its declared id
/// (`FluidPart` covers the source and the flowing form, `docs/gaps/port-p9.md`).
struct ContactProbe;

#[mod_api::sunrise_part]
impl FluidPart for ContactProbe {
    fn fluid_entity_inside(
        &self,
        level: LevelRandomSide<'_>,
        event: &mut FluidEntityInsideEvent<'_>,
    ) {
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        // The server's view cannot answer `fluid_state` (`SERVER_FLUID_STATE_GAP`), so the form
        // stays unknown there; the client's view can, and its answer is the prediction's.
        let (side, form) = match level {
            LevelRandomSide::Server(_) => (Side::Server, None),
            LevelRandomSide::Client(host) => (Side::Client, client_form_at(host, pos)),
        };
        let index = {
            let mut recorder = recorder();
            let tick = match side {
                Side::Server => recorder.server_tick,
                Side::Client => recorder.client_tick,
            };
            let index = recorder.contacts.len();
            recorder.contacts.push(Contact {
                side,
                tick,
                fluid: event.fluid.to_owned(),
                form,
                pos,
                entity: event.entity as u32,
                kind: event.kind.to_owned(),
                on_fire: None,
            });
            index
        };
        // `run_after` runs even when nothing queued the effect, so the `on_fire` read is a state
        // read of the flush, not a claim that this contact queued `LavaIgnite` itself.
        event.run_after(InsideEffect::LavaIgnite, move |view| {
            let mut recorder = recorder();
            if let Some(contact) = recorder.contacts.get_mut(index)
                && contact.side == Side::Server
            {
                contact.on_fire = Some(view.is_on_fire());
            }
        });
    }
}

/// The cell probe, attached to each fluid's liquid block. The player's block sweep visits the
/// cell whenever its box intersects it, so this pairs with the fluid contact for the same tick
/// and, with the cell's amount, proves the surface rule: inside the fluid shape one contact,
/// above it none. The amount is the held read (`SERVER_FLUID_STATE_GAP`); the row keeps the
/// visit and the feet so the pairing is recorded for when the view answers.
struct CellProbe;

#[mod_api::sunrise_part]
impl BlockPart for CellProbe {
    fn entity_inside(
        &self,
        _host: &mut dyn LevelRandomHost,
        event: &mut mod_api::EntityInsideEvent<'_>,
    ) {
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let tick = recorder().server_tick;
        let entity = event.entity as u32;
        let kind = event.kind.to_owned();
        event.run_after(InsideEffect::Freeze, move |view| {
            recorder().cells.push(Cell {
                tick,
                pos,
                feet: view.position()[1],
                // The server view cannot answer the cell's fluid state
                // (`SERVER_FLUID_STATE_GAP`), and an invented amount would size a surface the
                // witness compares against. `check_server` names the gap on this `None`.
                amount: None,
                entity,
                kind: kind.clone(),
            });
        });
    }
}

#[derive(Default)]
struct Observer;

#[mod_api::sunrise_mod]
impl Hooks for Observer {
    fn register(&self, registrar: &mut dyn Registrar, _: &RegistrationContext) {
        for fluid in FLUIDS {
            registrar.fluid_key(fluid);
            registrar.fluid_part(fluid, ContactProbe);
            let block = registrar.block_key(fluid);
            registrar.block_part(block, CellProbe);
        }
    }

    fn server_tick(
        &self,
        _host: &mut dyn mod_api::ServerHost,
        event: &mut mod_api::ServerTickEvent<'_>,
    ) {
        match event.phase {
            mod_api::ServerTickPhase::ServerTickStart {
                world_running: true,
            } => {
                recorder().server_tick =
                    i64::try_from(event.context.tick.get()).unwrap_or(i64::MAX);
            }
            mod_api::ServerTickPhase::ServerTickEnd {
                world_running: true,
            } => {
                write_log(Side::Server);
                check_server();
            }
            _ => {}
        }
    }

    fn client_tick_post(
        &self,
        _host: &mut dyn mod_api::ClientHost,
        _event: &mut mod_api::ClientTickPostEvent,
    ) {
        {
            let mut recorder = recorder();
            recorder.client_tick = recorder.client_tick.wrapping_add(1);
        }
        write_log(Side::Client);
        check_client();
    }
}

/// The number of the server's fluid contacts for the swept entity in `cell`'s tick.
fn contacts_in(contacts: &[Contact], cell: &Cell) -> usize {
    contacts
        .iter()
        .filter(|contact| {
            contact.side == Side::Server
                && contact.tick == cell.tick
                && contact.pos == cell.pos
                && contact.entity == cell.entity
        })
        .count()
}

/// The per-tick witness and the three classes' contacts, then the item and mob expectations.
fn check_server() {
    // The server view cannot answer a cell's fluid state (`SERVER_FLUID_STATE_GAP`): the witness
    // sizes its surface and the classes their forms from that read, so name the gap in the marker
    // and stop rather than compare a surface the case never learned. Written once.
    let held = {
        let recorder = recorder();
        !recorder.server_marker
            && recorder
                .cells
                .iter()
                .any(|cell| cell.kind == "minecraft:player" && cell.amount.is_none())
    };
    if held {
        eprintln!("[P25] {SERVER_FLUID_STATE_GAP}");
        write_marker(None, SERVER_FLUID_STATE_GAP);
        recorder().server_marker = true;
        return;
    }
    let (ready, failed, report) = {
        let recorder = recorder();
        if recorder.server_marker {
            return;
        }
        let contacts = &recorder.contacts;
        let player_cells: Vec<&Cell> = recorder
            .cells
            .iter()
            .filter(|cell| cell.kind == "minecraft:player")
            .collect();
        if player_cells.is_empty() {
            return;
        }
        // The witness is per cell: inside the fluid shape exactly one contact each tick, above
        // its surface (but still in the block cell) none. The cold source cell is the one the
        // case intersects twice and then stands above, so it must have both counts, and its
        // inside contacts must be deuterium's source form.
        let mut mismatches = 0usize;
        let mut witness_ok = false;
        let mut witness_cells = 0usize;
        let mut below_ticks = 0usize;
        let mut above_ticks = 0usize;
        let mut cells: BTreeMap<[i32; 3], (usize, usize)> = BTreeMap::new();
        // Every player cell's amount is read: a cell without one returned above as the gap.
        let read: Vec<(&Cell, u8)> = player_cells
            .iter()
            .filter_map(|cell| Some((*cell, cell.amount?)))
            .collect();
        for (cell, amount) in &read {
            let top = f64::from(cell.pos[1]) + f64::from(*amount) / 9.0;
            let inside = cell.feet < top;
            let seen = contacts_in(contacts, cell);
            if seen != usize::from(inside) {
                mismatches += 1;
                continue;
            }
            let entry = cells.entry(cell.pos).or_default();
            if inside {
                entry.0 += 1;
                below_ticks += 1;
            } else {
                entry.1 += 1;
                above_ticks += 1;
            }
        }
        for (pos, (below, above)) in &cells {
            if *below < 2 || *above < 1 {
                continue;
            }
            let cold = contacts.iter().filter(|contact| {
                contact.side == Side::Server
                    && contact.kind == "minecraft:player"
                    && contact.pos == *pos
                    && contact.fluid == COLD
                    && contact.form == Some(Form::Source)
            });
            witness_cells += 1;
            if cold.count() >= 2 {
                witness_ok = true;
            }
        }
        // A player contact with no block-cell entry of the same tick would mean the fluid shape
        // reached the box without the block sweep visiting the cell; that is a mismatch too.
        let unpaired = contacts.iter().any(|contact| {
            contact.side == Side::Server
                && contact.kind == "minecraft:player"
                && !recorder.cells.iter().any(|cell| {
                    cell.kind == "minecraft:player"
                        && cell.tick == contact.tick
                        && cell.pos == contact.pos
                        && cell.entity == contact.entity
                })
        });
        // The six measurement pairs: each fluid's source and flowing state must have been told
        // inside its shape at least once, and only the player's contacts are part of this check.
        let mut seen: BTreeMap<(&str, Form), usize> = BTreeMap::new();
        for contact in contacts {
            if contact.side != Side::Server || contact.kind != "minecraft:player" {
                continue;
            }
            let Some(form) = contact.form else { continue };
            *seen.entry((contact.fluid.as_str(), form)).or_default() += 1;
        }
        let classes = FLUIDS.iter().all(|fluid| {
            [Form::Source, Form::Flowing]
                .iter()
                .all(|form| seen.get(&(*fluid, *form)).is_some_and(|count| *count >= 1))
        });
        let items = FLUIDS
            .iter()
            .all(|fluid| delivered(contacts, "minecraft:item", fluid));
        let mobs = FLUIDS
            .iter()
            .all(|fluid| delivered(contacts, "minecraft:zombie", fluid));
        let ready = mismatches == 0 && !unpaired && witness_ok && classes && items && mobs;
        let report = format!(
            "server: witness cells={witness_cells} (inside {below_ticks}, above {above_ticks}), \
             mismatches={mismatches}, unpaired={unpaired}, classes={classes}, items={items}, \
             mobs={mobs}"
        );
        (ready, mismatches > 0 || unpaired, report)
    };
    if ready {
        eprintln!("[P25] fluid contact checks passed: {report}");
        let reopen = std::env::var_os("PA_REOPEN").is_some();
        write_marker(None, if reopen { "reopen" } else { "first open" });
        recorder().server_marker = true;
    } else if failed && !reported_failure() {
        // A refused or inconsistent contact is a real failure: put the reason in the marker so
        // `run.py` prints it instead of only timing out.
        eprintln!("[P25] fluid contact checks failed: {report}");
        write_marker(None, &report);
        recorder().reported_failure = true;
    }
}

fn reported_failure() -> bool {
    recorder().reported_failure
}

/// Whether every listed production fluid was told to `kind` in its source form on the server.
fn delivered(contacts: &[Contact], kind: &str, fluid: &str) -> bool {
    contacts.iter().any(|contact| {
        contact.side == Side::Server
            && contact.kind == kind
            && contact.fluid == fluid
            && contact.form == Some(Form::Source)
    })
}

/// The predicting client hears only the locally controlled player, so it proves the local
/// prediction saw each fluid (the cold source twice, for the two surface intersections) and
/// never an item or mob.
fn check_client() {
    let (ready, leaked) = {
        let recorder = recorder();
        if recorder.client_marker {
            return;
        }
        let player: Vec<&Contact> = recorder
            .contacts
            .iter()
            .filter(|contact| contact.side == Side::Client && contact.kind == "minecraft:player")
            .collect();
        let count = |fluid: &str| {
            player
                .iter()
                .filter(|contact| contact.fluid == fluid)
                .count()
        };
        let predicted = FLUIDS
            .iter()
            .all(|fluid| count(fluid) >= if *fluid == COLD { 2 } else { 1 });
        let leaked = recorder
            .contacts
            .iter()
            .any(|contact| contact.side == Side::Client && contact.kind != "minecraft:player");
        (predicted && !leaked, leaked)
    };
    if ready {
        eprintln!("[P25] predicting client saw the player's contacts for all three fluids");
        write_marker(Some("client"), "synced");
        recorder().client_marker = true;
    } else if leaked && !reported_failure() {
        // The predicting client predicts only the local player: any other entity kind is an
        // engine bug, recorded in the client marker so `run.py` prints it.
        eprintln!("[P25] the predicting client heard a non-player entity");
        write_marker(
            Some("client"),
            "the predicting client heard a non-player entity",
        );
        recorder().reported_failure = true;
    }
}
