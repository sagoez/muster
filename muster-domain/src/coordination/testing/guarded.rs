use std::sync::{Mutex, MutexGuard, PoisonError};

/// What `mutex` guards, poison or not, so one failed test never fails the
/// fakes another shares.
pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
