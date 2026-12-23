use muster_client::ServiceClient;
use muster_domain::{
    project::Project,
    value::{DetachKey, ProcessName},
};
use typed_builder::TypedBuilder;

use crate::cli::{
    failure::error::CliError,
    session::{
        attach::AttachSession,
        host::host_terminal::HostTerminal,
        pump::{announce::Announce, attach_end::AttachEnd},
        signals::host_signals::HostSignals,
    },
};

/// An attach `muster` was asked for, before the process is reached.
#[derive(TypedBuilder)]
pub struct Attachment {
    /// The process, by its exact name.
    name: ProcessName,
    /// The terminal to take over.
    terminal: HostTerminal,
    /// Whether keystrokes and resizes are kept from the process.
    read_only: bool,
    /// The key that ends it.
    detach: DetachKey,
    /// Says which process it attached to and how to detach, once the process
    /// is reached and before the terminal is taken over.
    announce: Announce,
}

impl Attachment {
    /// Attaches to the process, one of `project`, until the session ends. The
    /// holder counts the session for the service, so nothing is noted here.
    ///
    /// # Errors
    /// Returns [`CliError::Client`] when the process does not run, or the
    /// session's failure.
    pub fn run(self, client: ServiceClient, project: &Project) -> Result<AttachEnd, CliError> {
        let target = client.for_project(project).locate(&self.name)?;
        AttachSession::new(
            self.name,
            self.terminal,
            Box::new(HostSignals::default()),
            self.announce,
        )
        .run(target, self.read_only, self.detach)
    }
}
