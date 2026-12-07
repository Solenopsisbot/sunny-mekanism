// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What a transmitter saves, under Mekanism's own keys (`Transmitter.read`/`write`,
//! `UniversalCable.read`/`write`, `BufferedResourceTransmitter.read`/`write`,
//! `ThermodynamicConductor.read`/`write`, `LogisticalTransporter.read`/`write`,
//! `DiversionTransporter.readModes`/`writeModes`).
//!
//! # Why this is not a wire type
//!
//! A saved transmitter is small and every field has a default, so the port reads and writes the
//! block entity's compound field by field instead of carrying a `Wire` struct: an old save missing a
//! key keeps Mekanism's default for it, which is precisely `getByteOr`/`getIntArray(...).orElse`.
//! The compound is the format; [`TransmitterSave`] is the value a caller hands over, and
//! [`read_state`]/[`write_state`] move between the two.
//!
//! # Keys
//!
//! | Key | Java | Type |
//! |---|---|---|
//! | `redstone` | `Transmitter.write` | byte |
//! | `connections` | `currentTransmitterConnections` | byte |
//! | `acceptors` | `acceptorCache.currentAcceptorConnections` | byte |
//! | `connection` | `getRawConnections()` — the six modes | int[6] |
//! | `energy` | `UniversalCable`'s save share | long |
//! | `stored` | `BufferedResourceTransmitter`'s save share | `{type, amount}` |
//! | `heat` | `ThermodynamicConductor`'s buffer | double |
//! | `color` | `LogisticalTransporter.write` | string, absent when uncoloured |
//! | `mode` | `DiversionTransporter.writeModes` | int[6] |
//! | `network` | `writeReducedUpdatedTag` (client) | int, the port's network id |
//! | `scale` | network fill level (client) | float |

use mekanism_api::chemical::ChemicalInstance;
use mekanism_api::serialization_constants::{self as keys};
use mekanism_api::text::EnumColor;
use mekanism_transmitters::{Kind, Mode, Res};
use mod_api::{Compound, FluidIdentity, FluidResource, FluidStack, JavaString, Tag};

use crate::cell::{DiversionControl, TransmitterState};
use crate::shape::SIDES;

/// What one transmitter writes into its compound that is not [`TransmitterState`]: the two bitsets,
/// its share and, for a transporter, its colour and diversion controls.
///
/// The share is a separate value because Mekanism saves the *save share* (`saveShareJournal`), not
/// the live buffer: a chunk save asks the network for the amount this transmitter will take back
/// when it loads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TransmitterSave {
    /// `currentTransmitterConnections`.
    pub connections: u8,
    /// `acceptorCache.currentAcceptorConnections`.
    pub acceptors: u8,
    /// The share of a buffered network this transmitter holds on its own-out: joules,
    /// millibuckets of fluid, millibuckets of chemical, or a conductor's heat.
    pub share: i64,
    /// The share's identity, for a pipe or a tube.
    pub resource: Option<Res>,
    /// The resource's registry id (`minecraft:water`, `mekanism:steam`), which is what the saved
    /// `stored` tag holds. A fluid's id can only be read from a `Host`, so the tile keeps the name
    /// it was loaded with or pulled (`TransmitterState::resource_name`) and the save writes that.
    pub resource_name: Option<String>,
    /// The client's network id and fill level (`writeReducedUpdatedTag`), for package E10.
    pub network: Option<u32>,
    /// The fill level the client draws, `0..=1`.
    pub scale: f32,
}

impl TransmitterSave {
    /// An empty save: no connections and nothing stored.
    pub const fn empty() -> Self {
        Self {
            connections: 0,
            acceptors: 0,
            share: 0,
            resource: None,
            resource_name: None,
            network: None,
            scale: 0.0,
        }
    }
}

/// Reads a transmitter state out of a saved compound, and the bitsets and share beside it.
///
/// `state.kind` and `state.tier` come from the block, not from the compound: a transmitter that
/// loads in another tier (an alloy upgrade) keeps the new block's numbers and only its saved modes
/// and flags.
pub fn read_state(compound: &Compound, state: &mut TransmitterState) -> TransmitterSave {
    let mut save = TransmitterSave::empty();
    state.redstone_reactive = byte(compound, keys::REDSTONE, 0) != 0;
    save.connections = byte(compound, keys::CURRENT_CONNECTIONS, 0);
    save.acceptors = byte(compound, keys::CURRENT_ACCEPTORS, 0);
    if let Some(modes) = int_array(compound, keys::CONNECTION) {
        for (side, raw) in modes.iter().take(SIDES).enumerate() {
            // `ConnectionType.BY_ID.apply(raw)`: out of range reads as NORMAL.
            state.modes[side] = Mode::from_saved(*raw as u8);
        }
    }
    match state.family() {
        Kind::Energy => save.share = long(compound, keys::ENERGY, 0),
        Kind::Fluid | Kind::Chemical => {
            let (resource, name, amount) = read_stored(compound);
            save.resource = resource;
            save.resource_name = name.clone();
            save.share = amount;
            state.resource_name = name;
        }
        Kind::Heat => {
            save.share = double(compound, keys::HEAT_STORED, 0.0) as i64;
        }
        Kind::Item => {}
    }
    if let Some(Tag::String(name)) = compound.get(&JavaString::from(keys::COLOR)) {
        state.colour = EnumColor::from_serialized_name(&name.to_string_lossy());
    }
    if let Some(modes) = int_array(compound, keys::MODE) {
        for (side, raw) in modes.iter().take(SIDES).enumerate() {
            state.diversion[side] = DiversionControl::by_id(*raw);
        }
    }
    if let Some(Tag::Int(net)) = compound.get(&JavaString::from(keys::NETWORK)) {
        save.network = Some(*net as u32);
    }
    save.scale = float(compound, keys::SCALE, 0.0);
    save
}

/// Writes a transmitter state into a compound, keeping Mekanism's keys and leaving the rest of the
/// compound alone.
pub fn write_state(compound: &mut Compound, state: &TransmitterState, save: &TransmitterSave) {
    put_byte(compound, keys::REDSTONE, u8::from(state.redstone_reactive));
    put_byte(compound, keys::CURRENT_CONNECTIONS, save.connections);
    put_byte(compound, keys::CURRENT_ACCEPTORS, save.acceptors);
    compound.insert(
        JavaString::from(keys::CONNECTION),
        Tag::IntArray(state.modes.iter().map(|mode| *mode as i32).collect()),
    );
    match state.family() {
        Kind::Energy => {
            compound.insert(JavaString::from(keys::ENERGY), Tag::Long(save.share));
        }
        Kind::Fluid | Kind::Chemical => {
            // A chemical names itself; a fluid's id needs a `Host`, so it is the name the tile kept.
            let chemical = save.resource.as_ref().and_then(|resource| match resource {
                Res::Chemical(chemical) => Some(chemical.chemical_id().as_str().to_owned()),
                Res::Fluid(_) => None,
            });
            let name = chemical.or_else(|| {
                save.resource_name
                    .clone()
                    .or_else(|| state.resource_name.clone())
            });
            write_stored(compound, name.as_deref(), state.family(), save.share);
        }
        Kind::Heat => {
            compound.insert(
                JavaString::from(keys::HEAT_STORED),
                Tag::Double((save.share as f64).to_bits()),
            );
        }
        Kind::Item => {}
    }
    match state.colour {
        Some(colour) => {
            compound.insert(
                JavaString::from(keys::COLOR),
                Tag::String(JavaString::from(colour.registry_prefix())),
            );
        }
        None => {
            compound.remove(&JavaString::from(keys::COLOR));
        }
    }
    if state.kind == crate::kind::TransmitterType::DiversionTransporter {
        compound.insert(
            JavaString::from(keys::MODE),
            Tag::IntArray(state.diversion.iter().map(|c| *c as i32).collect()),
        );
    }
}

/// The client's reduced update (`Transmitter.writeReducedUpdatedTag`): the two bitsets, the modes,
/// the network id and the fill level. Written to the update tag and read by the client's copy.
pub fn write_client_state(
    compound: &mut Compound,
    state: &TransmitterState,
    save: &TransmitterSave,
) {
    write_state(compound, state, save);
    if let Some(net) = save.network {
        compound.insert(JavaString::from(keys::NETWORK), Tag::Int(net as i32));
    }
    compound.insert(
        JavaString::from(keys::SCALE),
        Tag::Float(save.scale.to_bits()),
    );
}

/// Reads a stored resource and its amount (`LargeResourceStack.StackHelper.readOrEmpty`).
///
/// Mekanism writes `stored` as `{type: <resource>, amount: <long>}`, where a fluid's type tag is
/// `{id: "minecraft:water"}` and a chemical's is its id string.
fn read_stored(compound: &Compound) -> (Option<Res>, Option<String>, i64) {
    let Some(Tag::Compound(inner)) = compound.get(&JavaString::from(keys::STORED)) else {
        return (None, None, 0);
    };
    let amount = match inner.get(&JavaString::from(keys::AMOUNT)) {
        Some(Tag::Long(amount)) => *amount,
        Some(Tag::Int(amount)) => i64::from(*amount),
        _ => 0,
    };
    let Some(kind) = inner.get(&JavaString::from(keys::TYPE)) else {
        return (None, None, amount);
    };
    let name = resource_name_from_tag(kind);
    (resource_from_tag(kind), name, amount)
}

fn write_stored(compound: &mut Compound, resource: Option<&str>, family: Kind, amount: i64) {
    match resource {
        Some(name) if amount > 0 => {
            let Some(kind) = resource_tag(name, family) else {
                compound.remove(&JavaString::from(keys::STORED));
                return;
            };
            compound.insert(
                JavaString::from(keys::STORED),
                Tag::compound([(keys::TYPE, kind), (keys::AMOUNT, Tag::Long(amount))]),
            );
        }
        _ => {
            // `storeNonEmpty`: an empty stack writes nothing at all.
            compound.remove(&JavaString::from(keys::STORED));
        }
    }
}

/// A fluid as `{id: name}` and a chemical as its name, matching the two `ResourceTagCodec`s
/// (`FluidResourceCodec` writes the compound, `ChemicalResourceCodec` the bare string).
///
/// The tag shape is how the two are told apart on the way back in, exactly as Mekanism's
/// `ContainerType.FLUID`/`CHEMICAL` containers do with their own codecs.
pub fn resource_tag(name: &str, family: Kind) -> Option<Tag> {
    if !name.contains(':') {
        return None;
    }
    match family {
        Kind::Chemical => Some(Tag::String(JavaString::from(name))),
        Kind::Fluid => Some(Tag::compound([(
            keys::ID,
            Tag::String(JavaString::from(name)),
        )])),
        Kind::Energy | Kind::Item | Kind::Heat => None,
    }
}

/// The resource name a saved tag holds, whichever of the two shapes it has.
pub fn resource_name_from_tag(tag: &Tag) -> Option<String> {
    match tag {
        Tag::String(name) => Some(name.to_string_lossy()),
        Tag::Compound(_) => match tag.get(keys::ID)? {
            Tag::String(name) => Some(name.to_string_lossy()),
            _ => None,
        },
        _ => None,
    }
}

/// The resource a saved tag names: a chemical (`mekanism:steam`) or a fluid (`minecraft:water`),
/// decided by whether the tag is the fluid shape (`{id: …}`) or a bare name.
pub fn resource_from_tag(tag: &Tag) -> Option<Res> {
    let name = resource_name_from_tag(tag)?;
    match tag {
        // A bare string is a chemical id (`ChemicalResourceCodec`).
        Tag::String(_) => mekanism_api::chemical::ChemicalResource::parse(&name).map(Res::Chemical),
        // The compound shape is a fluid (`FluidResourceCodec`).
        Tag::Compound(_) => {
            let identity = FluidIdentity::of_name(&name)?;
            let stack = FluidStack {
                fluid: identity,
                amount: 1,
                components: None,
            };
            Some(Res::Fluid(FluidResource::of(&stack)))
        }
        _ => None,
    }
}

fn byte(compound: &Compound, key: &str, default: u8) -> u8 {
    match compound.get(&JavaString::from(key)) {
        Some(Tag::Byte(value)) => *value as u8,
        Some(Tag::Int(value)) => *value as u8,
        _ => default,
    }
}

fn put_byte(compound: &mut Compound, key: &str, value: u8) {
    compound.insert(JavaString::from(key), Tag::Byte(value as i8));
}

fn long(compound: &Compound, key: &str, default: i64) -> i64 {
    match compound.get(&JavaString::from(key)) {
        Some(Tag::Long(value)) => *value,
        Some(Tag::Int(value)) => i64::from(*value),
        _ => default,
    }
}

fn float(compound: &Compound, key: &str, default: f32) -> f32 {
    match compound.get(&JavaString::from(key)) {
        Some(Tag::Float(bits)) => f32::from_bits(*bits),
        _ => default,
    }
}

fn double(compound: &Compound, key: &str, default: f64) -> f64 {
    match compound.get(&JavaString::from(key)) {
        Some(Tag::Double(bits)) => f64::from_bits(*bits),
        Some(Tag::Long(value)) => *value as f64,
        _ => default,
    }
}

fn int_array(compound: &Compound, key: &str) -> Option<Vec<i32>> {
    match compound.get(&JavaString::from(key)) {
        Some(Tag::IntArray(values)) => Some(values.clone()),
        Some(Tag::List(list)) => Some(
            list.iter()
                .filter_map(|tag| match tag {
                    Tag::Int(value) => Some(*value),
                    Tag::Byte(value) => Some(i32::from(*value)),
                    _ => None,
                })
                .collect(),
        ),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::tier::BaseTier;

    fn cable_state() -> TransmitterState {
        let mut state = TransmitterState::new(
            crate::kind::TransmitterType::UniversalCable,
            BaseTier::Basic,
        );
        state.modes[0] = Mode::Push;
        state.modes[5] = Mode::Pull;
        state.redstone_reactive = true;
        state
    }

    fn round_trip(
        state: &TransmitterState,
        save: &TransmitterSave,
    ) -> (TransmitterState, TransmitterSave) {
        let mut compound = Compound::new();
        write_state(&mut compound, state, save);
        let mut read = TransmitterState::new(state.kind, state.tier);
        let got = read_state(&compound, &mut read);
        (read, got)
    }

    #[test]
    fn a_cables_modes_and_redstone_survive_a_save() {
        // `Transmitter.write`: redstone, connections, acceptors and the six mode ordinals.
        let state = cable_state();
        let save = TransmitterSave {
            connections: 0b100001,
            acceptors: 0b000010,
            share: 3_000,
            ..TransmitterSave::empty()
        };
        let (read, got) = round_trip(&state, &save);
        assert_eq!(read.modes, state.modes);
        assert!(read.redstone_reactive);
        assert_eq!(got.connections, 0b100001);
        assert_eq!(got.acceptors, 0b000010);
        assert_eq!(got.share, 3_000, "a cable saves its share as `energy`");
    }

    #[test]
    fn a_missing_compound_reads_as_mekanisms_defaults() {
        // `getBooleanOr(REDSTONE, false)`, `getByteOr(CURRENT_CONNECTIONS, 0)` and a missing
        // `connection` array leaving the modes alone (`MISSING_RAW_CONNECTIONS` leaves nothing set).
        let mut state = cable_state();
        let save = read_state(&Compound::new(), &mut state);
        assert!(!state.redstone_reactive);
        assert_eq!(save.connections, 0);
        assert_eq!(save.acceptors, 0);
        assert_eq!(save.share, 0);
        assert_eq!(
            state.modes[0],
            Mode::Push,
            "an absent array changes no mode"
        );
    }

    #[test]
    fn a_pipes_resource_and_amount_survive() {
        // `BufferedResourceTransmitter`: `stored` is `{type, amount}`.
        let mut state = TransmitterState::new(
            crate::kind::TransmitterType::MechanicalPipe,
            BaseTier::Advanced,
        );
        state.modes[2] = Mode::Pull;
        let resource = Res::Fluid(fluid("minecraft:water"));
        let save = TransmitterSave {
            share: 7_500,
            resource: Some(resource.clone()),
            // A fluid's id needs a `Host`, so the tile keeps the name it was loaded with or pulled
            // (`TransmitterState::resource_name`).
            resource_name: Some(String::from("minecraft:water")),
            ..TransmitterSave::empty()
        };
        let (read, got) = round_trip(&state, &save);
        assert_eq!(read.modes, state.modes);
        assert_eq!(got.share, 7_500);
        assert_eq!(got.resource, Some(resource));
        assert_eq!(got.resource_name.as_deref(), Some("minecraft:water"));
    }

    #[test]
    fn a_tubes_chemical_is_saved_as_its_name() {
        // `ChemicalResource.CODEC` writes the id string.
        let state = TransmitterState::new(
            crate::kind::TransmitterType::PressurizedTube,
            BaseTier::Basic,
        );
        let chemical = Res::Chemical(
            mekanism_api::chemical::ChemicalResource::parse("mekanism:steam").expect("steam"),
        );
        let save = TransmitterSave {
            share: 1_000,
            resource: Some(chemical),
            ..TransmitterSave::empty()
        };
        let (_, got) = round_trip(&state, &save);
        assert_eq!(got.resource, save.resource);

        let mut compound = Compound::new();
        write_state(&mut compound, &state, &save);
        let stored = compound
            .get(&JavaString::from(keys::STORED))
            .expect("stored");
        let Tag::Compound(inner) = stored else {
            panic!("stored is a compound")
        };
        assert!(matches!(
            inner.get(&JavaString::from(keys::TYPE)),
            Some(Tag::String(name)) if name.to_string_lossy() == "mekanism:steam"
        ));
    }

    #[test]
    fn an_empty_share_writes_no_stored_key() {
        // `stackHelper.storeNonEmpty`: nothing stored, nothing written.
        let state = TransmitterState::new(
            crate::kind::TransmitterType::MechanicalPipe,
            BaseTier::Basic,
        );
        let mut compound = Compound::new();
        compound.insert(JavaString::from(keys::STORED), Tag::Byte(0));
        write_state(&mut compound, &state, &TransmitterSave::empty());
        assert!(
            !compound.contains_key(&JavaString::from(keys::STORED)),
            "an empty share leaves no stored key"
        );
    }

    #[test]
    fn a_conductors_heat_survives_as_a_double() {
        // `ContainerType.HEAT.saveTo` writes the buffer under `heat`.
        let state = TransmitterState::new(
            crate::kind::TransmitterType::ThermodynamicConductor,
            BaseTier::Elite,
        );
        let save = TransmitterSave {
            share: 123,
            ..TransmitterSave::empty()
        };
        let (_, got) = round_trip(&state, &save);
        assert_eq!(got.share, 123);
    }

    #[test]
    fn a_transporters_colour_and_diversion_modes_survive() {
        // `LogisticalTransporter.write`: `color` as its registry prefix; `DiversionTransporter`
        // writes `mode` as an int array.
        let mut state = TransmitterState::new(
            crate::kind::TransmitterType::DiversionTransporter,
            BaseTier::Basic,
        );
        state.colour = Some(EnumColor::Orange);
        state.diversion = [
            DiversionControl::High,
            DiversionControl::Low,
            DiversionControl::Disabled,
            DiversionControl::Disabled,
            DiversionControl::Disabled,
            DiversionControl::Disabled,
        ];
        let (read, _) = round_trip(&state, &TransmitterSave::empty());
        assert_eq!(read.colour, Some(EnumColor::Orange));
        assert_eq!(read.diversion, state.diversion);
        // Without a colour the key is absent, as `storeNullable` leaves it.
        let mut compound = Compound::new();
        let colourless = TransmitterState::new(
            crate::kind::TransmitterType::LogisticalTransporter,
            BaseTier::Basic,
        );
        write_state(&mut compound, &colourless, &TransmitterSave::empty());
        assert!(!compound.contains_key(&JavaString::from(keys::COLOR)));
    }

    #[test]
    fn the_client_state_carries_the_network_id_and_scale() {
        // `writeReducedUpdatedTag`: the bits, the modes, the network UUID and the scale.
        let state = cable_state();
        let save = TransmitterSave {
            connections: 1,
            acceptors: 0,
            share: 0,
            resource: None,
            resource_name: None,
            network: Some(7),
            scale: 0.5,
        };
        let mut compound = Compound::new();
        write_client_state(&mut compound, &state, &save);
        let mut read = TransmitterState::new(state.kind, state.tier);
        let got = read_state(&compound, &mut read);
        assert_eq!(got.network, Some(7));
        assert_eq!(got.scale, 0.5);
        assert_eq!(read.modes, state.modes);
    }

    fn fluid(id: &str) -> FluidResource {
        let stack = FluidStack {
            fluid: FluidIdentity::of_name(id).expect("a fluid name"),
            amount: 1,
            components: None,
        };
        FluidResource::of(&stack)
    }
}
