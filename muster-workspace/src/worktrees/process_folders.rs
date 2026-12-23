use std::path::{Path, PathBuf};

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// The working folders of the processes running now, read once, so each
/// worktree is checked against one reading.
#[derive(Debug, Default)]
pub(super) struct ProcessFolders {
    /// The folder of every process whose folder could be read.
    folders: Vec<PathBuf>,
}

impl ProcessFolders {
    /// The working folders of every process visible to this user.
    pub(super) fn read() -> Self {
        let mut system = System::new();
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_cwd(UpdateKind::Always),
        );
        Self {
            folders: system
                .processes()
                .values()
                .filter_map(|process| process.cwd().map(Path::to_path_buf))
                .collect(),
        }
    }

    /// Whether a process works in `worktree` or a folder inside it.
    pub(super) fn run_inside(&self, worktree: &Path) -> bool {
        self.folders
            .iter()
            .any(|folder| folder.starts_with(worktree))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A process working in the worktree or below it holds it; a sibling
    /// whose name only begins the same does not.
    #[test]
    fn a_folder_inside_holds_the_worktree_and_a_namesake_does_not() {
        let folders = ProcessFolders {
            folders: vec!["/wt/repo-a/src".into(), "/wt/repo-ab".into()],
        };

        assert!(folders.run_inside(Path::new("/wt/repo-a")));
        assert!(!folders.run_inside(Path::new("/wt/repo-c")));
        assert!(!ProcessFolders::default().run_inside(Path::new("/wt/repo-a")));
        assert!(folders.run_inside(Path::new("/wt/repo-ab")));
    }

    /// The reading includes this very test process, which works in a folder.
    #[test]
    fn the_reading_sees_this_process() {
        let here = std::env::current_dir().unwrap();

        assert!(ProcessFolders::read().run_inside(&here));
    }
}
