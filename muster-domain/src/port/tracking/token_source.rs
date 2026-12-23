use crate::coordination::{TokenCommand, TrackerToken};

/// Driven port: a tracker's token, printed by the command the user gave.
pub trait TokenSource: Send + Sync {
    /// The token `command` prints, none when it fails, runs too long or
    /// prints nothing that could be one.
    fn token(&self, command: &TokenCommand) -> Option<TrackerToken>;
}
