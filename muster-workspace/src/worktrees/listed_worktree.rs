use std::path::PathBuf;

/// The prefix of the line naming a worktree's folder.
const PATH_PREFIX: &str = "worktree ";
/// The prefix of the line naming its branch.
const BRANCH_PREFIX: &str = "branch ";
/// What precedes a branch's name in a ref.
const HEADS_PREFIX: &str = "refs/heads/";

/// A worktree as `git worktree list --porcelain` names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ListedWorktree {
    /// Where it is checked out.
    pub(super) path: PathBuf,
    /// The branch it has checked out, none when detached.
    pub(super) branch: Option<String>,
}

impl ListedWorktree {
    /// Every worktree `porcelain` lists, in order; records are separated by
    /// blank lines and one with no path is skipped.
    pub(super) fn parse_all(porcelain: &str) -> Vec<Self> {
        porcelain
            .split("\n\n")
            .filter_map(Self::parse_record)
            .collect()
    }

    /// The worktree one record describes, none without a path line.
    fn parse_record(record: &str) -> Option<Self> {
        let path = record
            .lines()
            .find_map(|line| line.strip_prefix(PATH_PREFIX))?;
        let branch = record
            .lines()
            .find_map(|line| line.strip_prefix(BRANCH_PREFIX))
            .map(|name| name.strip_prefix(HEADS_PREFIX).unwrap_or(name).to_string());
        Some(Self {
            path: PathBuf::from(path),
            branch,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A branch loses its ref prefix, a detached head has none, and a record
    /// with no path is skipped.
    #[test]
    fn records_name_a_path_and_maybe_a_branch() {
        let porcelain = "worktree /repo\nHEAD abc\nbranch refs/heads/main\n\n\
            worktree /repo-wt\nHEAD def\ndetached\n\nHEAD ghi\n";

        let listed = ListedWorktree::parse_all(porcelain);

        assert_eq!(listed, [
            ListedWorktree {
                path: "/repo".into(),
                branch: Some("main".to_string())
            },
            ListedWorktree {
                path: "/repo-wt".into(),
                branch: None
            },
        ]);
    }
}
