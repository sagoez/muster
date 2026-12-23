//! `muster view`: the page, served until interrupted.

use std::process::exit;

use muster_client::OpenedState;
use muster_domain::value::{LocalPort, ProjectName};

use super::ending::fail_with;
use crate::cli::{
    command_line::{cli_exit::CliExit, invocation::Invocation},
    failure::error::CliError,
    present::emit::{emit_line, fail_command},
    rows::report::print_note,
    view::{view_launch::ViewLaunch, view_started::ViewStarted},
};

/// What `muster view` prints after its address.
const VIEW_STOP_HINT: &str = "Press Ctrl-C to stop.";

/// Serves `muster view` on `port`, or a free one, until interrupted: prints
/// its address first, then how to stop it, and opens the browser unless
/// `no_open`, saying so when that failed. The page opens on the floor of
/// the project `--project` or `MUSTER_PROJECT` names, which must be
/// registered, else on the one holding the current folder. A Ctrl-C ends
/// it as interrupted; a terminate or hangup ends it by that signal, as
/// `attach` does, so its parent sees the signal.
pub(super) fn view(invocation: &Invocation<'_>, port: Option<LocalPort>, no_open: bool) {
    let cwd = invocation
        .cwd()
        .unwrap_or_else(|error| fail_command(false, &error));
    let floor = view_floor(invocation).unwrap_or_else(|error| fail_command(false, &error));
    let launch = ViewLaunch::builder()
        .port(port)
        .open(!no_open)
        .cwd(cwd)
        .floor(floor)
        .build();
    match invocation.ports().serve_view(launch, &announce_view) {
        Ok(Some(signal)) => {
            let _ = signal.resend();
            exit(CliExit::ActionFailed.code());
        },
        Ok(None) => exit(CliExit::Interrupted.code()),
        Err(error) => fail_with(&error),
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
fn view_floor(invocation: &Invocation<'_>) -> Result<Option<ProjectName>, CliError> {
    let Some(named) = invocation.project_named() else {
        return Ok(None);
    };
    let store = match invocation.ports().existing_state()? {
        OpenedState::Current(store) => store,
        OpenedState::Absent => return Err(CliError::UnknownProject(named)),
        OpenedState::Older => return Err(CliError::OlderState(named)),
    };
    Ok(Some(invocation.project(store.as_ref())?.name().clone()))
}

/// Prints the view's address and how to stop it, and warns on stderr why
/// the browser did not open when it did not.
fn announce_view(started: &ViewStarted) {
    emit_line(started.url());
    emit_line(VIEW_STOP_HINT);
    if let Some(note) = started.browser_note() {
        print_note(&note);
    }
}
