use getset::{CopyGetters, Getters};
use muster_domain::value::{ProcessName, ProjectRoot};
use muster_protocol::service::{LaunchEnvironment, ProcessAction};
use typed_builder::TypedBuilder;

/// A client's order to apply an action to one process.
#[derive(Debug, Getters, CopyGetters, TypedBuilder)]
pub(super) struct ControlOrder {
    /// The process's project.
    #[getset(get = "pub(super)")]
    project: ProjectRoot,
    /// The process.
    #[getset(get = "pub(super)")]
    name: ProcessName,
    /// What to do to it.
    #[getset(get_copy = "pub(super)")]
    action: ProcessAction,
    /// The client's environment, which a process it starts or restarts runs
    /// with.
    #[getset(get = "pub(super)")]
    environment: LaunchEnvironment,
}
