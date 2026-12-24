use std::collections::HashSet;

use getset::{CopyGetters, Getters};
use typed_builder::TypedBuilder;

use crate::{
    coordination::{Todo, TodoId, TodoNoticeReason, TodoStatus, ready_among},
    value::EpochSeconds,
};

/// A waited todo whose waiters a change tells, and why.
#[derive(Clone, Debug, PartialEq, Eq, Getters, CopyGetters, TypedBuilder)]
pub struct DueNotice<'a> {
    /// The todo waited on.
    #[getset(get = "pub")]
    todo: &'a Todo,
    /// What its waiters are told.
    #[getset(get_copy = "pub")]
    reason: TodoNoticeReason,
}

/// The todos among `todos`, of those named in `waited`, whose waiters are
/// told at `now`: each that can be claimed, then each finished.
pub fn notices_due<'a>(
    todos: &'a [Todo],
    waited: &'a HashSet<TodoId>,
    now: EpochSeconds,
) -> Vec<DueNotice<'a>> {
    let finished = todos
        .iter()
        .filter(|todo| *todo.status() == TodoStatus::Done && waited.contains(todo.id()));
    ready_among(todos, waited, now)
        .map(|todo| due(todo, TodoNoticeReason::Ready))
        .chain(finished.map(|todo| due(todo, TodoNoticeReason::Finished)))
        .collect()
}

/// The notice of `todo` for `reason`.
fn due(todo: &Todo, reason: TodoNoticeReason) -> DueNotice<'_> {
    DueNotice::builder().todo(todo).reason(reason).build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coordination::{Author, TodoTitle};

    /// A todo `id` with `status` depending on `deps`.
    fn todo(id: &str, status: TodoStatus, deps: &[&str]) -> Todo {
        Todo::builder()
            .id(TodoId::try_new(id).unwrap())
            .title(TodoTitle::try_new(id).unwrap())
            .status(status)
            .deps(
                deps.iter()
                    .map(|dep| TodoId::try_new(*dep).unwrap())
                    .collect(),
            )
            .claim(None)
            .author(Author::human())
            .updated_at(EpochSeconds::new(0))
            .build()
    }

    /// A waited todo now claimable is due as ready, a finished one as
    /// finished, and a blocked one or one no one waits on not at all.
    #[test]
    fn ready_and_finished_waited_todos_are_due() {
        let todos = [
            todo("blocker", TodoStatus::Pending, &[]),
            todo("blocked", TodoStatus::Pending, &["blocker"]),
            todo("ready", TodoStatus::Pending, &[]),
            todo("finished", TodoStatus::Done, &[]),
            todo("unwaited", TodoStatus::Pending, &[]),
        ];
        let waited: HashSet<TodoId> = ["blocked", "ready", "finished"]
            .iter()
            .map(|id| TodoId::try_new(*id).unwrap())
            .collect();

        let due: Vec<(&str, TodoNoticeReason)> = notices_due(&todos, &waited, EpochSeconds::new(0))
            .iter()
            .map(|notice| (notice.todo().id().as_ref(), notice.reason()))
            .collect();

        assert_eq!(due, [
            ("ready", TodoNoticeReason::Ready),
            ("finished", TodoNoticeReason::Finished)
        ]);
    }
}
