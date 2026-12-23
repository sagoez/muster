//! The probes of what the database holds.

use std::sync::Arc;

use muster_client::ProjectTarget;
use muster_domain::{
    config::{ConfigError, ProcessSpec, Stack},
    port::{LocalState, ProjectStore, StackStore},
    text::{ListForm, ValueList},
    value::printable,
};

use crate::cli::{
    diagnose::{doctor_check::DoctorCheck, probe::Probe, probes::DETAIL_SEPARATOR},
    failure::{error::CliError, error_chain::ErrorChain},
    status::COLUMN_GAP,
};

/// The database probe when the database opens and its settings read.
const DATABASE_OK: &str = "opens at the current schema, settings valid";
/// The current-folder probe outside every project.
const NO_PROJECT_HERE: &str = "not inside a project; `muster projects add` registers this \
                               folder, and `muster add` starts one with a process";
/// The processes probe when every stored process reads.
const PROCESSES_OK: &str = "every stored process reads";
/// What to do about projects whose stored processes do not read.
const INVALID_HINT: &str = "`muster projects rm <name> --yes` forgets them";
/// What to do about registered folders that are gone.
const GONE_HINT: &str = "`muster projects rm <name>` forgets them";
/// What to do about projects whose stored rows do not read.
const UNREADABLE_HINT: &str = "`muster projects rm <folder> --yes` forgets them";

impl Probe {
    /// Whether the database `opened` and its settings row reads.
    pub fn of_database(opened: &Result<Arc<dyn LocalState>, ConfigError>) -> Probe {
        match opened.as_ref().map(|state| state.load()) {
            Ok(Ok(_)) => Self::ok(DoctorCheck::Database, DATABASE_OK),
            Ok(Err(error)) => Self::fail(DoctorCheck::Database, ErrorChain(&error).to_string()),
            Err(error) => Self::fail(DoctorCheck::Database, ErrorChain(error).to_string()),
        }
    }

    /// How many projects are registered, failing on any whose stored row does
    /// not read, naming its folder, and warning of any whose folder is gone.
    pub fn of_projects(projects: &dyn ProjectStore) -> Probe {
        match projects.projects().and_then(|readable| {
            projects
                .unreadable_projects()
                .map(|unreadable| (readable, unreadable))
        }) {
            Ok((_, unreadable)) if !unreadable.is_empty() => {
                let named: Vec<String> = unreadable
                    .iter()
                    .map(|project| {
                        format!(
                            "{} ({})",
                            printable(&project.root().to_string_lossy()),
                            project.reason()
                        )
                    })
                    .collect();
                Self::fail(
                    DoctorCheck::Projects,
                    format!(
                        "unreadable: {}{DETAIL_SEPARATOR}{UNREADABLE_HINT}",
                        ValueList::of_values(&named).written(ListForm::Commas)
                    ),
                )
            },
            Ok((projects, _)) => {
                let gone: Vec<String> = projects
                    .iter()
                    .filter(|project| !project.root().as_ref().is_dir())
                    .map(|project| project.name().to_string())
                    .collect();
                if gone.is_empty() {
                    Self::ok(
                        DoctorCheck::Projects,
                        format!("{} registered", projects.len()),
                    )
                } else {
                    Self::warn(
                        DoctorCheck::Projects,
                        format!(
                            "folder gone for: {}{DETAIL_SEPARATOR}{GONE_HINT}",
                            ValueList::of_values(&gone).written(ListForm::Commas)
                        ),
                    )
                }
            },
            Err(error) => Self::fail(DoctorCheck::Projects, ErrorChain(&error).to_string()),
        }
    }

    /// Whether every registered project's stored processes read and may start,
    /// naming each project whose rows do not and why, and each process never
    /// started for a stored problem, with the commands that fix it.
    pub fn of_processes(projects: &dyn ProjectStore, stacks: &dyn StackStore) -> Probe {
        let projects = match projects.projects() {
            Ok(projects) => projects,
            Err(error) => {
                return Self::fail(DoctorCheck::Processes, ErrorChain(&error).to_string());
            },
        };
        let mut invalid = Vec::new();
        let mut never_started = Vec::new();
        for project in &projects {
            match stacks.stack(project.root()) {
                Ok(stack) => never_started.extend(
                    stack
                        .iter()
                        .flat_map(Stack::processes)
                        .filter_map(ProcessSpec::stored_problem)
                        .map(|problem| format!("in {}, {problem}", project.name())),
                ),
                Err(error) => invalid.push(format!("{} ({})", project.name(), ErrorChain(&error))),
            }
        }
        let mut problems = Vec::new();
        if !invalid.is_empty() {
            problems.push(format!(
                "invalid in: {}{DETAIL_SEPARATOR}{INVALID_HINT}",
                ValueList::of_values(&invalid).written(ListForm::Commas)
            ));
        }
        problems.extend(never_started);
        if problems.is_empty() {
            Self::ok(DoctorCheck::Processes, PROCESSES_OK)
        } else {
            Self::fail(
                DoctorCheck::Processes,
                printable(&problems.join(DETAIL_SEPARATOR)),
            )
        }
    }

    /// Which project the current folder belongs to, as every command finds it.
    pub fn of_this_folder(target: &Result<ProjectTarget, CliError>) -> Probe {
        match target {
            Ok(ProjectTarget::Registered(project)) => Self::ok(
                DoctorCheck::ThisFolder,
                format!(
                    "{}{COLUMN_GAP}{}",
                    project.name(),
                    project.root().as_ref().display()
                ),
            ),
            Ok(ProjectTarget::Unregistered(_)) => {
                Self::ok(DoctorCheck::ThisFolder, NO_PROJECT_HERE)
            },
            Err(error) => Self::fail(DoctorCheck::ThisFolder, ErrorChain(error).to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use muster_client::fixed_projects::FixedProjects;
    use muster_domain::{
        project::Project,
        value::{ProjectName, ProjectRoot},
    };
    use tempfile::TempDir;

    use super::*;
    use crate::cli::diagnose::probe_outcome::ProbeOutcome;

    /// A project called `name` at `root`.
    fn project(name: &str, root: &Path) -> Project {
        Project::builder()
            .root(ProjectRoot::try_new(root.to_path_buf()).unwrap())
            .name(ProjectName::try_new(name).unwrap())
            .build()
    }

    /// A registered project whose folder was deleted is named as a warning,
    /// never a failure.
    #[test]
    fn a_registered_folder_that_is_gone_is_a_warning() {
        let scratch = TempDir::new().unwrap();
        let here = scratch.path().canonicalize().unwrap();
        let probe = Probe::of_projects(&FixedProjects::new(vec![
            project("here", &here),
            project("gone", &here.join("gone")),
        ]));

        assert_eq!(probe.outcome(), ProbeOutcome::Warn);
        assert!(probe.detail().contains("gone"), "{}", probe.detail());
        let fine = Probe::of_projects(&FixedProjects::new(vec![project("here", &here)]));
        assert_eq!(fine.outcome(), ProbeOutcome::Ok);
        assert_eq!(fine.detail(), "1 registered");
    }

    /// A database that does not open fails the doctor, naming why.
    #[test]
    fn a_database_that_does_not_open_fails() {
        let probe = Probe::of_database(&Err(ConfigError::UnsupportedSchema {
            found: 9,
            supported: 1,
        }));

        assert_eq!(probe.outcome(), ProbeOutcome::Fail);
        assert!(
            probe.detail().contains("upgrade muster"),
            "{}",
            probe.detail()
        );
    }

    /// The current folder's project is named; outside one it is not a
    /// failure.
    #[test]
    fn the_current_project_is_named() {
        let root = ProjectRoot::try_new(PathBuf::from("/home/me/shop")).unwrap();
        let shop = project("shop", root.as_ref());

        assert_eq!(
            Probe::of_this_folder(&Ok(ProjectTarget::Registered(shop))).detail(),
            "shop  /home/me/shop"
        );
        assert_eq!(
            Probe::of_this_folder(&Ok(ProjectTarget::Unregistered(root))).outcome(),
            ProbeOutcome::Ok
        );
    }
}
