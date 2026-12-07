// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Radial menu data implementations and item-mode traits (`mekanism.common.lib.radial`).
//!
//! Re-exports `BooleanRadialData`, `BooleanRadialModes`, `EnumRadialData`, and
//! `TruncatedEnumRadialData` already ported in [`mekanism_api::radial`], and adds
//! [`DisableableEnumRadialData`], [`NestingRadialData`], [`GenericRadialModeItem`], and
//! [`RadialModeItem`].

use mekanism_api::math::get_by_index_mod;
pub use mekanism_api::radial::mode::{
    BasicRadialMode, INestedRadialMode, NestedRadialMode, RadialMode,
};
pub use mekanism_api::radial::{
    AnyRadialData, BooleanRadialData, BooleanRadialModes, EnumRadialData, RadialData,
    TruncatedEnumRadialData, TruncatedRadialError, find_nested_by_identifier,
};
use mekanism_api::{DisableableEnum, IncrementalEnum};
use mod_api::{
    Component, HostTransaction, Identifier, ItemPlace, ItemStack, PlayerRef, ServerHost,
    TransactionContext,
};
use std::any::Any;
use std::sync::Arc;

/// Enum-backed [`RadialData`] that dynamically filters disabled enum values
/// (`mekanism.common.lib.radial.data.DisableableEnumRadialData`).
#[derive(Clone, Debug)]
pub struct DisableableEnumRadialData<M> {
    identifier: Identifier,
    all_modes: Vec<M>,
    default_mode: Option<M>,
}

impl<M: DisableableEnum + RadialMode + Clone + PartialEq + 'static> DisableableEnumRadialData<M> {
    /// Creates disableable enum radial data with an explicit default mode.
    pub fn new(identifier: Identifier, all_modes: Vec<M>, default_mode: M) -> Self {
        Self {
            identifier,
            all_modes,
            default_mode: Some(default_mode),
        }
    }

    /// Creates disableable enum radial data defaulting to the first enum variant, if any.
    pub fn with_first_default(identifier: Identifier, all_modes: Vec<M>) -> Self {
        let default_mode = all_modes.first().copied();
        Self {
            identifier,
            all_modes,
            default_mode,
        }
    }
}

impl<M> PartialEq for DisableableEnumRadialData<M> {
    fn eq(&self, other: &Self) -> bool {
        self.identifier == other.identifier
    }
}

impl<M> Eq for DisableableEnumRadialData<M> {}

impl<M: DisableableEnum + RadialMode + Clone + PartialEq + 'static> AnyRadialData
    for DisableableEnumRadialData<M>
{
    fn identifier(&self) -> &Identifier {
        &self.identifier
    }

    fn try_network_representation(&self, mode: &dyn Any) -> i32 {
        match mode.downcast_ref::<M>() {
            Some(m) => self.network_representation(m),
            None => 0,
        }
    }
}

impl<M: DisableableEnum + RadialMode + Clone + PartialEq + 'static> RadialData
    for DisableableEnumRadialData<M>
{
    type Mode = M;

    fn modes(&self) -> Vec<Self::Mode> {
        self.all_modes
            .iter()
            .filter(|m| m.is_enabled())
            .copied()
            .collect()
    }

    fn default_mode(&self, _modes: &[Self::Mode]) -> Option<Self::Mode> {
        self.default_mode
    }

    fn index(&self, modes: &[Self::Mode], mode: &Self::Mode) -> Option<usize> {
        if modes.len() == self.all_modes.len() {
            self.all_modes.iter().position(|m| m == mode)
        } else {
            modes.iter().position(|m| m == mode)
        }
    }

    fn network_representation(&self, mode: &Self::Mode) -> i32 {
        if !mode.is_enabled() {
            return -1;
        }
        self.all_modes
            .iter()
            .position(|m| m == mode)
            .map_or(-1, |idx| idx as i32)
    }

    fn mode_from_network_representation(&self, repr: i32) -> Option<Self::Mode> {
        if self.all_modes.is_empty() {
            return None;
        }
        let mode = get_by_index_mod(&self.all_modes, repr);
        if mode.is_enabled() {
            Some(*mode)
        } else {
            self.default_mode
        }
    }
}

/// Top-level or intermediate radial menu whose slices each open a nested [`AnyRadialData`] submenu
/// (`mekanism.common.lib.radial.data.NestingRadialData`).
#[derive(Clone)]
pub struct NestingRadialData {
    identifier: Identifier,
    modes: Vec<NestedRadialMode>,
}

impl NestingRadialData {
    pub fn new(identifier: Identifier, modes: Vec<NestedRadialMode>) -> Self {
        Self { identifier, modes }
    }

    /// Returns all nested child slices in display order.
    pub fn modes(&self) -> &[NestedRadialMode] {
        &self.modes
    }

    /// Finds the nested slice whose child radial data has `identifier`
    /// (`NestingRadialData#fromIdentifier`).
    pub fn from_identifier(&self, identifier: &Identifier) -> Option<&NestedRadialMode> {
        self.modes
            .iter()
            .find(|nested| nested.nested_data.identifier() == identifier)
    }
}

impl PartialEq for NestingRadialData {
    fn eq(&self, other: &Self) -> bool {
        self.identifier == other.identifier
            && self.modes.len() == other.modes.len()
            && self.modes.iter().zip(&other.modes).all(|(a, b)| {
                a.nested_data.identifier() == b.nested_data.identifier()
                    && a.slice_name == b.slice_name
                    && a.icon == b.icon
                    && a.color == b.color
            })
    }
}

impl Eq for NestingRadialData {}

impl AnyRadialData for NestingRadialData {
    fn identifier(&self) -> &Identifier {
        &self.identifier
    }

    fn child_by_identifier(&self, identifier: &Identifier) -> Option<&dyn AnyRadialData> {
        self.from_identifier(identifier)
            .map(|nested| nested.nested_data.as_ref())
    }
}

/// `RadialData#fromIdentifier` walked down `path`: each element names one nested radial data, and
/// the walk stops at the first element that names none.
///
/// Java logs the missing identifier and returns, changing nothing; `None` is that early return.
pub fn walk_radial_path<'a>(
    root: &'a dyn AnyRadialData,
    path: &[Identifier],
) -> Option<&'a dyn AnyRadialData> {
    let mut current = root;
    for identifier in path {
        current = current.child_by_identifier(identifier)?;
    }
    Some(current)
}

/// Object-safe radial menu of an item, as used by the client and by PacketRadialModeChange.
pub trait GenericRadialModeItem: Send + Sync {
    fn radial_data(&self, stack: &ItemStack) -> Option<Arc<dyn AnyRadialData>>;

    fn get_mode_any(
        &self,
        stack: &ItemStack,
        data: &dyn AnyRadialData,
    ) -> Option<Box<dyn Any + Send + Sync>>;

    /// Decode a selection in this node. Unknown network values have no mode to apply.
    fn network_mode(
        &self,
        stack: &ItemStack,
        data: &dyn AnyRadialData,
        representation: i32,
    ) -> Option<Box<dyn Any + Send + Sync>>;

    fn set_mode_any(
        &self,
        host: &mut dyn ServerHost,
        place: &ItemPlace,
        player: PlayerRef,
        data: &dyn AnyRadialData,
        mode: &dyn Any,
        tx: Option<&TransactionContext>,
    ) -> bool;
}

/// An enum radial menu whose choice lives in a component on each stack.
pub trait RadialModeItem: Send + Sync {
    type Mode: IncrementalEnum + RadialMode + 'static;
    type Data: RadialData<Mode = Self::Mode> + 'static;
    const ITEM_ID: &'static str;

    fn typed_radial_data(&self) -> &'static Arc<Self::Data>;
    fn current_mode(&self, stack: &ItemStack) -> Self::Mode;
    fn radial_component(&self) -> impl Component<Value = Self::Mode>;
}

impl<T: RadialModeItem> GenericRadialModeItem for T {
    fn radial_data(&self, _stack: &ItemStack) -> Option<Arc<dyn AnyRadialData>> {
        Some(self.typed_radial_data().clone())
    }

    fn get_mode_any(
        &self,
        stack: &ItemStack,
        data: &dyn AnyRadialData,
    ) -> Option<Box<dyn Any + Send + Sync>> {
        (data.identifier() == self.typed_radial_data().identifier())
            .then(|| Box::new(self.current_mode(stack)) as _)
    }

    fn network_mode(
        &self,
        _stack: &ItemStack,
        data: &dyn AnyRadialData,
        representation: i32,
    ) -> Option<Box<dyn Any + Send + Sync>> {
        let menu = self.typed_radial_data();
        // EnumRadialData wraps indexes. A packet must name a declared ordinal before
        // the menu applies its configured fallback for a known but disabled mode.
        if data.identifier() != menu.identifier()
            || usize::try_from(representation).ok()? >= T::Mode::value_count()
        {
            return None;
        }
        menu.mode_from_network_representation(representation)
            .map(|mode| Box::new(mode) as _)
    }

    fn set_mode_any(
        &self,
        host: &mut dyn ServerHost,
        place: &ItemPlace,
        _player: PlayerRef,
        data: &dyn AnyRadialData,
        mode: &dyn Any,
        tx: Option<&TransactionContext>,
    ) -> bool {
        let Some(mode) = mode.downcast_ref::<T::Mode>().copied() else {
            return false;
        };
        if data.identifier() != self.typed_radial_data().identifier() {
            return false;
        }
        let write = |host: &mut dyn ServerHost, tx: &TransactionContext| {
            let item = place.with_stack(host, |stack| stack.item()).ok_or(())?;
            if item.id(host) != Some(T::ITEM_ID) {
                return Err(());
            }
            let mut written = false;
            place
                .edit(host, tx, |editor| {
                    written =
                        editor.item() == item && editor.set(&self.radial_component(), mode).is_ok();
                })
                .map_err(|_| ())?;
            written.then_some(()).ok_or(())
        };
        match tx {
            Some(tx) => write(host, tx).is_ok(),
            None => host.transaction(write).is_ok(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::IncrementalEnum;
    use mod_api::Text;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    static B_ENABLED: AtomicBool = AtomicBool::new(true);

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum SampleMode {
        A,
        B,
        C,
    }

    impl SampleMode {
        const ALL: [Self; 3] = [Self::A, Self::B, Self::C];
    }

    impl IncrementalEnum for SampleMode {
        fn value_count() -> usize {
            Self::ALL.len()
        }

        fn by_index(index: usize) -> Self {
            Self::ALL[index % Self::ALL.len()]
        }

        fn ordinal(self) -> usize {
            self as usize
        }
    }

    impl DisableableEnum for SampleMode {
        fn is_enabled(self) -> bool {
            match self {
                Self::B => B_ENABLED.load(Ordering::Relaxed),
                Self::A | Self::C => true,
            }
        }
    }

    impl RadialMode for SampleMode {
        fn slice_name(&self) -> Text {
            Text::literal(format!("{self:?}"))
        }

        fn icon(&self) -> Identifier {
            Identifier::parse("mekanism:textures/gui/radial/sample.png").unwrap()
        }
    }

    #[test]
    fn disableable_enum_radial_data_filters_and_falls_back_to_default() {
        let id = Identifier::parse("mekanism:sample").unwrap();
        let data = DisableableEnumRadialData::new(id, SampleMode::ALL.to_vec(), SampleMode::A);

        B_ENABLED.store(true, Ordering::Relaxed);
        assert_eq!(
            data.modes(),
            vec![SampleMode::A, SampleMode::B, SampleMode::C]
        );
        assert_eq!(data.network_representation(&SampleMode::B), 1);
        assert_eq!(
            data.mode_from_network_representation(1),
            Some(SampleMode::B)
        );

        B_ENABLED.store(false, Ordering::Relaxed);
        assert_eq!(data.modes(), vec![SampleMode::A, SampleMode::C]);
        assert_eq!(data.index(&data.modes(), &SampleMode::C), Some(1));
        assert_eq!(data.network_representation(&SampleMode::B), -1);
        assert_eq!(data.network_representation(&SampleMode::C), 2);
        // Disabled mode decodes to default_mode (A).
        assert_eq!(
            data.mode_from_network_representation(1),
            Some(SampleMode::A)
        );
        // Wrapping modulo still resolves enabled modes.
        assert_eq!(
            data.mode_from_network_representation(5),
            Some(SampleMode::C)
        );
        B_ENABLED.store(true, Ordering::Relaxed);
    }

    #[test]
    fn nesting_radial_data_finds_children_by_identifier() {
        let child_id = Identifier::parse("mekanism:child").unwrap();
        let child = Arc::new(EnumRadialData::with_first_default(
            child_id.clone(),
            SampleMode::ALL.to_vec(),
        ));
        let slice = NestedRadialMode::uncolored(
            child,
            Text::literal("Child"),
            Identifier::parse("mekanism:textures/gui/radial/child.png").unwrap(),
        );
        let root_id = Identifier::parse("mekanism:root").unwrap();
        let root = NestingRadialData::new(root_id.clone(), vec![slice]);

        assert_eq!(root.identifier(), &root_id);
        assert_eq!(root.modes().len(), 1);
        assert!(root.from_identifier(&child_id).is_some());
        assert_eq!(
            root.child_by_identifier(&child_id)
                .map(AnyRadialData::identifier),
            Some(&child_id)
        );
        let missing = Identifier::parse("mekanism:missing").unwrap();
        assert!(root.child_by_identifier(&missing).is_none());
    }
}
