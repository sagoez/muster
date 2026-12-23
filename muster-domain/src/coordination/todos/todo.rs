use std::collections::{HashMap, HashSet};

use getset::Getters;
use typed_builder::TypedBuilder;

use crate::{
    coordination::{
        Author, ClaimState, HeldTodo, TodoChange, TodoClaim, TodoDeletion, TodoId, TodoLease,
        TodoStatus, TodoTitle, TodoUpdate,
    },
    value::EpochSeconds,
};

/// A structured unit of shared work: a titled task with a lifecycle status and
/// optional dependencies on other todos, so agents and the human coordinate who
/// does what and in which order. The store stamps `updated_at`.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct Todo {
    /// The todo's stable identity.
    id: TodoId,
    /// What the task is.
    title: TodoTitle,
    /// Where the task sits in its lifecycle.
    status: TodoStatus,
    /// Ids of todos this one depends on. Persisted as data; the graph is not
    /// validated here.
    deps: Vec<TodoId>,
    /// The agent working it and until when, only while it is in progress.
    claim: Option<TodoClaim>,
    /// Who last wrote the todo, stamped by the store.
    author: Author,
    /// When it was last written, stamped by the store.
    updated_at: EpochSeconds,
}

impl Todo {
    /// Who holds this todo at `now`, if anyone.
    #[must_use]
    pub fn claim_state(&self, now: EpochSeconds) -> ClaimState<'_> {
        match &self.claim {
            None => ClaimState::Unclaimed,
            Some(claim) if claim.is_live(now) => ClaimState::Held {
                owner: claim.owner(),
                expires_in: claim.expires_in(now),
            },
            Some(claim) => ClaimState::Stale {
                owner: claim.owner(),
            },
        }
    }

    /// The status agents read at `now`: a todo whose lease ran out reads as
    /// pending, so abandoned work is picked up again.
    #[must_use]
    pub fn effective_status(&self, now: EpochSeconds) -> TodoStatus {
        match self.claim_state(now) {
            ClaimState::Stale { .. } => TodoStatus::Pending,
            ClaimState::Unclaimed | ClaimState::Held { .. } => self.status,
        }
    }

    /// Whether an agent can claim this todo at `now` without naming it: it
    /// reads as pending and every dependency `is_done` (a dependency that no
    /// longer exists does not block).
    #[must_use]
    pub fn is_claimable(
        &self,
        now: EpochSeconds,
        is_done: impl Fn(&TodoId) -> Option<bool>,
    ) -> bool {
        self.effective_status(now) == TodoStatus::Pending
            && self.deps.iter().all(|dep| is_done(dep).unwrap_or(true))
    }

    /// What deleting this todo comes to for `me` at `now`: refused, naming
    /// the holder, when another agent's live lease guards it and `held` keeps
    /// such a todo.
    #[must_use]
    pub fn deletion(&self, me: &Author, held: HeldTodo, now: EpochSeconds) -> TodoDeletion {
        match (self.claim_state(now), held) {
            (ClaimState::Held { owner, expires_in }, HeldTodo::Keep) if owner != me => {
                TodoDeletion::HeldBy {
                    owner: owner.clone(),
                    expires_in,
                }
            },
            (ClaimState::Held { .. } | ClaimState::Unclaimed | ClaimState::Stale { .. }, _) => {
                TodoDeletion::Deleted
            },
        }
    }

    /// This todo with `change` applied by `me` at `now`, or who holds it when
    /// another agent's live lease guards it and `change` does not force.
    /// Any status but in-progress drops the claim. Setting in-progress claims
    /// it for `me` unless `me` already holds it, and a forced change while
    /// another holds it moves the claim to `me`, so an in-progress todo always
    /// has an owner.
    #[must_use]
    pub fn changed(&self, me: &Author, change: &TodoChange, now: EpochSeconds) -> TodoUpdate {
        let taken_over = match self.claim_state(now) {
            ClaimState::Held { owner, expires_in } if owner != me => {
                if !change.force() {
                    return TodoUpdate::HeldBy {
                        owner: owner.clone(),
                        expires_in,
                    };
                }
                true
            },
            ClaimState::Held { .. } | ClaimState::Unclaimed | ClaimState::Stale { .. } => false,
        };
        let status = change.status().unwrap_or(self.status);
        let mine = self
            .claim
            .clone()
            .filter(|claim| claim.owner() == me && claim.is_live(now));
        let claim = match status {
            TodoStatus::InProgress if mine.is_some() => mine,
            TodoStatus::InProgress
                if taken_over || change.status() == Some(TodoStatus::InProgress) =>
            {
                Some(TodoClaim::fresh(me, TodoLease::DEFAULT, now))
            },
            TodoStatus::InProgress => self.claim.clone(),
            TodoStatus::Pending | TodoStatus::Done => None,
        };
        TodoUpdate::Updated(
            Todo::builder()
                .id(self.id.clone())
                .title(
                    change
                        .title()
                        .clone()
                        .map_or_else(|| self.title.clone(), TodoTitle::from),
                )
                .status(status)
                .deps(self.deps.clone())
                .claim(claim)
                .author(me.clone())
                .updated_at(now)
                .build(),
        )
    }
}

/// The todos of one project an agent can claim at `now`, oldest first: the
/// ones [`Todo::is_claimable`] accepts, reading dependencies from `todos`.
pub fn claimable(todos: &[Todo], now: EpochSeconds) -> impl Iterator<Item = &Todo> {
    let done: HashMap<&TodoId, bool> = todos
        .iter()
        .map(|todo| (todo.id(), todo.status == TodoStatus::Done))
        .collect();
    todos
        .iter()
        .filter(move |todo| todo.is_claimable(now, |id| done.get(id).copied()))
}

/// The todos among `todos` that someone waits on, named in `waited`, and an
/// agent can claim at `now`, oldest first.
pub fn ready_among<'a>(
    todos: &'a [Todo],
    waited: &'a HashSet<TodoId>,
    now: EpochSeconds,
) -> impl Iterator<Item = &'a Todo> {
    claimable(todos, now).filter(move |todo| waited.contains(todo.id()))
}

#[cfg(test)]
mod tests {
    use std::{collections::HashSet, slice, time::Duration};

    use super::*;

    /// The moment `secs` seconds after the epoch.
    fn at(secs: u64) -> EpochSeconds {
        EpochSeconds::new(secs)
    }
    use crate::coordination::NewTodoTitle;

    /// Generated ids are unique and non-empty.
    #[test]
    fn generated_ids_are_unique() {
        let one = TodoId::generate().unwrap();
        let two = TodoId::generate().unwrap();
        assert_ne!(one, two);
        assert!(!one.as_ref().is_empty());
    }

    /// A blank title is rejected.
    #[test]
    fn a_blank_title_is_rejected() {
        assert!(TodoTitle::try_new("   ").is_err());
        assert_eq!(TodoTitle::try_new("  ship  ").unwrap().as_ref(), "ship");
    }

    /// Status renders and parses as kebab-case, so `in-progress` round-trips.
    #[test]
    fn status_renders_kebab_case() {
        assert_eq!(TodoStatus::InProgress.to_string(), "in-progress");
        assert_eq!(
            "in-progress".parse::<TodoStatus>().unwrap(),
            TodoStatus::InProgress
        );
    }

    /// A delete is refused only while another agent's lease is live and it
    /// does not force: the owner's own todo and one whose lease lapsed go.
    #[test]
    fn only_another_agents_live_claim_keeps_a_todo() {
        let held = todo(TodoStatus::InProgress, Vec::new(), Some(("claude", 100)));
        let (owner, other) = (Author::agent("claude"), Author::agent("codex"));

        assert!(matches!(
            held.deletion(&other, HeldTodo::Keep, at(50)),
            TodoDeletion::HeldBy { owner: holder, .. } if holder == owner
        ));
        for (me, asked, now) in [
            (&owner, HeldTodo::Keep, 50),
            (&other, HeldTodo::Delete, 50),
            (&other, HeldTodo::Keep, 200),
        ] {
            assert_eq!(held.deletion(me, asked, at(now)), TodoDeletion::Deleted);
        }
    }

    /// A todo with `status`, `deps` and `claim`.
    fn todo(status: TodoStatus, deps: Vec<TodoId>, claim: Option<(&str, u64)>) -> Todo {
        Todo::builder()
            .id(TodoId::generate().unwrap())
            .title(TodoTitle::try_new("task").unwrap())
            .status(status)
            .deps(deps)
            .claim(claim.map(|(owner, until)| {
                TodoClaim::builder()
                    .owner(Author::agent(owner))
                    .claimed_until(at(until))
                    .build()
            }))
            .author(Author::human())
            .updated_at(at(0))
            .build()
    }

    /// A change to `status` alone, forced or not.
    fn change(status: Option<TodoStatus>, force: bool) -> TodoChange {
        TodoChange::builder()
            .title(None)
            .status(status)
            .force(force)
            .build()
    }

    /// A claim is held through its last second, then reads as stale and the
    /// todo as pending.
    #[test]
    fn a_lease_runs_out_after_its_last_second() {
        let claimed = todo(TodoStatus::InProgress, vec![], Some(("claude", 100)));
        assert_eq!(claimed.claim_state(at(40)), ClaimState::Held {
            owner: &Author::agent("claude"),
            expires_in: Duration::from_secs(60),
        });
        assert_eq!(claimed.effective_status(at(100)), TodoStatus::InProgress);
        assert_eq!(claimed.claim_state(at(101)), ClaimState::Stale {
            owner: &Author::agent("claude"),
        });
        assert_eq!(claimed.effective_status(at(101)), TodoStatus::Pending);
    }

    /// Only pending or stale todos whose dependencies are done, or gone, are
    /// claimable.
    #[test]
    fn claimable_needs_pending_and_done_deps() {
        let done = todo(TodoStatus::Done, vec![], None);
        let open = todo(TodoStatus::Pending, vec![], None);
        let ready = todo(TodoStatus::Pending, vec![done.id().clone()], None);
        let blocked = todo(TodoStatus::Pending, vec![open.id().clone()], None);
        let orphan = todo(TodoStatus::Pending, vec![TodoId::generate().unwrap()], None);
        let held = todo(TodoStatus::InProgress, vec![], Some(("claude", 100)));
        let stale = todo(TodoStatus::InProgress, vec![], Some(("claude", 10)));
        let unowned = todo(TodoStatus::InProgress, vec![], None);
        let all = vec![
            done,
            open.clone(),
            ready.clone(),
            blocked,
            orphan.clone(),
            held,
            stale.clone(),
            unowned,
        ];

        let ids: Vec<_> = claimable(&all, at(50)).map(Todo::id).collect();

        assert_eq!(ids, vec![open.id(), ready.id(), orphan.id(), stale.id()]);
    }

    /// The ids of the todos `ready_among` yields from `all` for `waited`.
    fn ready(all: &[Todo], waited: &[&Todo], now: EpochSeconds) -> Vec<TodoId> {
        let waited: HashSet<TodoId> = waited.iter().map(|todo| todo.id().clone()).collect();
        ready_among(all, &waited, now)
            .map(|todo| todo.id().clone())
            .collect()
    }

    /// A todo with two blockers is ready only once the second is done.
    #[test]
    fn ready_among_waits_for_the_last_of_two_blockers() {
        let first = todo(TodoStatus::Done, vec![], None);
        let second = todo(TodoStatus::Pending, vec![], None);
        let waited = todo(
            TodoStatus::Pending,
            vec![first.id().clone(), second.id().clone()],
            None,
        );
        let blocked = vec![first.clone(), second.clone(), waited.clone()];
        assert!(ready(&blocked, &[&waited], at(50)).is_empty());

        let second_done = todo_with_id(&second, TodoStatus::Done);
        let unblocked = vec![first, second_done, waited.clone()];
        assert_eq!(ready(&unblocked, &[&waited], at(50)), [waited.id().clone()]);
    }

    /// A claimable todo no one waits on is never yielded.
    #[test]
    fn ready_among_skips_todos_no_one_waits_on() {
        let open = todo(TodoStatus::Pending, vec![], None);
        assert!(ready(&[open], &[], at(50)).is_empty());
    }

    /// A blocker that no longer exists does not hold the todo back.
    #[test]
    fn ready_among_counts_a_deleted_blocker_as_done() {
        let done = todo(TodoStatus::Done, vec![], None);
        let waited = todo(
            TodoStatus::Pending,
            vec![done.id().clone(), TodoId::generate().unwrap()],
            None,
        );
        let all = vec![done, waited.clone()];
        assert_eq!(ready(&all, &[&waited], at(50)), [waited.id().clone()]);
    }

    /// A todo whose blockers are done but another agent holds is not ready.
    #[test]
    fn ready_among_skips_a_todo_held_by_another() {
        let held = todo(TodoStatus::InProgress, vec![], Some(("claude", 100)));
        assert!(ready(slice::from_ref(&held), &[&held], at(50)).is_empty());
    }

    /// `of` with its status set to `status`.
    fn todo_with_id(of: &Todo, status: TodoStatus) -> Todo {
        Todo::builder()
            .id(of.id().clone())
            .title(of.title().clone())
            .status(status)
            .deps(of.deps().clone())
            .claim(None)
            .author(Author::human())
            .updated_at(at(0))
            .build()
    }

    /// Another agent's live lease refuses a change unless it forces; the
    /// owner, or anyone once the lease ran out, may change it.
    #[test]
    fn a_live_lease_guards_the_todo() {
        let claimed = todo(TodoStatus::InProgress, vec![], Some(("claude", 100)));
        let done = change(Some(TodoStatus::Done), false);

        assert_eq!(
            claimed.changed(&Author::agent("codex"), &done, at(40)),
            TodoUpdate::HeldBy {
                owner: Author::agent("claude"),
                expires_in: Duration::from_secs(60),
            }
        );
        for (me, now, force) in [
            ("codex", 40, true),
            ("claude", 40, false),
            ("codex", 101, false),
        ] {
            let TodoUpdate::Updated(updated) = claimed.changed(
                &Author::agent(me),
                &change(Some(TodoStatus::Done), force),
                at(now),
            ) else {
                panic!("{me} at {now} should change it");
            };
            assert_eq!(*updated.status(), TodoStatus::Done);
            assert_eq!(updated.claim(), &None, "done drops the claim");
            assert_eq!(updated.author(), &Author::agent(me));
            assert_eq!(*updated.updated_at(), at(now));
        }
    }

    /// Releasing hands the todo back as pending and drops the claim; a title
    /// change keeps the claim of an in-progress todo.
    #[test]
    fn release_drops_and_retitle_keeps_the_claim() {
        let claimed = todo(TodoStatus::InProgress, vec![], Some(("claude", 100)));
        let me = Author::agent("claude");

        let TodoUpdate::Updated(released) =
            claimed.changed(&me, &change(Some(TodoStatus::Pending), false), at(40))
        else {
            panic!("the owner releases");
        };
        assert_eq!(*released.status(), TodoStatus::Pending);
        assert_eq!(released.claim(), &None);

        let retitle = TodoChange::builder()
            .title(Some(NewTodoTitle::try_new("renamed").unwrap()))
            .status(None)
            .force(false)
            .build();
        let TodoUpdate::Updated(renamed) = claimed.changed(&me, &retitle, at(40)) else {
            panic!("the owner renames");
        };
        assert_eq!(renamed.title().as_ref(), "renamed");
        assert_eq!(renamed.claim(), claimed.claim());
    }

    /// Setting in-progress claims the todo for the caller, so it never sits
    /// in progress with no owner; the owner setting it again keeps its lease.
    #[test]
    fn in_progress_is_claimed_by_the_caller() {
        let open = todo(TodoStatus::Pending, vec![], None);
        let me = Author::agent("codex");
        let start = change(Some(TodoStatus::InProgress), false);

        let TodoUpdate::Updated(started) = open.changed(&me, &start, at(40)) else {
            panic!("anyone may start an unclaimed todo");
        };
        assert_eq!(*started.status(), TodoStatus::InProgress);
        assert_eq!(
            started.claim(),
            &Some(TodoClaim::fresh(&me, TodoLease::DEFAULT, at(40)))
        );

        let held = todo(TodoStatus::InProgress, vec![], Some(("codex", 100)));
        let TodoUpdate::Updated(again) = held.changed(&me, &start, at(40)) else {
            panic!("the owner may set it again");
        };
        assert_eq!(again.claim(), held.claim());
    }

    /// A forced change by another agent moves the claim to it.
    #[test]
    fn a_forced_change_transfers_the_claim() {
        let held = todo(TodoStatus::InProgress, vec![], Some(("claude", 100)));
        let me = Author::agent("codex");
        let retitle = TodoChange::builder()
            .title(Some(NewTodoTitle::try_new("renamed").unwrap()))
            .status(None)
            .force(true)
            .build();

        let TodoUpdate::Updated(taken) = held.changed(&me, &retitle, at(40)) else {
            panic!("a forced change goes through");
        };
        assert_eq!(*taken.status(), TodoStatus::InProgress);
        assert_eq!(
            taken.claim().as_ref().map(TodoClaim::owner),
            Some(&me),
            "the claim follows the forced change"
        );
    }
}
