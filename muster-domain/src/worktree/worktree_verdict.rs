use strum::{Display, EnumIter, EnumMessage};

/// Whether a worktree holds anything that removing it would lose.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Display, EnumIter, EnumMessage)]
#[strum(serialize_all = "kebab-case")]
pub enum WorktreeVerdict {
    /// The project's own checkout, never removed.
    #[strum(message = "the project's own checkout")]
    Main,
    /// Clean, and every commit is on a remote: removing it loses nothing.
    #[strum(message = "clean, every commit is on a remote")]
    Safe,
    /// It has changes not committed.
    #[strum(message = "has uncommitted changes")]
    Dirty,
    /// It has commits no remote holds.
    #[strum(message = "has commits no remote holds")]
    Unpushed,
}

impl WorktreeVerdict {
    /// The verdict for a linked worktree that has `dirty` changes and
    /// `unpushed` commits no remote holds.
    #[must_use]
    pub fn of_linked(dirty: bool, unpushed: usize) -> Self {
        match (dirty, unpushed) {
            (true, _) => Self::Dirty,
            (false, 0) => Self::Safe,
            (false, _) => Self::Unpushed,
        }
    }

    /// Why the worktree is kept or may go, in words.
    pub fn reason(self) -> &'static str {
        self.get_message().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only a clean worktree with nothing unpushed is safe; uncommitted
    /// changes outrank unpushed commits.
    #[test]
    fn only_a_clean_pushed_worktree_is_safe() {
        assert_eq!(WorktreeVerdict::of_linked(false, 0), WorktreeVerdict::Safe);
        assert_eq!(
            WorktreeVerdict::of_linked(false, 2),
            WorktreeVerdict::Unpushed
        );
        assert_eq!(WorktreeVerdict::of_linked(true, 0), WorktreeVerdict::Dirty);
        assert_eq!(WorktreeVerdict::of_linked(true, 2), WorktreeVerdict::Dirty);
    }
}
