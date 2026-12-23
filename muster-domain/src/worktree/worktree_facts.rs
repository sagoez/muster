use getset::{CopyGetters, Getters};
use typed_builder::TypedBuilder;

/// What was found about a linked worktree, which its verdict follows from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Getters, CopyGetters, TypedBuilder)]
#[getset(get_copy = "pub")]
pub struct WorktreeFacts {
    /// It has changes not committed.
    dirty: bool,
    /// How many commits no remote holds.
    unpushed: usize,
    /// A process runs inside it, such as an agent working there.
    occupied: bool,
}
