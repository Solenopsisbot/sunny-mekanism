// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Recency-ordered unique collection with O(1) move-to-front, removal, and bidirectional iteration
//! (`mekanism.common.lib.collection.LRU`).
//!
//! Note: despite its name, Mekanism's `LRU` is an unbounded recency-ordered set (used for Z-ordered
//! GUI windows in `GuiMekanism`), not a size-bounded eviction cache.

use std::collections::HashMap;
use std::hash::Hash;

#[derive(Clone, Debug)]
struct Node<T> {
    value: T,
    prev: Option<usize>,
    next: Option<usize>,
}

/// Safe, arena-backed doubly-linked recency list with O(1) lookup, `add`, `move_up`, and `remove`
/// (`mekanism.common.lib.collection.LRU`).
#[derive(Clone, Debug)]
pub struct Lru<T> {
    nodes: Vec<Option<Node<T>>>,
    free: Vec<usize>,
    lookup: HashMap<T, usize>,
    head: Option<usize>,
    tail: Option<usize>,
    len: usize,
}

impl<T: Eq + Hash + Clone> Default for Lru<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Eq + Hash + Clone> Lru<T> {
    pub fn new() -> Self {
        Self {
            nodes: Vec::new(),
            free: Vec::new(),
            lookup: HashMap::new(),
            head: None,
            tail: None,
            len: 0,
        }
    }

    /// Inserts `element` at the front (most-recent position). If `element` is already present,
    /// moves it to the front rather than creating a duplicate.
    pub fn add(&mut self, element: T) -> bool {
        if let Some(&idx) = self.lookup.get(&element) {
            self.unlink(idx);
            self.link_front(idx);
            return true;
        }
        let idx = if let Some(slot) = self.free.pop() {
            self.nodes[slot] = Some(Node {
                value: element.clone(),
                prev: None,
                next: None,
            });
            slot
        } else {
            let slot = self.nodes.len();
            self.nodes.push(Some(Node {
                value: element.clone(),
                prev: None,
                next: None,
            }));
            slot
        };
        self.lookup.insert(element, idx);
        self.link_front(idx);
        self.len += 1;
        true
    }

    /// Moves an existing element to the front (most-recent position) (`LRU#moveUp`).
    pub fn move_up(&mut self, element: &T) {
        let Some(&idx) = self.lookup.get(element) else {
            return;
        };
        if self.head == Some(idx) {
            return;
        }
        self.unlink(idx);
        self.link_front(idx);
    }

    /// Removes `element` if present (`LRU#remove`).
    pub fn remove(&mut self, element: &T) -> bool {
        let Some(idx) = self.lookup.remove(element) else {
            return false;
        };
        self.unlink(idx);
        self.nodes[idx] = None;
        self.free.push(idx);
        self.len -= 1;
        true
    }

    pub fn contains(&self, element: &T) -> bool {
        self.lookup.contains_key(element)
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns the most-recent (front) element, if any (`LRU#peek` / `LRU#head`).
    pub fn peek(&self) -> Option<&T> {
        self.head
            .and_then(|idx| self.nodes[idx].as_ref())
            .map(|n| &n.value)
    }

    pub fn clear(&mut self) {
        self.nodes.clear();
        self.free.clear();
        self.lookup.clear();
        self.head = None;
        self.tail = None;
        self.len = 0;
    }

    /// Iterates from most-recent (`head`) to least-recent (`tail`) (`LRU#iterator`).
    pub fn iter(&self) -> LruIter<'_, T> {
        LruIter {
            lru: self,
            cur: self.head,
            reverse: false,
        }
    }

    /// Iterates from least-recent (`tail`) to most-recent (`head`) (`LRU#descendingIterator`).
    pub fn descending_iter(&self) -> LruIter<'_, T> {
        LruIter {
            lru: self,
            cur: self.tail,
            reverse: true,
        }
    }

    /// Invokes `callback` for every element from least-recent to most-recent (`LRU#reverseIterate`).
    pub fn reverse_iterate(&self, mut callback: impl FnMut(&T)) {
        for item in self.descending_iter() {
            callback(item);
        }
    }

    fn link_front(&mut self, idx: usize) {
        let old_head = self.head;
        if let Some(node) = self.nodes[idx].as_mut() {
            node.prev = None;
            node.next = old_head;
        }
        if let Some(h) = old_head {
            if let Some(head_node) = self.nodes[h].as_mut() {
                head_node.prev = Some(idx);
            }
        } else {
            self.tail = Some(idx);
        }
        self.head = Some(idx);
    }

    fn unlink(&mut self, idx: usize) {
        let (prev, next) = match self.nodes[idx].as_ref() {
            Some(node) => (node.prev, node.next),
            None => return,
        };
        if let Some(p) = prev {
            if let Some(pn) = self.nodes[p].as_mut() {
                pn.next = next;
            }
        } else {
            self.head = next;
        }
        if let Some(n) = next {
            if let Some(nn) = self.nodes[n].as_mut() {
                nn.prev = prev;
            }
        } else {
            self.tail = prev;
        }
        if let Some(node) = self.nodes[idx].as_mut() {
            node.prev = None;
            node.next = None;
        }
    }
}

/// Forward or reverse iterator over [`Lru`] (`LRU.LRUIterator`).
pub struct LruIter<'a, T> {
    lru: &'a Lru<T>,
    cur: Option<usize>,
    reverse: bool,
}

impl<'a, T> Iterator for LruIter<'a, T> {
    type Item = &'a T;

    fn next(&mut self) -> Option<Self::Item> {
        let idx = self.cur?;
        let node = self.lru.nodes[idx].as_ref()?;
        self.cur = if self.reverse { node.prev } else { node.next };
        Some(&node.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_move_up_remove_and_directional_iteration() {
        let mut lru = Lru::new();
        assert_eq!(lru.peek(), None);

        lru.add("w1");
        lru.add("w2");
        lru.add("w3");
        // Head is most recently added.
        assert_eq!(lru.peek(), Some(&"w3"));
        assert_eq!(
            lru.iter().copied().collect::<Vec<_>>(),
            vec!["w3", "w2", "w1"]
        );
        assert_eq!(
            lru.descending_iter().copied().collect::<Vec<_>>(),
            vec!["w1", "w2", "w3"]
        );

        lru.move_up(&"w1");
        assert_eq!(lru.peek(), Some(&"w1"));
        assert_eq!(
            lru.iter().copied().collect::<Vec<_>>(),
            vec!["w1", "w3", "w2"]
        );

        let mut rev = Vec::new();
        lru.reverse_iterate(|&x| rev.push(x));
        assert_eq!(rev, vec!["w2", "w3", "w1"]);

        assert!(lru.remove(&"w3"));
        assert!(!lru.contains(&"w3"));
        assert_eq!(lru.len(), 2);
        assert_eq!(lru.iter().copied().collect::<Vec<_>>(), vec!["w1", "w2"]);

        // Re-adding reuses freed slots cleanly.
        lru.add("w4");
        assert_eq!(
            lru.iter().copied().collect::<Vec<_>>(),
            vec!["w4", "w1", "w2"]
        );
    }
}
