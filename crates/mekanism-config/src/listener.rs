// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Derived cached suppliers that refresh automatically when dependent config values change
//! (`mekanism.common.config.listener.*`).

use crate::value::{CachedFloatValue, CachedValueHandle, ListenerId};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU32, Ordering};
use std::sync::{Arc, RwLock};

/// Lazily initialized cached value that recomputes whenever any dependent config value changes
/// (`ConfigBasedCachedSupplier<VALUE>`).
pub struct ConfigBasedCachedSupplier<T> {
    inner: Arc<GenericSupplierInner<T>>,
    _listener_ids: Vec<ListenerId>,
}

struct GenericSupplierInner<T> {
    resolver: Box<dyn Fn() -> T + Send + Sync>,
    cached: RwLock<Option<T>>,
}

impl<T: Clone + Send + Sync + 'static> ConfigBasedCachedSupplier<T> {
    /// Creates a new cached supplier bound to `dependents`.
    pub fn new(
        resolver: impl Fn() -> T + Send + Sync + 'static,
        dependents: &[&dyn CachedValueHandle],
    ) -> Self {
        let inner = Arc::new(GenericSupplierInner {
            resolver: Box::new(resolver),
            cached: RwLock::new(None),
        });
        let mut listener_ids = Vec::with_capacity(dependents.len());
        for dep in dependents {
            let weak = Arc::downgrade(&inner);
            let id = dep.add_invalidation_listener(Arc::new(WeakRefreshListener(move || {
                if let Some(strong) = weak.upgrade() {
                    strong.refresh();
                }
            })));
            listener_ids.push(id);
        }
        Self {
            inner,
            _listener_ids: listener_ids,
        }
    }

    /// Recomputes and caches the value immediately.
    pub fn refresh(&self) {
        self.inner.refresh();
    }

    /// Returns the cached value, computing it lazily on first access.
    pub fn get(&self) -> T {
        if let Some(val) = self.inner.cached.read().unwrap().as_ref() {
            return val.clone();
        }
        self.inner.refresh()
    }
}

impl<T: Clone + Send + Sync + 'static> GenericSupplierInner<T> {
    fn refresh(&self) -> T {
        let value = (self.resolver)();
        *self.cached.write().unwrap() = Some(value.clone());
        value
    }
}

/// Lock-free cached `i32` supplier that refreshes when dependent config values change
/// (`ConfigBasedCachedIntSupplier`).
pub struct ConfigBasedCachedIntSupplier {
    inner: Arc<IntSupplierInner>,
    _listener_ids: Vec<ListenerId>,
}

struct IntSupplierInner {
    resolver: Box<dyn Fn() -> i32 + Send + Sync>,
    resolved: AtomicBool,
    cached: AtomicI32,
}

impl ConfigBasedCachedIntSupplier {
    pub fn new(
        resolver: impl Fn() -> i32 + Send + Sync + 'static,
        dependents: &[&dyn CachedValueHandle],
    ) -> Self {
        let inner = Arc::new(IntSupplierInner {
            resolver: Box::new(resolver),
            resolved: AtomicBool::new(false),
            cached: AtomicI32::new(0),
        });
        let mut listener_ids = Vec::with_capacity(dependents.len());
        for dep in dependents {
            let weak = Arc::downgrade(&inner);
            let id = dep.add_invalidation_listener(Arc::new(WeakRefreshListener(move || {
                if let Some(strong) = weak.upgrade() {
                    strong.refresh();
                }
            })));
            listener_ids.push(id);
        }
        Self {
            inner,
            _listener_ids: listener_ids,
        }
    }

    pub fn refresh(&self) {
        self.inner.refresh();
    }

    pub fn get(&self) -> i32 {
        if !self.inner.resolved.load(Ordering::Acquire) {
            return self.inner.refresh();
        }
        self.inner.cached.load(Ordering::Acquire)
    }
}

impl IntSupplierInner {
    fn refresh(&self) -> i32 {
        let value = (self.resolver)();
        self.cached.store(value, Ordering::Release);
        self.resolved.store(true, Ordering::Release);
        value
    }
}

/// Lock-free cached `i64` supplier that refreshes when dependent config values change
/// (`ConfigBasedCachedLongSupplier`).
pub struct ConfigBasedCachedLongSupplier {
    inner: Arc<LongSupplierInner>,
    _listener_ids: Vec<ListenerId>,
}

struct LongSupplierInner {
    resolver: Box<dyn Fn() -> i64 + Send + Sync>,
    resolved: AtomicBool,
    cached: AtomicI64,
}

impl ConfigBasedCachedLongSupplier {
    pub fn new(
        resolver: impl Fn() -> i64 + Send + Sync + 'static,
        dependents: &[&dyn CachedValueHandle],
    ) -> Self {
        let inner = Arc::new(LongSupplierInner {
            resolver: Box::new(resolver),
            resolved: AtomicBool::new(false),
            cached: AtomicI64::new(0),
        });
        let mut listener_ids = Vec::with_capacity(dependents.len());
        for dep in dependents {
            let weak = Arc::downgrade(&inner);
            let id = dep.add_invalidation_listener(Arc::new(WeakRefreshListener(move || {
                if let Some(strong) = weak.upgrade() {
                    strong.refresh();
                }
            })));
            listener_ids.push(id);
        }
        Self {
            inner,
            _listener_ids: listener_ids,
        }
    }

    pub fn refresh(&self) {
        self.inner.refresh();
    }

    pub fn get(&self) -> i64 {
        if !self.inner.resolved.load(Ordering::Acquire) {
            return self.inner.refresh();
        }
        self.inner.cached.load(Ordering::Acquire)
    }
}

impl LongSupplierInner {
    fn refresh(&self) -> i64 {
        let value = (self.resolver)();
        self.cached.store(value, Ordering::Release);
        self.resolved.store(true, Ordering::Release);
        value
    }
}

/// Lock-free cached `f32` supplier that refreshes when dependent config values change
/// (`ConfigBasedCachedFloatSupplier`).
pub struct ConfigBasedCachedFloatSupplier {
    inner: Arc<FloatSupplierInner>,
    _listener_ids: Vec<ListenerId>,
}

struct FloatSupplierInner {
    resolver: Box<dyn Fn() -> f32 + Send + Sync>,
    resolved: AtomicBool,
    cached_bits: AtomicU32,
}

impl ConfigBasedCachedFloatSupplier {
    /// Creates a new cached float supplier depending on any [`CachedValueHandle`]s.
    pub fn new(
        resolver: impl Fn() -> f32 + Send + Sync + 'static,
        dependents: &[&dyn CachedValueHandle],
    ) -> Self {
        let inner = Arc::new(FloatSupplierInner {
            resolver: Box::new(resolver),
            resolved: AtomicBool::new(false),
            cached_bits: AtomicU32::new(0),
        });
        let mut listener_ids = Vec::with_capacity(dependents.len());
        for dep in dependents {
            let weak = Arc::downgrade(&inner);
            let id = dep.add_invalidation_listener(Arc::new(WeakRefreshListener(move || {
                if let Some(strong) = weak.upgrade() {
                    strong.refresh();
                }
            })));
            listener_ids.push(id);
        }
        Self {
            inner,
            _listener_ids: listener_ids,
        }
    }

    /// Convenience constructor matching Java's `CachedFloatValue...` overload.
    pub fn from_floats(
        resolver: impl Fn() -> f32 + Send + Sync + 'static,
        dependents: &[&CachedFloatValue],
    ) -> Self {
        let handles: Vec<&dyn CachedValueHandle> = dependents
            .iter()
            .map(|v| *v as &dyn CachedValueHandle)
            .collect();
        Self::new(resolver, &handles)
    }

    pub fn refresh(&self) {
        self.inner.refresh();
    }

    pub fn get(&self) -> f32 {
        if !self.inner.resolved.load(Ordering::Acquire) {
            return self.inner.refresh();
        }
        f32::from_bits(self.inner.cached_bits.load(Ordering::Acquire))
    }
}

impl FloatSupplierInner {
    fn refresh(&self) -> f32 {
        let value = (self.resolver)();
        self.cached_bits.store(value.to_bits(), Ordering::Release);
        self.resolved.store(true, Ordering::Release);
        value
    }
}

struct WeakRefreshListener<F>(F);

impl<F: Fn() + Send + Sync + 'static> crate::value::ConfigValueInvalidationListener
    for WeakRefreshListener<F>
{
    fn on_invalidate(&self) {
        (self.0)();
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
