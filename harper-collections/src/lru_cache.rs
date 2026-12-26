use std::borrow::Borrow;
use std::fmt;
use std::hash::{BuildHasher, Hash};
use std::num::NonZeroUsize;

use hashbrown::{DefaultHashBuilder, HashTable};

/// Stands for no entry in the links between entries.
const NONE: usize = usize::MAX;

/// A map with a fixed number of places. When they are all taken, a new entry takes the place of the
/// one that was not used for the longest time.
#[derive(Clone)]
pub struct LruCache<K, V> {
    capacity: NonZeroUsize,
    entries: Vec<Entry<K, V>>,
    /// The index of every entry, found by the hash of its key.
    indices: HashTable<usize>,
    hasher: DefaultHashBuilder,
    /// The index of the entry that was used last.
    newest: usize,
    /// The index of the entry that is replaced next.
    oldest: usize,
}

/// An entry, linked to those that were used just after it and just before it.
#[derive(Clone)]
struct Entry<K, V> {
    key: K,
    value: V,
    newer: usize,
    older: usize,
}

impl<K: Hash + Eq, V> LruCache<K, V> {
    pub fn new(capacity: NonZeroUsize) -> Self {
        Self {
            capacity,
            entries: Vec::new(),
            indices: HashTable::new(),
            hasher: DefaultHashBuilder::default(),
            newest: NONE,
            oldest: NONE,
        }
    }

    /// Get a value and mark its entry as used.
    pub fn get<Q: Hash + Eq + ?Sized>(&mut self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        let index = self.index_of(key)?;
        self.unlink(index);
        self.link_as_newest(index);

        Some(&self.entries[index].value)
    }

    /// Get a value without marking its entry as used.
    pub fn peek<Q: Hash + Eq + ?Sized>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        self.index_of(key).map(|index| &self.entries[index].value)
    }

    /// Insert an entry, or give the entry of this key a new value, and mark it as used.
    pub fn put(&mut self, key: K, value: V) {
        if let Some(index) = self.index_of(&key) {
            self.entries[index].value = value;
            self.unlink(index);
            self.link_as_newest(index);
            return;
        }

        let hash = self.hasher.hash_one(&key);
        let entry = Entry {
            key,
            value,
            newer: NONE,
            older: NONE,
        };

        let index = if self.entries.len() < self.capacity.get() {
            self.entries.push(entry);
            self.entries.len() - 1
        } else {
            let index = self.oldest;
            let old_hash = self.hasher.hash_one(&self.entries[index].key);
            if let Ok(place) = self.indices.find_entry(old_hash, |&i| i == index) {
                place.remove();
            }
            self.unlink(index);
            self.entries[index] = entry;
            index
        };

        let Self {
            entries,
            indices,
            hasher,
            ..
        } = self;
        indices.insert_unique(hash, index, |&i| hasher.hash_one(&entries[i].key));
        self.link_as_newest(index);
    }

    fn index_of<Q: Hash + Eq + ?Sized>(&self, key: &Q) -> Option<usize>
    where
        K: Borrow<Q>,
    {
        self.indices
            .find(self.hasher.hash_one(key), |&index| {
                self.entries[index].key.borrow() == key
            })
            .copied()
    }

    /// Link the neighbors of an entry to each other.
    fn unlink(&mut self, index: usize) {
        let Entry { newer, older, .. } = self.entries[index];

        match self.entries.get_mut(newer) {
            Some(entry) => entry.older = older,
            None => self.newest = older,
        }
        match self.entries.get_mut(older) {
            Some(entry) => entry.newer = newer,
            None => self.oldest = newer,
        }
    }

    /// Link an entry that has no neighbors before the newest one.
    fn link_as_newest(&mut self, index: usize) {
        let older = self.newest;
        self.entries[index].newer = NONE;
        self.entries[index].older = older;

        match self.entries.get_mut(older) {
            Some(entry) => entry.newer = index,
            None => self.oldest = index,
        }
        self.newest = index;
    }
}

impl<K, V> fmt::Debug for LruCache<K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LruCache")
            .field("capacity", &self.capacity)
            .field("len", &self.entries.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use super::LruCache;

    fn cache<V>(capacity: usize) -> LruCache<String, V> {
        LruCache::new(NonZeroUsize::new(capacity).unwrap())
    }

    #[test]
    fn replaces_the_entry_unused_for_longest() {
        let mut cache = cache(2);
        assert_eq!(cache.get("a"), None);
        cache.put("a".to_owned(), 1);
        cache.put("b".to_owned(), 2);
        assert_eq!(cache.get("a"), Some(&1));

        // "b" is the oldest, since "a" was used after it.
        cache.put("c".to_owned(), 3);
        assert_eq!(cache.get("b"), None);
        assert_eq!(cache.get("a"), Some(&1));

        // A look does not count as a use, and a new value does.
        assert_eq!(cache.peek("c"), Some(&3));
        cache.put("d".to_owned(), 4);
        assert_eq!(cache.peek("c"), None);
        cache.put("a".to_owned(), 5);
        cache.put("e".to_owned(), 6);
        assert_eq!(cache.peek("d"), None);
        assert_eq!(cache.peek("a"), Some(&5));
        assert_eq!(cache.peek("e"), Some(&6));
    }

    #[test]
    fn one_place() {
        let mut cache = cache(1);
        for (i, key) in ["a", "a", "b", "a"].into_iter().enumerate() {
            cache.put(key.to_owned(), i);
            assert_eq!(cache.get(key), Some(&i));
        }
        assert_eq!(cache.get("b"), None);
        assert_eq!(format!("{cache:?}"), "LruCache { capacity: 1, len: 1 }");
    }

    /// Do many operations here and on a list that is kept in the order of use.
    #[test]
    fn does_the_same_as_a_list() {
        let mut state = 1_u64;
        let mut random = |below: u64| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            (state >> 33) % below
        };

        for capacity in [1, 2, 3, 10, 64] {
            let mut cache = LruCache::new(NonZeroUsize::new(capacity).unwrap());
            let mut list: Vec<(u64, u64)> = Vec::new();

            for value in 0..20_000 {
                let key = random(capacity as u64 * 2);
                let place = list.iter().position(|(listed, _)| *listed == key);

                match random(3) {
                    0 => {
                        assert_eq!(cache.peek(&key), place.map(|place| &list[place].1));
                    }
                    1 => {
                        if let Some(place) = place {
                            let used = list.remove(place);
                            list.push(used);
                        }
                        assert_eq!(cache.get(&key), place.map(|_| &list[list.len() - 1].1));
                    }
                    _ => {
                        if let Some(place) = place {
                            list.remove(place);
                        } else if list.len() == capacity {
                            list.remove(0);
                        }
                        list.push((key, value));
                        cache.put(key, value);
                    }
                }
            }

            assert!(cache.entries.len() <= capacity);
            for (key, value) in &list {
                assert_eq!(cache.peek(key), Some(value));
            }
        }
    }
}
