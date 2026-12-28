use std::collections::HashSet;
use std::hash::Hash;
use std::iter::Peekable;
use std::vec;

/// What Harper needs from iterators beyond the standard library.
pub trait IterExt: Iterator + Sized {
    fn collect_vec(self) -> Vec<Self::Item> {
        self.collect()
    }

    /// The items as an array, or nothing when there are more or fewer than `N`.
    fn collect_array<const N: usize>(self) -> Option<[Self::Item; N]> {
        // One item too many is enough to know.
        self.take(N + 1).collect::<Vec<_>>().try_into().ok()
    }

    /// Every pair, triple or quadruple of items next to each other: `1, 2, 3` gives `(1, 2)` and
    /// `(2, 3)`.
    fn tuple_windows<W: Window<Self::Item>>(self) -> TupleWindows<Self, W> {
        TupleWindows {
            items: self,
            last: None,
        }
    }

    fn sorted(self) -> vec::IntoIter<Self::Item>
    where
        Self::Item: Ord,
    {
        let mut items = self.collect_vec();
        items.sort();
        items.into_iter()
    }

    /// Sort by a key. Items with the same key keep their order.
    fn sorted_by_key<K: Ord>(self, key: impl FnMut(&Self::Item) -> K) -> vec::IntoIter<Self::Item> {
        let mut items = self.collect_vec();
        items.sort_by_key(key);
        items.into_iter()
    }

    /// Leave out every item that equals the one before it.
    fn dedup(self) -> impl Iterator<Item = Self::Item>
    where
        Self::Item: PartialEq,
    {
        self.dedup_by(|a, b| a == b)
    }

    /// Leave out every item that is the same as the last one that was not left out.
    fn dedup_by<F: FnMut(&Self::Item, &Self::Item) -> bool>(self, is_same: F) -> Dedup<Self, F> {
        Dedup {
            items: self.peekable(),
            is_same,
        }
    }

    /// Leave out every item that was there before.
    fn unique(self) -> impl Iterator<Item = Self::Item>
    where
        Self::Item: Clone + Eq + Hash,
    {
        self.unique_by(Self::Item::clone)
    }

    /// Leave out every item with a key that was there before.
    fn unique_by<K: Eq + Hash>(
        self,
        mut key: impl FnMut(&Self::Item) -> K,
    ) -> impl Iterator<Item = Self::Item> {
        let mut seen = HashSet::new();
        self.filter(move |item| seen.insert(key(item)))
    }

    fn all_unique(mut self) -> bool
    where
        Self::Item: Eq + Hash,
    {
        let mut seen = HashSet::new();
        self.all(|item| seen.insert(item))
    }

    /// Whether all items are equal, as no items and one item are.
    fn all_equal(mut self) -> bool
    where
        Self::Item: PartialEq,
    {
        match self.next() {
            Some(first) => self.all(|item| item == first),
            None => true,
        }
    }

    /// The item, if there is one and no more.
    fn exactly_one(mut self) -> Option<Self::Item> {
        let one = self.next()?;
        self.next().is_none().then_some(one)
    }

    /// The first item that is wanted, and how many are before it.
    fn find_position(
        self,
        mut is_wanted: impl FnMut(&Self::Item) -> bool,
    ) -> Option<(usize, Self::Item)> {
        self.enumerate().find(|(_, item)| is_wanted(item))
    }
}

impl<I: Iterator> IterExt for I {}

/// Several items next to each other.
pub trait Window<T>: Clone {
    /// The first window, or nothing when there are not enough items.
    fn first(items: &mut impl Iterator<Item = T>) -> Option<Self>;

    /// Move on by one item.
    fn shift(&mut self, next: T);
}

macro_rules! window {
    ($first:ident $($rest:ident)*) => {
        impl<T: Clone> Window<T> for (T, $(window!(@type $rest)),*) {
            fn first(items: &mut impl Iterator<Item = T>) -> Option<Self> {
                let $first = items.next()?;
                $(let $rest = items.next()?;)*
                Some(($first, $($rest),*))
            }

            fn shift(&mut self, next: T) {
                let ($first, $($rest),*) = self;
                window!(@move next $first $($rest)*);
            }
        }
    };
    (@type $item:ident) => { T };
    (@move $next:ident $last:ident) => { *$last = $next; };
    (@move $next:ident $to:ident $from:ident $($rest:ident)*) => {
        $to.clone_from($from);
        window!(@move $next $from $($rest)*);
    };
}

window!(a b);
window!(a b c);
window!(a b c d);

/// See [`IterExt::tuple_windows`].
#[derive(Clone)]
pub struct TupleWindows<I, W> {
    items: I,
    last: Option<W>,
}

impl<I: Iterator, W: Window<I::Item>> Iterator for TupleWindows<I, W> {
    type Item = W;

    fn next(&mut self) -> Option<W> {
        match &mut self.last {
            Some(last) => last.shift(self.items.next()?),
            None => self.last = Some(W::first(&mut self.items)?),
        }
        self.last.clone()
    }
}

/// See [`IterExt::dedup_by`].
pub struct Dedup<I: Iterator, F> {
    items: Peekable<I>,
    is_same: F,
}

impl<I: Iterator, F: FnMut(&I::Item, &I::Item) -> bool> Iterator for Dedup<I, F> {
    type Item = I::Item;

    fn next(&mut self) -> Option<I::Item> {
        let item = self.items.next()?;
        while self
            .items
            .next_if(|next| (self.is_same)(&item, next))
            .is_some()
        {}
        Some(item)
    }
}

#[cfg(test)]
mod tests {
    use super::IterExt;

    #[test]
    fn windows() {
        let pairs = |n: i32| (0..n).tuple_windows::<(_, _)>().collect_vec();
        assert_eq!(pairs(0), []);
        assert_eq!(pairs(1), []);
        assert_eq!(pairs(2), [(0, 1)]);
        assert_eq!(pairs(4), [(0, 1), (1, 2), (2, 3)]);

        let words = ["a", "b", "c", "d", "e"].map(str::to_owned);
        let joined = words
            .iter()
            .tuple_windows()
            .map(|(a, b, c)| format!("{a}{b}{c}"));
        assert_eq!(joined.collect_vec(), ["abc", "bcd", "cde"]);
        assert_eq!(
            (0..5).tuple_windows::<(_, _, _, _)>().collect_vec(),
            [(0, 1, 2, 3), (1, 2, 3, 4)]
        );
        assert_eq!((0..3).tuple_windows::<(_, _, _, _)>().next(), None);
    }

    #[test]
    fn arrays() {
        assert_eq!((0..3).collect_array(), Some([0, 1, 2]));
        assert_eq!((0..3).collect_array::<2>(), None);
        assert_eq!((0..3).collect_array::<4>(), None);
        assert_eq!((0..).collect_array::<4>(), None);
        assert_eq!((0..0).collect_array(), Some([]));
    }

    #[test]
    fn sorting() {
        assert_eq!([3, 1, 2].into_iter().sorted().collect_vec(), [1, 2, 3]);
        let by_length = ["bb", "a", "cc", "d"]
            .into_iter()
            .sorted_by_key(|s| s.len());
        assert_eq!(by_length.collect_vec(), ["a", "d", "bb", "cc"]);
    }

    #[test]
    fn leaving_out() {
        let items = [1, 1, 2, 1, 3, 3, 3];
        assert_eq!(items.iter().dedup().collect_vec(), [&1, &2, &1, &3]);
        assert_eq!(items.iter().unique().collect_vec(), [&1, &2, &3]);

        // Each is compared with the last one that stays, and the first of several stays.
        let near = [1, 2, 3, 4, 5].into_iter().dedup_by(|a, b| b - a < 2);
        assert_eq!(near.collect_vec(), [1, 3, 5]);
        let tens = [11, 12, 25, 13].into_iter().unique_by(|n| n / 10);
        assert_eq!(tens.collect_vec(), [11, 25]);

        assert!(!items.iter().all_unique());
        assert!([2, 1].iter().all_unique());
    }

    #[test]
    fn finding() {
        assert_eq!((5..9).find_position(|n| n % 4 == 3), Some((2, 7)));
        assert_eq!((5..9).find_position(|n| *n > 9), None);

        assert_eq!((0..0).exactly_one(), None);
        assert_eq!((0..1).exactly_one(), Some(0));
        assert_eq!((0..2).exactly_one(), None);

        assert!(([] as [i32; 0]).iter().all_equal());
        assert!([1, 1].iter().all_equal());
        assert!(![1, 1, 2].iter().all_equal());
    }
}
