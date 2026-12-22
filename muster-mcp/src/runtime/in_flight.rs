//! One piece of notice work, counted while it runs.

use super::wakes_in_flight::WakesInFlight;

/// Holds one piece of work on its [`WakesInFlight`] count until dropped.
pub struct InFlight(WakesInFlight);

impl InFlight {
    /// The guard of work `count` has just counted.
    pub(super) fn of(count: WakesInFlight) -> Self {
        Self(count)
    }
}

impl Drop for InFlight {
    /// Uncounts the work and signals any server settling.
    fn drop(&mut self) {
        self.0.end();
    }
}
