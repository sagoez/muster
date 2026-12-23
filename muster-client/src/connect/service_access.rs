use std::time::Duration;

use muster_domain::value::{ProcessName, ProjectRoot};
use muster_protocol::service::{Notice, ProjectStatus, ServiceRequest};

use crate::{
    connect::{asked::Asked, service_client::ServiceClient},
    failure::client_error::ClientError,
    startup::service_status::ServiceStatus,
};

/// Driven port: how a driver reaches the muster service, injected so a test
/// runs without ever touching the user's real service socket.
pub trait ServiceAccess: Send + Sync {
    /// A client of the service, starting or replacing it as needed.
    ///
    /// # Errors
    /// Returns a [`ClientError`] when the service cannot be reached.
    fn connect(&self) -> Result<ServiceClient, ClientError>;

    /// The status of `project` when a running service has it loaded,
    /// without starting the service.
    ///
    /// # Errors
    /// Returns a [`ClientError`] when a service holds the socket but does
    /// not answer.
    fn loaded_status(&self, project: &ProjectRoot) -> Result<Option<ProjectStatus>, ClientError>;

    /// The recent notices a running service raised about `project` and
    /// itself, oldest first, without starting the service; none when no
    /// service runs.
    ///
    /// # Errors
    /// Returns a [`ClientError`] when a service holds the socket but does
    /// not answer.
    fn running_notices(&self, project: &ProjectRoot) -> Result<Option<Vec<Notice>>, ClientError>;

    /// Whether the service runs, its version and the projects it has
    /// loaded, without starting or replacing it.
    ///
    /// # Errors
    /// Returns a [`ClientError`] when a service holds the socket but does
    /// not answer.
    fn status(&self) -> Result<ServiceStatus, ClientError>;

    /// Asks the service to exit, leaving every process running. Returns
    /// whether a service was running.
    ///
    /// # Errors
    /// Returns a [`ClientError`] when the service does not exit in time.
    fn stop(&self) -> Result<bool, ClientError>;

    /// Sends `request` to a service that is running, best effort, never
    /// starting one.
    fn notify(&self, request: &ServiceRequest);

    /// Sends `request` to a running service of this version and returns its
    /// answer, never starting or replacing one; otherwise says whether a
    /// service of another version runs, one is being started, or none is.
    ///
    /// # Errors
    /// Returns a [`ClientError`] when a service holds the socket but does
    /// not answer in time.
    fn ask_if_running(&self, request: &ServiceRequest) -> Result<Asked, ClientError>;

    /// [`Self::ask_if_running`] for a request the service answers only after
    /// waiting up to `wait`; the answer is awaited that long beyond the
    /// ask's own bound.
    ///
    /// # Errors
    /// Returns a [`ClientError`] when a service holds the socket but does
    /// not answer in time.
    fn ask_waiting_if_running(
        &self,
        request: &ServiceRequest,
        wait: Duration,
    ) -> Result<Asked, ClientError>;

    /// Whether a service that already runs has
    /// `project` loaded and lists `name` as possibly running. It never starts
    /// the service, and an answer it cannot get reads as not running, since this
    /// only tells a caller whether an edit it already made waits for a restart.
    fn runs_now(&self, project: &ProjectRoot, name: &ProcessName) -> bool {
        self.loaded_status(project)
            .ok()
            .flatten()
            .is_some_and(|status| {
                status.processes().iter().any(|process| {
                    process.name().key() == name.key() && process.state().may_be_running()
                })
            })
    }
}
