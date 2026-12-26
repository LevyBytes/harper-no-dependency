use std::borrow::Borrow;
use std::fmt;
use std::hash::{BuildHasher, Hash};
use std::ops::Index;
use std::vec;

use hashbrown::{DefaultHashBuilder, HashTable};

/// A hash map that keeps its entries in the order they were inserted, so that each can also be found
/// by its index. Entries cannot be removed.
#[derive(Clone)]
pub struct IndexMap<K, V> {
    entries: Vec<(K, V)>,
    /// The index of every entry, found by the hash of its key.
    indices: HashTable<usize>,
    hasher: DefaultHashBuilder,
}

impl<K, V> IndexMap<K, V> {
    pub fn new() -> Self {
        Self::with_capacity(0)
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            entries: Vec::with_capacity(capacity),
            indices: HashTable::with_capacity(capacity),
            hasher: DefaultHashBuilder::default(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entry that was inserted after `index` others.
    pub fn get_index(&self, index: usize) -> Option<(&K, &V)> {
        self.entries.get(index).map(|(key, value)| (key, value))
    }

    /// The values, in the order they were inserted.
    pub fn values(&self) -> impl ExactSizeIterator<Item = &V> {
        self.entries.iter().map(|(_, value)| value)
    }

    /// The values, in the order they were inserted.
    pub fn into_values(self) -> IntoValues<K, V> {
        IntoValues(self.entries.into_iter())
    }
}

impl<K: Hash + Eq, V> IndexMap<K, V> {
    /// Make room for at least `additional` more entries.
    pub fn reserve(&mut self, additional: usize) {
        let Self {
            entries,
            indices,
            hasher,
        } = self;

        entries.reserve(additional);
        indices.reserve(additional, |&index| hasher.hash_one(&entries[index].0));
    }

    pub fn get_index_of<Q: Hash + Eq + ?Sized>(&self, key: &Q) -> Option<usize>
    where
        K: Borrow<Q>,
    {
        self.indices
            .find(self.hasher.hash_one(key), |&index| {
                self.entries[index].0.borrow() == key
            })
            .copied()
    }

    pub fn get<Q: Hash + Eq + ?Sized>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        self.get_index_of(key).map(|index| &self.entries[index].1)
    }

    pub fn get_mut<Q: Hash + Eq + ?Sized>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
    {
        self.get_index_of(key)
            .map(|index| &mut self.entries[index].1)
    }

    /// Insert an entry and return its index. If the key is already there, its entry keeps its index
    /// and gets the new value, and the old value is returned as well.
    pub fn insert_full(&mut self, key: K, value: V) -> (usize, Option<V>) {
        if let Some(index) = self.get_index_of(&key) {
            let old = std::mem::replace(&mut self.entries[index].1, value);
            return (index, Some(old));
        }

        let Self {
            entries,
            indices,
            hasher,
        } = self;
        let index = entries.len();

        indices.insert_unique(hasher.hash_one(&key), index, |&index| {
            hasher.hash_one(&entries[index].0)
        });
        entries.push((key, value));

        (index, None)
    }
}

impl<K, V> Default for IndexMap<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: fmt::Debug, V: fmt::Debug> fmt::Debug for IndexMap<K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map()
            .entries(self.entries.iter().map(|(key, value)| (key, value)))
            .finish()
    }
}

/// Two maps with the same entries are equal, whatever their order.
impl<K: Hash + Eq, V: PartialEq> PartialEq for IndexMap<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len()
            && self
                .entries
                .iter()
                .all(|(key, value)| other.get(key) == Some(value))
    }
}

impl<K: Hash + Eq, V: Eq> Eq for IndexMap<K, V> {}

impl<K, V> Index<usize> for IndexMap<K, V> {
    type Output = V;

    fn index(&self, index: usize) -> &V {
        &self.entries[index].1
    }
}

/// The values of an [`IndexMap`], in the order they were inserted.
pub struct IntoValues<K, V>(vec::IntoIter<(K, V)>);

impl<K, V> Iterator for IntoValues<K, V> {
    type Item = V;

    fn next(&mut self) -> Option<V> {
        self.0.next().map(|(_, value)| value)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
    }
}

impl<K, V> ExactSizeIterator for IntoValues<K, V> {}

#[cfg(test)]
mod tests {
    use super::IndexMap;

    fn words(text: &str) -> IndexMap<String, usize> {
        let mut map = IndexMap::new();
        for (i, word) in text.split(' ').enumerate() {
            map.insert_full(word.to_owned(), i);
        }
        map
    }

    #[test]
    fn keeps_the_order_of_insertion() {
        let mut map = IndexMap::new();
        assert!(map.is_empty());
        assert_eq!(map.insert_full("b".to_owned(), 1), (0, None));
        assert_eq!(map.insert_full("a".to_owned(), 2), (1, None));
        // The key keeps its place.
        assert_eq!(map.insert_full("b".to_owned(), 3), (0, Some(1)));

        assert_eq!(map.len(), 2);
        assert_eq!(map.get("b"), Some(&3));
        assert_eq!(map.get("c"), None);
        assert_eq!(map.get_index_of("a"), Some(1));
        assert_eq!(map.get_index(0), Some((&"b".to_owned(), &3)));
        assert_eq!(map.get_index(2), None);
        assert_eq!(map[1], 2);

        *map.get_mut("a").unwrap() += 5;
        assert_eq!(format!("{map:?}"), r#"{"b": 3, "a": 7}"#);
        assert_eq!(map.values().collect::<Vec<_>>(), [&3, &7]);
        assert_eq!(map.into_values().collect::<Vec<_>>(), [3, 7]);
    }

    #[test]
    fn finds_every_entry_of_a_large_map() {
        const COUNT: usize = 20_000;
        let key = |i: usize| (i * 7919) as u64;

        for (capacity, reserve) in [(0, 0), (COUNT, 0), (0, COUNT)] {
            let mut map = IndexMap::with_capacity(capacity);
            map.reserve(reserve);
            for i in 0..COUNT {
                assert_eq!(map.insert_full(key(i), i), (i, None));
            }

            let copy = map.clone();
            for i in 0..COUNT {
                assert_eq!(copy.get(&key(i)), Some(&i));
                assert_eq!(copy.get(&(key(i) + 1)), None);
            }
            assert_eq!(copy, map);
        }
    }

    #[test]
    fn equality_ignores_the_order() {
        let map = words("a b c");
        let mut reversed = IndexMap::new();
        for (key, value) in [("c", 2), ("b", 1), ("a", 0)] {
            reversed.insert_full(key.to_owned(), value);
        }

        assert_eq!(map, reversed);
        assert_ne!(map, words("a c b"));
        assert_ne!(map, words("a b"));
        assert_ne!(map, words("a b c d"));
        assert_ne!(map, words("a b d"));
    }
}
