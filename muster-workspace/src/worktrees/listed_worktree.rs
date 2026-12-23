use std::path::PathBuf;

use muster_domain::worktree::WorktreeVerdict;

/// The prefix of the line naming a worktree's folder.
const PATH_PREFIX: &str = "worktree ";
/// The prefix of the line naming its branch.
const BRANCH_PREFIX: &str = "branch ";
/// The field of a worktree git holds locked, alone or before its reason.
const LOCKED: &str = "locked";
/// The prefix of that field when it carries a reason.
const LOCKED_PREFIX: &str = "locked ";
/// The prefix of the field of a worktree whose folder is gone.
const PRUNABLE_PREFIX: &str = "prunable";
/// What ends each field of `git worktree list --porcelain -z`.
const FIELD_END: char = '\0';
/// What separates two records: the last field's end, then an empty field's.
const RECORD_END: &str = "\0\0";
/// What precedes a branch's name in a ref.
const HEADS_PREFIX: &str = "refs/heads/";

/// A worktree as `git worktree list --porcelain -z` names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ListedWorktree {
    /// Where it is checked out.
    pub(super) path: PathBuf,
    /// The branch it has checked out, none when detached.
    pub(super) branch: Option<String>,
    /// Whether git holds it locked.
    pub(super) locked: bool,
    /// Whether its folder is gone.
    pub(super) missing: bool,
}

impl ListedWorktree {
    /// Every worktree `porcelain` lists, in order; fields end in NUL, so a
    /// path may hold a newline, and records are separated by an empty field.
    /// One with no path is skipped.
    pub(super) fn parse_all(porcelain: &str) -> Vec<Self> {
        porcelain
            .split(RECORD_END)
            .filter_map(Self::parse_record)
            .collect()
    }

    /// The worktree one record describes, none without a path field.
    fn parse_record(record: &str) -> Option<Self> {
        let path = Self::fields(record).find_map(|field| field.strip_prefix(PATH_PREFIX))?;
        let branch = Self::fields(record)
            .find_map(|field| field.strip_prefix(BRANCH_PREFIX))
            .map(|name| name.strip_prefix(HEADS_PREFIX).unwrap_or(name).to_string());
        Some(Self {
            path: PathBuf::from(path),
            branch,
            locked: Self::fields(record).any(Self::is_locked),
            missing: Self::fields(record).any(|field| field.starts_with(PRUNABLE_PREFIX)),
        })
    }

    /// The verdict git's own state gives, without asking git more: a missing
    /// folder cannot be inspected and a locked worktree cannot be removed.
    pub(super) fn state_verdict(&self) -> Option<WorktreeVerdict> {
        match (self.locked, self.missing) {
            (true, _) => Some(WorktreeVerdict::Locked),
            (false, true) => Some(WorktreeVerdict::Missing),
            (false, false) => None,
        }
    }

    /// The fields of one record.
    fn fields(record: &str) -> impl Iterator<Item = &str> {
        record.split(FIELD_END)
    }

    /// Whether `field` says the worktree is locked, with or without a reason.
    fn is_locked(field: &str) -> bool {
        field == LOCKED || field.starts_with(LOCKED_PREFIX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A branch loses its ref prefix, a detached head has none, a locked or
    /// prunable record says so, a path may hold a newline, and a record with
    /// no path is skipped.
    #[test]
    fn records_name_a_path_a_branch_and_their_state() {
        let porcelain = "worktree /repo\0HEAD abc\0branch refs/heads/main\0\0\
            worktree /repo-wt\0HEAD def\0detached\0locked why\0\0\
            worktree /gone\0HEAD aaa\0detached\0prunable gitdir file points to non-existent location\0\0\
            worktree /line\nbreak\0HEAD bbb\0detached\0\0HEAD ghi\0\0";

        let listed = ListedWorktree::parse_all(porcelain);

        let paths: Vec<_> = listed.iter().map(|each| each.path.clone()).collect();
        assert_eq!(paths, [
            PathBuf::from("/repo"),
            PathBuf::from("/repo-wt"),
            PathBuf::from("/gone"),
            PathBuf::from("/line\nbreak"),
        ]);
        assert_eq!(listed[0].branch.as_deref(), Some("main"));
        assert!(listed[1].locked && !listed[1].missing && listed[1].branch.is_none());
        assert!(listed[2].missing && !listed[2].locked);
    }
}
