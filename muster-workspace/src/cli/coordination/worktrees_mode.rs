/// What `muster worktrees` does with the worktrees it judged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorktreesMode {
    /// Only list them.
    List,
    /// Also remove every one judged safe.
    RemoveSafe,
}
