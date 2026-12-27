use std::sync::{Arc, Mutex, PoisonError};

use super::pool::Pool;

pub struct MultiThreadPool<T> {
    ctor: fn() -> T,
    /// The members that no callback has at the moment.
    idle: Arc<Mutex<Vec<T>>>,
}

impl<T> Pool<T> for MultiThreadPool<T> {
    fn new(ctor: fn() -> T) -> Self {
        Self {
            idle: Arc::new(Mutex::new(vec![ctor()])),
            ctor,
        }
    }

    /// Run a callback with access to a member of the pool.
    fn run_with_pool<B, C: FnOnce(&mut T) -> B>(&self, callback: C) -> B {
        // The lock is only held to take a member out and to put it back. If the callback panics, its
        // member is dropped.
        let idle = self
            .idle
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop();
        let mut item = idle.unwrap_or_else(self.ctor);
        let result = callback(&mut item);

        self.idle
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(item);

        result
    }
}

impl<T> Clone for MultiThreadPool<T> {
    fn clone(&self) -> Self {
        Self {
            ctor: self.ctor,
            idle: self.idle.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    use super::{MultiThreadPool, Pool};

    #[test]
    fn makes_a_member_only_when_none_is_idle() {
        static MADE: AtomicUsize = AtomicUsize::new(0);
        let pool = MultiThreadPool::new(|| MADE.fetch_add(1, Ordering::Relaxed));
        assert_eq!(MADE.load(Ordering::Relaxed), 1);

        for _ in 0..3 {
            assert_eq!(pool.run_with_pool(|member| *member), 0);
        }

        // A callback can use the pool itself, and gets another member.
        let copy = pool.clone();
        assert_eq!(
            pool.run_with_pool(|outer| (*outer, copy.run_with_pool(|inner| *inner))),
            (0, 1)
        );
        assert_eq!(MADE.load(Ordering::Relaxed), 2);

        // Neither a panic nor the member it dropped keeps the others from being used.
        let panicked = catch_unwind(AssertUnwindSafe(|| {
            pool.run_with_pool(|_| panic!("on purpose"))
        }));
        assert!(panicked.is_err());
        pool.run_with_pool(|_| ());
        assert_eq!(MADE.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn threads_get_members_of_their_own() {
        const THREADS: usize = 8;
        let pool = MultiThreadPool::new(|| 0_usize);
        let barrier = Barrier::new(THREADS);

        thread::scope(|scope| {
            for _ in 0..THREADS {
                scope.spawn(|| {
                    pool.run_with_pool(|member| {
                        // Every thread is in its callback now.
                        barrier.wait();
                        *member += 1;
                    });
                });
            }
        });

        assert_eq!(*pool.idle.lock().unwrap(), [1; THREADS]);
    }
}
