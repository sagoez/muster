use getset::Getters;
use muster_domain::{config::ConfigError, port::TrackerStore, value::ProjectRoot};
use serde::Serialize;
use typed_builder::TypedBuilder;

use super::{LinkedIssueView, TrackerView};

/// Where a project's ledger is sent: its tracker, if any, and each todo
/// linked to an issue.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct TrackerStatus {
    /// The tracker, none when the ledger stays on this machine.
    tracker: Option<TrackerView>,
    /// Every linked todo.
    links: Vec<LinkedIssueView>,
}

impl TrackerStatus {
    /// How the project at `root` stands in `store`.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] when the store cannot be read.
    pub fn read(store: &dyn TrackerStore, root: &ProjectRoot) -> Result<Self, ConfigError> {
        Ok(Self {
            tracker: store.tracker(root)?.as_ref().map(Into::into),
            links: store.linked_threads(root)?.iter().map(Into::into).collect(),
        })
    }
}
