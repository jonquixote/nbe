//! A poisoned lock does not take the engine down with it (SPEC v0.4.44
//! row 10; split-brain finding C6).
//!
//! `std::sync::Mutex` is poisoned when a thread panics while holding it, and
//! every later `lock()` returns an error. The engine shares its state across
//! the render, tick, audio, record, stream and command threads through some
//! three hundred locks, and every one of them was taken by unwrapping
//! `lock()`: one panic while a lock was held, on any thread, made
//! the next thread to take that lock panic too, and the next, until the
//! render thread went down and the show went black.
//!
//! [`LockExt::locked`] takes the lock and, when it is poisoned, takes the
//! data anyway, clears the poison, counts the recovery and logs it at
//! `error` with the caller's location. The data is what the panicking thread
//! left: a half-made change, at worst, to one field. On air, that is better
//! than black. The panic itself is still logged where it happened, and the
//! thread that panicked is still gone; this only stops it from taking the
//! others with it.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

static RECOVERED: AtomicU64 = AtomicU64::new(0);

/// How many poisoned locks this process has recovered, every lock together.
pub fn poisoned_locks_recovered() -> u64 {
    RECOVERED.load(Ordering::Relaxed)
}

/// `locked()` in place of `lock().unwrap()`.
pub trait LockExt<T: ?Sized> {
    /// Take the lock. A lock poisoned by a panic is taken all the same, its
    /// poison cleared, and the recovery counted and logged once.
    fn locked(&self) -> MutexGuard<'_, T>;
}

impl<T: ?Sized> LockExt<T> for Mutex<T> {
    #[track_caller]
    fn locked(&self) -> MutexGuard<'_, T> {
        match self.lock() {
            Ok(guard) => guard,
            Err(poisoned) => {
                // Cleared, so the next taker finds a clean lock and this
                // poisoning is counted and logged once, not once per take.
                self.clear_poison();
                let total = RECOVERED.fetch_add(1, Ordering::Relaxed) + 1;
                let at = std::panic::Location::caller();
                tracing::error!(
                    %at,
                    recovered_total = total,
                    "a lock was poisoned by a panic on another thread; its data was taken as that thread left it, and the engine goes on"
                );
                poisoned.into_inner()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn poison<T: Send + 'static>(m: &Arc<Mutex<T>>) {
        let held = m.clone();
        let joined = std::thread::spawn(move || {
            let _guard = held.lock().unwrap_or_else(|p| p.into_inner());
            panic!("a panic while the lock is held (deliberate, the poison test)");
        })
        .join();
        assert!(joined.is_err(), "the thread panicked");
        assert!(m.is_poisoned(), "and the lock is poisoned");
    }

    #[test]
    fn a_poisoned_lock_is_taken_its_data_kept_and_its_poison_cleared() {
        let m = Arc::new(Mutex::new(vec![1, 2, 3]));
        poison(&m);
        let before = poisoned_locks_recovered();
        {
            let mut v = m.locked();
            assert_eq!(
                *v,
                vec![1, 2, 3],
                "the data as the panicking thread left it"
            );
            v.push(4);
        }
        assert!(!m.is_poisoned(), "the poison is cleared");
        assert!(
            poisoned_locks_recovered() > before,
            "the recovery is counted"
        );
        let plain = m.lock().expect("and a plain lock() works again");
        assert_eq!(*plain, vec![1, 2, 3, 4]);
    }

    #[test]
    fn a_clean_lock_is_taken_as_lock_takes_it() {
        let m = Mutex::new(7);
        *m.locked() += 1;
        assert_eq!(*m.locked(), 8);
        assert!(!m.is_poisoned());
    }
}
