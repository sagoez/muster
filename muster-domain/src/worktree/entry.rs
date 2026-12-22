use std::path::PathBuf;

use getset::{CopyGetters, Getters};
use typed_builder::TypedBuilder;

use crate::worktree::WorktreeVerdict;

/// One git worktree of a project, and whether removing it loses work.
#[derive(Clone, Debug, PartialEq, Eq, Getters, CopyGetters, TypedBuilder)]
pub struct Worktree {
    /// Where it is checked out.
    #[getset(get = "pub")]
    path: PathBuf,
    /// The branch it has checked out, none when its head is detached.
    #[getset(get = "pub")]
    branch: Option<String>,
    /// Whether removing it loses work.
    #[getset(get_copy = "pub")]
    verdict: WorktreeVerdict,
}
