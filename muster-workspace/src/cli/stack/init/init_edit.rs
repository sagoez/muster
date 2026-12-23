use getset::Getters;
use muster_application::StackEditor;
use muster_client::ProjectIdentityView;
use muster_domain::{
    config::{ImportMode, ProcessDraft, ProcessSpec},
    port::SettingsStore,
    value::{ProcessName, ProjectRoot},
};
use typed_builder::TypedBuilder;

use crate::{cli::failure::error::CliError, detect::Candidate};

/// Opens the outro of an interactive `init`.
const ADDED: &str = "added";
/// One process, counted.
const PROCESS: &str = "process";
/// Several processes, counted.
const PROCESSES: &str = "processes";
/// How what was added starts, when it autostarts.
const UP_HINT: &str = "`muster up` starts them";
/// How what was added starts, when it does not.
const START_HINT: &str = "`muster start <name>` starts one";

/// What adds the processes chosen of an offer to its project.
#[derive(TypedBuilder)]
pub struct InitEdit<'a> {
    /// Where the defaults of a new process are read.
    settings: &'a dyn SettingsStore,
    /// What writes the project's stack.
    editor: &'a StackEditor<'a>,
    /// The project's folder.
    root: &'a ProjectRoot,
    /// Whether `muster up` starts them; the default when not asked.
    autostart: Option<bool>,
}

impl InitEdit<'_> {
    /// Adds `chosen` in one transaction, registering the project when new.
    ///
    /// # Errors
    /// Returns the [`CliError`] of a name the project took meanwhile or a
    /// store that cannot be written.
    pub fn add(&self, chosen: &[Candidate]) -> Result<InitAdded, CliError> {
        if chosen.is_empty() {
            return Ok(InitAdded::default());
        }
        let defaults = self.settings.load()?.process_defaults();
        let specs: Vec<ProcessSpec> = chosen
            .iter()
            .map(|candidate| {
                ProcessDraft::builder()
                    .name(candidate.name().clone())
                    .command(candidate.command().clone())
                    .autostart(self.autostart)
                    .build()
                    .complete(&defaults)
            })
            .collect();
        let (registration, plan) = self.editor.import(self.root, &specs, ImportMode::Strict)?;
        let registered = registration
            .newly_registered()
            .then(|| ProjectIdentityView::from(registration.project()));
        Ok(InitAdded::builder()
            .added(plan.added().clone())
            .registered(registered)
            .build())
    }
}

/// What `muster init` added.
#[derive(Clone, Debug, Default, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct InitAdded {
    /// The processes added.
    added: Vec<ProcessName>,
    /// The project, when adding them registered it.
    registered: Option<ProjectIdentityView>,
}

impl InitAdded {
    /// How an interactive `init` ends once they were added, `autostart` or
    /// not.
    pub fn outro(&self, autostart: bool) -> String {
        let count = self.added.len();
        let noun = if count == 1 { PROCESS } else { PROCESSES };
        let hint = if autostart { UP_HINT } else { START_HINT };
        format!("{ADDED} {count} {noun}; {hint}")
    }
}
