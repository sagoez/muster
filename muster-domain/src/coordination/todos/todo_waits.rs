/// Most todos one agent waits on at once, so one agent cannot fill the
/// table or the inboxes the notices land in.
pub const TODO_WAITS_MAX: usize = 32;

/// What a wait call does with the caller's registration on a todo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitAction {
    /// Waits on the todo, so its becoming claimable is told.
    Register,
    /// Stops waiting on the todo.
    Cancel,
}
