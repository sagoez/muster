use getset::Getters;
use typed_builder::TypedBuilder;

use crate::{coordination::TrackerConnection, value::ProjectRoot};

/// A project whose ledger is sent to a tracker.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct ConnectedProject {
    /// The project's folder.
    root: ProjectRoot,
    /// The tracker it is connected to.
    connection: TrackerConnection,
}
