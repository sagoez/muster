//! The notice work a server started and that still runs: the todo writes
//! that may store notices, and the wakes they start.

use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

use super::in_flight::InFlight;

/// Counts the todo writes and wake threads still running, so the server
/// can wait them out before it exits. Cheap to clone; every clone counts
/// the same work.
#[derive(Clone, Default)]
pub struct WakesInFlight {
    /// How many run, and the signal each gives as it ends.
    running: Arc<(Mutex<usize>, Condvar)>,
}

impl WakesInFlight {
    /// Counts one piece of work until the returned guard is dropped.
    #[must_use]
    pub fn begin(&self) -> InFlight {
        *self.count() += 1;
        InFlight::of(self.clone())
    }

    /// Runs `wake` on a thread of its own, counted until it ends. A thread
    /// that cannot start runs nothing and counts nothing.
    pub fn spawn(&self, wake: impl FnOnce() + Send + 'static) {
        let in_flight = self.begin();
        // A thread that fails to start drops `wake` and its guard with it.
        let _ = thread::Builder::new().spawn(move || {
            let _in_flight = in_flight;
            wake();
        });
    }

    /// Waits until no counted work runs, or until `bound` has passed.
    pub fn settle(&self, bound: Duration) {
        let deadline = Instant::now() + bound;
        let (_, ended) = &*self.running;
        let mut running = self.count();
        while *running > 0 {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            running = ended
                .wait_timeout(running, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Uncounts one piece of work and signals any server settling.
    pub(super) fn end(&self) {
        *self.count() -= 1;
        self.running.1.notify_all();
    }

    /// The count of running work, locked.
    fn count(&self) -> MutexGuard<'_, usize> {
        self.running
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    /// How long a test wake takes.
    const WAKE: Duration = Duration::from_millis(300);
    /// A bound far past [`WAKE`].
    const AMPLE: Duration = Duration::from_secs(20);
    /// A bound well under [`WAKE`].
    const SHORT: Duration = Duration::from_millis(20);

    /// A wake that sleeps for [`WAKE`] and then marks `done`.
    fn slow_wake(done: &Arc<AtomicBool>) -> impl FnOnce() + Send + 'static {
        let done = Arc::clone(done);
        move || {
            thread::sleep(WAKE);
            done.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn settling_waits_out_a_running_wake() {
        let wakes = WakesInFlight::default();
        let done = Arc::new(AtomicBool::new(false));

        wakes.spawn(slow_wake(&done));
        wakes.settle(AMPLE);

        assert!(done.load(Ordering::SeqCst));
    }

    #[test]
    fn settling_gives_up_at_its_bound() {
        let wakes = WakesInFlight::default();
        let done = Arc::new(AtomicBool::new(false));

        wakes.spawn(slow_wake(&done));
        let started = Instant::now();
        wakes.settle(SHORT);

        assert!(!done.load(Ordering::SeqCst));
        assert!(started.elapsed() < WAKE);
    }

    #[test]
    fn settling_waits_out_begun_work_until_it_ends() {
        let wakes = WakesInFlight::default();
        let done = Arc::new(AtomicBool::new(false));
        let work = wakes.begin();
        let finishing = Arc::clone(&done);
        thread::spawn(move || {
            thread::sleep(WAKE);
            finishing.store(true, Ordering::SeqCst);
            drop(work);
        });

        wakes.settle(AMPLE);

        assert!(done.load(Ordering::SeqCst));
    }

    #[test]
    fn settling_with_nothing_running_returns_at_once() {
        let started = Instant::now();

        WakesInFlight::default().settle(AMPLE);

        assert!(started.elapsed() < WAKE);
    }
}
