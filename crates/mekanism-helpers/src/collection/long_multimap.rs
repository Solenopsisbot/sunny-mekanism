// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Sorted `i64`-keyed list multimap (`mekanism.common.lib.collection.LongMultimap`).

use std::collections::BTreeMap;

/// Sorted `i64`-keyed multimap storing an insertion-ordered `Vec<V>` per key
/// (`mekanism.common.lib.collection.LongMultimap`).
#[derive(Clone, Debug, Default)]
pub struct LongMultimap<V> {
    map: BTreeMap<i64, Vec<V>>,
}

impl<V> LongMultimap<V> {
    pub fn new() -> Self {
        Self {
            map: BTreeMap::new(),
        }
    }

    pub fn put(&mut self, key: i64, value: V) -> bool {
        self.map.entry(key).or_default().push(value);
        true
    }

    pub fn remove(&mut self, key: i64, value: &V) -> bool
    where
        V: PartialEq,
    {
        let Some(values) = self.map.get_mut(&key) else {
            return false;
        };
        let Some(idx) = values.iter().position(|v| v == value) else {
            return false;
        };
        values.remove(idx);
        if values.is_empty() {
            self.map.remove(&key);
        }
        true
    }

    pub fn remove_all(&mut self, key: i64) -> bool {
        self.map.remove(&key).is_some()
    }

    pub fn all_keys(&self) -> impl DoubleEndedIterator<Item = i64> + ExactSizeIterator + '_ {
        self.map.keys().copied()
    }

    pub fn get(&self, key: i64) -> Option<&[V]> {
        self.map.get(&key).map(Vec::as_slice)
    }

    pub fn has_all_keys(&self, keys: impl IntoIterator<Item = i64>) -> bool {
        keys.into_iter().all(|k| self.map.contains_key(&k))
    }

    pub fn clear(&mut self) {
        self.map.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn contains_key(&self, key: i64) -> bool {
        self.map.contains_key(&key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorted_keys_duplicate_values_and_cleanup() {
        let mut map = LongMultimap::new();
        map.put(10, "a");
        map.put(2, "b");
        map.put(2, "b");
        assert_eq!(map.all_keys().collect::<Vec<_>>(), vec![2, 10]);
        assert_eq!(map.get(2), Some(&["b", "b"][..]));

        assert!(map.remove(2, &"b"));
        assert_eq!(map.get(2), Some(&["b"][..]));
        assert!(map.remove(2, &"b"));
        assert!(!map.contains_key(2));
        assert!(map.remove_all(10));
        assert!(map.is_empty());
    }
}
