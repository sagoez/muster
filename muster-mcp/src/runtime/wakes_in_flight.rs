//! The wakes a server started on threads of their own and that still run.

use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

/// Counts the wake threads still running, so the server can wait them out
/// before it exits. Cheap to clone; every clone counts the same threads.
#[derive(Clone, Default)]
pub struct WakesInFlight {
    /// How many run, and the signal each gives as it ends.
    running: Arc<(Mutex<usize>, Condvar)>,
}

impl WakesInFlight {
    /// Runs `wake` on a thread of its own, counted until it ends. A thread
    /// that cannot start runs nothing and counts nothing.
    pub fn spawn(&self, wake: impl FnOnce() + Send + 'static) {
        *self.count() += 1;
        let ending = Ending(self.clone());
        // A thread that fails to start drops `wake` and its `Ending` with it.
        let _ = thread::Builder::new().spawn(move || {
            let _ending = ending;
            wake();
        });
    }

    /// Waits until no wake runs, or until `bound` has passed.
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

    /// The count of running wakes, locked.
    fn count(&self) -> MutexGuard<'_, usize> {
        self.running
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// Takes one wake off the count when dropped, as its thread ends or fails
/// to start, and signals any server waiting.
struct Ending(WakesInFlight);

impl Drop for Ending {
    /// Uncounts the wake and signals any server settling.
    fn drop(&mut self) {
        *self.0.count() -= 1;
        self.0.running.1.notify_all();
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
    fn settling_with_nothing_running_returns_at_once() {
        let started = Instant::now();

        WakesInFlight::default().settle(AMPLE);

        assert!(started.elapsed() < WAKE);
    }
}
