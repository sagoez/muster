/// What a delete does with a todo another agent holds under a live lease.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeldTodo {
    /// Leave it, answering who holds it.
    Keep,
    /// Delete it anyway.
    Delete,
}

impl HeldTodo {
    /// What a delete asked with or without `force` does.
    #[must_use]
    pub fn from_force(force: bool) -> Self {
        if force { Self::Delete } else { Self::Keep }
    }
}
