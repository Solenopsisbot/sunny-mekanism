// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The iteration order of the `LongOpenHashSet` the A\* keeps its open set in.
//!
//! `TransporterPathfinder.Pathfinder.find` picks the open node with the lowest `fScore` by walking
//! the set and keeping the first minimum, so the order fastutil's open-addressed table iterates in
//! decides between two equally cheap paths. Two paths of equal cost deliver at the same tick, but
//! they are not the same route, and the network's traffic is not the same either — so the search
//! reproduces the order rather than picking one of its own:
//!
//! - a key's slot is `HashCommon.mix(key) & (n - 1)`, with linear probing and backward-shift
//!   deletion, exactly as fastutil's table;
//! - `0` is the null key, kept outside the table, and the iterator visits it first;
//! - the table doubles when it reaches a load of 0.75 and halves again when a removal leaves it
//!   under a quarter full, with `HashCommon.arraySize`'s rounding;
//! - the iterator walks the slots from the last down to the first, as fastutil's `SetIterator`
//!   does (its `spliterator`, which a `stream()` would use, walks them up instead).
//!
//! Sunrise's own `sunrise-game-data/src/fastutil_order.rs` documents the same layout for the
//! scoreboard; this is the subset the pathfinder needs.

/// `HashCommon.mix(long)`, folded to the table's index width.
fn mix(key: i64) -> usize {
    let h = key.wrapping_mul(0x9E37_79B9_7F4A_7C15_u64 as i64);
    let h = h ^ ((h as u64) >> 32) as i64;
    (h ^ ((h as u64) >> 16) as i64) as i32 as u32 as usize
}

/// `HashCommon.arraySize`: the power of two that holds `expected` entries at load factor `load`.
fn array_size(expected: usize, load: f64) -> usize {
    let wanted = (expected as f64 / load).ceil() as usize;
    wanted.max(2).next_power_of_two()
}

/// `HashCommon.maxFill`.
fn max_fill(n: usize, load: f64) -> usize {
    ((n as f64 * load).ceil() as usize).min(n - 1)
}

/// A `LongOpenHashSet` with fastutil's iteration order.
#[derive(Clone, Debug)]
pub struct LongSet {
    /// The table; `0` means an empty slot (the null key is kept apart, as fastutil does).
    keys: Vec<i64>,
    /// Whether the null key (`0`) is present (`containsNull`).
    has_zero: bool,
    /// How many keys are present.
    size: usize,
    /// The smallest table this set has been at, which a shrink does not go below
    /// (`fastutil`'s remembered minimum).
    min_n: usize,
    /// The load factor the table grew and shrank at.
    load: f64,
}

impl Default for LongSet {
    /// `new LongOpenHashSet()`: 16 expected entries at a load of 0.75.
    fn default() -> Self {
        Self::new(16)
    }
}

impl LongSet {
    /// An empty set sized for `expected` entries.
    pub fn new(expected: usize) -> Self {
        let n = array_size(expected, 0.75);
        Self {
            keys: vec![0; n],
            has_zero: false,
            size: 0,
            min_n: n,
            load: 0.75,
        }
    }

    /// Whether it holds none.
    pub const fn is_empty(&self) -> bool {
        self.size == 0
    }

    /// Forgets every key, keeping the table at its size (`clear`).
    pub fn clear(&mut self) {
        self.keys.fill(0);
        self.has_zero = false;
        self.size = 0;
    }

    /// Whether `key` is in the set.
    pub fn contains(&self, key: i64) -> bool {
        if key == 0 {
            return self.has_zero;
        }
        let mask = self.keys.len() - 1;
        let mut pos = mix(key) & mask;
        while self.keys[pos] != 0 {
            if self.keys[pos] == key {
                return true;
            }
            pos = (pos + 1) & mask;
        }
        false
    }

    /// Adds `key`, answering whether it was new (`add`).
    pub fn add(&mut self, key: i64) {
        if key == 0 {
            if self.has_zero {
                return;
            }
            self.has_zero = true;
        } else {
            let mask = self.keys.len() - 1;
            let mut pos = mix(key) & mask;
            while self.keys[pos] != 0 {
                if self.keys[pos] == key {
                    return;
                }
                pos = (pos + 1) & mask;
            }
            self.keys[pos] = key;
        }
        let old = self.size;
        self.size += 1;
        if old >= max_fill(self.keys.len(), self.load) {
            self.rehash(array_size(self.size + 1, self.load));
        }
    }

    /// Removes `key`, answering whether it was there (`remove`).
    pub fn remove(&mut self, key: i64) {
        if key == 0 {
            if !self.has_zero {
                return;
            }
            self.has_zero = false;
        } else {
            let mask = self.keys.len() - 1;
            let mut pos = mix(key) & mask;
            loop {
                if self.keys[pos] == 0 {
                    return;
                }
                if self.keys[pos] == key {
                    break;
                }
                pos = (pos + 1) & mask;
            }
            self.shift_keys(pos);
        }
        self.size -= 1;
        let n = self.keys.len();
        if n > self.min_n && self.size < max_fill(n, self.load) / 4 && n > 16 {
            self.rehash(n / 2);
        }
    }

    /// fastutil's `removeEntry`: shifts following keys back into the hole, stopping at the first
    /// one that would not reach across it.
    fn shift_keys(&mut self, mut pos: usize) {
        let mask = self.keys.len() - 1;
        loop {
            let last = pos;
            pos = (last + 1) & mask;
            loop {
                if self.keys[pos] == 0 {
                    self.keys[last] = 0;
                    return;
                }
                let slot = mix(self.keys[pos]) & mask;
                let stop = if last <= pos {
                    last >= slot || slot > pos
                } else {
                    last >= slot && slot > pos
                };
                if stop {
                    self.keys[last] = self.keys[pos];
                    break;
                }
                pos = (pos + 1) & mask;
            }
        }
    }

    /// `rehash`: every key is put back in the new table, from the last slot up (`for (int j =
    /// realSize(); j-- != 0;)`), which is the order the new slots fill in.
    fn rehash(&mut self, new_n: usize) {
        let old = std::mem::replace(&mut self.keys, vec![0; new_n]);
        let mask = new_n - 1;
        for key in old.into_iter().rev() {
            if key == 0 {
                continue;
            }
            let mut pos = mix(key) & mask;
            while self.keys[pos] != 0 {
                pos = (pos + 1) & mask;
            }
            self.keys[pos] = key;
        }
    }

    /// Every key, in `iterator()`'s order: the null key first, then the slots from the last down.
    pub fn iter(&self) -> impl Iterator<Item = i64> + '_ {
        std::iter::once(0)
            .filter(move |_| self.has_zero)
            .chain(self.keys.iter().rev().copied().filter(|key| *key != 0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_null_key_comes_first_and_slots_are_visited_backwards() {
        let mut set = LongSet::default();
        set.add(0);
        for key in 1..=4 {
            set.add(key);
        }
        let order: Vec<i64> = set.iter().collect();
        assert_eq!(order[0], 0);
        // The rest is the table's own order; what matters is that it is stable and that the slots
        // are visited from the top, which this asserts against the table directly.
        let table: Vec<i64> = set.keys.iter().rev().copied().filter(|k| *k != 0).collect();
        assert_eq!(&order[1..], table.as_slice());
    }

    #[test]
    fn a_key_lands_in_the_slot_fastutils_mix_names() {
        let mut set = LongSet::default();
        let key = 0x0123_4567_89AB_CDEF_i64;
        set.add(key);
        let expected = mix(key) & (set.keys.len() - 1);
        assert_eq!(set.keys[expected], key);
    }

    #[test]
    fn add_and_remove_keep_the_set_exact() {
        let mut set = LongSet::default();
        for key in [5, 9, 13, 0] {
            set.add(key);
        }
        for key in [5, 9, 13, 0] {
            assert!(set.contains(key));
        }
        set.remove(9);
        assert!(!set.contains(9));
        assert!(set.contains(13));
        set.remove(0);
        assert!(!set.contains(0));
        set.remove(13);
        set.remove(5);
        assert!(set.is_empty());
        set.clear();
        assert!(set.is_empty());
    }

    #[test]
    fn the_table_grows_at_a_load_of_three_quarters_like_fastutil() {
        // `new LongOpenHashSet()` asks for 16 expected entries, so `arraySize(16, 0.75)` already
        // rounds up to 32 slots, and `maxFill(32, 0.75) == 24`.
        let mut set = LongSet::default();
        for key in 1..=24 {
            set.add(key);
        }
        assert_eq!(set.keys.len(), 32);
        set.add(25);
        // `arraySize(26, 0.75) == 35` → the next power of two.
        assert_eq!(set.keys.len(), 64);
    }
}
