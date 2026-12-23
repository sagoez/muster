use muster_domain::{
    config::{ConfigError, StartOrderError},
    coordination::TrackerRefusal,
};
use muster_protocol::service::ServiceErrorKind;
use serde::Serialize;

/// Why a request failed, as JSON output names it so a script or an agent can
/// act on it without parsing the message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum FailureKind {
    /// The service could not be started or reached.
    ServiceUnavailable,
    /// The service speaks another version of the protocol.
    VersionMismatch,
    /// No registered project matched the name or folder the request used.
    UnknownProject,
    /// muster's stored state was written by a newer muster.
    InvalidConfig,
    /// No process has the name typed; `candidates` lists the valid ones.
    UnknownProcess,
    /// The name typed matches more than one process.
    Ambiguous,
    /// No todo has the id typed.
    UnknownTodo,
    /// No note has the key typed.
    UnknownNote,
    /// No key-value entry has the key typed.
    UnknownKey,
    /// The process has nothing running to reach.
    NotRunning,
    /// The service is shutting down.
    Busy,
    /// Reading a log, writing the output, driving the terminal, keeping an
    /// attached process's connection, or reading or writing stored state
    /// failed.
    Io,
    /// The request's own arguments or files were not usable.
    InvalidInput,
    /// A setting the user chose forbids what was asked.
    NotAllowed,
    /// The request is well formed but the current state refuses it, such as a
    /// todo another agent holds.
    Conflict,
    /// The command line itself could not be parsed, or a question was
    /// cancelled.
    Usage,
    /// A person pressed Ctrl-C while the command waited at a terminal.
    Interrupted,
    /// The caller does not run inside a terminal workspace that could open a
    /// pane.
    NoWorkspace,
    /// The terminal workspace the caller runs in could not be reached, or
    /// refused or failed to open a pane.
    WorkspaceFailed,
}

impl FailureKind {
    /// Whether the request, rather than muster, is at fault, so the caller
    /// can correct it: a wrong name, an unusable input or project, or a
    /// refusal of what was asked.
    pub fn is_caller_fault(self) -> bool {
        match self {
            Self::UnknownProject
            | Self::InvalidConfig
            | Self::UnknownProcess
            | Self::Ambiguous
            | Self::UnknownTodo
            | Self::UnknownNote
            | Self::UnknownKey
            | Self::NotRunning
            | Self::InvalidInput
            | Self::NotAllowed
            | Self::Conflict
            | Self::Usage => true,
            Self::ServiceUnavailable
            | Self::VersionMismatch
            | Self::Busy
            | Self::Io
            | Self::Interrupted
            | Self::NoWorkspace
            | Self::WorkspaceFailed => false,
        }
    }
}

impl From<ServiceErrorKind> for FailureKind {
    fn from(kind: ServiceErrorKind) -> Self {
        match kind {
            ServiceErrorKind::UnknownProcess => Self::UnknownProcess,
            ServiceErrorKind::UnknownProject => Self::UnknownProject,
            ServiceErrorKind::NotRunning => Self::NotRunning,
            ServiceErrorKind::InvalidRequest => Self::VersionMismatch,
            ServiceErrorKind::InvalidInput => Self::InvalidInput,
            ServiceErrorKind::Busy => Self::Busy,
            ServiceErrorKind::Internal => Self::Io,
        }
    }
}

impl From<&ConfigError> for FailureKind {
    /// The caller's mistake for a wrong name, value or file, a conflict for
    /// a request the stored state refuses, and muster's own for a store that
    /// cannot be used.
    fn from(error: &ConfigError) -> Self {
        match error {
            ConfigError::UnknownProject { .. } => Self::UnknownProject,
            ConfigError::UnknownProcess { .. } => Self::UnknownProcess,
            ConfigError::DuplicateProcessName { .. }
            | ConfigError::ImportConflict { .. }
            | ConfigError::HoldsProject { .. }
            | ConfigError::InsideProject { .. }
            | ConfigError::TooManyProcesses { .. }
            | ConfigError::TooManyLocks
            | ConfigError::InboxFull { .. }
            | ConfigError::Tracker(
                TrackerRefusal::NotConnected
                | TrackerRefusal::AlreadyLinked(_)
                | TrackerRefusal::HasLinks(_),
            )
            | ConfigError::StartOrder(StartOrderError::Needed { .. }) => Self::Conflict,
            ConfigError::Tracker(TrackerRefusal::UnknownTodo(_)) => Self::UnknownTodo,
            ConfigError::StartOrder(
                StartOrderError::Repeated { .. }
                | StartOrderError::TooMany { .. }
                | StartOrderError::Unknown { .. }
                | StartOrderError::Cycle { .. },
            ) => Self::InvalidInput,
            ConfigError::Tracker(
                TrackerRefusal::OtherTeam { .. }
                | TrackerRefusal::NeedsSite(_)
                | TrackerRefusal::TakesNoSite(_),
            )
            | ConfigError::InvalidSetting { .. }
            | ConfigError::InvalidDefaultSize { .. }
            | ConfigError::TooLarge { .. }
            | ConfigError::OverCap { .. }
            | ConfigError::TooManyPorts(_)
            | ConfigError::RepeatedPort(_)
            | ConfigError::MailToSelf { .. }
            | ConfigError::RootNotADirectory { .. }
            | ConfigError::RootNotUtf8 { .. } => Self::InvalidInput,
            ConfigError::UnsupportedSchema { .. } => Self::InvalidConfig,
            ConfigError::CoordinationId(_)
            | ConfigError::Storage(_)
            | ConfigError::Busy(_)
            | ConfigError::CorruptRow { .. } => Self::Io,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use muster_domain::{
        config::{DECLARED_PORTS_MAX, DeclaredPorts},
        value::LocalPort,
    };

    use super::*;

    /// A wrong name or input is the caller's to fix; a service that cannot
    /// be reached or speaks another version is muster's.
    #[test]
    fn a_wrong_name_is_the_callers_fault_and_an_unreachable_service_is_not() {
        assert!(FailureKind::UnknownProcess.is_caller_fault());
        assert!(FailureKind::NotRunning.is_caller_fault());
        assert!(FailureKind::InvalidInput.is_caller_fault());
        assert!(!FailureKind::ServiceUnavailable.is_caller_fault());
        assert!(!FailureKind::VersionMismatch.is_caller_fault());
        assert!(!FailureKind::Busy.is_caller_fault());
    }

    /// A stored-state failure is the caller's for a wrong name or value and
    /// muster's for a database that cannot be used.
    #[test]
    fn a_stored_state_failure_is_classified_by_its_cause() {
        let unknown = ConfigError::UnknownProject {
            root: PathBuf::from("/p"),
        };
        let broken = ConfigError::Storage("locked".into());

        assert_eq!(FailureKind::from(&unknown), FailureKind::UnknownProject);
        assert_eq!(FailureKind::from(&broken), FailureKind::Io);
        assert!(!FailureKind::from(&broken).is_caller_fault());
    }

    /// More declared ports than a process may have is the caller's input to
    /// fix, and the refusal names the limit.
    #[test]
    fn too_many_ports_is_invalid_input_naming_the_limit() {
        let refused = ConfigError::from(
            DeclaredPorts::of(
                (1..=DECLARED_PORTS_MAX + 1)
                    .map(|port| LocalPort::try_new(u16::try_from(port).unwrap()).unwrap()),
            )
            .unwrap_err(),
        );

        assert_eq!(FailureKind::from(&refused), FailureKind::InvalidInput);
        assert!(
            refused
                .to_string()
                .contains(&format!("the {DECLARED_PORTS_MAX} a process may declare")),
            "{refused}"
        );
    }

    /// Running outside a terminal workspace, or in one that fails, is not
    /// the caller's fault, and each kind is named in kebab case.
    #[test]
    fn workspace_kinds_are_kebab_case_and_not_the_callers_fault() {
        for (kind, named) in [
            (FailureKind::NoWorkspace, "no-workspace"),
            (FailureKind::WorkspaceFailed, "workspace-failed"),
        ] {
            assert_eq!(serde_json::to_value(kind).unwrap(), named);
            assert!(!kind.is_caller_fault());
        }
    }

    /// A port listed twice is the caller's input to fix.
    #[test]
    fn a_repeated_port_is_invalid_input() {
        let port = LocalPort::try_new(3000).unwrap();
        let refused = DeclaredPorts::listed([port, port]).unwrap_err();

        assert_eq!(FailureKind::from(&refused), FailureKind::InvalidInput);
    }
}
