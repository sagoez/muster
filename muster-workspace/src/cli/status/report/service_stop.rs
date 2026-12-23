use strum::EnumMessage;

use crate::cli::{
    command_line::CommandName,
    rows::{report::Report, row::Row, row_kind::RowKind},
    status::Title,
};

/// What stopping the service leaves alone.
const PROCESSES_KEEP_RUNNING: &str =
    "every process keeps running; the next muster command starts the service again";

/// What `muster service stop` came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumMessage)]
pub enum ServiceStop {
    /// A running service was stopped.
    #[strum(message = "stopped the muster service")]
    Stopped,
    /// No service ran.
    #[strum(message = "the muster service was not running")]
    WasNotRunning,
}

impl From<bool> for ServiceStop {
    /// What asking a service that `was_running` to stop came to.
    fn from(was_running: bool) -> Self {
        if was_running {
            Self::Stopped
        } else {
            Self::WasNotRunning
        }
    }
}

impl From<ServiceStop> for Report {
    /// The human `muster service stop` report.
    fn from(stop: ServiceStop) -> Self {
        Self::new(Title::without_project(CommandName::Service), vec![
            Row::unlabeled(RowKind::Ok, stop.get_message().unwrap_or_default()),
            Row::unlabeled(RowKind::Dim, PROCESSES_KEEP_RUNNING),
        ])
    }
}
