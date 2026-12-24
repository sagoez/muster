use getset::Getters;
use typed_builder::TypedBuilder;

use crate::coordination::{KeyValue, Scratchpad, Todo};

/// The notes, todos and values an import restores into a project, each as
/// it was exported.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct ImportedEntries {
    /// The notes.
    scratchpads: Vec<Scratchpad>,
    /// The todos.
    todos: Vec<Todo>,
    /// The key-value entries.
    values: Vec<KeyValue>,
}
