use std::{io, path::PathBuf};

use getset::Getters;
use muster_client::{ProjectIdentityView, ProjectTarget, ServiceAccess};
use muster_domain::{
    config::{ImportMode, ImportPlan, ProcessSpec, Stack},
    port::{LocalState, StackStore},
    value::{ProcessName, ProjectRoot},
};
use muster_os::{
    bounded_read::{read_bounded, read_capped},
    path::resolved,
};
use typed_builder::TypedBuilder;

use super::{import_view::ImportView, imported_run::ImportedRun};
use crate::{
    cli::{
        command_line::invocation::Invocation, failure::error::CliError,
        transfer::stack_path::StackPath,
    },
    exchange::{EntryError, ExchangeError, read_stack_file},
};

/// Names stdin as the file read.
const STDIN_NAME: &str = "stdin";
/// Largest stack file import reads; a real stack is a few kilobytes.
const MAX_STACK_FILE_BYTES: u64 = 1024 * 1024;

/// A stack file read and checked whole, ready to plan against a project.
#[derive(Debug, Clone, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct StackRead {
    /// The project it goes into.
    target: ProjectTarget,
    /// The processes it defines.
    processes: Vec<ProcessSpec>,
}

impl StackRead {
    /// Reads and checks the whole stack file `file` (the project's stack file
    /// when absent, stdin for `-`) before anything is planned. Only a regular
    /// file, or stdin, of at most [`MAX_STACK_FILE_BYTES`] is read.
    ///
    /// # Errors
    /// Returns [`CliError::ReadFile`] or [`CliError::StackFile`] for a file that
    /// cannot be read or is not a stack, or the [`CliError`] of a project that
    /// cannot be resolved.
    pub fn of(
        invocation: &Invocation<'_>,
        store: &dyn LocalState,
        file: Option<&str>,
    ) -> Result<Self, CliError> {
        let target = invocation.registering_target(store)?;
        let (path, text) = match StackPath::of(invocation, target.root().as_ref(), file)? {
            StackPath::Stdio => (
                PathBuf::from(STDIN_NAME),
                read_capped(io::stdin().lock(), MAX_STACK_FILE_BYTES),
            ),
            StackPath::File(path) => {
                let text = read_bounded(&path, MAX_STACK_FILE_BYTES);
                (path, text)
            },
        };
        let text = text.map_err(|source| CliError::ReadFile {
            path: path.clone(),
            source,
        })?;
        let processes = read_stack_file(&text)
            .and_then(|processes| Self::stay_inside(target.root(), processes))
            .map_err(|source| CliError::StackFile { path, source })?;
        Ok(Self::builder().target(target).processes(processes).build())
    }

    /// What importing it under `mode` would change against the project's
    /// current stack; every process of a folder that is not a project is added.
    ///
    /// # Errors
    /// Returns the [`CliError::Config`] of a conflict, a duplicate name, or a
    /// stack that cannot be read.
    pub fn plan(&self, store: &dyn StackStore, mode: ImportMode) -> Result<ImportPlan, CliError> {
        match store.stack(self.target.root())? {
            Some(stack) => Ok(stack.plan_import(&self.processes, mode)?),
            None => {
                Stack::check_unique(&self.processes)?;
                Ok(ImportPlan::builder()
                    .added(
                        self.processes
                            .iter()
                            .map(|spec| spec.name().clone())
                            .collect(),
                    )
                    .updated(Vec::new())
                    .removed(Vec::new())
                    .build())
            },
        }
    }

    /// `plan` as `--dry-run` reports it, against `store`'s current stack, each
    /// removed process marked stopped when the running service, if any, has it
    /// running.
    ///
    /// # Errors
    /// Returns the [`CliError`] of a stack that cannot be read.
    pub fn dry_run(
        &self,
        store: &dyn StackStore,
        service: &dyn ServiceAccess,
        plan: &ImportPlan,
    ) -> Result<ImportView, CliError> {
        let root = self.target.root();
        let current = store.stack(root)?;
        Ok(ImportView::builder()
            .project(self.identity())
            .registered(None)
            .would_register(matches!(self.target, ProjectTarget::Unregistered(_)))
            .added(plan.added().clone())
            .updated(plan.updated().clone())
            .removed(ImportView::removals(plan.removed(), |name| {
                service.runs_now(root, name)
            }))
            .runs(self.runs(current.as_ref(), plan))
            .dry_run(true)
            .failed(false)
            .build())
    }

    /// What each process `plan` adds or changes runs as the file defines
    /// it, with what a changed one ran in `current`, the project's stack
    /// before.
    pub fn runs(&self, current: Option<&Stack>, plan: &ImportPlan) -> Vec<ImportedRun> {
        let added = plan.added().iter().filter_map(|name| {
            self.defined(name)
                .map(|spec| ImportedRun::builder().spec(spec).before(None).build())
        });
        let updated = plan.updated().iter().filter_map(|name| {
            self.defined(name).map(|spec| {
                ImportedRun::builder()
                    .spec(spec)
                    .before(current.and_then(|stack| stack.process(name)).cloned())
                    .build()
            })
        });
        added.chain(updated).collect()
    }

    /// The process `name` as the file defines it.
    fn defined(&self, name: &ProcessName) -> Option<ProcessSpec> {
        self.processes
            .iter()
            .find(|spec| spec.name().key() == name.key())
            .cloned()
    }

    /// The project it goes into, or the one registering its folder would
    /// make.
    fn identity(&self) -> Option<ProjectIdentityView> {
        match &self.target {
            ProjectTarget::Registered(project) => Some(ProjectIdentityView::from(project)),
            ProjectTarget::Unregistered(root) => self.target.name().map(|name| {
                ProjectIdentityView::builder()
                    .name(name)
                    .root(root.as_ref().clone())
                    .build()
            }),
        }
    }

    /// `processes`, refusing the first whose working directory, followed through
    /// its symlinks, leads outside `root`: a file that passes as relative must
    /// not run a process in `/etc` through `sub/link`.
    ///
    /// # Errors
    /// Returns [`ExchangeError::Entry`] naming that process.
    fn stay_inside(
        root: &ProjectRoot,
        processes: Vec<ProcessSpec>,
    ) -> Result<Vec<ProcessSpec>, ExchangeError> {
        let escaping = processes.iter().enumerate().find_map(|(index, spec)| {
            let dir = spec.working_dir().as_ref()?;
            let resolved = resolved(&root.as_ref().join(dir));
            (!root.contains(&resolved)).then(|| ExchangeError::Entry {
                index,
                name: Some(spec.name().to_string()),
                source: EntryError::WorkingDirLeavesRoot {
                    dir: dir.clone(),
                    resolved,
                },
            })
        });
        match escaping {
            Some(error) => Err(error),
            None => Ok(processes),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::fs::symlink};

    use tempfile::TempDir;

    use super::*;
    use crate::cli::transfer::import::testing::spec;

    /// A working directory that is relative as written but leads out of the
    /// root through a symlink is refused; one that stays inside, or does not
    /// exist yet, is kept.
    #[test]
    fn a_working_dir_through_a_symlink_out_of_the_root_is_refused() {
        let scratch = TempDir::new().unwrap();
        let base = scratch.path().canonicalize().unwrap();
        let root_dir = base.join("shop");
        fs::create_dir_all(root_dir.join("sub/inside")).unwrap();
        fs::create_dir_all(base.join("outside")).unwrap();
        symlink(base.join("outside"), root_dir.join("sub/link")).unwrap();
        let root = ProjectRoot::try_new(root_dir).unwrap();

        let refused = StackRead::stay_inside(&root, vec![
            spec("ok", "true", Some("sub/inside")),
            spec("evil", "true", Some("sub/link/deeper")),
        ])
        .unwrap_err();
        assert!(matches!(
            refused,
            ExchangeError::Entry {
                index: 1,
                source: EntryError::WorkingDirLeavesRoot { ref resolved, .. },
                ..
            } if *resolved == base.join("outside/deeper")
        ));
        assert_eq!(
            StackRead::stay_inside(&root, vec![spec("new", "true", Some("not/yet"))])
                .unwrap()
                .len(),
            1
        );
    }
}
