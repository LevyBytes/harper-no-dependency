/// Finds the place of an entry in a list by the hash of its key.
///
/// The slots are a power of two in number, and at most three quarters of them are taken. An index is
/// in the first free slot from the one that its hash names.
#[derive(Clone, Default)]
pub(crate) struct IndexTable {
    slots: Vec<Slot>,
    taken: usize,
}

#[derive(Clone, Copy)]
struct Slot {
    hash: u64,
    index: usize,
}

const FREE: Slot = Slot {
    hash: 0,
    index: usize::MAX,
};

impl Slot {
    fn is_free(self) -> bool {
        self.index == FREE.index
    }
}

impl IndexTable {
    pub fn with_capacity(capacity: usize) -> Self {
        let mut table = Self::default();
        table.reserve(capacity);
        table
    }

    /// Make room for at least `additional` more indices.
    pub fn reserve(&mut self, additional: usize) {
        let wanted = self.taken + additional;
        if wanted * 4 <= self.slots.len() * 3 {
            return;
        }

        let size = (wanted * 4).div_ceil(3).next_power_of_two().max(8);
        let old = std::mem::replace(&mut self.slots, vec![FREE; size]);
        for slot in old.into_iter().filter(|slot| !slot.is_free()) {
            let place = self.free_slot(slot.hash);
            self.slots[place] = slot;
        }
    }

    /// The index with this hash that `is_wanted` takes.
    pub fn find(&self, hash: u64, mut is_wanted: impl FnMut(usize) -> bool) -> Option<usize> {
        if self.slots.is_empty() {
            return None;
        }

        let mut place = self.first_slot(hash);
        loop {
            let slot = self.slots[place];
            if slot.is_free() {
                return None;
            }
            if slot.hash == hash && is_wanted(slot.index) {
                return Some(slot.index);
            }
            place = self.next_slot(place);
        }
    }

    /// Add an index that is not in the table yet.
    pub fn insert(&mut self, hash: u64, index: usize) {
        self.reserve(1);
        let place = self.free_slot(hash);
        self.slots[place] = Slot { hash, index };
        self.taken += 1;
    }

    /// Take an index out, if it is there.
    pub fn remove(&mut self, hash: u64, index: usize) {
        if self.slots.is_empty() {
            return;
        }

        let mut hole = self.first_slot(hash);
        while self.slots[hole].index != index {
            if self.slots[hole].is_free() {
                return;
            }
            hole = self.next_slot(hole);
        }
        self.taken -= 1;

        // A search goes on from the first slot of a hash until it meets a free one. So every later
        // slot whose search would meet the hole moves into it, and leaves a hole in turn.
        let mut place = hole;
        loop {
            place = self.next_slot(place);
            let slot = self.slots[place];
            if slot.is_free() {
                break;
            }
            let first = self.first_slot(slot.hash);
            if self.distance(first, place) >= self.distance(hole, place) {
                self.slots[hole] = slot;
                hole = place;
            }
        }
        self.slots[hole] = FREE;
    }

    fn first_slot(&self, hash: u64) -> usize {
        hash as usize & (self.slots.len() - 1)
    }

    fn next_slot(&self, place: usize) -> usize {
        (place + 1) & (self.slots.len() - 1)
    }

    /// The number of steps from one slot to another.
    fn distance(&self, from: usize, to: usize) -> usize {
        to.wrapping_sub(from) & (self.slots.len() - 1)
    }

    fn free_slot(&self, hash: u64) -> usize {
        let mut place = self.first_slot(hash);
        while !self.slots[place].is_free() {
            place = self.next_slot(place);
        }
        place
    }
}

#[cfg(test)]
mod tests {
    use super::IndexTable;

    /// Do many operations here and on a list, with hashes that often land in the same slots.
    #[test]
    fn does_the_same_as_a_list() {
        let mut state = 1u64;
        let mut random = |below: u64| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            (state >> 33) % below
        };

        for spread in [1, 3, 8, 1000] {
            let mut table = IndexTable::with_capacity(5);
            let mut list: Vec<(u64, usize)> = Vec::new();

            for index in 0..4000 {
                if random(5) < 2 && !list.is_empty() {
                    let (hash, index) = list.swap_remove(random(list.len() as u64) as usize);
                    table.remove(hash, index);
                    assert_eq!(table.find(hash, |found| found == index), None);
                    // It is not there any more, so nothing changes.
                    table.remove(hash, index);
                } else if list.len() < 100 {
                    // Some hashes name the last slots, from which a search goes on at the start.
                    let hash = random(spread).wrapping_sub(2);
                    table.insert(hash, index);
                    list.push((hash, index));
                }

                assert_eq!(table.taken, list.len());
                for &(hash, index) in &list {
                    assert_eq!(table.find(hash, |found| found == index), Some(index));
                }
            }
        }
    }

    #[test]
    fn an_empty_table_has_nothing() {
        let mut table = IndexTable::default();
        assert_eq!(table.find(7, |_| true), None);
        table.remove(7, 0);
        table.insert(7, 0);
        assert_eq!(table.find(7, |_| true), Some(0));
        assert_eq!(table.find(7, |_| false), None);
        assert_eq!(table.find(8, |_| true), None);
    }
}
