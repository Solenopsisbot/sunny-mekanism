// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Bidirectional hash multimap (`mekanism.common.lib.collection.BiMultimap`).

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

/// Bidirectional set-multimap supporting lookup and removal by either key or value
/// (`mekanism.common.lib.collection.BiMultimap`).
#[derive(Clone, Debug, Default)]
pub struct BiMultimap<K, V> {
    map: HashMap<K, HashSet<V>>,
    reverse_map: HashMap<V, HashSet<K>>,
}

impl<K: Eq + Hash + Clone, V: Eq + Hash + Clone> BiMultimap<K, V> {
    pub fn new() -> Self {
        Self {
            map: HashMap::new(),
            reverse_map: HashMap::new(),
        }
    }

    pub fn put(&mut self, key: K, value: V) -> bool {
        let a = self
            .map
            .entry(key.clone())
            .or_default()
            .insert(value.clone());
        let b = self.reverse_map.entry(value).or_default().insert(key);
        a && b
    }

    pub fn put_all(&mut self, keys: impl IntoIterator<Item = K>, value: V) -> bool {
        let mut changed = false;
        for key in keys {
            changed |= self.put(key, value.clone());
        }
        changed
    }

    pub fn remove(&mut self, key: &K, value: &V) -> bool {
        let mut a = false;
        if let Some(set) = self.map.get_mut(key) {
            a = set.remove(value);
            if set.is_empty() {
                self.map.remove(key);
            }
        }
        let mut b = false;
        if let Some(set) = self.reverse_map.get_mut(value) {
            b = set.remove(key);
            if set.is_empty() {
                self.reverse_map.remove(value);
            }
        }
        a && b
    }

    pub fn remove_key(&mut self, key: &K) -> bool {
        let Some(values) = self.map.remove(key) else {
            return false;
        };
        let mut changed = false;
        for value in values {
            if let Some(keys) = self.reverse_map.get_mut(&value) {
                changed |= keys.remove(key);
                if keys.is_empty() {
                    self.reverse_map.remove(&value);
                }
            }
        }
        changed
    }

    pub fn remove_value(&mut self, value: &V) -> bool {
        let Some(keys) = self.reverse_map.remove(value) else {
            return false;
        };
        let mut changed = false;
        for key in keys {
            if let Some(values) = self.map.get_mut(&key) {
                changed |= values.remove(value);
                if values.is_empty() {
                    self.map.remove(&key);
                }
            }
        }
        changed
    }

    pub fn all_keys(&self) -> impl Iterator<Item = &K> {
        self.map.keys()
    }

    pub fn values(&self, key: &K) -> Option<&HashSet<V>> {
        self.map.get(key)
    }

    pub fn keys(&self, value: &V) -> Option<&HashSet<K>> {
        self.reverse_map.get(value)
    }

    pub fn entries(&self) -> impl Iterator<Item = (&K, &V)> {
        self.map
            .iter()
            .flat_map(|(k, vs)| vs.iter().map(move |v| (k, v)))
    }

    pub fn reverse_entries(&self) -> impl Iterator<Item = (&V, &K)> {
        self.reverse_map
            .iter()
            .flat_map(|(v, ks)| ks.iter().map(move |k| (v, k)))
    }

    pub fn has_all_keys<'a>(&self, keys: impl IntoIterator<Item = &'a K>) -> bool
    where
        K: 'a,
    {
        keys.into_iter().all(|k| self.map.contains_key(k))
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.reverse_map.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty() && self.reverse_map.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn put_lookup_and_reverse_remove() {
        let mut map = BiMultimap::new();
        assert!(map.put_all(["a", "b"], 1));
        assert!(map.put("b", 2));
        assert!(map.has_all_keys([&"a", &"b"]));
        assert_eq!(map.values(&"b").unwrap().len(), 2);
        assert_eq!(map.keys(&1).unwrap().len(), 2);
        assert_eq!(map.entries().count(), 3);
        assert_eq!(map.reverse_entries().count(), 3);

        assert!(map.remove_value(&1));
        assert!(map.values(&"a").is_none());
        assert_eq!(map.values(&"b").unwrap().len(), 1);
        assert!(map.remove_key(&"b"));
        assert!(map.is_empty());
    }
}
