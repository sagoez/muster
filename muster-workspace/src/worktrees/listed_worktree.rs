use std::{ffi::OsStr, os::unix::ffi::OsStrExt, path::PathBuf};

use muster_domain::worktree::WorktreeVerdict;

/// The prefix of the line naming a worktree's folder.
const PATH_PREFIX: &[u8] = b"worktree ";
/// The prefix of the line naming its branch.
const BRANCH_PREFIX: &[u8] = b"branch ";
/// The field of a worktree git holds locked, alone or before its reason.
const LOCKED: &[u8] = b"locked";
/// The prefix of that field when it carries a reason.
const LOCKED_PREFIX: &[u8] = b"locked ";
/// The prefix of the field of a worktree whose folder is gone.
const PRUNABLE_PREFIX: &[u8] = b"prunable";
/// What ends each field of `git worktree list --porcelain -z`.
const FIELD_END: u8 = 0;

/// What precedes a branch's name in a ref.
const HEADS_PREFIX: &[u8] = b"refs/heads/";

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
    /// path may hold a newline or bytes that are not UTF-8, and a record ends
    /// with an empty field. One with no path is skipped.
    pub(super) fn parse_all(porcelain: &[u8]) -> Vec<Self> {
        let mut records: Vec<Vec<&[u8]>> = vec![Vec::new()];
        for field in porcelain.split(|byte| *byte == FIELD_END) {
            match (field.is_empty(), records.last_mut()) {
                (true, _) => records.push(Vec::new()),
                (false, Some(record)) => record.push(field),
                (false, None) => {},
            }
        }
        records
            .iter()
            .filter_map(|record| Self::parse_record(record))
            .collect()
    }

    /// The worktree one record's `fields` describe, none without a path.
    fn parse_record(fields: &[&[u8]]) -> Option<Self> {
        let path = fields
            .iter()
            .find_map(|field| field.strip_prefix(PATH_PREFIX))?;
        let branch = fields
            .iter()
            .find_map(|field| field.strip_prefix(BRANCH_PREFIX))
            .map(|name| name.strip_prefix(HEADS_PREFIX).unwrap_or(name))
            .map(|name| String::from_utf8_lossy(name).into_owned());
        Some(Self {
            path: PathBuf::from(OsStr::from_bytes(path)),
            branch,
            locked: fields.iter().any(|field| Self::is_locked(field)),
            missing: fields
                .iter()
                .any(|field| field.starts_with(PRUNABLE_PREFIX)),
        })
    }

    /// Whether `field` says the worktree is locked, with or without a reason.
    fn is_locked(field: &[u8]) -> bool {
        field == LOCKED || field.starts_with(LOCKED_PREFIX)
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
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A branch loses its ref prefix, a detached head has none, a locked or
    /// prunable record says so, a path may hold a newline, and a record with
    /// no path is skipped.
    #[test]
    fn records_name_a_path_a_branch_and_their_state() {
        let porcelain = b"worktree /repo\0HEAD abc\0branch refs/heads/main\0\0\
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

    /// A path that is not UTF-8 is kept byte for byte, not mangled into a
    /// folder that does not exist.
    #[test]
    fn a_path_that_is_not_utf8_is_kept_whole() {
        let listed = ListedWorktree::parse_all(b"worktree /w\xff3\0HEAD abc\0detached\0\0");

        assert_eq!(listed[0].path.as_os_str().as_bytes(), b"/w\xff3");
    }
}
