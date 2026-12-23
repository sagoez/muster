use strum::{Display, EnumIter, EnumMessage};

use crate::worktree::WorktreeFacts;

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
    /// Git holds it locked, so it refuses to remove it.
    #[strum(message = "git has it locked")]
    Locked,
    /// Its folder is gone, which `git worktree prune` clears.
    #[strum(message = "its folder is gone; git worktree prune clears it")]
    Missing,
    /// Clean and pushed, but a process runs inside it, such as an agent
    /// working there.
    #[strum(message = "a process runs inside it")]
    InUse,
}

impl WorktreeVerdict {
    /// The verdict for a linked worktree with `facts`: uncommitted changes
    /// outrank commits no remote holds, which outrank a process running
    /// inside it, which keeps even a clean pushed one.
    #[must_use]
    pub fn of_linked(facts: WorktreeFacts) -> Self {
        match (facts.dirty(), facts.unpushed(), facts.occupied()) {
            (true, ..) => Self::Dirty,
            (false, 0, false) => Self::Safe,
            (false, 0, true) => Self::InUse,
            (false, ..) => Self::Unpushed,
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

    /// The facts of a worktree, clean and pushed unless told otherwise.
    fn facts(dirty: bool, unpushed: usize, occupied: bool) -> WorktreeFacts {
        WorktreeFacts::builder()
            .dirty(dirty)
            .unpushed(unpushed)
            .occupied(occupied)
            .build()
    }

    /// Only a clean, pushed worktree nothing runs in is safe; uncommitted
    /// changes outrank unpushed commits, which outrank a process inside.
    #[test]
    fn only_a_clean_pushed_vacant_worktree_is_safe() {
        let cases = [
            (facts(false, 0, false), WorktreeVerdict::Safe),
            (facts(false, 0, true), WorktreeVerdict::InUse),
            (facts(false, 2, false), WorktreeVerdict::Unpushed),
            (facts(false, 2, true), WorktreeVerdict::Unpushed),
            (facts(true, 0, false), WorktreeVerdict::Dirty),
            (facts(true, 2, true), WorktreeVerdict::Dirty),
        ];
        for (found, verdict) in cases {
            assert_eq!(WorktreeVerdict::of_linked(found), verdict, "{found:?}");
        }
    }
}
