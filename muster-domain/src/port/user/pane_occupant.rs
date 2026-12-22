use crate::terminal_workspace::{PaneAddress, PaneOccupancy};

/// Driven port: which agent session runs in a terminal pane, so a name or a
/// wake is never taken from a pane the agent only inherited. Best effort:
/// when the pane cannot be asked, the answer says so.
pub trait PaneOccupant {
    /// The session running in the pane at `address`.
    fn occupancy(&self, address: &PaneAddress) -> PaneOccupancy;
}
