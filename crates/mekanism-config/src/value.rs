// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Cached config values (`mekanism.common.config.value.*`).
//!
//! All primitive cached values (`bool`, `i8`, `i16`, `i32`, `i64`, `f32`, `f64`) read lock-free
//! via atomics on hot paths. Composite values (enums, string lists, maps, oredictionificator
//! filters) use `RwLock` so concurrent readers never block each other.

use crate::types::ConfigEnum;
use mod_api::Identifier;
use std::any::Any;
use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicU32, AtomicU64, Ordering,
};
use std::sync::{Arc, Mutex, RwLock};

/// Unique handle for a registered [`ConfigValueInvalidationListener`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ListenerId(u64);

static NEXT_LISTENER_ID: AtomicU64 = AtomicU64::new(1);

fn next_listener_id() -> ListenerId {
    ListenerId(NEXT_LISTENER_ID.fetch_add(1, Ordering::Relaxed))
}

/// Callback invoked when a cached config value changes on reload
/// (`CachedValue.IConfigValueInvalidationListener`).
///
/// Implements [`Any`] so callers (like `Mekanism.java`'s level-unload cleanup for
/// `ODConfigValueInvalidationListener`) can match and remove concrete listener types via
/// [`CachedValueHandle::remove_invalidation_listeners_matching`].
pub trait ConfigValueInvalidationListener: Any + Send + Sync {
    /// Called after the cached value was invalidated and resolved to a different value.
    fn on_invalidate(&self);

    /// Upcasts to `&dyn Any` for predicate-based removal.
    fn as_any(&self) -> &dyn Any;
}

/// Dimension-scoped config invalidation listener (`ODConfigValueInvalidationListener`,
/// `TileEntityOredictionificator.java:219-232`, `Mekanism.java:428-433`).
///
/// Carries the dimension id that registered the listener so `level_unload` can remove every
/// listener belonging to an unloaded dimension without disturbing other dimensions.
pub struct DimensionScopedListener {
    dimension: String,
    callback: Box<dyn Fn() + Send + Sync>,
}

impl DimensionScopedListener {
    /// Creates a listener bound to `dimension`.
    pub fn new(dimension: impl Into<String>, callback: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            dimension: dimension.into(),
            callback: Box::new(callback),
        }
    }

    /// Returns the dimension identifier that owns this listener.
    pub fn dimension(&self) -> &str {
        &self.dimension
    }

    /// Returns `true` if this listener belongs to `dimension` (`ODConfigValueInvalidationListener#isIn`).
    pub fn is_in(&self, dimension: &str) -> bool {
        self.dimension == dimension
    }
}

impl ConfigValueInvalidationListener for DimensionScopedListener {
    fn on_invalidate(&self) {
        (self.callback)();
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

struct ClosureListener<F>(F);

impl<F: Fn() + Send + Sync + 'static> ConfigValueInvalidationListener for ClosureListener<F> {
    fn on_invalidate(&self) {
        (self.0)();
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Shared listener registry stored inside every `Cached*Value`.
#[derive(Default)]
struct ListenerBag {
    listeners: Mutex<Vec<(ListenerId, Arc<dyn ConfigValueInvalidationListener>)>>,
}

impl ListenerBag {
    fn is_empty(&self) -> bool {
        self.listeners.lock().unwrap().is_empty()
    }

    fn add(&self, listener: Arc<dyn ConfigValueInvalidationListener>) -> ListenerId {
        let mut guard = self.listeners.lock().unwrap();
        if guard
            .iter()
            .any(|(_, existing)| Arc::ptr_eq(existing, &listener))
        {
            log::warn!("Duplicate invalidation listener added");
            return guard
                .iter()
                .find(|(_, existing)| Arc::ptr_eq(existing, &listener))
                .expect("checked above")
                .0;
        }
        let id = next_listener_id();
        guard.push((id, listener));
        id
    }

    fn remove(&self, id: ListenerId) -> bool {
        let mut guard = self.listeners.lock().unwrap();
        let before = guard.len();
        guard.retain(|(existing, _)| *existing != id);
        if guard.len() == before {
            log::warn!("Unable to remove specified invalidation listener.");
            false
        } else {
            true
        }
    }

    fn remove_matching(
        &self,
        predicate: impl Fn(&dyn ConfigValueInvalidationListener) -> bool,
    ) -> usize {
        let mut guard = self.listeners.lock().unwrap();
        let before = guard.len();
        guard.retain(|(_, listener)| !predicate(listener.as_ref()));
        before - guard.len()
    }

    fn notify_all(&self) {
        // Clone the Arc list before invoking so callbacks may safely add/remove listeners without deadlocking.
        let snapshot: Vec<Arc<dyn ConfigValueInvalidationListener>> = self
            .listeners
            .lock()
            .unwrap()
            .iter()
            .map(|(_, l)| Arc::clone(l))
            .collect();
        for listener in snapshot {
            listener.on_invalidate();
        }
    }
}

/// Common metadata and lifecycle operations shared by every `Cached*Value` (`CachedValue<T>`).
pub trait CachedValueHandle: Send + Sync {
    /// Returns whether any invalidation listener is registered (`CachedValue#hasInvalidationListeners`).
    fn has_invalidation_listeners(&self) -> bool;

    /// Adds a typed invalidation listener (`CachedValue#addInvalidationListener`).
    fn add_invalidation_listener(
        &self,
        listener: Arc<dyn ConfigValueInvalidationListener>,
    ) -> ListenerId;

    /// Convenience helper to add a closure invalidation listener.
    fn add_invalidation_callback(&self, f: impl Fn() + Send + Sync + 'static) -> ListenerId
    where
        Self: Sized,
    {
        self.add_invalidation_listener(Arc::new(ClosureListener(f)))
    }

    /// Removes a listener by its [`ListenerId`] (`CachedValue#removeInvalidationListener`).
    fn remove_invalidation_listener(&self, id: ListenerId) -> bool;

    /// Removes all listeners matching `predicate` (`CachedValue#removeInvalidationListenersMatching`).
    fn remove_invalidation_listeners_matching(
        &self,
        predicate: &dyn Fn(&dyn ConfigValueInvalidationListener) -> bool,
    ) -> usize;

    /// Clears the cached value and, when `!unloading && is_loaded` and the value changed,
    /// invokes registered invalidation listeners (`CachedValue#clearCache`).
    fn clear_cache(&self, unloading: bool);
}

/// Internal trait implemented by every cached value so `BuiltConfigSpec` can load/serialize TOML.
pub(crate) trait ConfigEntryStorage: CachedValueHandle {
    /// Applies a TOML value (or resets to default when `None` or invalid).
    fn apply_toml(&self, value: Option<&toml::Value>, dotted_path: &str);

    /// Resets the backing value to its default on config unload so values from a closed world
    /// cannot leak into an unloaded state or the next world.
    fn reset_to_default(&self);

    /// Serializes the current backing value as a `toml::Value`.
    fn current_toml(&self) -> toml::Value;

    /// Serializes the default value as a `toml::Value`.
    fn default_toml(&self) -> toml::Value;
}

/// Shared config-loaded flag owned by a config spec and shared with all its `Cached*Value`s.
pub(crate) type LoadedFlag = Arc<AtomicBool>;

/// Metadata carried by every cached value for introspection and diagnostics.
#[derive(Clone, Debug)]
pub(crate) struct ValueMeta {
    pub(crate) path: Vec<String>,
    pub(crate) translation_key: String,
    pub(crate) loaded: LoadedFlag,
}

macro_rules! impl_common_meta_and_listeners {
    ($name:ident) => {
        impl $name {
            /// TOML path segments of this key (e.g. `["rendering", "particle", "machineEffects"]`).
            pub fn path(&self) -> &[String] {
                &self.inner.meta.path
            }

            /// Dot-joined TOML key path (e.g. `"rendering.particle.machineEffects"`).
            pub fn dotted_path(&self) -> String {
                self.inner.meta.path.join(".")
            }

            /// Translation key (`configuration.mekanism.*`).
            pub fn translation_key(&self) -> &str {
                &self.inner.meta.translation_key
            }

            /// Whether the owning config spec is currently loaded.
            pub fn is_loaded(&self) -> bool {
                self.inner.meta.loaded.load(Ordering::Acquire)
            }

            /// Returns whether any invalidation listener is registered.
            pub fn has_invalidation_listeners(&self) -> bool {
                !self.inner.listeners.is_empty()
            }

            /// Registers an invalidation listener and returns its handle.
            pub fn add_invalidation_listener(
                &self,
                listener: Arc<dyn ConfigValueInvalidationListener>,
            ) -> ListenerId {
                self.inner.listeners.add(listener)
            }

            /// Registers a closure invalidation listener and returns its handle.
            pub fn add_invalidation_callback(
                &self,
                f: impl Fn() + Send + Sync + 'static,
            ) -> ListenerId {
                self.inner.listeners.add(Arc::new(ClosureListener(f)))
            }

            /// Removes an invalidation listener by ID.
            pub fn remove_invalidation_listener(&self, id: ListenerId) -> bool {
                self.inner.listeners.remove(id)
            }

            /// Removes all invalidation listeners matching `predicate`.
            pub fn remove_invalidation_listeners_matching(
                &self,
                predicate: impl Fn(&dyn ConfigValueInvalidationListener) -> bool,
            ) -> usize {
                self.inner.listeners.remove_matching(predicate)
            }
        }

        impl CachedValueHandle for $name {
            fn has_invalidation_listeners(&self) -> bool {
                $name::has_invalidation_listeners(self)
            }

            fn add_invalidation_listener(
                &self,
                listener: Arc<dyn ConfigValueInvalidationListener>,
            ) -> ListenerId {
                $name::add_invalidation_listener(self, listener)
            }

            fn remove_invalidation_listener(&self, id: ListenerId) -> bool {
                $name::remove_invalidation_listener(self, id)
            }

            fn remove_invalidation_listeners_matching(
                &self,
                predicate: &dyn Fn(&dyn ConfigValueInvalidationListener) -> bool,
            ) -> usize {
                self.inner.listeners.remove_matching(predicate)
            }

            fn clear_cache(&self, unloading: bool) {
                if unloading {
                    if !self.inner.listeners.is_empty() {
                        self.snapshot_for_listeners();
                    }
                    self.clear_resolved_only();
                } else if !self.inner.listeners.is_empty() {
                    if self.is_loaded() && self.clear_cached_value(true) {
                        self.inner.listeners.notify_all();
                    }
                } else {
                    self.clear_cached_value(false);
                }
            }
        }
    };
}

// ============================================================================
// CachedBooleanValue
// ============================================================================

struct BoolInner {
    meta: ValueMeta,
    default: bool,
    backing: AtomicBool,
    cached: AtomicBool,
    resolved: AtomicBool,
    has_listener_baseline: AtomicBool,
    listener_baseline: AtomicBool,
    listeners: ListenerBag,
}

/// Lock-free cached `bool` config value (`CachedBooleanValue`).
#[derive(Clone)]
pub struct CachedBooleanValue {
    inner: Arc<BoolInner>,
}

impl fmt::Debug for CachedBooleanValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CachedBooleanValue")
            .field("path", &self.inner.meta.path)
            .field("value", &self.get_or_default())
            .field("default", &self.inner.default)
            .finish()
    }
}

impl_common_meta_and_listeners!(CachedBooleanValue);

impl CachedBooleanValue {
    pub(crate) fn new(meta: ValueMeta, default: bool) -> Self {
        Self {
            inner: Arc::new(BoolInner {
                meta,
                default,
                backing: AtomicBool::new(default),
                cached: AtomicBool::new(default),
                resolved: AtomicBool::new(false),
                has_listener_baseline: AtomicBool::new(false),
                listener_baseline: AtomicBool::new(default),
                listeners: ListenerBag::default(),
            }),
        }
    }

    pub fn default_value(&self) -> bool {
        self.inner.default
    }

    pub fn get_or_default(&self) -> bool {
        if self.inner.resolved.load(Ordering::Acquire) || self.is_loaded() {
            self.get()
        } else {
            self.inner.default
        }
    }

    pub fn get(&self) -> bool {
        if !self.inner.resolved.load(Ordering::Acquire) {
            let val = self.inner.backing.load(Ordering::Acquire);
            self.inner.cached.store(val, Ordering::Release);
            self.inner.resolved.store(true, Ordering::Release);
            return val;
        }
        self.inner.cached.load(Ordering::Acquire)
    }

    pub fn set(&self, value: bool) {
        self.inner.backing.store(value, Ordering::Release);
        self.inner.cached.store(value, Ordering::Release);
        self.inner.resolved.store(true, Ordering::Release);
    }

    fn snapshot_for_listeners(&self) {
        if self.inner.resolved.load(Ordering::Acquire) {
            let current = self.inner.cached.load(Ordering::Acquire);
            self.inner
                .listener_baseline
                .store(current, Ordering::Release);
            self.inner
                .has_listener_baseline
                .store(true, Ordering::Release);
        }
    }

    fn clear_resolved_only(&self) {
        self.inner.resolved.store(false, Ordering::Release);
    }

    fn clear_cached_value(&self, check_changed: bool) -> bool {
        let had_baseline = self
            .inner
            .has_listener_baseline
            .swap(false, Ordering::AcqRel);
        let was_resolved = self.inner.resolved.swap(false, Ordering::AcqRel);
        let old = if had_baseline {
            Some(self.inner.listener_baseline.load(Ordering::Acquire))
        } else if was_resolved {
            Some(self.inner.cached.load(Ordering::Acquire))
        } else {
            None
        };
        let Some(old) = old else {
            return false;
        };
        check_changed && old != self.get()
    }
}

impl ConfigEntryStorage for CachedBooleanValue {
    fn apply_toml(&self, value: Option<&toml::Value>, dotted_path: &str) {
        let next = match value {
            Some(toml::Value::Boolean(b)) => *b,
            Some(other) => {
                log::warn!(
                    "Config key '{dotted_path}' expected boolean, got {other}; using default {}",
                    self.inner.default
                );
                self.inner.default
            }
            None => self.inner.default,
        };
        self.inner.backing.store(next, Ordering::Release);
    }

    fn reset_to_default(&self) {
        self.inner
            .backing
            .store(self.inner.default, Ordering::Release);
    }

    fn current_toml(&self) -> toml::Value {
        toml::Value::Boolean(self.inner.backing.load(Ordering::Acquire))
    }

    fn default_toml(&self) -> toml::Value {
        toml::Value::Boolean(self.inner.default)
    }
}

// ============================================================================
// CachedByteValue
// ============================================================================

struct ByteInner {
    meta: ValueMeta,
    default: i8,
    min: i8,
    max: i8,
    backing: AtomicI8,
    cached: AtomicI8,
    resolved: AtomicBool,
    has_listener_baseline: AtomicBool,
    listener_baseline: AtomicI8,
    listeners: ListenerBag,
}

/// Lock-free cached `i8` config value (`CachedByteValue`).
#[derive(Clone)]
pub struct CachedByteValue {
    inner: Arc<ByteInner>,
}

impl fmt::Debug for CachedByteValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CachedByteValue")
            .field("path", &self.inner.meta.path)
            .field("value", &self.get_or_default())
            .field("default", &self.inner.default)
            .finish()
    }
}

impl_common_meta_and_listeners!(CachedByteValue);

impl CachedByteValue {
    pub(crate) fn new(meta: ValueMeta, default: i8, min: i8, max: i8) -> Self {
        debug_assert!((min..=max).contains(&default));
        Self {
            inner: Arc::new(ByteInner {
                meta,
                default,
                min,
                max,
                backing: AtomicI8::new(default),
                cached: AtomicI8::new(default),
                resolved: AtomicBool::new(false),
                has_listener_baseline: AtomicBool::new(false),
                listener_baseline: AtomicI8::new(default),
                listeners: ListenerBag::default(),
            }),
        }
    }

    pub fn default_value(&self) -> i8 {
        self.inner.default
    }

    pub fn range(&self) -> (i8, i8) {
        (self.inner.min, self.inner.max)
    }

    pub fn get_or_default(&self) -> i8 {
        if self.inner.resolved.load(Ordering::Acquire) || self.is_loaded() {
            self.get()
        } else {
            self.inner.default
        }
    }

    pub fn get(&self) -> i8 {
        if !self.inner.resolved.load(Ordering::Acquire) {
            let val = self.inner.backing.load(Ordering::Acquire);
            self.inner.cached.store(val, Ordering::Release);
            self.inner.resolved.store(true, Ordering::Release);
            return val;
        }
        self.inner.cached.load(Ordering::Acquire)
    }

    pub fn set(&self, value: i8) {
        self.inner.backing.store(value, Ordering::Release);
        self.inner.cached.store(value, Ordering::Release);
        self.inner.resolved.store(true, Ordering::Release);
    }

    fn snapshot_for_listeners(&self) {
        if self.inner.resolved.load(Ordering::Acquire) {
            let current = self.inner.cached.load(Ordering::Acquire);
            self.inner
                .listener_baseline
                .store(current, Ordering::Release);
            self.inner
                .has_listener_baseline
                .store(true, Ordering::Release);
        }
    }

    fn clear_resolved_only(&self) {
        self.inner.resolved.store(false, Ordering::Release);
    }

    fn clear_cached_value(&self, check_changed: bool) -> bool {
        let had_baseline = self
            .inner
            .has_listener_baseline
            .swap(false, Ordering::AcqRel);
        let was_resolved = self.inner.resolved.swap(false, Ordering::AcqRel);
        let old = if had_baseline {
            Some(self.inner.listener_baseline.load(Ordering::Acquire))
        } else if was_resolved {
            Some(self.inner.cached.load(Ordering::Acquire))
        } else {
            None
        };
        let Some(old) = old else {
            return false;
        };
        check_changed && old != self.get()
    }
}

impl ConfigEntryStorage for CachedByteValue {
    fn apply_toml(&self, value: Option<&toml::Value>, dotted_path: &str) {
        let next = match value {
            Some(toml::Value::Integer(v)) => match i8::try_from(*v) {
                Ok(b) if (self.inner.min..=self.inner.max).contains(&b) => b,
                _ => {
                    log::warn!(
                        "Config key '{dotted_path}' value {v} out of range {}..={}; using default {}",
                        self.inner.min,
                        self.inner.max,
                        self.inner.default
                    );
                    self.inner.default
                }
            },
            Some(other) => {
                log::warn!(
                    "Config key '{dotted_path}' expected integer, got {other}; using default {}",
                    self.inner.default
                );
                self.inner.default
            }
            None => self.inner.default,
        };
        self.inner.backing.store(next, Ordering::Release);
    }

    fn reset_to_default(&self) {
        self.inner
            .backing
            .store(self.inner.default, Ordering::Release);
    }

    fn current_toml(&self) -> toml::Value {
        toml::Value::Integer(i64::from(self.inner.backing.load(Ordering::Acquire)))
    }

    fn default_toml(&self) -> toml::Value {
        toml::Value::Integer(i64::from(self.inner.default))
    }
}

// ============================================================================
// CachedShortValue
// ============================================================================

struct ShortInner {
    meta: ValueMeta,
    default: i16,
    min: i16,
    max: i16,
    backing: AtomicI16,
    cached: AtomicI16,
    resolved: AtomicBool,
    has_listener_baseline: AtomicBool,
    listener_baseline: AtomicI16,
    listeners: ListenerBag,
}

/// Lock-free cached `i16` config value (`CachedShortValue`).
#[derive(Clone)]
pub struct CachedShortValue {
    inner: Arc<ShortInner>,
}

impl fmt::Debug for CachedShortValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CachedShortValue")
            .field("path", &self.inner.meta.path)
            .field("value", &self.get_or_default())
            .field("default", &self.inner.default)
            .finish()
    }
}

impl_common_meta_and_listeners!(CachedShortValue);

impl CachedShortValue {
    pub(crate) fn new(meta: ValueMeta, default: i16, min: i16, max: i16) -> Self {
        debug_assert!((min..=max).contains(&default));
        Self {
            inner: Arc::new(ShortInner {
                meta,
                default,
                min,
                max,
                backing: AtomicI16::new(default),
                cached: AtomicI16::new(default),
                resolved: AtomicBool::new(false),
                has_listener_baseline: AtomicBool::new(false),
                listener_baseline: AtomicI16::new(default),
                listeners: ListenerBag::default(),
            }),
        }
    }

    pub fn default_value(&self) -> i16 {
        self.inner.default
    }

    pub fn range(&self) -> (i16, i16) {
        (self.inner.min, self.inner.max)
    }

    pub fn get_or_default(&self) -> i16 {
        if self.inner.resolved.load(Ordering::Acquire) || self.is_loaded() {
            self.get()
        } else {
            self.inner.default
        }
    }

    pub fn get(&self) -> i16 {
        if !self.inner.resolved.load(Ordering::Acquire) {
            let val = self.inner.backing.load(Ordering::Acquire);
            self.inner.cached.store(val, Ordering::Release);
            self.inner.resolved.store(true, Ordering::Release);
            return val;
        }
        self.inner.cached.load(Ordering::Acquire)
    }

    pub fn set(&self, value: i16) {
        self.inner.backing.store(value, Ordering::Release);
        self.inner.cached.store(value, Ordering::Release);
        self.inner.resolved.store(true, Ordering::Release);
    }

    fn snapshot_for_listeners(&self) {
        if self.inner.resolved.load(Ordering::Acquire) {
            let current = self.inner.cached.load(Ordering::Acquire);
            self.inner
                .listener_baseline
                .store(current, Ordering::Release);
            self.inner
                .has_listener_baseline
                .store(true, Ordering::Release);
        }
    }

    fn clear_resolved_only(&self) {
        self.inner.resolved.store(false, Ordering::Release);
    }

    fn clear_cached_value(&self, check_changed: bool) -> bool {
        let had_baseline = self
            .inner
            .has_listener_baseline
            .swap(false, Ordering::AcqRel);
        let was_resolved = self.inner.resolved.swap(false, Ordering::AcqRel);
        let old = if had_baseline {
            Some(self.inner.listener_baseline.load(Ordering::Acquire))
        } else if was_resolved {
            Some(self.inner.cached.load(Ordering::Acquire))
        } else {
            None
        };
        let Some(old) = old else {
            return false;
        };
        check_changed && old != self.get()
    }
}

impl ConfigEntryStorage for CachedShortValue {
    fn apply_toml(&self, value: Option<&toml::Value>, dotted_path: &str) {
        let next = match value {
            Some(toml::Value::Integer(v)) => match i16::try_from(*v) {
                Ok(s) if (self.inner.min..=self.inner.max).contains(&s) => s,
                _ => {
                    log::warn!(
                        "Config key '{dotted_path}' value {v} out of range {}..={}; using default {}",
                        self.inner.min,
                        self.inner.max,
                        self.inner.default
                    );
                    self.inner.default
                }
            },
            Some(other) => {
                log::warn!(
                    "Config key '{dotted_path}' expected integer, got {other}; using default {}",
                    self.inner.default
                );
                self.inner.default
            }
            None => self.inner.default,
        };
        self.inner.backing.store(next, Ordering::Release);
    }

    fn reset_to_default(&self) {
        self.inner
            .backing
            .store(self.inner.default, Ordering::Release);
    }

    fn current_toml(&self) -> toml::Value {
        toml::Value::Integer(i64::from(self.inner.backing.load(Ordering::Acquire)))
    }

    fn default_toml(&self) -> toml::Value {
        toml::Value::Integer(i64::from(self.inner.default))
    }
}

// ============================================================================
// CachedIntValue
// ============================================================================

type IntValidator = Box<dyn Fn(i32) -> bool + Send + Sync>;

struct IntInner {
    meta: ValueMeta,
    default: i32,
    range: Option<(i32, i32)>,
    validator: Option<IntValidator>,
    backing: AtomicI32,
    cached: AtomicI32,
    resolved: AtomicBool,
    has_listener_baseline: AtomicBool,
    listener_baseline: AtomicI32,
    listeners: ListenerBag,
}

/// Lock-free cached `i32` config value (`CachedIntValue`).
#[derive(Clone)]
pub struct CachedIntValue {
    inner: Arc<IntInner>,
}

impl fmt::Debug for CachedIntValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CachedIntValue")
            .field("path", &self.inner.meta.path)
            .field("value", &self.get_or_default())
            .field("default", &self.inner.default)
            .field("range", &self.inner.range)
            .finish()
    }
}

impl_common_meta_and_listeners!(CachedIntValue);

impl CachedIntValue {
    pub(crate) fn new(
        meta: ValueMeta,
        default: i32,
        range: Option<(i32, i32)>,
        validator: Option<IntValidator>,
    ) -> Self {
        if let Some((min, max)) = range {
            debug_assert!((min..=max).contains(&default));
        }
        Self {
            inner: Arc::new(IntInner {
                meta,
                default,
                range,
                validator,
                backing: AtomicI32::new(default),
                cached: AtomicI32::new(default),
                resolved: AtomicBool::new(false),
                has_listener_baseline: AtomicBool::new(false),
                listener_baseline: AtomicI32::new(default),
                listeners: ListenerBag::default(),
            }),
        }
    }

    pub fn default_value(&self) -> i32 {
        self.inner.default
    }

    pub fn range(&self) -> Option<(i32, i32)> {
        self.inner.range
    }

    /// Returns whether `value` passes this entry's range and custom validator.
    pub fn is_valid(&self, value: i32) -> bool {
        if let Some((min, max)) = self.inner.range
            && !(min..=max).contains(&value)
        {
            return false;
        }
        if let Some(validator) = &self.inner.validator
            && !validator(value)
        {
            return false;
        }
        true
    }

    pub fn get_or_default(&self) -> i32 {
        if self.inner.resolved.load(Ordering::Acquire) || self.is_loaded() {
            self.get()
        } else {
            self.inner.default
        }
    }

    pub fn get(&self) -> i32 {
        if !self.inner.resolved.load(Ordering::Acquire) {
            let val = self.inner.backing.load(Ordering::Acquire);
            self.inner.cached.store(val, Ordering::Release);
            self.inner.resolved.store(true, Ordering::Release);
            return val;
        }
        self.inner.cached.load(Ordering::Acquire)
    }

    /// Widening helper matching Java's `CachedIntValue implements LongSupplier`.
    pub fn get_as_i64(&self) -> i64 {
        i64::from(self.get())
    }

    pub fn set(&self, value: i32) {
        self.inner.backing.store(value, Ordering::Release);
        self.inner.cached.store(value, Ordering::Release);
        self.inner.resolved.store(true, Ordering::Release);
    }

    fn snapshot_for_listeners(&self) {
        if self.inner.resolved.load(Ordering::Acquire) {
            let current = self.inner.cached.load(Ordering::Acquire);
            self.inner
                .listener_baseline
                .store(current, Ordering::Release);
            self.inner
                .has_listener_baseline
                .store(true, Ordering::Release);
        }
    }

    fn clear_resolved_only(&self) {
        self.inner.resolved.store(false, Ordering::Release);
    }

    fn clear_cached_value(&self, check_changed: bool) -> bool {
        let had_baseline = self
            .inner
            .has_listener_baseline
            .swap(false, Ordering::AcqRel);
        let was_resolved = self.inner.resolved.swap(false, Ordering::AcqRel);
        let old = if had_baseline {
            Some(self.inner.listener_baseline.load(Ordering::Acquire))
        } else if was_resolved {
            Some(self.inner.cached.load(Ordering::Acquire))
        } else {
            None
        };
        let Some(old) = old else {
            return false;
        };
        check_changed && old != self.get()
    }
}

impl ConfigEntryStorage for CachedIntValue {
    fn apply_toml(&self, value: Option<&toml::Value>, dotted_path: &str) {
        let next = match value {
            Some(toml::Value::Integer(v)) => match i32::try_from(*v) {
                Ok(n) if self.is_valid(n) => n,
                _ => {
                    log::warn!(
                        "Config key '{dotted_path}' value {v} failed validation; using default {}",
                        self.inner.default
                    );
                    self.inner.default
                }
            },
            Some(other) => {
                log::warn!(
                    "Config key '{dotted_path}' expected integer, got {other}; using default {}",
                    self.inner.default
                );
                self.inner.default
            }
            None => self.inner.default,
        };
        self.inner.backing.store(next, Ordering::Release);
    }

    fn reset_to_default(&self) {
        self.inner
            .backing
            .store(self.inner.default, Ordering::Release);
    }

    fn current_toml(&self) -> toml::Value {
        toml::Value::Integer(i64::from(self.inner.backing.load(Ordering::Acquire)))
    }

    fn default_toml(&self) -> toml::Value {
        toml::Value::Integer(i64::from(self.inner.default))
    }
}

// ============================================================================
// CachedLongValue
// ============================================================================

struct LongInner {
    meta: ValueMeta,
    default: i64,
    min: i64,
    max: i64,
    backing: AtomicI64,
    cached: AtomicI64,
    resolved: AtomicBool,
    has_listener_baseline: AtomicBool,
    listener_baseline: AtomicI64,
    listeners: ListenerBag,
}

/// Lock-free cached `i64` config value (`CachedLongValue`).
#[derive(Clone)]
pub struct CachedLongValue {
    inner: Arc<LongInner>,
}

impl fmt::Debug for CachedLongValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CachedLongValue")
            .field("path", &self.inner.meta.path)
            .field("value", &self.get_or_default())
            .field("default", &self.inner.default)
            .field("min", &self.inner.min)
            .field("max", &self.inner.max)
            .finish()
    }
}

impl_common_meta_and_listeners!(CachedLongValue);

impl CachedLongValue {
    pub(crate) fn new(meta: ValueMeta, default: i64, min: i64, max: i64) -> Self {
        debug_assert!((min..=max).contains(&default));
        Self {
            inner: Arc::new(LongInner {
                meta,
                default,
                min,
                max,
                backing: AtomicI64::new(default),
                cached: AtomicI64::new(default),
                resolved: AtomicBool::new(false),
                has_listener_baseline: AtomicBool::new(false),
                listener_baseline: AtomicI64::new(default),
                listeners: ListenerBag::default(),
            }),
        }
    }

    pub fn default_value(&self) -> i64 {
        self.inner.default
    }

    pub fn range(&self) -> (i64, i64) {
        (self.inner.min, self.inner.max)
    }

    pub fn is_valid(&self, value: i64) -> bool {
        (self.inner.min..=self.inner.max).contains(&value)
    }

    pub fn get_or_default(&self) -> i64 {
        if self.inner.resolved.load(Ordering::Acquire) || self.is_loaded() {
            self.get()
        } else {
            self.inner.default
        }
    }

    pub fn get(&self) -> i64 {
        if !self.inner.resolved.load(Ordering::Acquire) {
            let val = self.inner.backing.load(Ordering::Acquire);
            self.inner.cached.store(val, Ordering::Release);
            self.inner.resolved.store(true, Ordering::Release);
            return val;
        }
        self.inner.cached.load(Ordering::Acquire)
    }

    pub fn set(&self, value: i64) {
        self.inner.backing.store(value, Ordering::Release);
        self.inner.cached.store(value, Ordering::Release);
        self.inner.resolved.store(true, Ordering::Release);
    }

    fn snapshot_for_listeners(&self) {
        if self.inner.resolved.load(Ordering::Acquire) {
            let current = self.inner.cached.load(Ordering::Acquire);
            self.inner
                .listener_baseline
                .store(current, Ordering::Release);
            self.inner
                .has_listener_baseline
                .store(true, Ordering::Release);
        }
    }

    fn clear_resolved_only(&self) {
        self.inner.resolved.store(false, Ordering::Release);
    }

    fn clear_cached_value(&self, check_changed: bool) -> bool {
        let had_baseline = self
            .inner
            .has_listener_baseline
            .swap(false, Ordering::AcqRel);
        let was_resolved = self.inner.resolved.swap(false, Ordering::AcqRel);
        let old = if had_baseline {
            Some(self.inner.listener_baseline.load(Ordering::Acquire))
        } else if was_resolved {
            Some(self.inner.cached.load(Ordering::Acquire))
        } else {
            None
        };
        let Some(old) = old else {
            return false;
        };
        check_changed && old != self.get()
    }
}

impl ConfigEntryStorage for CachedLongValue {
    fn apply_toml(&self, value: Option<&toml::Value>, dotted_path: &str) {
        let next = match value {
            Some(toml::Value::Integer(v)) if self.is_valid(*v) => *v,
            Some(toml::Value::Integer(v)) => {
                log::warn!(
                    "Config key '{dotted_path}' value {v} out of range {}..={}; using default {}",
                    self.inner.min,
                    self.inner.max,
                    self.inner.default
                );
                self.inner.default
            }
            Some(other) => {
                log::warn!(
                    "Config key '{dotted_path}' expected integer, got {other}; using default {}",
                    self.inner.default
                );
                self.inner.default
            }
            None => self.inner.default,
        };
        self.inner.backing.store(next, Ordering::Release);
    }

    fn reset_to_default(&self) {
        self.inner
            .backing
            .store(self.inner.default, Ordering::Release);
    }

    fn current_toml(&self) -> toml::Value {
        toml::Value::Integer(self.inner.backing.load(Ordering::Acquire))
    }

    fn default_toml(&self) -> toml::Value {
        toml::Value::Integer(self.inner.default)
    }
}

// ============================================================================
// CachedFloatValue
// ============================================================================

/// Clamps an `f64` to finite `f32` range (`CachedFloatValue#clampInternal`).
pub(crate) fn clamp_f64_to_f32(val: f64) -> f32 {
    if val > f64::from(f32::MAX) {
        f32::MAX
    } else if val < f64::from(-f32::MAX) {
        -f32::MAX
    } else {
        val as f32
    }
}

struct FloatInner {
    meta: ValueMeta,
    default: f64,
    min: f64,
    max: f64,
    backing_bits: AtomicU64,
    cached_bits: AtomicU32,
    resolved: AtomicBool,
    has_listener_baseline: AtomicBool,
    listener_baseline_bits: AtomicU32,
    listeners: ListenerBag,
}

/// Lock-free cached `f32` config value backed by `f64` in TOML (`CachedFloatValue`).
#[derive(Clone)]
pub struct CachedFloatValue {
    inner: Arc<FloatInner>,
}

impl fmt::Debug for CachedFloatValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CachedFloatValue")
            .field("path", &self.inner.meta.path)
            .field("value", &self.get_or_default())
            .field("default", &self.default_value())
            .field("min", &self.inner.min)
            .field("max", &self.inner.max)
            .finish()
    }
}

impl_common_meta_and_listeners!(CachedFloatValue);

impl CachedFloatValue {
    pub(crate) fn new(meta: ValueMeta, default: f64, min: f64, max: f64) -> Self {
        debug_assert!(default.is_finite() && (min..=max).contains(&default));
        Self {
            inner: Arc::new(FloatInner {
                meta,
                default,
                min,
                max,
                backing_bits: AtomicU64::new(default.to_bits()),
                cached_bits: AtomicU32::new(clamp_f64_to_f32(default).to_bits()),
                resolved: AtomicBool::new(false),
                has_listener_baseline: AtomicBool::new(false),
                listener_baseline_bits: AtomicU32::new(clamp_f64_to_f32(default).to_bits()),
                listeners: ListenerBag::default(),
            }),
        }
    }

    pub fn default_value(&self) -> f32 {
        clamp_f64_to_f32(self.inner.default)
    }

    pub fn range(&self) -> (f64, f64) {
        (self.inner.min, self.inner.max)
    }

    pub fn is_valid(&self, value: f64) -> bool {
        value.is_finite() && (self.inner.min..=self.inner.max).contains(&value)
    }

    pub fn get_or_default(&self) -> f32 {
        if self.inner.resolved.load(Ordering::Acquire) || self.is_loaded() {
            self.get()
        } else {
            clamp_f64_to_f32(self.inner.default)
        }
    }

    pub fn get(&self) -> f32 {
        if !self.inner.resolved.load(Ordering::Acquire) {
            let raw = f64::from_bits(self.inner.backing_bits.load(Ordering::Acquire));
            let clamped = clamp_f64_to_f32(raw);
            self.inner
                .cached_bits
                .store(clamped.to_bits(), Ordering::Release);
            self.inner.resolved.store(true, Ordering::Release);
            return clamped;
        }
        f32::from_bits(self.inner.cached_bits.load(Ordering::Acquire))
    }

    pub fn set(&self, value: f32) {
        self.inner
            .backing_bits
            .store(f64::from(value).to_bits(), Ordering::Release);
        self.inner
            .cached_bits
            .store(value.to_bits(), Ordering::Release);
        self.inner.resolved.store(true, Ordering::Release);
    }

    pub fn set_f64(&self, value: f64) {
        self.inner
            .backing_bits
            .store(value.to_bits(), Ordering::Release);
        self.inner
            .cached_bits
            .store(clamp_f64_to_f32(value).to_bits(), Ordering::Release);
        self.inner.resolved.store(true, Ordering::Release);
    }

    fn snapshot_for_listeners(&self) {
        if self.inner.resolved.load(Ordering::Acquire) {
            let current = self.inner.cached_bits.load(Ordering::Acquire);
            self.inner
                .listener_baseline_bits
                .store(current, Ordering::Release);
            self.inner
                .has_listener_baseline
                .store(true, Ordering::Release);
        }
    }

    fn clear_resolved_only(&self) {
        self.inner.resolved.store(false, Ordering::Release);
    }

    fn clear_cached_value(&self, check_changed: bool) -> bool {
        let had_baseline = self
            .inner
            .has_listener_baseline
            .swap(false, Ordering::AcqRel);
        let was_resolved = self.inner.resolved.swap(false, Ordering::AcqRel);
        let old = if had_baseline {
            Some(f32::from_bits(
                self.inner.listener_baseline_bits.load(Ordering::Acquire),
            ))
        } else if was_resolved {
            Some(f32::from_bits(
                self.inner.cached_bits.load(Ordering::Acquire),
            ))
        } else {
            None
        };
        let Some(old) = old else {
            return false;
        };
        check_changed && old != self.get()
    }
}

fn toml_as_f64(value: &toml::Value) -> Option<f64> {
    match value {
        toml::Value::Float(v) => Some(*v),
        toml::Value::Integer(v) => Some(*v as f64),
        _ => None,
    }
}

impl ConfigEntryStorage for CachedFloatValue {
    fn apply_toml(&self, value: Option<&toml::Value>, dotted_path: &str) {
        let next = match value {
            Some(v) => match toml_as_f64(v) {
                Some(n) if self.is_valid(n) => n,
                Some(n) => {
                    log::warn!(
                        "Config key '{dotted_path}' value {n} out of range {}..={}; using default {}",
                        self.inner.min,
                        self.inner.max,
                        self.inner.default
                    );
                    self.inner.default
                }
                None => {
                    log::warn!(
                        "Config key '{dotted_path}' expected number, got {v}; using default {}",
                        self.inner.default
                    );
                    self.inner.default
                }
            },
            None => self.inner.default,
        };
        self.inner
            .backing_bits
            .store(next.to_bits(), Ordering::Release);
    }

    fn reset_to_default(&self) {
        self.inner
            .backing_bits
            .store(self.inner.default.to_bits(), Ordering::Release);
    }

    fn current_toml(&self) -> toml::Value {
        toml::Value::Float(f64::from_bits(
            self.inner.backing_bits.load(Ordering::Acquire),
        ))
    }

    fn default_toml(&self) -> toml::Value {
        toml::Value::Float(self.inner.default)
    }
}

// ============================================================================
// CachedDoubleValue
// ============================================================================

struct DoubleInner {
    meta: ValueMeta,
    default: f64,
    min: f64,
    max: f64,
    backing_bits: AtomicU64,
    cached_bits: AtomicU64,
    resolved: AtomicBool,
    has_listener_baseline: AtomicBool,
    listener_baseline_bits: AtomicU64,
    listeners: ListenerBag,
}

/// Lock-free cached `f64` config value (`CachedDoubleValue`).
#[derive(Clone)]
pub struct CachedDoubleValue {
    inner: Arc<DoubleInner>,
}

impl fmt::Debug for CachedDoubleValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CachedDoubleValue")
            .field("path", &self.inner.meta.path)
            .field("value", &self.get_or_default())
            .field("default", &self.inner.default)
            .field("min", &self.inner.min)
            .field("max", &self.inner.max)
            .finish()
    }
}

impl_common_meta_and_listeners!(CachedDoubleValue);

impl CachedDoubleValue {
    pub(crate) fn new(meta: ValueMeta, default: f64, min: f64, max: f64) -> Self {
        debug_assert!(default.is_finite() && (min..=max).contains(&default));
        Self {
            inner: Arc::new(DoubleInner {
                meta,
                default,
                min,
                max,
                backing_bits: AtomicU64::new(default.to_bits()),
                cached_bits: AtomicU64::new(default.to_bits()),
                resolved: AtomicBool::new(false),
                has_listener_baseline: AtomicBool::new(false),
                listener_baseline_bits: AtomicU64::new(default.to_bits()),
                listeners: ListenerBag::default(),
            }),
        }
    }

    pub fn default_value(&self) -> f64 {
        self.inner.default
    }

    pub fn range(&self) -> (f64, f64) {
        (self.inner.min, self.inner.max)
    }

    pub fn is_valid(&self, value: f64) -> bool {
        value.is_finite() && (self.inner.min..=self.inner.max).contains(&value)
    }

    pub fn get_or_default(&self) -> f64 {
        if self.inner.resolved.load(Ordering::Acquire) || self.is_loaded() {
            self.get()
        } else {
            self.inner.default
        }
    }

    pub fn get(&self) -> f64 {
        if !self.inner.resolved.load(Ordering::Acquire) {
            let val = f64::from_bits(self.inner.backing_bits.load(Ordering::Acquire));
            self.inner
                .cached_bits
                .store(val.to_bits(), Ordering::Release);
            self.inner.resolved.store(true, Ordering::Release);
            return val;
        }
        f64::from_bits(self.inner.cached_bits.load(Ordering::Acquire))
    }

    pub fn set(&self, value: f64) {
        self.inner
            .backing_bits
            .store(value.to_bits(), Ordering::Release);
        self.inner
            .cached_bits
            .store(value.to_bits(), Ordering::Release);
        self.inner.resolved.store(true, Ordering::Release);
    }

    fn snapshot_for_listeners(&self) {
        if self.inner.resolved.load(Ordering::Acquire) {
            let current = self.inner.cached_bits.load(Ordering::Acquire);
            self.inner
                .listener_baseline_bits
                .store(current, Ordering::Release);
            self.inner
                .has_listener_baseline
                .store(true, Ordering::Release);
        }
    }

    fn clear_resolved_only(&self) {
        self.inner.resolved.store(false, Ordering::Release);
    }

    fn clear_cached_value(&self, check_changed: bool) -> bool {
        let had_baseline = self
            .inner
            .has_listener_baseline
            .swap(false, Ordering::AcqRel);
        let was_resolved = self.inner.resolved.swap(false, Ordering::AcqRel);
        let old = if had_baseline {
            Some(f64::from_bits(
                self.inner.listener_baseline_bits.load(Ordering::Acquire),
            ))
        } else if was_resolved {
            Some(f64::from_bits(
                self.inner.cached_bits.load(Ordering::Acquire),
            ))
        } else {
            None
        };
        let Some(old) = old else {
            return false;
        };
        check_changed && old != self.get()
    }
}

impl ConfigEntryStorage for CachedDoubleValue {
    fn apply_toml(&self, value: Option<&toml::Value>, dotted_path: &str) {
        let next = match value {
            Some(v) => match toml_as_f64(v) {
                Some(n) if self.is_valid(n) => n,
                Some(n) => {
                    log::warn!(
                        "Config key '{dotted_path}' value {n} out of range {}..={}; using default {}",
                        self.inner.min,
                        self.inner.max,
                        self.inner.default
                    );
                    self.inner.default
                }
                None => {
                    log::warn!(
                        "Config key '{dotted_path}' expected number, got {v}; using default {}",
                        self.inner.default
                    );
                    self.inner.default
                }
            },
            None => self.inner.default,
        };
        self.inner
            .backing_bits
            .store(next.to_bits(), Ordering::Release);
    }

    fn reset_to_default(&self) {
        self.inner
            .backing_bits
            .store(self.inner.default.to_bits(), Ordering::Release);
    }

    fn current_toml(&self) -> toml::Value {
        toml::Value::Float(f64::from_bits(
            self.inner.backing_bits.load(Ordering::Acquire),
        ))
    }

    fn default_toml(&self) -> toml::Value {
        toml::Value::Float(self.inner.default)
    }
}

// ============================================================================
// CachedEnumValue<T>
// ============================================================================

struct EnumInner<T: ConfigEnum> {
    meta: ValueMeta,
    default: T,
    backing: RwLock<T>,
    cached: RwLock<Option<T>>,
    listener_baseline: RwLock<Option<T>>,
    listeners: ListenerBag,
}

/// Cached enum config value (`CachedEnumValue<T>`).
pub struct CachedEnumValue<T: ConfigEnum> {
    inner: Arc<EnumInner<T>>,
}

impl<T: ConfigEnum> Clone for CachedEnumValue<T> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<T: ConfigEnum> fmt::Debug for CachedEnumValue<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CachedEnumValue")
            .field("path", &self.inner.meta.path)
            .field("value", &self.get_or_default())
            .field("default", &self.inner.default)
            .finish()
    }
}

impl<T: ConfigEnum> CachedEnumValue<T> {
    pub(crate) fn new(meta: ValueMeta, default: T) -> Self {
        Self {
            inner: Arc::new(EnumInner {
                meta,
                default,
                backing: RwLock::new(default),
                cached: RwLock::new(None),
                listener_baseline: RwLock::new(None),
                listeners: ListenerBag::default(),
            }),
        }
    }

    pub fn path(&self) -> &[String] {
        &self.inner.meta.path
    }

    pub fn dotted_path(&self) -> String {
        self.inner.meta.path.join(".")
    }

    pub fn translation_key(&self) -> &str {
        &self.inner.meta.translation_key
    }

    pub fn is_loaded(&self) -> bool {
        self.inner.meta.loaded.load(Ordering::Acquire)
    }

    pub fn default_value(&self) -> T {
        self.inner.default
    }

    pub fn get_or_default(&self) -> T {
        if self.inner.cached.read().unwrap().is_some() || self.is_loaded() {
            self.get()
        } else {
            self.inner.default
        }
    }

    pub fn get(&self) -> T {
        if let Some(v) = *self.inner.cached.read().unwrap() {
            return v;
        }
        let val = *self.inner.backing.read().unwrap();
        *self.inner.cached.write().unwrap() = Some(val);
        val
    }

    pub fn set(&self, value: T) {
        *self.inner.backing.write().unwrap() = value;
        *self.inner.cached.write().unwrap() = Some(value);
    }

    pub fn has_invalidation_listeners(&self) -> bool {
        !self.inner.listeners.is_empty()
    }

    pub fn add_invalidation_listener(
        &self,
        listener: Arc<dyn ConfigValueInvalidationListener>,
    ) -> ListenerId {
        self.inner.listeners.add(listener)
    }

    pub fn add_invalidation_callback(&self, f: impl Fn() + Send + Sync + 'static) -> ListenerId {
        self.inner.listeners.add(Arc::new(ClosureListener(f)))
    }

    pub fn remove_invalidation_listener(&self, id: ListenerId) -> bool {
        self.inner.listeners.remove(id)
    }

    pub fn remove_invalidation_listeners_matching(
        &self,
        predicate: impl Fn(&dyn ConfigValueInvalidationListener) -> bool,
    ) -> usize {
        self.inner.listeners.remove_matching(predicate)
    }

    fn snapshot_for_listeners(&self) {
        if let Some(current) = *self.inner.cached.read().unwrap_or_else(|e| e.into_inner()) {
            *self
                .inner
                .listener_baseline
                .write()
                .unwrap_or_else(|e| e.into_inner()) = Some(current);
        }
    }

    fn clear_resolved_only(&self) {
        *self.inner.cached.write().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn clear_cached_value(&self, check_changed: bool) -> bool {
        let baseline = self
            .inner
            .listener_baseline
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let cached = self
            .inner
            .cached
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let Some(old) = baseline.or(cached) else {
            return false;
        };
        check_changed && old != self.get()
    }
}

impl<T: ConfigEnum> CachedValueHandle for CachedEnumValue<T> {
    fn has_invalidation_listeners(&self) -> bool {
        CachedEnumValue::has_invalidation_listeners(self)
    }

    fn add_invalidation_listener(
        &self,
        listener: Arc<dyn ConfigValueInvalidationListener>,
    ) -> ListenerId {
        CachedEnumValue::add_invalidation_listener(self, listener)
    }

    fn remove_invalidation_listener(&self, id: ListenerId) -> bool {
        CachedEnumValue::remove_invalidation_listener(self, id)
    }

    fn remove_invalidation_listeners_matching(
        &self,
        predicate: &dyn Fn(&dyn ConfigValueInvalidationListener) -> bool,
    ) -> usize {
        self.inner.listeners.remove_matching(predicate)
    }

    fn clear_cache(&self, unloading: bool) {
        if unloading {
            if !self.inner.listeners.is_empty() {
                self.snapshot_for_listeners();
            }
            self.clear_resolved_only();
        } else if !self.inner.listeners.is_empty() {
            if self.is_loaded() && self.clear_cached_value(true) {
                self.inner.listeners.notify_all();
            }
        } else {
            self.clear_cached_value(false);
        }
    }
}

impl<T: ConfigEnum> ConfigEntryStorage for CachedEnumValue<T> {
    fn apply_toml(&self, value: Option<&toml::Value>, dotted_path: &str) {
        let next = match value {
            Some(toml::Value::String(s)) => match T::parse_config_name(s) {
                Some(parsed) => parsed,
                None => {
                    log::warn!(
                        "Config key '{dotted_path}' invalid enum value '{s}'; allowed: [{}]; using default {}",
                        T::allowed_values_comment(),
                        self.inner.default.config_name()
                    );
                    self.inner.default
                }
            },
            Some(other) => {
                log::warn!(
                    "Config key '{dotted_path}' expected string enum, got {other}; using default {}",
                    self.inner.default.config_name()
                );
                self.inner.default
            }
            None => self.inner.default,
        };
        *self
            .inner
            .backing
            .write()
            .unwrap_or_else(|e| e.into_inner()) = next;
    }

    fn reset_to_default(&self) {
        *self
            .inner
            .backing
            .write()
            .unwrap_or_else(|e| e.into_inner()) = self.inner.default;
    }

    fn current_toml(&self) -> toml::Value {
        toml::Value::String(self.inner.backing.read().unwrap().config_name().to_owned())
    }

    fn default_toml(&self) -> toml::Value {
        toml::Value::String(self.inner.default.config_name().to_owned())
    }
}

// ============================================================================
// CachedResolvableConfigValue<T, R> & CachedConfigValue<T>
// ============================================================================

type ResolveFn<T, R> = Box<dyn Fn(&R) -> T + Send + Sync>;
type EncodeFn<T, R> = Box<dyn Fn(&T) -> R + Send + Sync>;
type ParseRawFn<R> = Box<dyn Fn(&toml::Value) -> Option<R> + Send + Sync>;
type ToTomlRawFn<R> = Box<dyn Fn(&R) -> toml::Value + Send + Sync>;

struct ResolvableInner<T, R> {
    meta: ValueMeta,
    default_raw: R,
    backing_raw: RwLock<R>,
    cached: RwLock<Option<T>>,
    listener_baseline: RwLock<Option<T>>,
    resolve: ResolveFn<T, R>,
    encode: EncodeFn<T, R>,
    parse_raw: ParseRawFn<R>,
    to_toml_raw: ToTomlRawFn<R>,
    listeners: ListenerBag,
}

/// Generic cached config value resolving raw TOML representation `R` into runtime value `T`
/// (`CachedResolvableConfigValue<TYPE, REAL>`).
pub struct CachedResolvableConfigValue<T, R> {
    inner: Arc<ResolvableInner<T, R>>,
}

impl<T, R> Clone for CachedResolvableConfigValue<T, R> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<T, R> fmt::Debug for CachedResolvableConfigValue<T, R>
where
    T: Clone + PartialEq + fmt::Debug + Send + Sync + 'static,
    R: Clone + Send + Sync + 'static,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CachedResolvableConfigValue")
            .field("path", &self.inner.meta.path)
            .field("value", &self.get_or_default())
            .finish()
    }
}

impl<T, R> CachedResolvableConfigValue<T, R>
where
    T: Clone + PartialEq + Send + Sync + 'static,
    R: Clone + Send + Sync + 'static,
{
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        meta: ValueMeta,
        default_raw: R,
        resolve: impl Fn(&R) -> T + Send + Sync + 'static,
        encode: impl Fn(&T) -> R + Send + Sync + 'static,
        parse_raw: impl Fn(&toml::Value) -> Option<R> + Send + Sync + 'static,
        to_toml_raw: impl Fn(&R) -> toml::Value + Send + Sync + 'static,
    ) -> Self {
        Self {
            inner: Arc::new(ResolvableInner {
                meta,
                backing_raw: RwLock::new(default_raw.clone()),
                default_raw,
                cached: RwLock::new(None),
                listener_baseline: RwLock::new(None),
                resolve: Box::new(resolve),
                encode: Box::new(encode),
                parse_raw: Box::new(parse_raw),
                to_toml_raw: Box::new(to_toml_raw),
                listeners: ListenerBag::default(),
            }),
        }
    }

    pub fn path(&self) -> &[String] {
        &self.inner.meta.path
    }

    pub fn dotted_path(&self) -> String {
        self.inner.meta.path.join(".")
    }

    pub fn translation_key(&self) -> &str {
        &self.inner.meta.translation_key
    }

    pub fn is_loaded(&self) -> bool {
        self.inner.meta.loaded.load(Ordering::Acquire)
    }

    pub fn default_value(&self) -> T {
        (self.inner.resolve)(&self.inner.default_raw)
    }

    pub fn get_or_default(&self) -> T {
        if self.inner.cached.read().unwrap().is_some() || self.is_loaded() {
            self.get()
        } else {
            (self.inner.resolve)(&self.inner.default_raw)
        }
    }

    pub fn get(&self) -> T {
        if let Some(v) = self.inner.cached.read().unwrap().as_ref() {
            return v.clone();
        }
        let raw = self.inner.backing_raw.read().unwrap().clone();
        let resolved = (self.inner.resolve)(&raw);
        *self.inner.cached.write().unwrap() = Some(resolved.clone());
        resolved
    }

    pub fn set(&self, value: T) {
        let encoded = (self.inner.encode)(&value);
        *self.inner.backing_raw.write().unwrap() = encoded;
        *self.inner.cached.write().unwrap() = Some(value);
    }

    pub fn has_invalidation_listeners(&self) -> bool {
        !self.inner.listeners.is_empty()
    }

    pub fn add_invalidation_listener(
        &self,
        listener: Arc<dyn ConfigValueInvalidationListener>,
    ) -> ListenerId {
        self.inner.listeners.add(listener)
    }

    pub fn add_invalidation_callback(&self, f: impl Fn() + Send + Sync + 'static) -> ListenerId {
        self.inner.listeners.add(Arc::new(ClosureListener(f)))
    }

    pub fn remove_invalidation_listener(&self, id: ListenerId) -> bool {
        self.inner.listeners.remove(id)
    }

    pub fn remove_invalidation_listeners_matching(
        &self,
        predicate: impl Fn(&dyn ConfigValueInvalidationListener) -> bool,
    ) -> usize {
        self.inner.listeners.remove_matching(predicate)
    }

    fn snapshot_for_listeners(&self) {
        if let Some(current) = self
            .inner
            .cached
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            *self
                .inner
                .listener_baseline
                .write()
                .unwrap_or_else(|e| e.into_inner()) = Some(current);
        }
    }

    fn clear_resolved_only(&self) {
        *self.inner.cached.write().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn clear_cached_value(&self, check_changed: bool) -> bool {
        let baseline = self
            .inner
            .listener_baseline
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let cached = self
            .inner
            .cached
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let Some(old) = baseline.or(cached) else {
            return false;
        };
        check_changed && old != self.get()
    }
}

impl<T, R> CachedValueHandle for CachedResolvableConfigValue<T, R>
where
    T: Clone + PartialEq + Send + Sync + 'static,
    R: Clone + Send + Sync + 'static,
{
    fn has_invalidation_listeners(&self) -> bool {
        CachedResolvableConfigValue::has_invalidation_listeners(self)
    }

    fn add_invalidation_listener(
        &self,
        listener: Arc<dyn ConfigValueInvalidationListener>,
    ) -> ListenerId {
        CachedResolvableConfigValue::add_invalidation_listener(self, listener)
    }

    fn remove_invalidation_listener(&self, id: ListenerId) -> bool {
        CachedResolvableConfigValue::remove_invalidation_listener(self, id)
    }

    fn remove_invalidation_listeners_matching(
        &self,
        predicate: &dyn Fn(&dyn ConfigValueInvalidationListener) -> bool,
    ) -> usize {
        self.inner.listeners.remove_matching(predicate)
    }

    fn clear_cache(&self, unloading: bool) {
        if unloading {
            if !self.inner.listeners.is_empty() {
                self.snapshot_for_listeners();
            }
            self.clear_resolved_only();
        } else if !self.inner.listeners.is_empty() {
            if self.is_loaded() && self.clear_cached_value(true) {
                self.inner.listeners.notify_all();
            }
        } else {
            self.clear_cached_value(false);
        }
    }
}

impl<T, R> ConfigEntryStorage for CachedResolvableConfigValue<T, R>
where
    T: Clone + PartialEq + Send + Sync + 'static,
    R: Clone + Send + Sync + 'static,
{
    fn apply_toml(&self, value: Option<&toml::Value>, dotted_path: &str) {
        let next = match value {
            Some(v) => match (self.inner.parse_raw)(v) {
                Some(parsed) => parsed,
                None => {
                    log::warn!(
                        "Config key '{dotted_path}' failed validation for value {v}; using default"
                    );
                    self.inner.default_raw.clone()
                }
            },
            None => self.inner.default_raw.clone(),
        };
        *self
            .inner
            .backing_raw
            .write()
            .unwrap_or_else(|e| e.into_inner()) = next;
    }

    fn reset_to_default(&self) {
        *self
            .inner
            .backing_raw
            .write()
            .unwrap_or_else(|e| e.into_inner()) = self.inner.default_raw.clone();
    }

    fn current_toml(&self) -> toml::Value {
        let raw = self.inner.backing_raw.read().unwrap();
        (self.inner.to_toml_raw)(&raw)
    }

    fn default_toml(&self) -> toml::Value {
        (self.inner.to_toml_raw)(&self.inner.default_raw)
    }
}

/// Identity-resolved cached config value (`CachedConfigValue<T>`).
pub type CachedConfigValue<T> = CachedResolvableConfigValue<T, T>;

/// Map-valued cached config stored in TOML as a sorted list of strings (`CachedMapConfigValue<K, V>`).
pub type CachedMapConfigValue<K, V> = CachedResolvableConfigValue<HashMap<K, V>, Vec<String>>;

/// Oredictionificator tag-prefix filter map (`CachedOredictionificatorConfigValue`).
///
/// Stored in TOML as a sorted list of lowercase Minecraft identifiers (`"namespace:path"`),
/// resolved into `HashMap<namespace, Vec<path>>`.
pub type CachedOredictionificatorConfigValue = CachedMapConfigValue<String, Vec<String>>;

/// Encodes a map of `namespace -> paths` into sorted lowercase identifier strings
/// (`CachedOredictionificatorConfigValue.encodeStatic` + `CachedMapConfigValue.encodeStatic`).
pub fn encode_oredictionificator_filters(values: &HashMap<String, Vec<String>>) -> Vec<String> {
    let mut encoded = Vec::new();
    for (key, paths) in values {
        let namespace = key.to_ascii_lowercase();
        for path in paths {
            let lower_path = path.to_ascii_lowercase();
            if let Ok(id) = Identifier::from_parts(&namespace, &lower_path) {
                encoded.push(id.to_string());
            }
        }
    }
    encoded.sort();
    encoded
}

/// Resolves a list of identifier strings into `HashMap<namespace, Vec<path>>`
/// (`CachedOredictionificatorConfigValue#resolve`).
pub fn resolve_oredictionificator_filters(encoded: &[String]) -> HashMap<String, Vec<String>> {
    let mut resolved: HashMap<String, Vec<String>> = HashMap::with_capacity(encoded.len());
    for entry in encoded {
        let lower = entry.to_ascii_lowercase();
        if let Ok(id) = Identifier::parse(&lower) {
            resolved
                .entry(id.namespace().to_owned())
                .or_default()
                .push(id.path().to_owned());
        }
    }
    resolved
}

/// Validates a single string entry for `validItemFilters` (`Identifier.tryParse(s.toLowerCase()) != null`).
pub fn is_valid_oredictionificator_entry(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    Identifier::parse(&lower).is_ok()
}

/// Validates a single modid entry for `cardboardModBlacklist` (`Identifier.isValidNamespace`).
pub fn is_valid_namespace(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b))
}
