use std::path::{Path, PathBuf};

use muster_client::WorktreeList;
use muster_domain::{
    port::Worktrees,
    value::ProjectRoot,
    worktree::{Worktree, WorktreeVerdict},
};

use crate::cli::{
    coordination::{worktrees_mode::WorktreesMode, worktrees_words::WorktreesWords},
    failure::error::CliError,
    rows::{answer::Answer, row::Row, row_kind::RowKind},
};

/// One `muster worktrees` run: the project whose git worktrees are judged
/// and what is done with them.
pub struct WorktreesRun<'a> {
    /// What reads and removes the worktrees.
    worktrees: &'a dyn Worktrees,
    /// The project listed.
    project: &'a ProjectRoot,
    /// Whether the safe ones are removed too.
    mode: WorktreesMode,
}

impl<'a> WorktreesRun<'a> {
    /// A run over the worktrees of `project`, read through `worktrees`.
    pub fn new(
        worktrees: &'a dyn Worktrees,
        project: &'a ProjectRoot,
        mode: WorktreesMode,
    ) -> Self {
        Self {
            worktrees,
            project,
            mode,
        }
    }

    /// Lists the project's worktrees, each with whether removing it loses
    /// work, removing the safe ones first in [`WorktreesMode::RemoveSafe`];
    /// its JSON is the same list and what was removed.
    ///
    /// # Errors
    /// Returns [`CliError`] when git cannot list, inspect or remove them.
    pub fn run(self) -> Result<Answer, CliError> {
        let listed = self.worktrees.list(self.project)?;
        let removed = self.remove_safe(&listed)?;
        let mut rows: Vec<Row> = listed
            .iter()
            .filter(|worktree| !removed.contains(worktree.path()))
            .map(Self::row)
            .collect();
        rows.extend(removed.iter().map(PathBuf::as_path).map(Self::removed_row));
        if listed.len() <= 1 {
            rows.push(Row::unlabeled(
                RowKind::Hint,
                WorktreesWords::NoOthers.to_string(),
            ));
        }
        Answer::of(rows, &WorktreeList::of(&listed, removed))
    }

    /// Removes every safe worktree when the mode says to, returning the
    /// folders removed.
    ///
    /// # Errors
    /// Returns [`CliError`] when git cannot remove one.
    fn remove_safe(&self, listed: &[Worktree]) -> Result<Vec<PathBuf>, CliError> {
        match self.mode {
            WorktreesMode::List => Ok(Vec::new()),
            WorktreesMode::RemoveSafe => listed
                .iter()
                .filter(|worktree| worktree.verdict() == WorktreeVerdict::Safe)
                .map(|worktree| {
                    self.worktrees.remove(self.project, worktree.path())?;
                    Ok(worktree.path().clone())
                })
                .collect(),
        }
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

    /// The row of one worktree this run removed.
    fn removed_row(path: &Path) -> Row {
        Row::labeled(
            RowKind::Ok,
            path.display().to_string(),
            WorktreesWords::Removed.to_string(),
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

        let answer = WorktreesRun::new(&listing, &root, WorktreesMode::List)
            .run()
            .unwrap();

        let json = answer.json();
        assert_eq!(json["worktrees"][0]["verdict"], "main");
        assert_eq!(json["worktrees"][0]["branch"], "main");
        assert_eq!(json["worktrees"][1]["verdict"], "dirty");
        assert!(json["worktrees"][1].get("branch").is_none());
        assert_eq!(answer.rows().len(), 2);

        let alone = FakeWorktrees::listing(vec![worktree("/repo", None, WorktreeVerdict::Main)]);
        let answer = WorktreesRun::new(&alone, &root, WorktreesMode::List)
            .run()
            .unwrap();
        assert_eq!(answer.rows().len(), 2);
    }

    /// Only the safe worktree is removed; the dirty one, the unpushed one and
    /// the project's own checkout stay, and a plain listing removes nothing.
    #[test]
    fn only_safe_worktrees_are_removed() {
        let listing = FakeWorktrees::listing(vec![
            worktree("/repo", Some("main"), WorktreeVerdict::Main),
            worktree("/safe", None, WorktreeVerdict::Safe),
            worktree("/dirty", None, WorktreeVerdict::Dirty),
            worktree("/ahead", None, WorktreeVerdict::Unpushed),
        ]);
        let root = root();

        WorktreesRun::new(&listing, &root, WorktreesMode::List)
            .run()
            .unwrap();
        assert!(listing.removed().is_empty());

        let answer = WorktreesRun::new(&listing, &root, WorktreesMode::RemoveSafe)
            .run()
            .unwrap();

        assert_eq!(listing.removed(), [PathBuf::from("/safe")]);
        assert_eq!(answer.json()["removed"][0], "/safe");
    }
}
