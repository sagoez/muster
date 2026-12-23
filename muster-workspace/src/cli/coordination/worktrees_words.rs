use strum::Display;

/// The words `muster worktrees` prints around what it lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Display)]
pub(crate) enum WorktreesWords {
    /// Printed when the project has only its own checkout.
    #[strum(serialize = "no other worktrees")]
    NoOthers,
    /// Printed before the folder of each worktree git refused to remove.
    #[strum(serialize = "not removed")]
    Refused,
    /// Printed before the folder of each worktree removed.
    #[strum(serialize = "removed")]
    Removed,
}
