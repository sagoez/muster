use strum::EnumMessage;

/// The git subcommands muster runs to judge a worktree, each with its
/// arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::EnumIter, EnumMessage)]
pub(super) enum GitCall {
    /// Lists every worktree of the repository.
    #[strum(message = "worktree list --porcelain -z")]
    List,
    /// Lists what a worktree has changed or not tracked.
    #[strum(message = "status --porcelain")]
    Status,
    /// Counts commits no remote holds.
    #[strum(message = "rev-list --count HEAD --not --remotes")]
    Unpushed,
    /// Removes a linked worktree, which git refuses when it is dirty.
    #[strum(message = "worktree remove")]
    Remove,
}

impl GitCall {
    /// The arguments git is run with.
    pub(super) fn args(self) -> Vec<&'static str> {
        self.get_message()
            .unwrap_or_default()
            .split_whitespace()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use strum::IntoEnumIterator;

    use super::*;

    /// Every call has arguments to run.
    #[test]
    fn every_call_has_arguments() {
        for call in GitCall::iter() {
            assert!(!call.args().is_empty(), "{call:?}");
        }
    }
}
