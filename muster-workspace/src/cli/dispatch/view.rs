//! `muster view`: the page, served until interrupted.

use std::process::exit;

use muster_client::OpenedState;
use muster_domain::value::{LocalPort, ProjectName};

use super::dispatcher::Dispatcher;
use crate::cli::{
    command_line::cli_exit::CliExit,
    failure::error::CliError,
    present::{answer_form::AnswerForm, output::Output},
    rows::row::Row,
    view::{view_launch::ViewLaunch, view_started::ViewStarted},
};

/// What `muster view` prints after its address.
const VIEW_STOP_HINT: &str = "Press Ctrl-C to stop.";

impl Dispatcher<'_> {
    /// Serves `muster view` on `port`, or a free one, until interrupted: prints
    /// its address first, then how to stop it, and opens the browser unless
    /// `no_open`, saying so when that failed. The page opens on the floor of
    /// the project `--project` or `MUSTER_PROJECT` names, which must be
    /// registered, else on the one holding the current folder. A Ctrl-C ends
    /// it as interrupted; a terminate or hangup ends it by that signal, as
    /// `attach` does, so its parent sees the signal.
    pub(super) fn view(&self, port: Option<LocalPort>, no_open: bool) {
        let cwd = self
            .invocation
            .cwd()
            .unwrap_or_else(|error| AnswerForm::Lines.fail(&error));
        let floor = self
            .view_floor()
            .unwrap_or_else(|error| AnswerForm::Lines.fail(&error));
        let launch = ViewLaunch::builder()
            .port(port)
            .open(!no_open)
            .cwd(cwd)
            .floor(floor)
            .build();
        match self
            .invocation
            .ports()
            .serve_view(launch, &Self::announce_view)
        {
            Ok(Some(signal)) => {
                let _ = signal.resend();
                exit(CliExit::ActionFailed.code());
            },
            Ok(None) => exit(CliExit::Interrupted.code()),
            Err(error) => Self::fail_with(&error),
        }
    }

    /// The registered project `--project` or `MUSTER_PROJECT` names, resolved
    /// by the rule every command follows, as `muster view` opens on it; none
    /// when neither names one, as the page then opens on the project holding
    /// the current folder itself. The state is only read, so a view never
    /// creates a database.
    ///
    /// # Errors
    /// Returns [`CliError::UnknownProject`] when no registered project, or no
    /// database at all, matches it, [`CliError::OlderState`] while an older
    /// muster's database waits for its migration, or the [`CliError`] of a
    /// state that cannot be read.
    fn view_floor(&self) -> Result<Option<ProjectName>, CliError> {
        let Some(named) = self.invocation.project_named() else {
            return Ok(None);
        };
        let store = match self.invocation.ports().existing_state()? {
            OpenedState::Current(store) => store,
            OpenedState::Absent => return Err(CliError::UnknownProject(named)),
            OpenedState::Older => return Err(CliError::OlderState(named)),
        };
        Ok(Some(
            self.invocation.project(store.as_ref())?.name().clone(),
        ))
    }

    /// Prints the view's address and how to stop it, and warns on stderr why
    /// the browser did not open when it did not.
    fn announce_view(started: &ViewStarted) {
        Output::Line(started.url()).emit();
        Output::Line(VIEW_STOP_HINT).emit();
        if let Some(note) = started.browser_note() {
            Row::warning(&note).print_on_stderr();
        }
    }
}
