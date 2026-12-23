use std::collections::HashMap;

use getset::{CopyGetters, Getters};
use muster_client::TrackerView;
use muster_domain::{
    coordination::{LedgerEntry, LinkedThread, Todo, TodoId},
    value::ProjectRoot,
};
use typed_builder::TypedBuilder;

/// What reading one project's ledger found.
#[derive(Clone, Debug, PartialEq, Eq, Getters, CopyGetters, TypedBuilder)]
pub(crate) struct LedgerReading {
    /// The project's folder.
    #[getset(get = "pub(crate)")]
    root: ProjectRoot,
    /// Its newest entries, newest first.
    #[getset(get = "pub(crate)")]
    entries: Vec<LedgerEntry>,
    /// The todo of each thread they belong to and of each link, none for one deleted; a todo
    /// that did not read is missing.
    #[getset(get = "pub(crate)")]
    threads: HashMap<TodoId, Option<Todo>>,
    /// Whether more entries are kept than were read.
    #[getset(get_copy = "pub(crate)")]
    more: bool,
    /// The tracker it is sent to, if any.
    #[getset(get = "pub(crate)")]
    tracker: Option<TrackerView>,
    /// Every todo linked to an issue, and how its entries' delivery stands.
    #[getset(get = "pub(crate)")]
    links: Vec<LinkedThread>,
}
