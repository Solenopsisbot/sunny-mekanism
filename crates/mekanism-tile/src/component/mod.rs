// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The component seam (`TileEntityMekanism`'s `components` list and `ITileComponent`), and package
//! C4's components: the side config, the ejector, the upgrades, the security component, the chunk
//! loader and the frequency component.
//!
//! `TileEntityMekanism` keeps a list of `ITileComponent`s — the side config, the ejector, the
//! upgrades, the security component, the chunk loader — and walks it for five things: saving
//! (`read`/`write` under the component's own key), the reduced client tag
//! (`addToUpdateTag`/`readFromUpdateTag`), menu tracking, and teardown (`invalidate` on removal and
//! unload, `removed` on permanent removal only).
//!
//! # A component is a handle
//!
//! Java's components hold a `TileEntityMekanism tile` field and are reached through it. In the port a
//! machine owns its components in a [`ComponentList`] *and* needs a typed handle to some of them: the
//! side config is what a capability holder asks (B1's `SideConfigComponent`), the upgrade counts are
//! what `UpgradeAwareTile` asks, the security component is what the block's owner/security
//! capabilities answer. So each component's state is behind an `Arc`, and the component value is a
//! cheap clone of that handle:
//!
//! ```ignore
//! let config = TileComponentConfig::new(host.clone(), [TransmissionType::Item]);
//! components.add(Box::new(config.clone())); // the list saves it, ticks nothing
//! let side_config: Arc<dyn SideConfigComponent> = Arc::new(config.clone()); // the holders read it
//! ```
//!
//! Every mutation is `&self` over that shared state, so the clone the machine keeps and the clone in
//! the list are one value. The trip through [`TileComponent`]'s `&mut self` methods is only the
//! trait's shape; the components themselves never need to be alone to change.

use mekanism_menus::sync::TrackedList;
use mod_api::{Compound, JavaString, Tag};

pub mod chunk_loader;
pub mod config;
pub mod ejector;
pub mod frequency;
pub mod host;
pub mod security;
pub mod upgrade;

pub use chunk_loader::TileComponentChunkLoader;
pub use config::{ConfigInfo, TileComponentConfig};
pub use ejector::TileComponentEjector;
pub use frequency::{TileComponentFrequency, Track};
pub use host::ComponentHost;
pub use security::TileComponentSecurity;
pub use upgrade::{MachineUpgrades, TileComponentUpgrade, UpgradeTable};

/// One of a tile's components (`ITileComponent`).
///
/// Implementors keep their own state and their own tick: Java does not tick components through the
/// interface (`TileComponentEjector` and `TileComponentUpgrade` are called by name from the base
/// tile, `TileComponentConfig` does not tick at all), so neither does this.
pub trait TileComponent: Send + Sync {
    /// The key the component's state is saved under (`getComponentKey`), e.g. `"upgrades"`.
    fn component_key(&self) -> &str;

    /// Saves the component's state (`serialize`). The compound is only written under
    /// [`component_key`](Self::component_key) when this leaves it non-empty, as
    /// `ITileComponent.write` discards an empty child.
    fn save(&self, _tag: &mut Compound) {}

    /// Loads the component's state from its child compound (`deserialize`).
    fn load_tag(&mut self, _tag: &Compound) {}

    /// The reduced client update tag's part for this component (`addToUpdateTag`).
    fn save_update_tag(&self, _tag: &mut Compound) {}

    /// Applies the client update tag (`readFromUpdateTag`).
    fn load_update_tag(&mut self, _tag: &Compound) {}

    /// The tile is going away, permanently or for an unload (`invalidate`).
    fn invalidate(&mut self) {}

    /// The tile is permanently removed (`removed`).
    fn removed(&mut self) {}

    /// Registers the component's synced values with the tile's menu (`trackForMainContainer`).
    fn track(&self, _tracked: &mut TrackedList) {}
}

/// The components of one tile, in the order they were added (`TileEntityMekanism.components`).
#[derive(Default)]
pub struct ComponentList {
    components: Vec<Box<dyn TileComponent>>,
}

impl ComponentList {
    /// An empty list.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a component (`addComponent`).
    pub fn add(&mut self, component: Box<dyn TileComponent>) {
        self.components.push(component);
    }

    /// The components, in order (`getComponents`).
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &dyn TileComponent> {
        self.components.iter().map(AsRef::as_ref)
    }

    /// The components, mutably, for a tick that calls one by name.
    pub fn iter_mut(&mut self) -> impl ExactSizeIterator<Item = &mut Box<dyn TileComponent>> {
        self.components.iter_mut()
    }

    /// The number of components.
    pub fn len(&self) -> usize {
        self.components.len()
    }

    /// Whether the tile has no components.
    pub fn is_empty(&self) -> bool {
        self.components.is_empty()
    }

    /// `loadAdditional`'s walk: every component reads its own child compound.
    pub fn read(&mut self, tag: &Compound) {
        for component in &mut self.components {
            let key = JavaString::from(component.component_key());
            if let Some(Tag::Compound(child)) = tag.get(&key) {
                component.load_tag(child);
            }
        }
    }

    /// `saveAdditional`'s walk: every component writes its own child compound, and an empty one is
    /// left out entirely (`ITileComponent.write`'s `output.discard(key)`).
    pub fn write(&self, tag: &mut Compound) {
        for component in &self.components {
            let mut child = Compound::new();
            component.save(&mut child);
            if !child.is_empty() {
                tag.insert(
                    JavaString::from(component.component_key()),
                    Tag::Compound(child),
                );
            }
        }
    }

    /// `writeReducedUpdatedTag`'s walk.
    pub fn write_update_tag(&self, tag: &mut Compound) {
        for component in &self.components {
            component.save_update_tag(tag);
        }
    }

    /// `handleUpdateTag`'s walk.
    pub fn read_update_tag(&mut self, tag: &Compound) {
        for component in &mut self.components {
            component.load_update_tag(tag);
        }
    }

    /// `trackForMainContainer`'s walk.
    pub fn track(&self, tracked: &mut TrackedList) {
        for component in &self.components {
            component.track(tracked);
        }
    }

    /// `setRemoved`'s walk.
    pub fn invalidate(&mut self) {
        for component in &mut self.components {
            component.invalidate();
        }
    }

    /// `preRemoveSideEffects`'s walk.
    pub fn removed(&mut self) {
        for component in &mut self.components {
            component.removed();
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod seam_tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// How often a component heard each moment, shared with the test that reads it.
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    struct Counters {
        invalidated: u32,
        removed: u32,
        tracked: u32,
        update_tags: u32,
        loaded: Option<i32>,
    }

    struct Probe {
        key: &'static str,
        counters: Arc<Mutex<Counters>>,
        /// Whether this component has anything to save.
        has_state: bool,
    }

    impl Probe {
        fn new(key: &'static str, counters: &Arc<Mutex<Counters>>) -> Self {
            Self {
                key,
                counters: Arc::clone(counters),
                has_state: false,
            }
        }

        fn with_state(key: &'static str, counters: &Arc<Mutex<Counters>>) -> Self {
            Self {
                has_state: true,
                ..Self::new(key, counters)
            }
        }
    }

    impl TileComponent for Probe {
        fn component_key(&self) -> &str {
            self.key
        }

        fn save(&self, tag: &mut Compound) {
            if self.has_state {
                tag.insert(JavaString::from("value"), Tag::Int(7));
            }
        }

        fn load_tag(&mut self, tag: &Compound) {
            if let Some(Tag::Int(value)) = tag.get(&JavaString::from("value")) {
                self.counters.lock().unwrap().loaded = Some(*value);
            }
        }

        fn save_update_tag(&self, _tag: &mut Compound) {
            self.counters.lock().unwrap().update_tags += 1;
        }

        fn invalidate(&mut self) {
            self.counters.lock().unwrap().invalidated += 1;
        }

        fn removed(&mut self) {
            self.counters.lock().unwrap().removed += 1;
        }

        fn track(&self, _tracked: &mut TrackedList) {
            self.counters.lock().unwrap().tracked += 1;
        }
    }

    /// An empty component writes no key at all, which is what `output.discard(key)` achieves in
    /// Java and what keeps a plain machine's NBT unchanged by the component walk.
    #[test]
    fn an_empty_component_writes_nothing() {
        let counters = Arc::new(Mutex::new(Counters::default()));
        let mut components = ComponentList::new();
        components.add(Box::new(Probe::new("probe", &counters)));
        let mut tag = Compound::new();
        components.write(&mut tag);
        assert!(tag.get(&JavaString::from("probe")).is_none());

        let mut with_state = ComponentList::new();
        with_state.add(Box::new(Probe::with_state("probe", &counters)));
        let mut tag = Compound::new();
        with_state.write(&mut tag);
        let Some(Tag::Compound(child)) = tag.get(&JavaString::from("probe")) else {
            panic!("the component's state is written under its key");
        };
        assert_eq!(child.get(&JavaString::from("value")), Some(&Tag::Int(7)));
    }

    /// A component reads only its own child compound, and only when that child is a compound.
    #[test]
    fn a_component_reads_only_its_own_child() {
        let counters = Arc::new(Mutex::new(Counters::default()));
        let mut components = ComponentList::new();
        components.add(Box::new(Probe::new("probe", &counters)));
        let mut tag = Compound::new();
        tag.insert(JavaString::from("other"), Tag::Compound(Compound::new()));
        tag.insert(JavaString::from("probe"), Tag::Int(3));
        components.read(&tag);
        assert_eq!(counters.lock().unwrap().loaded, None);

        let mut child = Compound::new();
        child.insert(JavaString::from("value"), Tag::Int(11));
        tag.insert(JavaString::from("probe"), Tag::Compound(child));
        components.read(&tag);
        assert_eq!(counters.lock().unwrap().loaded, Some(11));
    }

    /// `setRemoved` invalidates every component; a permanent removal tells them separately, and a
    /// client tag update and a menu tracking pass reach them too.
    #[test]
    fn teardown_and_tracking_walk_every_component() {
        let counters = Arc::new(Mutex::new(Counters::default()));
        let mut components = ComponentList::new();
        components.add(Box::new(Probe::new("first", &counters)));
        components.add(Box::new(Probe::new("second", &counters)));
        assert_eq!(components.len(), 2);

        let mut tracked = TrackedList::new();
        components.track(&mut tracked);
        components.write_update_tag(&mut Compound::new());
        components.invalidate();
        components.invalidate();
        components.removed();

        let seen = counters.lock().unwrap().clone();
        assert_eq!(seen.tracked, 2);
        assert_eq!(seen.update_tags, 2);
        assert_eq!(
            seen.invalidated, 4,
            "invalidate is per removal, per component"
        );
        assert_eq!(seen.removed, 2, "a permanent removal is told once");
        assert_eq!(tracked.next_slot(), 0, "nothing was tracked here");
    }
}
