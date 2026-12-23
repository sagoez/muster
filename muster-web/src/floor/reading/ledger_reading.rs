use getset::Getters;
use muster_domain::{
    coordination::{LedgerEntry, Todo},
    value::ProjectRoot,
};
use typed_builder::TypedBuilder;

/// What reading one project's ledger found.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub(crate)")]
pub(crate) struct LedgerReading {
    /// The project's folder.
    root: ProjectRoot,
    /// Its newest entries, newest first.
    entries: Vec<LedgerEntry>,
    /// Its todos, which name the entries' threads.
    todos: Vec<Todo>,
}
