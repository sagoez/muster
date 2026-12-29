use muster_client::TodoView;
use muster_domain::{coordination::TodoWait, value::EpochSeconds};
use serde::Serialize;
use typed_builder::TypedBuilder;

/// What `todo_wait` answers: whether the caller now waits on the todo,
/// whether it is claimable now, and the todo, when there is one to show.
#[derive(Debug, Clone, PartialEq, Serialize, TypedBuilder)]
pub struct WaitView {
    /// Whether the caller waits on the todo after the call.
    waiting: bool,
    /// Whether the todo is claimable now, so nothing was stored.
    ready: bool,
    /// The todo as it stands, absent after a cancel.
    #[serde(skip_serializing_if = "Option::is_none")]
    todo: Option<TodoView>,
}

impl WaitView {
    /// The view of `wait` at `now`.
    pub fn of(wait: &TodoWait, now: EpochSeconds) -> Self {
        let (waiting, ready, todo) = match wait {
            TodoWait::Waiting(todo) => (true, false, Some(todo)),
            TodoWait::Ready(todo) => (false, true, Some(todo)),
            TodoWait::Done(todo) => (false, false, Some(todo)),
            TodoWait::Cancelled { .. } | TodoWait::Full | TodoWait::Missing => (false, false, None),
        };
        Self {
            waiting,
            ready,
            todo: todo.map(|todo| TodoView::at(todo, now)),
        }
    }
}
