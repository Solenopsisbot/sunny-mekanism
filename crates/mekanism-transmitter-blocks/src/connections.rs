// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Which sides a transmitter connects on: `Transmitter`'s connection pass, as rules over a
//! neighbour view a test can fake.
//!
//! A connection pass reads two bitsets from six neighbours:
//!
//! - **links** (`currentTransmitterConnections`): sides that reach another transmitter of the same
//!   family whose buffer and settings allow the join. These are the graph's edges.
//! - **acceptors** (`currentAcceptorConnections`): sides that reach a capability holder of the
//!   family — the machines a network moves its contents into.
//!
//! A side can be neither, either, or (a machine that is also a transmitter of another family) both.
//! Java derives the mode a player sees from both bitsets: a side with no connection shows `NONE`, a
//! side reaching another transmitter shows `NORMAL`, and otherwise the side's own mode
//! (`Transmitter.getConnectionType`). That derivation is [`ConnectionRules::visible_types`], and the
//! shape table keys off it.
//!
//! The rules themselves — redstone sensitivity, colour compatibility, diversion control, which
//! neighbour is a valid transmitter and which an acceptor — are [`ConnectionRules`], so a unit test
//! runs a whole connection pass without a world.

use mekanism_api::text::EnumColor;
use mekanism_transmitters::{Kind, Mode, Res};
use mod_api::Direction;

use crate::kind::{TransmitterType, family, handles_redstone, has_colour};
use crate::shape::SIDES;

/// The diversion transporter's per-side redstone control (`DiversionTransporter.DiversionControl`).
///
/// Saved as the ordinal, so the order is Mekanism's and must not change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum DiversionControl {
    /// `DISABLED(0)`: the side behaves as its mode says.
    #[default]
    Disabled = 0,
    /// `HIGH(1)`: the side is open only while the block has power.
    High = 1,
    /// `LOW(2)`: the side is open only while the block has no power.
    Low = 2,
}

impl DiversionControl {
    /// All three in ordinal order (`DiversionControl.VALUES`).
    pub const ALL: [Self; 3] = [Self::Disabled, Self::High, Self::Low];

    /// From a saved or synced ordinal (`DiversionControl.BY_ID`, out of range reads as
    /// `DISABLED`).
    pub const fn by_id(index: i32) -> Self {
        match index {
            1 => Self::High,
            2 => Self::Low,
            _ => Self::Disabled,
        }
    }

    /// The next value a right-click cycles to (`IIncrementalEnum.getNext`).
    pub const fn next(self) -> Self {
        match self {
            Self::Disabled => Self::High,
            Self::High => Self::Low,
            Self::Low => Self::Disabled,
        }
    }

    /// The previous value.
    pub const fn previous(self) -> Self {
        match self {
            Self::Disabled => Self::Low,
            Self::High => Self::Disabled,
            Self::Low => Self::High,
        }
    }

    /// Whether the side is open at this power level (`modeReqsMet`): `HIGH` needs power, `LOW` needs
    /// none, `DISABLED` never cares.
    pub const fn reqs_met(self, powered: bool) -> bool {
        match self {
            Self::Disabled => true,
            Self::High => powered,
            Self::Low => !powered,
        }
    }

    /// The translation key of the control's description (`getTextComponent`).
    pub const fn lang_key(self) -> &'static str {
        match self {
            Self::Disabled => "transmitter.mekanism.control.disabled.desc",
            Self::High => "transmitter.mekanism.control.high.desc",
            Self::Low => "transmitter.mekanism.control.low.desc",
        }
    }
}

/// What sits on one side of a transmitter, as the connection pass sees it.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Neighbour {
    /// Nothing there (air, or a block with no block entity).
    #[default]
    Nothing,
    /// Another transmitter.
    Transmitter(Box<TransmitterNeighbour>),
    /// Another block entity, or a normal block.
    Other {
        /// Whether it answers this family's acceptor capability on the side facing back
        /// (`AcceptorCache.getConnectedAcceptor(side) != null`).
        accepts: bool,
    },
}

impl Neighbour {
    /// A neighbouring transmitter of `kind` with `colour`, its buffer's resource when it has one,
    /// whether it is in a network, and whether its facing side allows a connection.
    pub fn transmitter(
        kind: TransmitterType,
        colour: Option<EnumColor>,
        buffer: Option<Res>,
        has_network: bool,
        facing_open: bool,
    ) -> Self {
        Self::Transmitter(Box::new(TransmitterNeighbour {
            kind,
            colour,
            buffer,
            has_network,
            facing_open,
            accepts: false,
        }))
    }

    /// A neighbour that is not a transmitter, answering whether it accepts.
    pub const fn other(accepts: bool) -> Self {
        Self::Other { accepts }
    }

    /// The neighbouring transmitter, if it is one.
    pub fn as_transmitter(&self) -> Option<&TransmitterNeighbour> {
        match self {
            Self::Transmitter(link) => Some(link),
            _ => None,
        }
    }
}

/// A neighbouring transmitter's share of what the connection rules ask about it.
#[derive(Clone, Debug, PartialEq)]
pub struct TransmitterNeighbour {
    /// Its kind, so the family decides whether it is the same network family.
    pub kind: TransmitterType,
    /// Its colour (`LogisticalTransporterBase.getColor`).
    pub colour: Option<EnumColor>,
    /// `getBufferWithFallback().resource()`, empty when it holds nothing.
    pub buffer: Option<Res>,
    /// Whether it is already in a network (`hasTransmitterNetwork`).
    pub has_network: bool,
    /// Whether its own mode on the facing side allows the connection
    /// (`transmitter.canConnect(side.getOpposite())`, the second half of `canConnectMutual`).
    pub facing_open: bool,
    /// Whether it answers *this* family's capability on the side facing back: a transmitter of
    /// another family is an acceptor when it does (`isValidAcceptor`'s cache read).
    pub accepts: bool,
}

impl TransmitterNeighbour {
    /// A neighbour of `kind` that allows the connection and holds nothing.
    pub fn empty(kind: TransmitterType) -> Self {
        Self {
            kind,
            colour: None,
            buffer: None,
            has_network: false,
            facing_open: true,
            accepts: false,
        }
    }

    /// The same neighbour, answering whether it also accepts this family's capability.
    pub const fn accepting(mut self, accepts: bool) -> Self {
        self.accepts = accepts;
        self
    }
}

/// The six neighbours around a transmitter, asked one side at a time.
pub trait NeighbourView {
    /// What is on `side` (`Direction` ordinal).
    fn neighbour(&mut self, side: usize) -> Neighbour;
}

/// Six fixed neighbours, for a unit test or a caller that already has them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FixedNeighbours(pub [Neighbour; SIDES]);

impl NeighbourView for FixedNeighbours {
    fn neighbour(&mut self, side: usize) -> Neighbour {
        self.0[side].clone()
    }
}

/// One transmitter's connection rules: everything `Transmitter` and its subclasses decide about a
/// side, without the world.
#[derive(Clone, Debug, PartialEq)]
pub struct ConnectionRules {
    /// The transmitter's kind, which is its family and its size.
    pub kind: TransmitterType,
    /// The six side modes (`Transmitter.connectionTypes`).
    pub modes: [Mode; SIDES],
    /// Whether the transmitter reacts to redstone at all (`handlesRedstone`).
    pub handles_redstone: bool,
    /// `redstoneReactive`: the saved "reacts to redstone" toggle.
    pub redstone_reactive: bool,
    /// Whether the block currently has power (`setRedstoneState`'s answer, cached).
    pub redstone_powered: bool,
    /// The diversion transporter's per-side controls, `None` for every other transmitter.
    pub diversion: Option<[DiversionControl; SIDES]>,
    /// Its colour, for a logistical transporter (`getColor`).
    pub colour: Option<EnumColor>,
    /// `getBufferWithFallback().resource()`: what it holds, when it holds anything.
    pub buffer: Option<Res>,
}

impl ConnectionRules {
    /// The rules of a `kind` transmitter with `modes` and no redstone reactivity.
    pub fn new(kind: TransmitterType, modes: [Mode; SIDES]) -> Self {
        Self {
            kind,
            modes,
            handles_redstone: handles_redstone(kind),
            redstone_reactive: false,
            redstone_powered: false,
            diversion: None,
            colour: None,
            buffer: None,
        }
    }

    /// Its family.
    pub const fn family(&self) -> Kind {
        family(self.kind)
    }

    /// `isRedstoneActivated`: a redstone-sensitive transmitter with the toggle on and power.
    pub const fn is_redstone_activated(&self) -> bool {
        self.handles_redstone && self.redstone_reactive && self.redstone_powered
    }

    /// `Transmitter.canConnect(side)`: the side is not `NONE`, the block is not redstone-disabled, and
    /// a diversion side's control requirement is met.
    pub fn can_connect(&self, side: usize) -> bool {
        if self.modes[side] == Mode::None {
            return false;
        }
        if self.is_redstone_activated() {
            return false;
        }
        self.diversion_ok(side)
    }

    /// `DiversionTransporter.modeReqsMet(side)`, true for every other transmitter.
    pub fn diversion_ok(&self, side: usize) -> bool {
        match &self.diversion {
            Some(controls) => controls[side].reqs_met(self.redstone_powered),
            None => true,
        }
    }

    /// `exposesInsertCap(side)`: whether the world may insert into this side, which is the mode's
    /// `canAccept` and, for a diversion transporter, the control's requirement.
    pub fn exposes_insert_cap(&self, side: usize) -> bool {
        let base = self.modes[side].can_accept();
        base && self.diversion_ok(side)
    }

    /// Whether another transmitter is a valid neighbour for this family
    /// (`isValidTransmitter`/`isValidTransmitterBasic`).
    ///
    /// The chain is Mekanism's: the families must match (a cable never links a pipe), the
    /// transmitter must support a shared transmission type (one family each here), both sides must
    /// allow the connection (`canConnectMutual`), a logistics neighbour must be colour compatible,
    /// and a buffered one must hold no competing resource.
    pub fn accepts_transmitter(&self, side: usize, other: &TransmitterNeighbour) -> bool {
        if family(other.kind) != self.family() {
            return false;
        }
        if !self.can_connect(side) {
            return false;
        }
        // `canConnectMutual`: the neighbour's own mode on the facing side must allow it.
        if !other.facing_open {
            return false;
        }
        if !self.colour_compatible(other) {
            return false;
        }
        self.buffer_compatible(other)
    }

    /// `LogisticalTransporterBase.isValidTransmitterBasic`: two colours agree when either has none.
    fn colour_compatible(&self, other: &TransmitterNeighbour) -> bool {
        if !has_colour(self.kind) {
            return true;
        }
        match (self.colour, other.colour) {
            (None, _) | (_, None) => true,
            (Some(mine), Some(theirs)) => mine == theirs,
        }
    }

    /// `BufferedResourceTransmitter.isValidTransmitter(other)`: a pipe or a tube joins another only
    /// when one of the two holds nothing or they hold the same resource.
    fn buffer_compatible(&self, other: &TransmitterNeighbour) -> bool {
        if !self.family().is_resource() {
            return true;
        }
        match (&self.buffer, &other.buffer) {
            (None, _) | (_, None) => true,
            (Some(mine), Some(theirs)) => mine == theirs,
        }
    }

    /// The two bitsets a full pass produces: the sides that reach a transmitter, and the sides that
    /// reach an acceptor (`getPossibleTransmitterConnections` +
    /// `getPossibleAcceptorConnections`).
    ///
    /// Both are empty while redstone disables the transmitter, as Java returns zero from both.
    pub fn connections(&self, view: &mut impl NeighbourView) -> (u8, u8) {
        if self.is_redstone_activated() {
            return (0, 0);
        }
        let mut links = 0u8;
        let mut acceptors = 0u8;
        for side in 0..SIDES {
            match view.neighbour(side) {
                Neighbour::Nothing => {}
                Neighbour::Transmitter(other) => {
                    let linked = self.accepts_transmitter(side, &other);
                    if linked {
                        links |= 1 << side;
                    }
                    // `ThermodynamicConductor.isValidAcceptor` (`ThermodynamicConductor.java:72-75`):
                    // other conductors in the heat network are intentionally acceptors as well.
                    if (!linked || self.family() == Kind::Heat)
                        && self.accepts_acceptor(side, &Neighbour::Transmitter(other))
                    {
                        acceptors |= 1 << side;
                    }
                }
                other @ Neighbour::Other { .. } => {
                    if self.accepts_acceptor(side, &other) {
                        acceptors |= 1 << side;
                    }
                }
            }
        }
        (links, acceptors)
    }

    /// `isValidAcceptor`: a machine of this family on the side accepts. For buffered/item
    /// families a transmitter of the same family is never an acceptor, whereas for heat
    /// (`ThermodynamicConductor.java:72-75`) neighbouring conductors are intentionally acceptors.
    pub fn accepts_acceptor(&self, side: usize, neighbour: &Neighbour) -> bool {
        if !self.can_connect(side) {
            // `getPossibleAcceptorConnection` starts from `canConnectMutual(side, tile)`.
            return false;
        }
        match neighbour {
            Neighbour::Nothing => false,
            Neighbour::Transmitter(other) => {
                other.facing_open
                    && (self.family() == Kind::Heat || family(other.kind) != self.family())
                    && other.accepts
            }
            Neighbour::Other { accepts } => *accepts,
        }
    }

    /// `getAllCurrentConnections`: the two bitsets or'd.
    pub const fn all_current(links: u8, acceptors: u8) -> u8 {
        links | acceptors
    }

    /// `Transmitter.getConnectionType(side)`: what the side shows, from the two bitsets.
    pub fn visible_type(&self, side: usize, links: u8, acceptors: u8) -> Mode {
        if !contains_side(Self::all_current(links, acceptors), side) {
            Mode::None
        } else if contains_side(links, side) {
            Mode::Normal
        } else {
            self.modes[side]
        }
    }

    /// The six visible connection types, in `Direction` order: the shape table's key.
    pub fn visible_types(&self, links: u8, acceptors: u8) -> [Mode; SIDES] {
        let mut types = [Mode::None; SIDES];
        for (side, kind) in types.iter_mut().enumerate() {
            *kind = self.visible_type(side, links, acceptors);
        }
        types
    }

    /// `Transmitter.isConnectionType(side, type)`.
    pub fn is_visible_type(&self, side: usize, links: u8, acceptors: u8, kind: Mode) -> bool {
        self.visible_type(side, links, acceptors) == kind
    }
}

/// The side opposite `side` (`Direction.opposite().ordinal()`).
#[inline]
pub const fn opposite_side(side: usize) -> usize {
    side ^ 1
}

/// Whether `bits` contains `side` (`Transmitter.connectionMapContainsSide`).
#[inline]
pub const fn contains_side(bits: u8, side: usize) -> bool {
    bits & (1 << side) != 0
}

/// `Transmitter.setConnectionBit`: `bits` with `side` set or cleared.
#[inline]
pub const fn set_connection_bit(bits: u8, on: bool, side: usize) -> u8 {
    if on {
        bits | (1 << side)
    } else {
        bits & !(1 << side)
    }
}

/// The `Direction` of `side` in vanilla's order.
pub fn direction(side: usize) -> Direction {
    Direction::ALL[side]
}

/// `Transmitter.getSideLookingAt`: which connected side a click landed on, or `None` when it landed
/// on the core.
///
/// The hit point is in block units (`0..1` on each axis). Java ray-traces the player's look vector
/// against the collision boxes and maps the hit box back to a direction, skipping the core; the
/// click's own hit point says the same thing without the player's rotation, so the port reads it
/// directly: the side whose stub contains the point wins, and a point only in the core is the core.
pub fn part_at(size: crate::shape::Size, kinds: &[Mode; SIDES], hit: [f64; 3]) -> Option<usize> {
    for (side, kind) in kinds.iter().enumerate() {
        for b in crate::shape::side_shape(size, *kind, side) {
            if contains_point(b, hit) {
                return Some(side);
            }
        }
    }
    None
}

/// Whether `point` is inside `b`, with the tiny tolerance a floating-point hit on a face needs.
fn contains_point(b: &[f64; 6], point: [f64; 3]) -> bool {
    const EPSILON: f64 = 1e-7;
    (0..3).all(|axis| point[axis] >= b[axis] - EPSILON && point[axis] <= b[axis + 3] + EPSILON)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::chemical::ChemicalResource;

    /// A fluid as a `Res` identity, the way a pipe carries one.
    fn fluid(id: &str) -> Res {
        let stack = mod_api::FluidStack {
            fluid: mod_api::FluidIdentity::of_name(id).expect("a fluid name"),
            amount: 1,
            components: None,
        };
        Res::Fluid(mod_api::FluidResource::of(&stack))
    }

    /// A chemical as a `Res` identity.
    fn chemical(id: &str) -> Res {
        Res::Chemical(ChemicalResource::parse(id).expect("a chemical id"))
    }

    fn rules(kind: TransmitterType, mode: Mode) -> ConnectionRules {
        ConnectionRules::new(kind, [mode; SIDES])
    }

    #[test]
    fn modes_decide_which_side_shows_what() {
        // `Transmitter.getConnectionType`: no connection at all is NONE, a transmitter link is
        // NORMAL whatever the mode says, and otherwise the side's own mode shows.
        let mut r = rules(TransmitterType::UniversalCable, Mode::Pull);
        r.modes[3] = Mode::Push;
        let links = 1 << 0 | 1 << 3;
        let acceptors = 1 << 1 | 1 << 3;
        assert_eq!(
            r.visible_type(0, links, acceptors),
            Mode::Normal,
            "a link shows NORMAL"
        );
        assert_eq!(
            r.visible_type(1, links, acceptors),
            Mode::Pull,
            "an acceptor shows the mode"
        );
        assert_eq!(
            r.visible_type(3, links, acceptors),
            Mode::Normal,
            "a link wins over the mode"
        );
        assert_eq!(
            r.visible_type(2, links, acceptors),
            Mode::None,
            "nothing connects"
        );
        assert!(r.is_visible_type(2, links, acceptors, Mode::None));
        assert!(!r.is_visible_type(0, links, acceptors, Mode::Pull));
    }

    #[test]
    fn a_none_side_never_connects_even_to_a_transmitter() {
        let mut r = rules(TransmitterType::MechanicalPipe, Mode::Normal);
        r.modes[0] = Mode::None;
        let view = FixedNeighbours([
            Neighbour::transmitter(TransmitterType::MechanicalPipe, None, None, false, true),
            Neighbour::transmitter(TransmitterType::MechanicalPipe, None, None, false, true),
            Neighbour::Nothing,
            Neighbour::Nothing,
            Neighbour::Nothing,
            Neighbour::Nothing,
        ]);
        let (links, acceptors) = r.connections(&mut FixedNeighbours(view.0.clone()));
        assert_eq!(links, 1 << 1, "only the UP side links");
        assert_eq!(acceptors, 0);
    }

    #[test]
    fn redstone_disables_both_bitsets_entirely() {
        // `getPossibleTransmitterConnections`/`getPossibleAcceptorConnections` return zero when
        // `isRedstoneActivated()`.
        let mut r = rules(TransmitterType::UniversalCable, Mode::Normal);
        r.redstone_reactive = true;
        r.redstone_powered = true;
        let mut view = FixedNeighbours([
            Neighbour::transmitter(TransmitterType::UniversalCable, None, None, true, true),
            Neighbour::other(true),
            Neighbour::other(true),
            Neighbour::other(true),
            Neighbour::other(true),
            Neighbour::other(true),
        ]);
        assert!(r.is_redstone_activated());
        assert_eq!(r.connections(&mut view), (0, 0));
        assert!(!r.can_connect(0), "a powered reactor connects nothing");
        // A transporter ignores redstone altogether (`handlesRedstone` is false).
        let mut t = rules(TransmitterType::LogisticalTransporter, Mode::Normal);
        t.redstone_reactive = true;
        t.redstone_powered = true;
        assert!(!t.is_redstone_activated());
        let mut view = FixedNeighbours([
            Neighbour::transmitter(
                TransmitterType::LogisticalTransporter,
                None,
                None,
                true,
                true,
            ),
            Neighbour::Nothing,
            Neighbour::Nothing,
            Neighbour::Nothing,
            Neighbour::Nothing,
            Neighbour::Nothing,
        ]);
        assert_eq!(t.connections(&mut view).0, 1);
    }

    #[test]
    fn two_pipes_with_different_fluids_do_not_link() {
        // `MechanicalPipe.isValidTransmitter`: `isValidTransmitter(other)` compares the buffers.
        let water = fluid("minecraft:water");
        let lava = fluid("minecraft:lava");
        let mut r = rules(TransmitterType::MechanicalPipe, Mode::Normal);
        r.buffer = Some(water.clone());
        assert!(r.accepts_transmitter(0, &neighbour_pipe(Some(water.clone()))));
        assert!(!r.accepts_transmitter(0, &neighbour_pipe(Some(lava))));
        assert!(
            r.accepts_transmitter(0, &neighbour_pipe(None)),
            "an empty neighbour joins anything"
        );
        // And an empty pipe joins a full one.
        r.buffer = None;
        assert!(r.accepts_transmitter(0, &neighbour_pipe(Some(fluid("minecraft:lava")))));
    }

    fn neighbour_pipe(buffer: Option<Res>) -> TransmitterNeighbour {
        TransmitterNeighbour {
            kind: TransmitterType::MechanicalPipe,
            colour: None,
            buffer,
            has_network: false,
            facing_open: true,
            accepts: false,
        }
    }

    #[test]
    fn a_tube_compares_chemicals_the_same_way() {
        let steam = chemical("mekanism:steam");
        let other = chemical("mekanism:hydrogen");
        let mut r = rules(TransmitterType::PressurizedTube, Mode::Normal);
        r.buffer = Some(steam.clone());
        let mut n = neighbour_pipe(Some(other));
        n.kind = TransmitterType::PressurizedTube;
        assert!(!r.accepts_transmitter(1, &n));
        n.buffer = Some(steam);
        assert!(r.accepts_transmitter(1, &n));
    }

    #[test]
    fn a_cable_never_links_a_pipe() {
        let r = rules(TransmitterType::UniversalCable, Mode::Normal);
        let mut n = neighbour_pipe(None);
        assert!(!r.accepts_transmitter(0, &n));
        n.kind = TransmitterType::UniversalCable;
        assert!(r.accepts_transmitter(0, &n), "same family and both empty");
    }

    #[test]
    fn transporter_colours_must_agree_where_both_are_set() {
        // `LogisticalTransporterBase.isValidTransmitterBasic`: null, null or equal.
        let mut r = rules(TransmitterType::LogisticalTransporter, Mode::Normal);
        let mut n = TransmitterNeighbour {
            kind: TransmitterType::LogisticalTransporter,
            colour: Some(EnumColor::Red),
            buffer: None,
            has_network: false,
            facing_open: true,
            accepts: false,
        };
        assert!(r.accepts_transmitter(0, &n), "uncoloured joins a red one");
        r.colour = Some(EnumColor::Red);
        assert!(r.accepts_transmitter(0, &n), "two reds join");
        n.colour = Some(EnumColor::DarkBlue);
        assert!(!r.accepts_transmitter(0, &n), "red does not join dark blue");
        n.colour = None;
        assert!(
            r.accepts_transmitter(0, &n),
            "a red joins an uncoloured one"
        );
        // The restrictive transporter has no colour, so it never compares one.
        let mut restrictive = rules(TransmitterType::RestrictiveTransporter, Mode::Normal);
        restrictive.colour = None;
        let mut other = n.clone();
        other.colour = Some(EnumColor::DarkBlue);
        assert!(restrictive.accepts_transmitter(0, &other));
    }

    #[test]
    fn a_machine_of_another_family_is_an_acceptor_not_a_link() {
        // `isValidAcceptor`: a transmitter of *another* transmission type answers its own
        // capability, and is an acceptor when it does.
        let r = rules(TransmitterType::UniversalCable, Mode::Normal);
        let mut view = FixedNeighbours([
            Neighbour::transmitter(TransmitterType::MechanicalPipe, None, None, true, true),
            Neighbour::other(true),
            Neighbour::other(false),
            Neighbour::transmitter(TransmitterType::UniversalCable, None, None, true, true),
            Neighbour::Nothing,
            Neighbour::Nothing,
        ]);
        let (links, acceptors) = r.connections(&mut view);
        assert_eq!(links, 1 << 3, "the cable on DOWN links");
        assert_eq!(
            acceptors, 0b10,
            "the machine accepts; a pipe that answers no energy capability does not"
        );
        // A pipe that does answer the capability is an acceptor, exactly as `isValidAcceptor`
        // polls it.
        let mut view = FixedNeighbours([
            Neighbour::Transmitter(Box::new(
                TransmitterNeighbour::empty(TransmitterType::MechanicalPipe).accepting(true),
            )),
            Neighbour::Nothing,
            Neighbour::Nothing,
            Neighbour::Nothing,
            Neighbour::Nothing,
            Neighbour::Nothing,
        ]);
        assert_eq!(r.connections(&mut view), (0, 1));
        // A pipe that does not answer the energy capability is not an acceptor.
        let mut view = FixedNeighbours([
            Neighbour::Transmitter(Box::new(TransmitterNeighbour {
                kind: TransmitterType::MechanicalPipe,
                colour: None,
                buffer: None,
                has_network: true,
                facing_open: true,
                accepts: false,
            })),
            Neighbour::Nothing,
            Neighbour::Nothing,
            Neighbour::Nothing,
            Neighbour::Nothing,
            Neighbour::Nothing,
        ]);
        assert_eq!(r.connections(&mut view), (0, 0));
    }

    #[test]
    fn a_push_side_exposes_no_insert_cap() {
        // `TileEntityTransmitter.canInsert`: `getConnectionType(side).canAccept()`, plus the
        // diversion control's requirement.
        let mut r = rules(TransmitterType::LogisticalTransporter, Mode::Push);
        assert!(!r.exposes_insert_cap(0));
        r.modes[0] = Mode::Pull;
        assert!(r.exposes_insert_cap(0));
        r.modes[0] = Mode::Normal;
        assert!(r.exposes_insert_cap(0));
        r.modes[0] = Mode::None;
        assert!(!r.exposes_insert_cap(0));
    }

    #[test]
    fn diversion_control_gates_a_side_on_power() {
        // `DiversionTransporter`: HIGH opens with power, LOW without, DISABLED always.
        let mut r = rules(TransmitterType::DiversionTransporter, Mode::Normal);
        r.diversion = Some([
            DiversionControl::High,
            DiversionControl::Low,
            DiversionControl::Disabled,
            DiversionControl::Disabled,
            DiversionControl::Disabled,
            DiversionControl::Disabled,
        ]);
        r.redstone_powered = false;
        assert!(!r.can_connect(0), "HIGH is shut while unpowered");
        assert!(r.can_connect(1), "LOW is open while unpowered");
        assert!(r.can_connect(2));
        r.redstone_powered = true;
        assert!(r.can_connect(0));
        assert!(!r.can_connect(1));
        // It is a transmitter of the item family, which ignores redstone sensitivity, so
        // `redstone_reactive` never disables it as a whole.
        r.redstone_reactive = true;
        assert!(!r.is_redstone_activated());
        assert!(r.can_connect(0));
        // Cycling skips nothing: DISABLED → HIGH → LOW → DISABLED.
        assert_eq!(DiversionControl::Disabled.next(), DiversionControl::High);
        assert_eq!(DiversionControl::High.next(), DiversionControl::Low);
        assert_eq!(DiversionControl::Low.next(), DiversionControl::Disabled);
        assert_eq!(
            DiversionControl::High.previous(),
            DiversionControl::Disabled
        );
        assert_eq!(DiversionControl::by_id(9), DiversionControl::Disabled);
    }

    #[test]
    fn the_bit_helpers_are_mekanisms() {
        assert!(contains_side(0b100001, 0) && contains_side(0b100001, 5));
        assert!(!contains_side(0b100001, 1));
        assert_eq!(set_connection_bit(0, true, 2), 0b100);
        assert_eq!(set_connection_bit(0b100, false, 2), 0);
        assert_eq!(set_connection_bit(0, false, 2), 0);
        assert_eq!(ConnectionRules::all_current(0b1, 0b10), 0b11);
    }

    #[test]
    fn a_click_on_a_stub_names_its_side() {
        // The core is 5..11 on every axis for a small transmitter, so a hit at x = 0.5, y = 0.5,
        // z = 0.05 is the north stub's face.
        let kinds = [Mode::Normal; SIDES];
        assert_eq!(
            part_at(crate::shape::Size::Small, &kinds, [0.5, 0.5, 0.05]),
            Some(2)
        );
        assert_eq!(
            part_at(crate::shape::Size::Small, &kinds, [0.5, 0.99, 0.5]),
            Some(1)
        );
        // A hit at the very centre is the core, not a side.
        assert_eq!(
            part_at(crate::shape::Size::Small, &kinds, [0.5, 0.5, 0.5]),
            None
        );
        // A side with no connection has no stub to hit.
        let mut none = kinds;
        none[2] = Mode::None;
        assert_eq!(
            part_at(crate::shape::Size::Small, &none, [0.5, 0.5, 0.05]),
            None
        );
    }

    /// `ThermodynamicConductor.isValidAcceptor` (`ThermodynamicConductor.java:72-75`):
    /// a neighbouring conductor exposing `HEAT` is BOTH a transmitter link and an acceptor,
    /// while a `NONE` or redstone-disabled face connects neither.
    #[test]
    fn a_thermodynamic_conductor_treats_neighbouring_conductors_as_both_links_and_acceptors() {
        let mut r = rules(TransmitterType::ThermodynamicConductor, Mode::Normal);
        r.modes[0] = Mode::None;
        let other = || {
            Neighbour::Transmitter(Box::new(
                TransmitterNeighbour::empty(TransmitterType::ThermodynamicConductor)
                    .accepting(true),
            ))
        };
        let mut closed_neighbour =
            TransmitterNeighbour::empty(TransmitterType::ThermodynamicConductor).accepting(true);
        closed_neighbour.facing_open = false;
        let mut view = FixedNeighbours([
            other(),
            other(),
            Neighbour::Transmitter(Box::new(closed_neighbour)),
            Neighbour::other(true),
            Neighbour::Nothing,
            Neighbour::Nothing,
        ]);
        let (links, acceptors) = r.connections(&mut view);
        assert_eq!(links, 1 << 1, "only the open UP conductor links");
        assert_eq!(
            acceptors,
            (1 << 1) | (1 << 3),
            "UP conductor and SOUTH heat machine are acceptors; DOWN (NONE) and NORTH (neighbour NONE) are rejected"
        );

        r.redstone_reactive = true;
        r.redstone_powered = true;
        assert_eq!(r.connections(&mut view), (0, 0));
    }
}
