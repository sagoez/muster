use std::path::Path;

use muster_client::{RemovalFailure, WorktreeList};
use muster_domain::{port::Worktrees, value::ProjectRoot, worktree::Worktree};

use crate::cli::{
    coordination::{
        removals::Removals, worktrees_mode::WorktreesMode, worktrees_words::WorktreesWords,
    },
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
    /// work, removing the safe ones first in [`WorktreesMode::RemoveSafe`],
    /// going on past one git refuses; its JSON is the same list, what was
    /// removed and what git refused.
    ///
    /// # Errors
    /// Returns [`CliError`] when git cannot list or inspect them.
    pub fn run(self) -> Result<Answer, CliError> {
        let listed = self.worktrees.list(self.project)?;
        let done = match self.mode {
            WorktreesMode::List => Removals::none(),
            WorktreesMode::RemoveSafe => Removals::of_safe(self.worktrees, self.project, &listed),
        };
        let mut rows: Vec<Row> = listed
            .iter()
            .filter(|worktree| !done.has_handled(worktree.path()))
            .map(Self::row)
            .collect();
        rows.extend(done.removed.iter().map(|path| Self::removed_row(path)));
        rows.extend(done.failed.iter().map(Self::failed_row));
        if listed.len() <= 1 {
            rows.push(Row::unlabeled(
                RowKind::Hint,
                WorktreesWords::NoOthers.to_string(),
            ));
        }
        let failed = !done.failed.is_empty();
        let answer = Answer::of(rows, &WorktreeList::of(&listed, done.removed, done.failed))?;
        Ok(if failed { answer.failing() } else { answer })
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

    /// The row of one worktree git refused to remove, with its reason.
    fn failed_row(failure: &RemovalFailure) -> Row {
        Row::labeled(
            RowKind::Fail,
            failure.path().display().to_string(),
            WorktreesWords::Refused.to_string(),
        )
        .with_note(failure.error().clone())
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
    use std::path::PathBuf;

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

    /// A refusal on one worktree is reported with git's reason and the safe
    /// ones after it are still removed.
    #[test]
    fn a_refused_removal_does_not_stop_the_rest() {
        let listing = FakeWorktrees::listing(vec![
            worktree("/repo", Some("main"), WorktreeVerdict::Main),
            worktree("/first", None, WorktreeVerdict::Safe),
            worktree("/stuck", None, WorktreeVerdict::Safe),
            worktree("/last", None, WorktreeVerdict::Safe),
        ])
        .refusing(PathBuf::from("/stuck"));
        let root = root();

        let answer = WorktreesRun::new(&listing, &root, WorktreesMode::RemoveSafe)
            .run()
            .unwrap();

        assert_eq!(listing.removed(), [
            PathBuf::from("/first"),
            PathBuf::from("/last")
        ]);
        assert_eq!(answer.json()["failed"][0]["path"], "/stuck");
        assert_eq!(answer.json()["failed"][0]["error"], "git failed: refused");
        assert!(*answer.failed());
        assert_eq!(
            answer.shown().matches("/stuck").count(),
            1,
            "{}",
            answer.shown()
        );
    }
}
