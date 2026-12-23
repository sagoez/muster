/// Whether a tool's result is one the agent must act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Standing {
    /// The call did what it was asked.
    Answered,
    /// The call ended in a way the agent must act on, flagged `isError`.
    Failed,
}

impl From<bool> for Standing {
    /// Failed when `failed`, answered otherwise.
    fn from(failed: bool) -> Self {
        if failed { Self::Failed } else { Self::Answered }
    }
}
