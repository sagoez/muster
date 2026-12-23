//! `muster rm`: processes removed from a project, those running stopped
//! through their stop policy by the service.

use getset::{CopyGetters, Getters};
use muster_client::{Action, ActionReport, Outcome, ProjectIdentityView, RemovedView};
use serde::Serialize;
use strum::EnumMessage;
use typed_builder::TypedBuilder;

use crate::cli::{
    rows::{report::Report, row::Row, row_kind::RowKind},
    status::Title,
};

/// Opens the line naming a removed process.
const REMOVED: &str = "removed";
/// Follows a removed process that was stopped.
const STOPPED: &str = "(stopped)";
/// Between a removed process and what became of it otherwise.
const DETAIL_SEPARATOR: &str = ": ";

/// What `muster rm` did, as `--json` shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Getters, CopyGetters, TypedBuilder)]
pub struct RmView {
    /// The project the processes were removed from.
    #[getset(get = "pub")]
    project: ProjectIdentityView,
    /// Each removed process, and whether it was stopped.
    #[getset(get = "pub")]
    removed: Vec<RemovedView>,
    /// Whether a process was still running when the wait ended.
    #[serde(skip)]
    #[getset(get_copy = "pub")]
    failed: bool,
    /// What became of each, for the human report.
    #[serde(skip)]
    #[getset(get = "pub")]
    report: ActionReport,
}

/// One line per removed process, saying it was stopped, or what kept it from
/// stopping.
impl From<&RmView> for Report {
    fn from(view: &RmView) -> Self {
        let mut rows = vec![Row::unlabeled(
            RowKind::Dim,
            view.project().root().display().to_string(),
        )];
        rows.extend(view.report().processes().iter().map(|process| {
            let outcome = process.outcome();
            let line = match outcome {
                Outcome::Stopped => format!("{REMOVED} {} {STOPPED}", process.name()),
                Outcome::WasNotRunning => format!("{REMOVED} {}", process.name()),
                Outcome::Started
                | Outcome::Restarted
                | Outcome::AlreadyRunning
                | Outcome::Exited
                | Outcome::Crashed
                | Outcome::Unsupervised
                | Outcome::Waiting
                | Outcome::StillStarting
                | Outcome::NotStarted
                | Outcome::StillStopping
                | Outcome::StillRunning
                | Outcome::Paused
                | Outcome::AlreadyPaused
                | Outcome::Resumed
                | Outcome::Unchanged
                | Outcome::Refused
                | Outcome::Gone => format!(
                    "{REMOVED} {}{DETAIL_SEPARATOR}{}",
                    process.name(),
                    outcome.get_message().unwrap_or_default()
                ),
            };
            let kind = if outcome.is_failure() {
                RowKind::Fail
            } else {
                RowKind::Ok
            };
            Row::unlabeled(kind, line)
        }));
        Self::new(
            Title::of_action(Action::Remove, view.project().name()),
            rows,
        )
        .with_failure(view.failed())
    }
}
