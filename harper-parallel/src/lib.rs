//! Work on many items at once, on as many threads as the computer runs at the same time.
//!
//! ```
//! let squares = harper_parallel::map([1, 2, 3], |n| n * n);
//! assert_eq!(squares, [1, 4, 9]);
//! ```

use std::num::NonZeroUsize;
use std::panic::resume_unwind;
use std::sync::{Mutex, PoisonError};
use std::thread;

/// Apply a function to every item. The results are in the order of the items.
///
/// A thread takes the next item whenever it is done with one, so a few long ones do not hold up the
/// rest. When the function panics, so does this, once the other threads have stopped.
pub fn map<T, R, I>(items: I, work: impl Fn(T) -> R + Sync) -> Vec<R>
where
    I: IntoIterator<Item = T, IntoIter: ExactSizeIterator + Send>,
    R: Send,
{
    let threads = thread::available_parallelism().map_or(1, NonZeroUsize::get);
    map_on(threads, items, work)
}

/// Sort items by a key that takes long to find. Items with the same key keep their order.
pub fn sort_by_cached_key<T, K>(items: &mut Vec<T>, key: impl Fn(&T) -> K + Sync)
where
    T: Send + Sync,
    K: Ord + Send,
{
    let keys = map(items.iter(), key);
    let mut keyed: Vec<(K, T)> = keys.into_iter().zip(items.drain(..)).collect();
    keyed.sort_by(|(a, _), (b, _)| a.cmp(b));
    items.extend(keyed.into_iter().map(|(_, item)| item));
}

fn map_on<T, R, I>(threads: usize, items: I, work: impl Fn(T) -> R + Sync) -> Vec<R>
where
    I: IntoIterator<Item = T, IntoIter: ExactSizeIterator + Send>,
    R: Send,
{
    let items = items.into_iter();
    let count = items.len();
    let threads = threads.min(count);
    if threads <= 1 {
        return items.map(work).collect();
    }

    let items = Mutex::new(items.enumerate());
    let next = || items.lock().unwrap_or_else(PoisonError::into_inner).next();

    let mut results: Vec<Option<R>> = Vec::new();
    results.resize_with(count, || None);

    thread::scope(|scope| {
        let threads: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    while let Some((place, item)) = next() {
                        done.push((place, work(item)));
                    }
                    done
                })
            })
            .collect();

        for thread in threads {
            match thread.join() {
                Ok(done) => {
                    for (place, result) in done {
                        results[place] = Some(result);
                    }
                }
                Err(panic) => resume_unwind(panic),
            }
        }
    });

    results
        .into_iter()
        .map(|result| result.expect("every item was worked on"))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::cmp::Reverse;
    use std::collections::HashSet;
    use std::panic::catch_unwind;
    use std::sync::Barrier;
    use std::thread;
    use std::time::Duration;

    use super::{map, map_on, sort_by_cached_key};

    #[test]
    fn results_keep_the_order() {
        for threads in [0, 1, 2, 7, 64] {
            for count in [0, 1, 2, 50] {
                let results = map_on(threads, 0..count, |n: usize| {
                    // The first ones take longest.
                    thread::sleep(Duration::from_micros(200 * (50 - n as u64)));
                    n.to_string()
                });
                let expected: Vec<_> = (0..count).map(|n| n.to_string()).collect();
                assert_eq!(results, expected, "{threads} threads, {count} items");
            }
        }
    }

    #[test]
    fn works_at_the_same_time() {
        // Nobody gets past the barrier before all four are there.
        let all_there = Barrier::new(4);
        let threads = map_on(4, 0..4, |_| {
            all_there.wait();
            thread::current().id()
        });
        assert_eq!(threads.into_iter().collect::<HashSet<_>>().len(), 4);
    }

    #[test]
    fn a_panic_comes_through() {
        let result = catch_unwind(|| {
            map_on(3, 0..20, |n| {
                assert_ne!(n, 7, "seven is not allowed");
                n
            })
        });
        let message = *result.unwrap_err().downcast::<String>().unwrap();
        assert!(message.contains("seven is not allowed"), "{message}");
    }

    #[test]
    fn takes_items_and_borrows_them() {
        let words = ["one", "three", "five"].map(str::to_owned);
        assert_eq!(map(&words, |word| word.len()), [3, 5, 4]);
        assert_eq!(map(words, |word| word + "!"), ["one!", "three!", "five!"]);
    }

    #[test]
    fn sorting_keeps_the_order_of_equal_keys() {
        let mut words = vec!["bb", "a", "cc", "ddd", "e"];
        sort_by_cached_key(&mut words, |word| Reverse(word.len()));
        assert_eq!(words, ["ddd", "bb", "cc", "a", "e"]);
    }
}
