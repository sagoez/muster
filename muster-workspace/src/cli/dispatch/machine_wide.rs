use strum::Display;

use crate::cli::{
    command_line::invocation::Invocation, failure::error::CliError,
    present::answer_form::AnswerForm,
};

/// What a command acts on that no one project owns, each worded as why the
/// command refuses the global --project.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Display)]
pub(super) enum MachineWide {
    /// muster's settings.
    #[strum(
        serialize = "settings are for every project on this machine, so `muster config` takes no \
            --project; `muster projects set` changes one project's idle stop"
    )]
    Settings,
    /// The service.
    #[strum(
        serialize = "one service runs every project on this machine, so `muster service` takes no \
            --project; `muster down` stops one project's processes"
    )]
    Service,
    /// The list of registered projects.
    #[strum(
        serialize = "`muster projects` lists every registered project, so it takes no --project"
    )]
    Projects,
}

impl MachineWide {
    /// Fails the command, as JSON with `json`, when `invocation` names a
    /// project it would otherwise ignore.
    pub(super) fn refuse_project(self, invocation: &Invocation<'_>, json: bool) {
        if invocation.project_flag().is_some() {
            AnswerForm::of(json).fail(&CliError::Usage(self.to_string()));
        }
    }
}
