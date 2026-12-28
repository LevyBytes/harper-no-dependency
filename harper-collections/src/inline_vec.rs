use std::borrow::Borrow;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::{Deref, DerefMut};

use harper_json::{Deserialize, Reader, Serialize, Writer};

/// A list that holds up to `N` items in itself, and only a longer one in memory of its own.
#[derive(Clone)]
pub struct InlineVec<T, const N: usize>(Items<T, N>);

#[derive(Clone)]
enum Items<T, const N: usize> {
    /// The first `len` items count.
    Inline {
        len: u8,
        items: [T; N],
    },
    Heap(Vec<T>),
}

impl<T: Copy + Default, const N: usize> InlineVec<T, N> {
    const FITS_THE_LENGTH: () = assert!(N <= u8::MAX as usize);

    pub fn new() -> Self {
        let () = Self::FITS_THE_LENGTH;

        Self(Items::Inline {
            len: 0,
            items: [T::default(); N],
        })
    }

    /// Make a list with room for this many items.
    pub fn with_capacity(capacity: usize) -> Self {
        if capacity <= N {
            Self::new()
        } else {
            Self(Items::Heap(Vec::with_capacity(capacity)))
        }
    }

    pub fn push(&mut self, item: T) {
        match &mut self.0 {
            Items::Inline { len, items } => match items.get_mut(usize::from(*len)) {
                Some(place) => {
                    *place = item;
                    *len += 1;
                }
                None => self.move_out(1).push(item),
            },
            Items::Heap(vec) => vec.push(item),
        }
    }

    pub fn extend_from_slice(&mut self, more: &[T]) {
        match &mut self.0 {
            Items::Inline { len, items } => {
                let start = usize::from(*len);
                match items.get_mut(start..start + more.len()) {
                    Some(places) => {
                        places.copy_from_slice(more);
                        *len += more.len() as u8;
                    }
                    None => self.move_out(more.len()).extend_from_slice(more),
                }
            }
            Items::Heap(vec) => vec.extend_from_slice(more),
        }
    }

    pub fn as_slice(&self) -> &[T] {
        self
    }

    /// Take an item out. Those after it move up.
    ///
    /// # Panics
    ///
    /// Panics if there is no item at the index.
    pub fn remove(&mut self, index: usize) -> T {
        let item = self[index];
        self.copy_within(index + 1.., index);
        self.truncate(self.len() - 1);
        item
    }

    pub fn pop(&mut self) -> Option<T> {
        let last = *self.last()?;
        self.truncate(self.len() - 1);
        Some(last)
    }

    /// Keep only the first `length` items. A shorter list stays as it is.
    pub fn truncate(&mut self, length: usize) {
        match &mut self.0 {
            Items::Inline { len, .. } => *len = usize::from(*len).min(length) as u8,
            Items::Heap(vec) => vec.truncate(length),
        }
    }

    pub fn clear(&mut self) {
        self.truncate(0);
    }

    /// Remove all but the first of equal items next to each other.
    pub fn dedup(&mut self)
    where
        T: PartialEq,
    {
        let mut kept = 0;
        for i in 0..self.len() {
            if kept == 0 || self[i] != self[kept - 1] {
                self[kept] = self[i];
                kept += 1;
            }
        }
        self.truncate(kept);
    }

    pub fn into_vec(self) -> Vec<T> {
        match self.0 {
            Items::Inline { .. } => self.to_vec(),
            Items::Heap(vec) => vec,
        }
    }

    /// Move the items to memory of their own, with room for more.
    fn move_out(&mut self, additional: usize) -> &mut Vec<T> {
        // At least twice the room, so that a list that goes on growing is not moved every time.
        let mut vec = Vec::with_capacity((self.len() + additional).max(N * 2));
        vec.extend_from_slice(self);
        self.0 = Items::Heap(vec);

        match &mut self.0 {
            Items::Heap(vec) => vec,
            Items::Inline { .. } => unreachable!("the items were just moved"),
        }
    }
}

impl<T, const N: usize> Deref for InlineVec<T, N> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        match &self.0 {
            Items::Inline { len, items } => &items[..usize::from(*len)],
            Items::Heap(vec) => vec,
        }
    }
}

impl<T, const N: usize> DerefMut for InlineVec<T, N> {
    fn deref_mut(&mut self) -> &mut [T] {
        match &mut self.0 {
            Items::Inline { len, items } => &mut items[..usize::from(*len)],
            Items::Heap(vec) => vec,
        }
    }
}

impl<T: Copy + Default, const N: usize> Default for InlineVec<T, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: fmt::Debug, const N: usize> fmt::Debug for InlineVec<T, N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}

impl<T, const N: usize> AsRef<[T]> for InlineVec<T, N> {
    fn as_ref(&self) -> &[T] {
        self
    }
}

impl<T, const N: usize> Borrow<[T]> for InlineVec<T, N> {
    fn borrow(&self) -> &[T] {
        self
    }
}

impl<T: Hash, const N: usize> Hash for InlineVec<T, N> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (**self).hash(state);
    }
}

impl<T: PartialEq, const N: usize> PartialEq for InlineVec<T, N> {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl<T: Eq, const N: usize> Eq for InlineVec<T, N> {}

impl<T: PartialOrd, const N: usize> PartialOrd for InlineVec<T, N> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        (**self).partial_cmp(&**other)
    }
}

impl<T: Ord, const N: usize> Ord for InlineVec<T, N> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (**self).cmp(&**other)
    }
}

impl<T: Copy + Default, const N: usize> From<&[T]> for InlineVec<T, N> {
    fn from(items: &[T]) -> Self {
        let mut list = Self::with_capacity(items.len());
        list.extend_from_slice(items);
        list
    }
}

impl<T: Copy + Default, const N: usize> From<Vec<T>> for InlineVec<T, N> {
    fn from(items: Vec<T>) -> Self {
        Self(Items::Heap(items))
    }
}

impl<T: Copy + Default, const N: usize> Extend<T> for InlineVec<T, N> {
    fn extend<I: IntoIterator<Item = T>>(&mut self, items: I) {
        let items = items.into_iter();
        let (at_least, _) = items.size_hint();

        if let Items::Inline { len, .. } = &self.0
            && usize::from(*len) + at_least > N
        {
            self.move_out(at_least);
        }
        for item in items {
            self.push(item);
        }
    }
}

impl<T: Copy + Default, const N: usize> FromIterator<T> for InlineVec<T, N> {
    fn from_iter<I: IntoIterator<Item = T>>(items: I) -> Self {
        let mut list = Self::new();
        list.extend(items);
        list
    }
}

impl<'a, T, const N: usize> IntoIterator for &'a InlineVec<T, N> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<T: Copy, const N: usize> IntoIterator for InlineVec<T, N> {
    type Item = T;
    type IntoIter = IntoIter<T, N>;

    fn into_iter(self) -> Self::IntoIter {
        IntoIter {
            left: 0..self.len(),
            list: self,
        }
    }
}

/// The items of an [`InlineVec`].
#[derive(Clone)]
pub struct IntoIter<T, const N: usize> {
    list: InlineVec<T, N>,
    left: std::ops::Range<usize>,
}

impl<T: Copy, const N: usize> Iterator for IntoIter<T, N> {
    type Item = T;

    fn next(&mut self) -> Option<T> {
        self.left.next().map(|i| self.list[i])
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.left.size_hint()
    }
}

impl<T: Copy, const N: usize> DoubleEndedIterator for IntoIter<T, N> {
    fn next_back(&mut self) -> Option<T> {
        self.left.next_back().map(|i| self.list[i])
    }
}

impl<T: Copy, const N: usize> ExactSizeIterator for IntoIter<T, N> {}

impl<T: Serialize, const N: usize> Serialize for InlineVec<T, N> {
    fn serialize(&self, writer: &mut Writer) {
        (**self).serialize(writer);
    }
}

impl<'de, T: Copy + Default + Deserialize<'de>, const N: usize> Deserialize<'de>
    for InlineVec<T, N>
{
    fn deserialize(reader: &mut Reader<'de>) -> harper_json::Result<Self> {
        Vec::<T>::deserialize(reader).map(|items| Self::from(items.as_slice()))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{InlineVec, Items};

    type Text = InlineVec<char, 4>;

    fn text(text: &str) -> Text {
        text.chars().collect()
    }

    fn is_inline(list: &Text) -> bool {
        matches!(list.0, Items::Inline { .. })
    }

    #[test]
    fn moves_out_when_it_is_full() {
        let mut list = Text::new();
        for (i, c) in "abcdef".chars().enumerate() {
            assert_eq!(list.len(), i);
            list.push(c);
            assert_eq!(is_inline(&list), i < 4);
        }
        assert_eq!(list, text("abcdef"));

        let mut list = text("ab");
        list.extend_from_slice(&['c', 'd']);
        assert!(is_inline(&list));
        list.extend_from_slice(&[]);
        assert!(is_inline(&list));
        list.extend_from_slice(&['e']);
        assert!(!is_inline(&list));
        list.extend_from_slice(&['f']);
        assert_eq!(list, text("abcdef"));

        assert!(is_inline(&Text::with_capacity(4)));
        assert!(!is_inline(&Text::with_capacity(5)));
        assert!(is_inline(&Text::from(['a'; 4].as_slice())));
        assert!(!is_inline(&Text::from(['a'; 5].as_slice())));
    }

    /// Do the same to a list and to a vector.
    #[test]
    fn does_the_same_as_a_vector() {
        let mut state = 1u64;
        let mut random = |below: u64| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            (state >> 33) % below
        };

        for _ in 0..2000 {
            let (mut list, mut vec) = (Text::new(), Vec::new());

            for _ in 0..12 {
                let c = char::from(b'a' + random(3) as u8);
                match random(9) {
                    0..3 => {
                        list.push(c);
                        vec.push(c);
                    }
                    3 => {
                        let more = vec![c; random(4) as usize];
                        list.extend_from_slice(&more);
                        vec.extend_from_slice(&more);
                    }
                    4 => {
                        let more = random(4) as usize;
                        list.extend(std::iter::repeat_n(c, more));
                        vec.extend(std::iter::repeat_n(c, more));
                    }
                    5 => assert_eq!(list.pop(), vec.pop()),
                    6 => {
                        let length = random(7) as usize;
                        list.truncate(length);
                        vec.truncate(length);
                    }
                    7 if !vec.is_empty() => {
                        let index = random(vec.len() as u64) as usize;
                        assert_eq!(list.remove(index), vec.remove(index));
                    }
                    _ => {
                        list.sort();
                        list.dedup();
                        vec.sort();
                        vec.dedup();
                    }
                }

                assert_eq!(*list, *vec);
                assert_eq!(list.clone().into_vec(), vec);
                assert_eq!(format!("{list:?}"), format!("{vec:?}"));
                assert!(list.clone().into_iter().eq(vec.iter().copied()));
                assert!(list.clone().into_iter().rev().eq(vec.iter().rev().copied()));
                assert_eq!(list.clone().into_iter().len(), vec.len());
            }
        }
    }

    #[test]
    fn compares_and_hashes_like_a_slice() {
        let mut moved_out = text("abcdef");
        moved_out.truncate(2);
        assert!(!is_inline(&moved_out));
        assert_eq!(moved_out, text("ab"));
        assert!(text("ab") < text("abc"));
        assert!(text("b") > text("abcdef"));

        let set = HashSet::from([text("ab"), text("abcdef")]);
        assert!(set.contains(&moved_out));
        assert!(set.contains(['a', 'b'].as_slice()));
        assert!(!set.contains(['a'].as_slice()));

        let mut empty = moved_out;
        empty.clear();
        assert_eq!(empty, Text::default());
        assert_eq!(empty.pop(), None);
    }
}
