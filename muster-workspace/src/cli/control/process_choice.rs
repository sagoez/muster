use muster_client::{ProcessNames, ServiceClient};
use muster_domain::{
    process::ProcessState,
    project::Project,
    value::{ProcessName, ProcessRef},
};
use muster_protocol::service::{ProcessStatus, ProjectStatus};
use typed_builder::TypedBuilder;

use crate::cli::{failure::error::CliError, present::presenter::Presenter};

/// Which process of a project a command is for: the one it names, or the one
/// a person chooses when it names none.
#[derive(Clone, Copy, Debug, TypedBuilder)]
pub struct ProcessChoice<'a> {
    /// The project.
    project: &'a Project,
    /// The process the command names, if any.
    name: Option<&'a ProcessRef>,
    /// Asks the person.
    presenter: Presenter,
}

impl ProcessChoice<'_> {
    /// The process named, or chosen among all of them, from `status`, a
    /// listing of the project.
    ///
    /// # Errors
    /// Returns a [`CliError`] when the name matches no single process, or no
    /// process was chosen.
    pub fn among(self, status: &ProjectStatus) -> Result<ProcessName, CliError> {
        match self.name {
            Some(name) => Ok(ProcessNames::listed(self.project, status).resolve(name)?),
            None => {
                let candidates: Vec<&ProcessStatus> = status.processes().iter().collect();
                self.presenter
                    .choose_process(&candidates, self.project.name())
            },
        }
    }

    /// The process named, or chosen among all of them, as `client`'s service
    /// lists the project.
    ///
    /// # Errors
    /// Returns a [`CliError`] when the service cannot be reached, or as
    /// [`Self::among`] does.
    pub fn listed_by(self, client: &ServiceClient) -> Result<ProcessName, CliError> {
        self.among(&client.for_project(self.project).status()?)
    }

    /// The process named, or chosen among the running ones only.
    ///
    /// # Errors
    /// Returns [`CliError::NothingRunning`] when there is none to choose, or
    /// another [`CliError`] when the service cannot be reached, the name
    /// matches no single process, or no process was chosen.
    pub fn running(self, client: &ServiceClient) -> Result<ProcessName, CliError> {
        if self.name.is_some() {
            return self.listed_by(client);
        }
        let status = client.for_project(self.project).status()?;
        let running: Vec<&ProcessStatus> = status
            .processes()
            .iter()
            .filter(|process| {
                matches!(
                    process.state(),
                    ProcessState::Running | ProcessState::Paused
                )
            })
            .collect();
        if running.is_empty() {
            return Err(CliError::NothingRunning(self.project.name().clone()));
        }
        self.presenter.choose_process(&running, self.project.name())
    }
}
