//! What the commands share: finding their project or failing at once, and
//! printing what they came to.

use std::{error::Error, process::exit};

use muster_domain::{port::LocalState, project::Project, value::ProjectRoot};

use super::dispatcher::Dispatcher;
use crate::{
    cli::{
        command_line::{CommandName, cli_exit::CliExit},
        failure::error::CliError,
        present::{
            emit::{fail_command, finish_result, written},
            presenter::Presenter,
        },
        rows::{
            answer::Answer,
            report::{Report, print_error, write_plain},
        },
    },
    error::MusterError,
};

/// The flag that answers a confirmation up front.
pub(super) const YES_FLAG: &str = "--yes";

impl Dispatcher<'_> {
    /// Prints `report`, data a command answers with, as plain lines on stdout
    /// even at a terminal, so it reads and pastes as it is.
    pub(super) fn show(report: &Report) {
        written(write_plain(
            report,
            &mut anstream::stdout(),
            &mut anstream::stderr(),
            false,
        ));
    }

    /// Prints `error` to stderr in the CLI's voice and exits with the code its
    /// kind documents: a command's own failure by its kind, stored state that
    /// cannot be used as invalid input, anything else as a failed action.
    pub(super) fn fail_with(error: &(dyn Error + 'static)) -> ! {
        print_error(error);
        let code = if let Some(error) = error.downcast_ref::<CliError>() {
            CliExit::from(error.kind())
        } else if let Some(MusterError::Config(_)) = error.downcast_ref::<MusterError>() {
            CliExit::InvalidInput
        } else {
            CliExit::ActionFailed
        };
        exit(code.code());
    }

    /// Ends a hidden entry point: quietly on success, in the CLI's voice on
    /// failure.
    pub(super) fn internal(result: Result<(), MusterError>) {
        if let Err(error) = result {
            Self::fail_with(&error);
        }
    }

    /// The registered project the invocation acts on, or the command fails at
    /// once, before anything else is done.
    pub(super) fn project_or_fail(&self, json: bool) -> Project {
        match self
            .invocation
            .store()
            .and_then(|store| self.invocation.project(store.as_ref()))
        {
            Ok(project) => project,
            Err(error) => fail_command(json, &error),
        }
    }

    /// `project` when a command's next step must name it: the command named it
    /// with `-p`, or ran outside its folder, so a bare `muster logs` there would
    /// not find it.
    pub(super) fn project_to_name<'a>(&self, project: &'a Project) -> Option<&'a Project> {
        let named = self.invocation.project_flag().is_some()
            || self
                .invocation
                .cwd()
                .map_or(true, |cwd| !cwd.starts_with(project.root().as_ref()));
        named.then_some(project)
    }

    /// `presenter`, once `check` says it can ask the question a command needs
    /// when `needed`; otherwise the command fails at once, before it reaches
    /// the service.
    pub(super) fn asking_first(
        presenter: Presenter,
        json: bool,
        needed: bool,
        check: impl FnOnce(Presenter) -> Result<(), CliError>,
    ) -> Presenter {
        if needed && let Err(error) = check(presenter) {
            fail_command(json, &error);
        }
        presenter
    }

    /// Runs the coordination command `name` on the invocation's project,
    /// printing its rows titled after it as data, or its JSON with `json`.
    pub(super) fn with_root(
        &self,
        json: bool,
        name: CommandName,
        command: impl FnOnce(&dyn LocalState, &ProjectRoot) -> Result<Answer, CliError>,
    ) {
        let result = self.invocation.store().and_then(|store| {
            let project = self.invocation.project(store.as_ref())?;
            command(store.as_ref(), project.root())
        });
        Self::print_answer(json, name, result);
    }

    /// Prints what the command `name` answered: its rows titled after it, or
    /// its JSON with `json`, or its failure.
    pub(super) fn print_answer(json: bool, name: CommandName, result: Result<Answer, CliError>) {
        match result {
            Ok(answer) => finish_result(json, *answer.failed(), answer.json(), |_| {
                Self::show(&Report::new(name.invocation(), answer.rows().clone()));
            }),
            Err(error) => fail_command(json, &error),
        }
    }
}
