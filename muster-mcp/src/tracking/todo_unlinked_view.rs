use getset::{CopyGetters, Getters};
use serde::Serialize;
use typed_builder::TypedBuilder;

/// What `todo_unlink` answers: the todo named, and whether it was linked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Getters, CopyGetters, TypedBuilder)]
pub struct TodoUnlinkedView {
    /// The todo's id.
    #[getset(get = "pub")]
    id: String,
    /// Whether it was linked to an issue.
    #[getset(get_copy = "pub")]
    unlinked: bool,
}
