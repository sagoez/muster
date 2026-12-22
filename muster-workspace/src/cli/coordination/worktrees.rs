use muster_client::WorktreeList;
use muster_domain::{port::Worktrees, value::ProjectRoot, worktree::Worktree};

use crate::cli::{
    coordination::worktrees_words::WorktreesWords,
    failure::error::CliError,
    rows::{answer::Answer, row::Row, row_kind::RowKind},
};

/// One `muster worktrees` run: the project whose git worktrees are judged.
pub struct WorktreesRun<'a> {
    /// What reads the worktrees.
    worktrees: &'a dyn Worktrees,
    /// The project listed.
    project: &'a ProjectRoot,
}

impl<'a> WorktreesRun<'a> {
    /// A run over the worktrees of `project`, read through `worktrees`.
    pub fn new(worktrees: &'a dyn Worktrees, project: &'a ProjectRoot) -> Self {
        Self { worktrees, project }
    }

    /// Lists the project's worktrees, each with whether removing it loses
    /// work; its JSON is the same list.
    ///
    /// # Errors
    /// Returns [`CliError`] when git cannot list or inspect them.
    pub fn run(self) -> Result<Answer, CliError> {
        let listed = self.worktrees.list(self.project)?;
        let mut rows: Vec<Row> = listed.iter().map(Self::row).collect();
        if listed.len() <= 1 {
            rows.push(Row::unlabeled(
                RowKind::Hint,
                WorktreesWords::NoOthers.to_string(),
            ));
        }
        Answer::of(rows, &WorktreeList::of(&listed))
    }

    /// The row of one worktree: its folder and branch, labeled by the
    /// verdict and why.
    fn row(worktree: &Worktree) -> Row {
        let branch = worktree
            .branch()
            .as_ref()
            .map(|name| format!(" [{name}]"))
            .unwrap_or_default();
        Row::labeled(
            RowKind::Plain,
            format!("{}{branch}", worktree.path().display()),
            format!("{}: {}", worktree.verdict(), worktree.verdict().reason()),
        )
    }
}

#[cfg(test)]
mod tests {
    use muster_domain::worktree::{FakeWorktrees, WorktreeVerdict};

    use super::*;

    /// The project's root, which the fake ignores.
    fn root() -> ProjectRoot {
        ProjectRoot::try_new(std::env::temp_dir()).unwrap()
    }

    /// A worktree at `path` on `branch` judged `verdict`.
    fn worktree(path: &str, branch: Option<&str>, verdict: WorktreeVerdict) -> Worktree {
        Worktree::builder()
            .path(path.into())
            .branch(branch.map(str::to_string))
            .verdict(verdict)
            .build()
    }

    /// Every worktree is listed with its verdict in JSON, and a project with
    /// only its own checkout says there are no others.
    #[test]
    fn worktrees_list_with_their_verdicts() {
        let listing = FakeWorktrees::listing(vec![
            worktree("/repo", Some("main"), WorktreeVerdict::Main),
            worktree("/repo-wt", None, WorktreeVerdict::Dirty),
        ]);
        let root = root();

        let answer = WorktreesRun::new(&listing, &root).run().unwrap();

        let json = answer.json();
        assert_eq!(json["worktrees"][0]["verdict"], "main");
        assert_eq!(json["worktrees"][0]["branch"], "main");
        assert_eq!(json["worktrees"][1]["verdict"], "dirty");
        assert!(json["worktrees"][1].get("branch").is_none());
        assert_eq!(answer.rows().len(), 2);

        let alone = FakeWorktrees::listing(vec![worktree("/repo", None, WorktreeVerdict::Main)]);
        let answer = WorktreesRun::new(&alone, &root).run().unwrap();
        assert_eq!(answer.rows().len(), 2);
    }
}
