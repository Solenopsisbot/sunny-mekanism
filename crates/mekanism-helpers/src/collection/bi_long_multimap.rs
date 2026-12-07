// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Bidirectional sorted-`i64`-keyed multimap (`mekanism.common.lib.collection.BiLongMultimap`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::Hash;

/// Bidirectional multimap mapping sorted `i64` keys to sets of `V`, with reverse lookup from `V`
/// to sorted `i64` keys (`mekanism.common.lib.collection.BiLongMultimap`).
#[derive(Clone, Debug, Default)]
pub struct BiLongMultimap<V> {
    map: BTreeMap<i64, HashSet<V>>,
    reverse_map: HashMap<V, BTreeSet<i64>>,
}

impl<V: Eq + Hash + Clone> BiLongMultimap<V> {
    pub fn new() -> Self {
        Self {
            map: BTreeMap::new(),
            reverse_map: HashMap::new(),
        }
    }

    pub fn put(&mut self, key: i64, value: V) -> bool {
        let changed1 = self.map.entry(key).or_default().insert(value.clone());
        let changed2 = self.reverse_map.entry(value).or_default().insert(key);
        changed2 || changed1
    }

    pub fn put_all(&mut self, keys: impl IntoIterator<Item = i64>, value: V) -> bool {
        let mut changed = false;
        for key in keys {
            changed |= self.put(key, value.clone());
        }
        changed
    }

    pub fn remove(&mut self, key: i64, value: &V) -> bool {
        let mut remove1 = false;
        if let Some(value_set) = self.map.get_mut(&key) {
            remove1 = value_set.remove(value);
            if value_set.is_empty() {
                self.map.remove(&key);
            }
        }
        let mut remove2 = false;
        if let Some(key_set) = self.reverse_map.get_mut(value) {
            remove2 = key_set.remove(&key);
            if key_set.is_empty() {
                self.reverse_map.remove(value);
            }
        }
        remove1 && remove2
    }

    pub fn remove_key(&mut self, key: i64) -> bool {
        let Some(values) = self.map.remove(&key) else {
            return false;
        };
        let mut changed = false;
        for value in values {
            if let Some(keys) = self.reverse_map.get_mut(&value) {
                changed |= keys.remove(&key);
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

    /// Iterates over all present keys in sorted ascending order (`getAllKeys`).
    pub fn all_keys(&self) -> impl DoubleEndedIterator<Item = i64> + ExactSizeIterator + '_ {
        self.map.keys().copied()
    }

    pub fn values(&self, key: i64) -> Option<&HashSet<V>> {
        self.map.get(&key)
    }

    pub fn keys(&self, value: &V) -> Option<&BTreeSet<i64>> {
        self.reverse_map.get(value)
    }

    pub fn has_all_keys(&self, keys: impl IntoIterator<Item = i64>) -> bool {
        keys.into_iter().all(|k| self.map.contains_key(&k))
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.reverse_map.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty() && self.reverse_map.is_empty()
    }

    pub fn contains_key(&self, key: i64) -> bool {
        self.map.contains_key(&key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported verbatim from mekanism/common/lib/collection/BiLongMultimapTest.java
    #[test]
    fn single_value() {
        let mut map = BiLongMultimap::new();
        let first = "first".to_owned();
        map.put(1, first.clone());
        map.put_all([2, 3], first.clone());

        assert_eq!(map.all_keys().collect::<Vec<_>>(), vec![1, 2, 3]);

        for i in 1..4 {
            let vals: Vec<_> = map.values(i).unwrap().iter().cloned().collect();
            assert_eq!(vals, vec![first.clone()]);
        }

        assert_eq!(
            map.keys(&first)
                .unwrap()
                .iter()
                .copied()
                .collect::<Vec<_>>(),
            vec![1, 2, 3]
        );

        assert!(map.remove_key(3));
        assert_eq!(map.all_keys().collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(
            map.keys(&first)
                .unwrap()
                .iter()
                .copied()
                .collect::<Vec<_>>(),
            vec![1, 2]
        );
        assert!(map.values(3).is_none());

        assert!(map.remove_value(&first));
        assert!(map.is_empty());
        assert_eq!(map.all_keys().count(), 0);
    }

    #[test]
    fn multiple_values() {
        let mut map = BiLongMultimap::new();
        let first = "first".to_owned();
        let second = "second".to_owned();
        let third = "third".to_owned();
        map.put_all([1, 2], first.clone());
        map.put_all([2, 3], second.clone());
        map.put_all([3, 4], third.clone());

        assert_eq!(map.all_keys().collect::<Vec<_>>(), vec![1, 2, 3, 4]);
        let sorted_vals = |map: &BiLongMultimap<String>, k: i64| -> Vec<String> {
            let mut v: Vec<String> = map.values(k).unwrap().iter().cloned().collect();
            v.sort();
            v
        };
        assert_eq!(sorted_vals(&map, 1), vec![first.clone()]);
        assert_eq!(sorted_vals(&map, 2), vec![first.clone(), second.clone()]);
        assert_eq!(sorted_vals(&map, 3), vec![second.clone(), third.clone()]);
        assert_eq!(sorted_vals(&map, 4), vec![third.clone()]);
        assert_eq!(
            map.keys(&first)
                .unwrap()
                .iter()
                .copied()
                .collect::<Vec<_>>(),
            vec![1, 2]
        );
        assert_eq!(
            map.keys(&second)
                .unwrap()
                .iter()
                .copied()
                .collect::<Vec<_>>(),
            vec![2, 3]
        );
        assert_eq!(
            map.keys(&third)
                .unwrap()
                .iter()
                .copied()
                .collect::<Vec<_>>(),
            vec![3, 4]
        );

        assert!(!map.remove(1, &third));
        assert_eq!(map.all_keys().collect::<Vec<_>>(), vec![1, 2, 3, 4]);

        assert!(map.remove(4, &third));
        assert_eq!(map.all_keys().collect::<Vec<_>>(), vec![1, 2, 3]);
        assert_eq!(
            map.keys(&third)
                .unwrap()
                .iter()
                .copied()
                .collect::<Vec<_>>(),
            vec![3]
        );
        assert!(map.values(4).is_none());

        assert!(map.remove_value(&second));
        assert_eq!(map.all_keys().collect::<Vec<_>>(), vec![1, 2, 3]);
        assert_eq!(sorted_vals(&map, 2), vec![first.clone()]);
        assert_eq!(sorted_vals(&map, 3), vec![third.clone()]);
        assert!(map.keys(&second).is_none());

        assert!(map.remove(3, &third));
        assert_eq!(map.all_keys().collect::<Vec<_>>(), vec![1, 2]);
    }
}
