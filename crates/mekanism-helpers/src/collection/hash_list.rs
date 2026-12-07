// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Insertion-ordered unique list with O(1) membership checks and indexed updates
//! (`mekanism.common.lib.collection.HashList`).

use std::collections::HashSet;
use std::hash::Hash;

/// Ordered unique collection combining `Vec<T>` indexing with `HashSet<T>` uniqueness
/// (`mekanism.common.lib.collection.HashList`).
#[derive(Clone, Debug)]
pub struct HashList<T> {
    list: Vec<T>,
    set: HashSet<T>,
}

impl<T: Eq + Hash + Clone> Default for HashList<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Eq + Hash + Clone> HashList<T> {
    pub fn new() -> Self {
        Self {
            list: Vec::new(),
            set: HashSet::new(),
        }
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            list: Vec::with_capacity(capacity),
            set: HashSet::with_capacity(capacity),
        }
    }

    /// Appends `value` if not already present (`HashList#add(T)`).
    pub fn add(&mut self, value: T) -> bool {
        if self.set.insert(value.clone()) {
            self.list.push(value);
            true
        } else {
            false
        }
    }

    /// Inserts `value` at `index` if not already present (`HashList#add(int, T)`).
    pub fn insert(&mut self, index: usize, value: T) -> bool {
        if self.set.insert(value.clone()) {
            self.list.insert(index, value);
            true
        } else {
            false
        }
    }

    /// Replaces the element at `index` with `value`, returning the displaced element (`HashList#set`).
    pub fn set(&mut self, index: usize, value: T) -> T {
        let old = std::mem::replace(&mut self.list[index], value.clone());
        self.set.remove(&old);
        self.set.insert(value);
        old
    }

    /// Replaces `existing` in-place with `replacement`, or removes `existing` when `replacement` is
    /// `None` or already present (`HashList#replace`).
    pub fn replace(&mut self, existing: &T, replacement: Option<T>) -> bool {
        if replacement.as_ref() == Some(existing) {
            return false;
        }
        let Some(index) = self.index_of(existing) else {
            return false;
        };
        match replacement {
            Some(rep) if !self.contains(&rep) => {
                self.set(index, rep);
            }
            _ => {
                self.remove_at(index);
            }
        }
        true
    }

    pub fn get(&self, index: usize) -> Option<&T> {
        self.list.get(index)
    }

    pub fn elements(&self) -> &[T] {
        &self.list
    }

    pub fn contains(&self, value: &T) -> bool {
        self.set.contains(value)
    }

    pub fn index_of(&self, value: &T) -> Option<usize> {
        if self.contains(value) {
            self.list.iter().position(|e| e == value)
        } else {
            None
        }
    }

    pub fn remove_at(&mut self, index: usize) -> T {
        let removed = self.list.remove(index);
        self.set.remove(&removed);
        removed
    }

    pub fn remove(&mut self, value: &T) -> bool {
        if self.set.remove(value) {
            if let Some(idx) = self.list.iter().position(|e| e == value) {
                self.list.remove(idx);
            }
            true
        } else {
            false
        }
    }

    /// Swaps elements at `source` and `target` if both are distinct and in bounds, then calls
    /// `post_swap(original_source, original_target)` (`HashList#swap`).
    pub fn swap(&mut self, source: usize, target: usize, post_swap: impl FnOnce(&T, &T)) {
        if source == target || source >= self.list.len() || target >= self.list.len() {
            return;
        }
        self.list.swap(source, target);
        // After swap, original source is at `target` and original target is at `source`.
        post_swap(&self.list[target], &self.list[source]);
    }

    pub fn clear(&mut self) {
        self.list.clear();
        self.set.clear();
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, T> {
        self.list.iter()
    }
}

impl<T: PartialEq> PartialEq for HashList<T> {
    fn eq(&self, other: &Self) -> bool {
        self.list == other.list
    }
}

impl<T: Eq> Eq for HashList<T> {}

impl<T: Eq + Hash + Clone> FromIterator<T> for HashList<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        let mut out = Self::new();
        for item in iter {
            out.add(item);
        }
        out
    }
}

impl<'a, T> IntoIterator for &'a HashList<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.list.iter()
    }
}

impl<T> IntoIterator for HashList<T> {
    type Item = T;
    type IntoIter = std::vec::IntoIter<T>;

    fn into_iter(self) -> Self::IntoIter {
        self.list.into_iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniqueness_replace_and_swap() {
        let mut list: HashList<&str> = ["a", "b", "c", "a"].into_iter().collect();
        assert_eq!(list.elements(), &["a", "b", "c"]);
        assert_eq!(list.index_of(&"b"), Some(1));
        assert_eq!(list.index_of(&"z"), None);

        // Replace with same element -> false, unchanged.
        assert!(!list.replace(&"b", Some("b")));
        // Replace with new element -> in-place update.
        assert!(list.replace(&"b", Some("d")));
        assert_eq!(list.elements(), &["a", "d", "c"]);
        assert!(!list.contains(&"b"));
        assert!(list.contains(&"d"));

        // Replace with already-contained element -> removes existing.
        assert!(list.replace(&"d", Some("a")));
        assert_eq!(list.elements(), &["a", "c"]);

        // Swap passes (original_source, original_target).
        let mut seen = None;
        list.swap(0, 1, |s, t| seen = Some((*s, *t)));
        assert_eq!(list.elements(), &["c", "a"]);
        assert_eq!(seen, Some(("a", "c")));

        // Out-of-bounds swap is a no-op.
        let mut called = false;
        list.swap(0, 9, |_, _| called = true);
        assert!(!called);
    }
}
