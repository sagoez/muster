use std::{path::Path, process::Command};

use muster_domain::{
    port::Worktrees,
    value::ProjectRoot,
    worktree::{Worktree, WorktreeError, WorktreeFacts, WorktreeVerdict},
};

use crate::worktrees::{
    git_call::GitCall, listed_worktree::ListedWorktree, process_folders::ProcessFolders,
};

/// The git binary run for each question.
const GIT: &str = "git";
/// The option naming the folder git works in.
const FOLDER_OPTION: &str = "-C";

/// [`Worktrees`] answered by running git in the project's folder.
#[derive(Clone, Copy, Debug, Default)]
pub struct GitWorktrees;

impl GitWorktrees {
    /// What `call` prints when run in `folder`.
    ///
    /// # Errors
    /// Returns a [`WorktreeError`] when git cannot run or exits with failure.
    fn run(folder: &Path, call: GitCall) -> Result<String, WorktreeError> {
        Self::run_with(folder, call, None)
    }

    /// What `call` prints when run in `folder`, with `target` as its last
    /// argument.
    ///
    /// # Errors
    /// Returns a [`WorktreeError`] when git cannot run or exits with failure.
    fn run_with(
        folder: &Path,
        call: GitCall,
        target: Option<&Path>,
    ) -> Result<String, WorktreeError> {
        Self::output(folder, call, target).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
    }

    /// The bytes `call` prints when run in `folder`, with `target` as its
    /// last argument, for output that holds paths.
    ///
    /// # Errors
    /// Returns a [`WorktreeError`] when git cannot run or exits with failure.
    fn output(
        folder: &Path,
        call: GitCall,
        target: Option<&Path>,
    ) -> Result<Vec<u8>, WorktreeError> {
        let output = Command::new(GIT)
            .arg(FOLDER_OPTION)
            .arg(folder)
            .args(call.args())
            .args(target)
            .output()
            .map_err(|error| WorktreeError::Git(error.to_string()))?;
        if output.status.success() {
            Ok(output.stdout)
        } else {
            Err(WorktreeError::Git(
                String::from_utf8_lossy(&output.stderr).trim().to_string(),
            ))
        }
    }

    /// The worktree `listed` is, judged by its changes, its commits no remote
    /// holds and whether a process of `folders` runs inside it.
    ///
    /// # Errors
    /// Returns a [`WorktreeError`] when git cannot inspect it.
    fn judged(listed: ListedWorktree, folders: &ProcessFolders) -> Result<Worktree, WorktreeError> {
        if let Some(verdict) = listed.state_verdict() {
            return Ok(Worktree::builder()
                .path(listed.path)
                .branch(listed.branch)
                .verdict(verdict)
                .build());
        }
        let dirty = !Self::run(&listed.path, GitCall::Status)?.trim().is_empty();
        let unpushed = Self::run(&listed.path, GitCall::Unpushed)?
            .trim()
            .parse::<usize>()
            .map_err(|error| WorktreeError::Git(error.to_string()))?;
        let facts = WorktreeFacts::builder()
            .dirty(dirty)
            .unpushed(unpushed)
            .occupied(folders.run_inside(&listed.path))
            .build();
        Ok(Worktree::builder()
            .path(listed.path)
            .branch(listed.branch)
            .verdict(WorktreeVerdict::of_linked(facts))
            .build())
    }
}

impl Worktrees for GitWorktrees {
    fn remove(&self, root: &ProjectRoot, path: &Path) -> Result<(), WorktreeError> {
        Self::run_with(root.as_ref(), GitCall::Remove, Some(path)).map(drop)
    }

    fn list(&self, root: &ProjectRoot) -> Result<Vec<Worktree>, WorktreeError> {
        let folders = ProcessFolders::read();
        let mut listed =
            ListedWorktree::parse_all(&Self::output(root.as_ref(), GitCall::List, None)?)
                .into_iter();
        let main = listed.next().map(|own| {
            Worktree::builder()
                .path(own.path)
                .branch(own.branch)
                .verdict(WorktreeVerdict::Main)
                .build()
        });
        main.map(Ok)
            .into_iter()
            .chain(listed.map(|worktree| Self::judged(worktree, &folders)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    /// How long the process kept inside a worktree sleeps, ended before then.
    const OCCUPANT_SECONDS: &str = "60";

    /// A scratch folder holding a repository, its remote and a worktree.
    struct Scratch {
        /// The folder every path below lives in.
        dir: TempDir,
    }

    impl Scratch {
        /// A repository with one commit pushed to a bare remote.
        fn pushed() -> Self {
            let scratch = Self {
                dir: TempDir::new().unwrap(),
            };
            let remote = scratch.dir.path().join("remote.git");
            fs::create_dir(&remote).unwrap();
            scratch.git(&remote, &["init", "--bare", "-q"]);
            let repo = scratch.repo();
            fs::create_dir(&repo).unwrap();
            scratch.git(&repo, &["init", "-q", "-b", "main"]);
            scratch.commit(&repo, "one");
            scratch.git(&repo, &["remote", "add", "origin", "../remote.git"]);
            scratch.git(&repo, &["push", "-q", "origin", "main"]);
            scratch
        }

        /// The repository's folder.
        fn repo(&self) -> std::path::PathBuf {
            self.dir.path().join("repo")
        }

        /// The linked worktree's folder.
        fn linked(&self) -> std::path::PathBuf {
            self.dir.path().join("linked")
        }

        /// Runs git in the existing `folder` with `args`, failing the test
        /// on error.
        fn git(&self, folder: &Path, args: &[&str]) {
            let output = Command::new(GIT)
                .arg(FOLDER_OPTION)
                .arg(folder)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }

        /// Commits a file named `name` in `folder`.
        fn commit(&self, folder: &Path, name: &str) {
            fs::write(folder.join(name), name).unwrap();
            self.git(folder, &["add", name]);
            self.git(folder, &["commit", "-q", "-m", name]);
        }

        /// The verdict of the linked worktree, judged now.
        fn verdict(&self) -> WorktreeVerdict {
            let root = ProjectRoot::try_new(self.repo().canonicalize().unwrap()).unwrap();
            let listed = GitWorktrees.list(&root).unwrap();
            listed[1].verdict()
        }
    }

    /// The project's own checkout is listed first as main; a linked worktree
    /// is safe while clean and pushed, dirty with a change, and unpushed once
    /// it commits.
    #[test]
    fn a_linked_worktree_is_judged_by_its_changes_and_commits() {
        let scratch = Scratch::pushed();
        scratch.git(&scratch.repo(), &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feat",
            "../linked",
        ]);
        let root = ProjectRoot::try_new(scratch.repo().canonicalize().unwrap()).unwrap();

        assert_eq!(
            GitWorktrees.list(&root).unwrap()[0].verdict(),
            WorktreeVerdict::Main
        );
        assert_eq!(scratch.verdict(), WorktreeVerdict::Safe);

        let draft = scratch.linked().join("draft");
        fs::write(&draft, "x").unwrap();
        assert_eq!(scratch.verdict(), WorktreeVerdict::Dirty);
        fs::remove_file(&draft).unwrap();

        scratch.commit(&scratch.linked(), "two");
        assert_eq!(scratch.verdict(), WorktreeVerdict::Unpushed);
    }

    /// A clean, pushed worktree a process works in is in use, not safe, and
    /// is safe again once the process ends.
    #[test]
    fn a_process_inside_keeps_a_clean_worktree_in_use() {
        let scratch = Scratch::pushed();
        scratch.git(&scratch.repo(), &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feat",
            "../linked",
        ]);
        let mut occupant = Command::new("sleep")
            .arg(OCCUPANT_SECONDS)
            .current_dir(scratch.linked())
            .spawn()
            .unwrap();

        let busy = scratch.verdict();
        occupant.kill().unwrap();
        occupant.wait().unwrap();

        assert_eq!(busy, WorktreeVerdict::InUse);
        assert_eq!(scratch.verdict(), WorktreeVerdict::Safe);
    }

    /// The verdicts of every linked worktree, judged now.
    fn verdicts(scratch: &Scratch) -> Vec<WorktreeVerdict> {
        let root = ProjectRoot::try_new(scratch.repo().canonicalize().unwrap()).unwrap();
        GitWorktrees
            .list(&root)
            .unwrap()
            .iter()
            .skip(1)
            .map(Worktree::verdict)
            .collect()
    }

    /// A worktree whose folder was deleted by hand is listed missing, a
    /// locked one locked, and a path holding a newline is read whole, none of
    /// which stops the listing.
    #[test]
    fn missing_locked_and_oddly_named_worktrees_are_listed() {
        let scratch = Scratch::pushed();
        let repo = scratch.repo();
        scratch.git(&repo, &["worktree", "add", "-q", "-b", "gone", "../gone"]);
        fs::remove_dir_all(scratch.dir.path().join("gone")).unwrap();
        scratch.git(&repo, &["worktree", "add", "-q", "-b", "held", "../held"]);
        scratch.git(&repo, &["worktree", "lock", "../held"]);
        scratch.git(&repo, &[
            "worktree",
            "add",
            "-q",
            "-b",
            "odd",
            "../odd\nname",
        ]);

        let verdicts = verdicts(&scratch);

        assert!(verdicts.contains(&WorktreeVerdict::Missing), "{verdicts:?}");
        assert!(verdicts.contains(&WorktreeVerdict::Locked), "{verdicts:?}");
        assert!(verdicts.contains(&WorktreeVerdict::Safe), "{verdicts:?}");
        assert_eq!(verdicts.len(), 3);
    }
}
