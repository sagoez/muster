use std::time::Duration;

use crate::coordination::Author;

/// What deleting a todo came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TodoDeletion {
    /// It is gone.
    Deleted,
    /// Another agent holds it under a live lease and the delete did not
    /// force, so it stays.
    HeldBy {
        /// The agent holding it.
        owner: Author,
        /// How long its lease has left.
        expires_in: Duration,
    },
    /// No todo has the id.
    Missing,
}
