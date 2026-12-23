//! `muster rm`: processes removed from a project, those running stopped
//! through their stop policy by the service.

use std::time::SystemTime;

use getset::{CopyGetters, Getters};
use muster_application::StackEditor;
use muster_client::{
    Action, ActionReport, Outcome, ProcessNames, ProjectIdentityView, RemovedView, ServiceClient,
    SettleWatch, Settling,
};
use muster_domain::{
    config::{ConfigError, Stack, StartOrderError},
    coordination::Author,
    port::StackStore,
    project::Project,
    value::{ProcessName, ProcessRef},
};
use serde::Serialize;
use strum::EnumMessage;
use typed_builder::TypedBuilder;

use crate::cli::{
    failure::error::CliError,
    rows::{report::Report, row::Row, row_kind::RowKind},
    status::Title,
};

/// Opens the line naming a removed process.
const REMOVED: &str = "removed";
/// Follows a removed process that was stopped.
const STOPPED: &str = "(stopped)";
/// Between a removed process and what became of it otherwise.
const DETAIL_SEPARATOR: &str = ": ";

/// What `muster rm` did, as `--json` shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Getters, CopyGetters, TypedBuilder)]
pub struct RmView {
    /// The project the processes were removed from.
    #[getset(get = "pub")]
    project: ProjectIdentityView,
    /// Each removed process, and whether it was stopped.
    #[getset(get = "pub")]
    removed: Vec<RemovedView>,
    /// Whether a process was still running when the wait ended.
    #[serde(skip)]
    #[getset(get_copy = "pub")]
    failed: bool,
    /// What became of each, for the human report.
    #[serde(skip)]
    #[getset(get = "pub")]
    report: ActionReport,
}

/// The processes of `project` that `names` mean, checked all together
/// before anything is removed, in an order that removes each after the
/// processes among them that start after it.
///
/// # Errors
/// Returns the [`CliError`] of the first name that matches no single
/// process, and [`StartOrderError::Needed`] for one a process left in the
/// stack starts after; nothing is removed then.
pub fn removable(
    store: &dyn StackStore,
    project: &Project,
    names: &[ProcessRef],
) -> Result<Vec<ProcessName>, CliError> {
    let stack = store
        .stack(project.root())?
        .ok_or_else(|| ConfigError::UnknownProject {
            root: project.root().as_ref().clone(),
        })?;
    let mut resolved: Vec<ProcessName> = Vec::new();
    for name in names {
        let found = ProcessNames::new(project, stack.names()).resolve(name)?;
        if !resolved.iter().any(|seen| seen.key() == found.key()) {
            resolved.push(found);
        }
    }
    for name in &resolved {
        let left: Vec<ProcessName> = stack
            .dependents_of(name)
            .into_iter()
            .filter(|dependent| !holds(&resolved, dependent))
            .collect();
        if !left.is_empty() {
            return Err(ConfigError::from(StartOrderError::Needed {
                name: name.clone(),
                dependents: left,
            })
            .into());
        }
    }
    Ok(dependents_first(&stack, resolved))
}

/// `names` reordered so each comes after those among them that start after
/// it; a loop stored by hand keeps the order given for what it leaves.
fn dependents_first(stack: &Stack, mut names: Vec<ProcessName>) -> Vec<ProcessName> {
    let mut ordered = Vec::with_capacity(names.len());
    while !names.is_empty() {
        let next = names
            .iter()
            .position(|name| {
                stack
                    .dependents_of(name)
                    .iter()
                    .all(|dependent| !holds(&names, dependent))
            })
            .unwrap_or_default();
        ordered.push(names.remove(next));
    }
    ordered
}

/// Whether `names` holds `name`, by key.
fn holds(names: &[ProcessName], name: &ProcessName) -> bool {
    names.iter().any(|held| held.key() == name.key())
}

/// Removes `names` from `project`, one stored removal each, then waits for
/// the service to stop the ones that ran and reports what became of them.
/// `watch` hears what is still stopping.
///
/// # Errors
/// Returns a [`CliError`] when the service cannot be reached, a removal is
/// refused, or the wait is interrupted.
pub fn remove(
    client: &ServiceClient,
    editor: &StackEditor<'_>,
    project: &Project,
    names: &[ProcessName],
    watch: &mut dyn SettleWatch,
) -> Result<RmView, CliError> {
    let before = client.for_project(project).status()?;
    watch.ready_to_send()?;
    let sent = SystemTime::now();
    for name in names {
        editor.remove(project.root(), name, &Author::human())?;
    }
    let report = client.for_project(project).settle(
        Settling::builder()
            .action(Action::Remove)
            .before(&before)
            .names(names)
            .sent(sent)
            .build(),
        watch,
    )?;
    Ok(RmView::builder()
        .project(ProjectIdentityView::from(project))
        .removed(report.processes().iter().map(RemovedView::from).collect())
        .failed(report.failed())
        .report(report)
        .build())
}

/// The human report of `view`: one line per removed process, saying it was
/// stopped, or what kept it from stopping.
pub fn rm_rows(view: &RmView) -> Report {
    let mut rows = vec![Row::unlabeled(
        RowKind::Dim,
        view.project().root().display().to_string(),
    )];
    rows.extend(view.report().processes().iter().map(|process| {
        let outcome = process.outcome();
        let line = match outcome {
            Outcome::Stopped => format!("{REMOVED} {} {STOPPED}", process.name()),
            Outcome::WasNotRunning => format!("{REMOVED} {}", process.name()),
            Outcome::Started
            | Outcome::Restarted
            | Outcome::AlreadyRunning
            | Outcome::Exited
            | Outcome::Crashed
            | Outcome::Unsupervised
            | Outcome::Waiting
            | Outcome::StillStarting
            | Outcome::NotStarted
            | Outcome::StillStopping
            | Outcome::StillRunning
            | Outcome::Paused
            | Outcome::AlreadyPaused
            | Outcome::Resumed
            | Outcome::Unchanged
            | Outcome::Refused
            | Outcome::Gone => format!(
                "{REMOVED} {}{DETAIL_SEPARATOR}{}",
                process.name(),
                outcome.get_message().unwrap_or_default()
            ),
        };
        let kind = if outcome.is_failure() {
            RowKind::Fail
        } else {
            RowKind::Ok
        };
        Row::unlabeled(kind, line)
    }));
    Report::new(
        Title::of_action(Action::Remove, view.project().name()),
        rows,
    )
    .with_failure(view.failed())
}

#[cfg(test)]
mod tests {
    use std::{fs, iter};

    use clap::Parser;
    use muster_store::test_support::fresh_store;

    use super::{
        super::{add::add, add_args::AddArgs},
        *,
    };
    use crate::cli::command_line::{
        args::Args, command::Command, fake_ports::FakePorts, invocation::Invocation,
    };

    /// `muster add <words>` parsed.
    fn add_args(words: &[&str]) -> AddArgs {
        match Args::try_parse_from(
            iter::once("muster")
                .chain(["add"])
                .chain(words.iter().copied()),
        )
        .unwrap()
        .into_command()
        {
            Some(Command::Add(args)) => args,
            _ => panic!("add parses as add"),
        }
    }

    /// The process name or reference `raw`.
    fn named(raw: &str) -> ProcessRef {
        ProcessRef::try_new(raw).unwrap()
    }

    /// Removing a process with what starts after it, in either order, removes
    /// the dependent first; leaving that dependent behind is refused before
    /// anything is removed.
    #[test]
    fn a_removal_orders_dependents_first_and_refuses_leaving_one() {
        let (store, scratch) = fresh_store();
        let dir = scratch.path().join("shop");
        fs::create_dir_all(&dir).unwrap();
        let fakes = FakePorts::new(store);
        let invocation = Invocation::new(Some(dir.to_str().unwrap().to_string()), &fakes);
        add(&invocation, add_args(&["web", "--", "bin/web"])).unwrap();
        add(&invocation, add_args(&["db", "--", "bin/db"])).unwrap();
        add(
            &invocation,
            add_args(&["api", "--after", "db", "--", "bin/api"]),
        )
        .unwrap();
        let store = invocation.store().unwrap();
        let project = invocation.project(store.as_ref()).unwrap();

        let ordered = removable(store.as_ref(), &project, &[
            named("web"),
            named("db"),
            named("api"),
        ])
        .unwrap();
        assert_eq!(
            ordered.iter().map(ToString::to_string).collect::<Vec<_>>(),
            ["web", "api", "db"]
        );

        let refused = removable(store.as_ref(), &project, &[named("web"), named("db")])
            .map(|_| ())
            .unwrap_err();
        assert!(
            refused
                .to_string()
                .contains("'db' is in the after of 'api'"),
            "{refused}"
        );
    }
}
