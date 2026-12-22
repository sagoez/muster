use crate::coordination::Todo;

/// What asking to wait on a todo came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TodoWait {
    /// The caller now waits on the todo, blocked or held as it stands.
    Waiting(Todo),
    /// The todo is claimable now, so nothing was stored.
    Ready(Todo),
    /// The todo is already done, so there is nothing to wait for.
    Done,
    /// The caller holds the todo itself, so there is nothing to wait for.
    Holding,
    /// A cancel ran; whether the caller was waiting on the todo.
    Cancelled {
        /// Whether a registration was removed.
        was_waiting: bool,
    },
    /// The caller already waits on as many todos as it may.
    Full,
    /// No todo has the id.
    Missing,
}
