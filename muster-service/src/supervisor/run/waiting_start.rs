use getset::{CopyGetters, Getters};
use muster_protocol::service::LaunchEnvironment;
use typed_builder::TypedBuilder;

/// A launch held until every process its pane starts after is up.
#[derive(Clone, Debug, PartialEq, CopyGetters, Getters, TypedBuilder)]
pub(crate) struct WaitingStart {
    /// Whether the held launch is a restart, by its policy or asked for, so
    /// it counts as one once it goes ahead.
    #[getset(get_copy = "pub(crate)")]
    restarting: bool,
    /// The environment of the command that asked for the launch, applied
    /// only once it goes ahead, so a refused one keeps the last launch's.
    #[getset(get = "pub(crate)")]
    environment: Option<LaunchEnvironment>,
}

impl WaitingStart {
    /// This hold, counted as a restart once it goes ahead.
    pub(crate) fn into_restart(self) -> Self {
        Self {
            restarting: true,
            ..self
        }
    }

    /// The environment the held launch goes ahead with, taken out.
    pub(crate) fn into_environment(self) -> Option<LaunchEnvironment> {
        self.environment
    }
}
