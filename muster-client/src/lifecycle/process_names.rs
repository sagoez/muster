use muster_domain::{
    project::Project,
    value::{ProcessName, ProcessRef, UnresolvedProcess},
};
use muster_protocol::service::ProjectStatus;

use crate::failure::client_error::ClientError;

/// The names a typed process reference is matched against, and the project
/// they belong to.
pub struct ProcessNames<'a> {
    /// The project a refusal names.
    project: &'a Project,
    /// Every valid name.
    names: Vec<ProcessName>,
}

impl<'a> ProcessNames<'a> {
    /// `names`, the processes of `project`.
    pub fn new(project: &'a Project, names: Vec<ProcessName>) -> Self {
        Self { project, names }
    }

    /// The processes of `project` that `status` lists.
    pub fn listed(project: &'a Project, status: &ProjectStatus) -> Self {
        let names = status
            .processes()
            .iter()
            .map(|process| process.name().clone())
            .collect();
        Self::new(project, names)
    }

    /// Picks, from a listing of `project`, the process `name` means.
    pub fn pick<E: From<ClientError>>(
        project: &'a Project,
        name: &'a ProcessRef,
    ) -> impl FnOnce(&ProjectStatus) -> Result<ProcessName, E> + 'a {
        move |status| Ok(Self::listed(project, status).resolve(name)?)
    }

    /// The one of them that `name` means.
    ///
    /// # Errors
    /// Returns [`ClientError::UnknownProcess`] listing every valid name, or
    /// [`ClientError::AmbiguousProcess`].
    pub fn resolve(self, name: &ProcessRef) -> Result<ProcessName, ClientError> {
        match name.resolve(&self.names) {
            Ok(found) => Ok(found.clone()),
            Err(UnresolvedProcess::Unknown(typed)) => Err(ClientError::UnknownProcess {
                name: typed.to_string(),
                project: self.project.name().clone(),
                valid: self.names,
            }),
            Err(UnresolvedProcess::Ambiguous(typed, candidates)) => {
                Err(ClientError::AmbiguousProcess {
                    name: typed.to_string(),
                    project: self.project.name().clone(),
                    candidates,
                })
            },
        }
    }
}
