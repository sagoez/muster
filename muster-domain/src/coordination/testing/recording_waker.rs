use std::sync::Mutex;

use super::guarded::lock;
use crate::{
    coordination::{MailArrival, Woken},
    port::MailWaker,
};

/// A [`MailWaker`] that records each arrival instead of reaching anyone,
/// answering that it reached the agent unless told otherwise.
#[derive(Debug)]
pub struct RecordingWaker {
    /// Every arrival it was asked to make known, oldest first.
    woken: Mutex<Vec<MailArrival>>,
    /// Every arrival it was asked to make known to its recipient alone,
    /// oldest first.
    prompted: Mutex<Vec<MailArrival>>,
    /// Who it answers each wake reached.
    reaches: Mutex<Woken>,
}

impl Default for RecordingWaker {
    fn default() -> Self {
        Self {
            woken: Mutex::default(),
            prompted: Mutex::default(),
            reaches: Mutex::new(Woken::Agent),
        }
    }
}

impl RecordingWaker {
    /// Every arrival so far, oldest first.
    pub fn woken(&self) -> Vec<MailArrival> {
        lock(&self.woken).clone()
    }

    /// Every arrival for its recipient alone so far, oldest first.
    pub fn prompted(&self) -> Vec<MailArrival> {
        lock(&self.prompted).clone()
    }

    /// Makes every later wake answer that it reached `whom`.
    pub fn reach(&self, whom: Woken) {
        *lock(&self.reaches) = whom;
    }
}

impl MailWaker for RecordingWaker {
    fn wake(&self, arrival: &MailArrival) -> Woken {
        lock(&self.woken).push(arrival.clone());
        *lock(&self.reaches)
    }

    fn prompt(&self, arrival: &MailArrival) -> Woken {
        lock(&self.prompted).push(arrival.clone());
        *lock(&self.reaches)
    }
}
