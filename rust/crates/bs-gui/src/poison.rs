//! Poison-tolerant mutex locking for shared GUI state.
//!
//! Worker threads panic while holding locks (translation workers, upload
//! tasks); a plain `lock().unwrap()` then poisons the mutex and every later
//! lock cascades into a panic on the UI thread. Every shared-state lock in
//! this crate goes through [`lock`], which recovers the guard via
//! [`PoisonError::into_inner`] instead: a panic corrupts at most the data the
//! panicking thread was mid-write on, not the whole app. The non-poisoned
//! path is bit-for-bit identical to `lock().unwrap()`.

use std::sync::{MutexGuard, PoisonError, Mutex};

/// Lock `m`, tolerating a poisoned lock: returns the inner guard either way.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A worker panics while holding the lock; the next lock through the
    /// helper must succeed instead of cascading a PoisonError panic.
    #[test]
    fn lock_recovers_a_poisoned_mutex() {
        let m = Arc::new(Mutex::new(vec![1, 2, 3]));
        let worker = {
            let m = m.clone();
            std::thread::spawn(move || {
                let mut guard = m.lock().unwrap();
                guard.push(4);
                panic!("worker exploded while holding the lock");
            })
        };
        assert!(worker.join().is_err(), "worker must have panicked");
        let guard = lock(&m);
        assert_eq!(*guard, vec![1, 2, 3, 4], "mutated state is kept");
        drop(guard);
        // and repeated locks keep working — no cascade on later lock() calls
        assert_eq!(lock(&m).len(), 4);
        assert_eq!(lock(&m).len(), 4);
    }
}