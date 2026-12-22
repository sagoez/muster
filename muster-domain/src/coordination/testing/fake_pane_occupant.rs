use std::sync::Mutex;

use super::guarded::lock;
use crate::{
    port::PaneOccupant,
    terminal_workspace::{PaneAddress, PaneOccupancy},
};

/// A [`PaneOccupant`] that answers what the test set for every pane, and
/// counts how many times it was asked.
#[derive(Debug)]
pub struct FakePaneOccupant {
    /// What every pane runs.
    occupancy: Mutex<PaneOccupancy>,
    /// Every pane asked about, oldest first.
    asked: Mutex<Vec<PaneAddress>>,
}

impl Default for FakePaneOccupant {
    fn default() -> Self {
        Self {
            occupancy: Mutex::new(PaneOccupancy::Unreported),
            asked: Mutex::default(),
        }
    }
}

impl FakePaneOccupant {
    /// A fake answering that every pane runs `occupancy`.
    pub fn running(occupancy: PaneOccupancy) -> Self {
        Self {
            occupancy: Mutex::new(occupancy),
            asked: Mutex::default(),
        }
    }

    /// Makes every later answer `occupancy`, as herdr's own hook reporting
    /// a new session does.
    pub fn run(&self, occupancy: PaneOccupancy) {
        *lock(&self.occupancy) = occupancy;
    }

    /// Every pane asked about so far, oldest first.
    pub fn asked(&self) -> Vec<PaneAddress> {
        lock(&self.asked).clone()
    }
}

impl PaneOccupant for FakePaneOccupant {
    fn occupancy(&self, address: &PaneAddress) -> PaneOccupancy {
        lock(&self.asked).push(address.clone());
        lock(&self.occupancy).clone()
    }
}
