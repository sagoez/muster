//! The agents waiting on todos, and the notices a todo write stores for
//! them.

use std::collections::HashSet;

use muster_domain::{
    config::ConfigError,
    coordination::{
        AgentId, Audience, Author, MessageKind, Notice, TODO_WAITS_MAX, Todo, TodoId, TodoStatus,
        TodoWait, ready_among,
    },
    value::EpochSeconds,
};
use rusqlite::{Connection, named_params};

use crate::{
    coordination::{
        coordination_rows::EntryRows,
        mail_rows::{MailRows, MessageRow},
        notice_reason::NoticeReason,
    },
    sql::{BindInteger, Field},
    store_error::StoreError,
};

/// The ids of the todos of `:project` someone waits on.
const WAITED: &str = "SELECT DISTINCT todo_id FROM todo_waiters WHERE project_id = :project";
/// Drops every wait on the todo `:todo` of `:project`, answering each
/// waiter.
const TAKE_WAITERS: &str = "\
DELETE FROM todo_waiters WHERE project_id = :project AND todo_id = :todo RETURNING agent";
/// Drops `:agent`'s wait on the todo `:todo` of `:project`.
const DROP_WAIT: &str = "\
DELETE FROM todo_waiters WHERE project_id = :project AND todo_id = :todo AND agent = :agent";
/// Whether `:agent` waits on the todo `:todo` of `:project`.
const IS_WAITING: &str = "\
SELECT EXISTS (SELECT 1 FROM todo_waiters \
  WHERE project_id = :project AND todo_id = :todo AND agent = :agent)";
/// How many todos `:agent` waits on, in any project.
const COUNT_WAITS: &str = "SELECT count(*) FROM todo_waiters WHERE agent = :agent";
/// Has `:agent` wait on the todo `:todo` of `:project` since `:now`.
const ADD_WAIT: &str = "\
INSERT OR IGNORE INTO todo_waiters (project_id, todo_id, agent, since) \
VALUES (:project, :todo, :agent, :now)";
/// Opens the savepoint a notice pass runs in.
const OPEN_NOTICES: &str = "SAVEPOINT todo_notices";
/// Keeps what a notice pass wrote.
const KEEP_NOTICES: &str = "RELEASE todo_notices";
/// Undoes what a notice pass wrote, waits included.
const UNDO_NOTICES: &str = "ROLLBACK TO todo_notices; RELEASE todo_notices";
/// What a stored waiter or waited todo is called in a refusal.
const WAITED_TODO: &str = "waited todo id";

/// The writer and time every notice of one todo write shares.
#[derive(Clone, Copy)]
pub(super) struct NoticeScope<'a> {
    /// Who made the write, whom the notices are from.
    pub(super) by: &'a Author,
    /// When the write was made.
    pub(super) now: EpochSeconds,
}

/// The agents waiting on one project's todos, reached inside one
/// transaction.
#[derive(Clone, Copy)]
pub(super) struct WaiterRows<'a> {
    /// The transaction every statement runs in.
    conn: &'a Connection,
    /// The row id of the project.
    project_id: i64,
}

impl<'a> WaiterRows<'a> {
    /// The rows reached through `conn` of the project `project_id`.
    pub(super) fn new(conn: &'a Connection, project_id: i64) -> Self {
        Self { conn, project_id }
    }

    /// The ids of the todos of the project someone waits on.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the waits cannot be read.
    fn waited_todos(&self) -> Result<HashSet<TodoId>, ConfigError> {
        let ids: Vec<String> = self
            .conn
            .prepare(WAITED)
            .and_then(|mut statement| {
                statement
                    .query_map(named_params! { ":project": self.project_id }, |row| {
                        row.get(0)
                    })?
                    .collect::<Result<_, _>>()
            })
            .map_err(StoreError::sqlite)?;
        ids.into_iter()
            .map(|id| TodoId::try_new(id).map_err(|error| Field(WAITED_TODO).refused(&error)))
            .collect()
    }

    /// Has `agent` wait on the todo `id` of the project at `now`, unless it
    /// is missing, done or claimable already, or the agent waits on as many as
    /// it may.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the todos or waits cannot be read or
    /// written.
    pub(super) fn register(
        &self,
        agent: &AgentId,
        id: &TodoId,
        now: EpochSeconds,
    ) -> Result<TodoWait, ConfigError> {
        let Some(todo) = EntryRows::new(self.conn, self.project_id).find_todo(id)? else {
            return Ok(TodoWait::Missing);
        };
        if *todo.status() == TodoStatus::Done {
            return Ok(TodoWait::Done(todo));
        }
        let only = HashSet::from([id.clone()]);
        if ready_among(
            &EntryRows::new(self.conn, self.project_id).project_todos()?,
            &only,
            now,
        )
        .next()
        .is_some()
        {
            return Ok(TodoWait::Ready(todo));
        }
        let wait = named_params! {
            ":project": self.project_id,
            ":todo": id.as_ref(),
            ":agent": agent.as_ref(),
        };
        let waiting: bool = self
            .conn
            .query_row(IS_WAITING, wait, |row| row.get(0))
            .map_err(StoreError::sqlite)?;
        if waiting {
            return Ok(TodoWait::Waiting(todo));
        }
        let count: i64 = self
            .conn
            .query_row(
                COUNT_WAITS,
                named_params! { ":agent": agent.as_ref() },
                |row| row.get(0),
            )
            .map_err(StoreError::sqlite)?;
        if count >= TODO_WAITS_MAX.bound() {
            return Ok(TodoWait::Full);
        }
        MailRows::new(self.conn).see(agent, Some(self.project_id), now)?;
        self.conn
            .execute(ADD_WAIT, named_params! {
                ":project": self.project_id,
                ":todo": id.as_ref(),
                ":agent": agent.as_ref(),
                ":now": now.bound(),
            })
            .map_err(StoreError::sqlite)?;
        Ok(TodoWait::Waiting(todo))
    }

    /// Drops `agent`'s wait on the todo `id` of the project, answering
    /// whether there was one.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the wait cannot be written.
    pub(super) fn cancel(&self, agent: &AgentId, id: &TodoId) -> Result<bool, ConfigError> {
        self.conn
            .execute(DROP_WAIT, named_params! {
                ":project": self.project_id,
                ":todo": id.as_ref(),
                ":agent": agent.as_ref(),
            })
            .map(|dropped| dropped > 0)
            .map_err(StoreError::sqlite)
    }

    /// The notices `work` stores, run in a savepoint so a failure undoes them
    /// alone and leaves their waits standing, answering none: a notice never
    /// fails the todo write it rides on.
    pub(super) fn noticed(
        &self,
        work: impl FnOnce(&Self) -> Result<Vec<Notice>, ConfigError>,
    ) -> Vec<Notice> {
        if self.conn.execute_batch(OPEN_NOTICES).is_err() {
            return Vec::new();
        }
        match work(self).and_then(|notices| {
            self.conn
                .execute_batch(KEEP_NOTICES)
                .map_err(StoreError::sqlite)?;
            Ok(notices)
        }) {
            Ok(notices) => notices,
            Err(_) => {
                let _ = self.conn.execute_batch(UNDO_NOTICES);
                Vec::new()
            },
        }
    }

    /// Tells the waiters of every todo of the scope's project that can now be
    /// claimed, or is finished, and drops their waits.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the todos or waits cannot be read or a
    /// notice cannot be written.
    pub(super) fn notify_waiters(
        &self,
        scope: NoticeScope<'_>,
    ) -> Result<Vec<Notice>, ConfigError> {
        let waited = self.waited_todos()?;
        if waited.is_empty() {
            return Ok(Vec::new());
        }
        let todos = EntryRows::new(self.conn, self.project_id).project_todos()?;
        let finished = todos
            .iter()
            .filter(|todo| *todo.status() == TodoStatus::Done && waited.contains(todo.id()))
            .map(|todo| (todo, NoticeReason::Finished));
        let ready = ready_among(&todos, &waited, scope.now).map(|todo| (todo, NoticeReason::Ready));
        let mut notices = Vec::new();
        for (todo, reason) in ready.chain(finished) {
            notices.extend(self.notify(scope, todo, reason)?);
        }
        Ok(notices)
    }

    /// Tells the waiters of `todo` why, and drops their waits.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the waits cannot be taken or a notice
    /// cannot be written.
    pub(super) fn notify(
        &self,
        scope: NoticeScope<'_>,
        todo: &Todo,
        reason: NoticeReason,
    ) -> Result<Vec<Notice>, ConfigError> {
        let waiters: Vec<String> = self
            .conn
            .prepare(TAKE_WAITERS)
            .and_then(|mut statement| {
                statement
                    .query_map(
                        named_params! { ":project": self.project_id, ":todo": todo.id().as_ref() },
                        |row| row.get(0),
                    )?
                    .collect::<Result<_, _>>()
            })
            .map_err(StoreError::sqlite)?;
        let sender = MailRows::bare_sender(scope.by);
        let body = reason.body(todo.id().as_ref(), todo.title().as_ref(), sender.label());
        waiters
            .iter()
            .filter_map(|name| AgentId::exactly(name))
            .map(|recipient| {
                let sent = MailRows::new(self.conn).store_message(
                    &MessageRow::builder()
                        .sender(&sender)
                        .recipient(&recipient)
                        .project_id(Some(self.project_id))
                        .body(&body)
                        .kind(MessageKind::from(reason))
                        .audience(Audience::One)
                        .now(scope.now)
                        .build(),
                    Vec::new(),
                )?;
                Ok(Notice::builder().recipient(recipient).sent(sent).build())
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::{thread, time::Duration};

    use muster_domain::{
        coordination::{
            AgentId, Audience, Author, HeldTodo, MAIL_WAITING_MAX, Message, MessageBody,
            MessageKind, Outgoing, TODO_WAITS_MAX, Todo, TodoDeletion, TodoLease, TodoStatus,
            TodoUpdate, TodoWait, WaitAction, Written,
        },
        port::{CoordinationStore, Mailbox},
        value::ProjectRoot,
    };
    use rusqlite::Connection;
    use tempfile::TempDir;

    use crate::{
        SqliteStore,
        coordination::todo_fixtures::{add, author, project, status},
        test_support::{database, fresh_store},
    };

    /// The agent waiting in every test.
    fn waiter() -> AgentId {
        AgentId::parse("waiter").unwrap()
    }

    /// Registers `agent` as waiting on `todo`.
    fn wait(store: &SqliteStore, root: &ProjectRoot, agent: &AgentId, todo: &Todo) -> TodoWait {
        store
            .wait_for_todo(root, agent, todo.id(), WaitAction::Register)
            .unwrap()
    }

    /// Has the waiter stop waiting on `todo`.
    fn stop_waiting(store: &SqliteStore, root: &ProjectRoot, todo: &Todo) -> TodoWait {
        store
            .wait_for_todo(root, &waiter(), todo.id(), WaitAction::Cancel)
            .unwrap()
    }

    /// Sets `todo` to `to` as the test author.
    fn set(
        store: &SqliteStore,
        root: &ProjectRoot,
        todo: &Todo,
        to: TodoStatus,
    ) -> Written<TodoUpdate> {
        store
            .update_todo(root, &author(), todo.id(), &status(to, false))
            .unwrap()
    }

    /// Every kept message to `agent`, oldest first.
    fn inbox(store: &SqliteStore, agent: &AgentId) -> Vec<Message> {
        store
            .messages(Some(agent), None, 500)
            .unwrap()
            .entries()
            .clone()
    }

    /// How many registrations the database holds.
    fn waits(scratch: &TempDir) -> i64 {
        Connection::open(database(scratch))
            .unwrap()
            .query_row("SELECT count(*) FROM todo_waiters", [], |row| row.get(0))
            .unwrap()
    }

    /// A todo with two blockers tells its waiter once, when the second is
    /// done, and never again on a later write.
    #[test]
    fn the_last_of_two_blockers_notifies_once() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        let first = add(&store, &root, "first", &[]);
        let second = add(&store, &root, "second", &[]);
        let after = add(&store, &root, "after", &[
            first.id().clone(),
            second.id().clone(),
        ]);
        let unrelated = add(&store, &root, "unrelated", &[]);
        assert!(matches!(
            wait(&store, &root, &waiter(), &after),
            TodoWait::Waiting(_)
        ));

        assert!(
            set(&store, &root, &first, TodoStatus::Done)
                .notices()
                .is_empty()
        );
        let finished = set(&store, &root, &second, TodoStatus::Done);
        assert!(
            set(&store, &root, &unrelated, TodoStatus::Done)
                .notices()
                .is_empty()
        );

        assert_eq!(finished.notices().len(), 1);
        assert_eq!(finished.notices()[0].recipient(), &waiter());
        let told = inbox(&store, &waiter());
        assert_eq!(told.len(), 1);
        assert_eq!(*told[0].kind(), MessageKind::TodoReady);
        assert_eq!(told[0].sender(), &author());
        assert!(told[0].body().as_ref().contains(after.id().as_ref()));
        assert!(told[0].body().as_ref().contains("\"after\""));
        assert_eq!(waits(&scratch), 0);
    }

    /// A todo claimable as the wait is asked answers ready and stores
    /// nothing, so no later write tells it again.
    #[test]
    fn a_todo_already_claimable_answers_ready_and_stores_nothing() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        let open = add(&store, &root, "open", &[]);
        let other = add(&store, &root, "other", &[]);

        assert!(matches!(
            wait(&store, &root, &waiter(), &open),
            TodoWait::Ready(_)
        ));
        set(&store, &root, &other, TodoStatus::Done);

        assert_eq!(waits(&scratch), 0);
        assert!(inbox(&store, &waiter()).is_empty());
    }

    /// Waiting twice is one registration, and past the most waits an agent
    /// is refused.
    #[test]
    fn registering_twice_waits_once_and_past_the_most_is_full() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        let blocker = add(&store, &root, "blocker", &[]);
        let blocked: Vec<Todo> = (0..=TODO_WAITS_MAX)
            .map(|at| {
                add(&store, &root, &format!("blocked {at}"), &[blocker
                    .id()
                    .clone()])
            })
            .collect();

        wait(&store, &root, &waiter(), &blocked[0]);
        wait(&store, &root, &waiter(), &blocked[0]);
        assert_eq!(waits(&scratch), 1);
        for todo in &blocked[1..TODO_WAITS_MAX] {
            assert!(matches!(
                wait(&store, &root, &waiter(), todo),
                TodoWait::Waiting(_)
            ));
        }

        assert_eq!(
            wait(&store, &root, &waiter(), &blocked[TODO_WAITS_MAX]),
            TodoWait::Full
        );
        assert!(matches!(
            wait(&store, &root, &waiter(), &blocked[0]),
            TodoWait::Waiting(_)
        ));
    }

    /// A done todo has nothing to wait for, a missing one is missing, and a
    /// cancel takes the wait back.
    #[test]
    fn done_missing_and_cancelled_waits() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        let blocker = add(&store, &root, "blocker", &[]);
        let blocked = add(&store, &root, "blocked", &[blocker.id().clone()]);
        let done = add(&store, &root, "done", &[]);
        set(&store, &root, &done, TodoStatus::Done);
        let gone = add(&store, &root, "gone", &[]);
        store
            .delete_todo(&root, &author(), gone.id(), HeldTodo::Keep)
            .unwrap();

        assert!(matches!(
            wait(&store, &root, &waiter(), &done),
            TodoWait::Done(_)
        ));
        assert_eq!(wait(&store, &root, &waiter(), &gone), TodoWait::Missing);
        wait(&store, &root, &waiter(), &blocked);
        assert_eq!(stop_waiting(&store, &root, &blocked), TodoWait::Cancelled {
            was_waiting: true
        });
        assert_eq!(stop_waiting(&store, &root, &blocked), TodoWait::Cancelled {
            was_waiting: false
        });
        set(&store, &root, &blocker, TodoStatus::Done);
        assert!(inbox(&store, &waiter()).is_empty());
    }

    /// A waiter whose inbox is full of unread mail is still told.
    #[test]
    fn a_full_inbox_still_gets_the_notice() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        let blocker = add(&store, &root, "blocker", &[]);
        let blocked = add(&store, &root, "blocked", &[blocker.id().clone()]);
        wait(&store, &root, &waiter(), &blocked);
        for at in 0..MAIL_WAITING_MAX {
            store
                .send(
                    &Outgoing::builder()
                        .sender(Author::human())
                        .recipient(waiter())
                        .project(None)
                        .body(MessageBody::try_new(format!("mail {at}")).unwrap())
                        .audience(Audience::One)
                        .build(),
                )
                .unwrap();
        }

        let finished = set(&store, &root, &blocker, TodoStatus::Done);

        assert_eq!(finished.notices().len(), 1);
        assert_eq!(inbox(&store, &waiter()).len(), MAIL_WAITING_MAX + 1);
    }

    /// A notice that cannot be stored leaves the todo write done and the
    /// wait standing for a later write to tell.
    #[test]
    fn a_failed_notice_keeps_the_update_and_the_wait() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        let blocker = add(&store, &root, "blocker", &[]);
        let blocked = add(&store, &root, "blocked", &[blocker.id().clone()]);
        wait(&store, &root, &waiter(), &blocked);
        Connection::open(database(&scratch))
            .unwrap()
            .execute_batch("DROP TABLE messages")
            .unwrap();

        let finished = set(&store, &root, &blocker, TodoStatus::Done);

        assert!(matches!(finished.outcome(), TodoUpdate::Updated(_)));
        assert!(finished.notices().is_empty());
        let stored = store.todos(&root).unwrap();
        assert_eq!(*stored[0].status(), TodoStatus::Done);
        assert_eq!(waits(&scratch), 1);
    }

    /// Deleting the last blocker unblocks the todo, which tells its waiter.
    #[test]
    fn deleting_the_last_blocker_notifies() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        let blocker = add(&store, &root, "blocker", &[]);
        let blocked = add(&store, &root, "blocked", &[blocker.id().clone()]);
        wait(&store, &root, &waiter(), &blocked);

        let deleted = store
            .delete_todo(&root, &author(), blocker.id(), HeldTodo::Keep)
            .unwrap();

        assert_eq!(*deleted.outcome(), TodoDeletion::Deleted);
        assert_eq!(deleted.notices().len(), 1);
        assert_eq!(*inbox(&store, &waiter())[0].kind(), MessageKind::TodoReady);
    }

    /// Deleting the waited todo tells its waiter it is gone.
    #[test]
    fn deleting_the_waited_todo_says_it_is_gone() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        let blocker = add(&store, &root, "blocker", &[]);
        let blocked = add(&store, &root, "blocked", &[blocker.id().clone()]);
        wait(&store, &root, &waiter(), &blocked);

        let deleted = store
            .delete_todo(&root, &author(), blocked.id(), HeldTodo::Keep)
            .unwrap();

        assert_eq!(deleted.notices().len(), 1);
        assert_eq!(*inbox(&store, &waiter())[0].kind(), MessageKind::TodoGone);
        assert_eq!(waits(&scratch), 0);
    }

    /// A todo whose blockers are done but another agent holds tells its
    /// waiter once it is handed back as pending, and that it is finished
    /// when it is finished instead.
    #[test]
    fn a_held_todo_tells_its_waiter_when_released_or_finished() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        let released = add(&store, &root, "released", &[]);
        let finished = add(&store, &root, "finished", &[]);
        set(&store, &root, &released, TodoStatus::InProgress);
        set(&store, &root, &finished, TodoStatus::InProgress);
        assert!(matches!(
            wait(&store, &root, &waiter(), &released),
            TodoWait::Waiting(_)
        ));
        assert!(matches!(
            wait(&store, &root, &waiter(), &finished),
            TodoWait::Waiting(_)
        ));

        set(&store, &root, &released, TodoStatus::Pending);
        set(&store, &root, &finished, TodoStatus::Done);

        let kinds: Vec<MessageKind> = inbox(&store, &waiter())
            .iter()
            .map(|message| *message.kind())
            .collect();
        assert_eq!(kinds, [MessageKind::TodoReady, MessageKind::TodoGone]);
    }

    /// An agent claiming the todo it waits on stops waiting on it.
    #[test]
    fn claiming_the_waited_todo_ends_the_wait() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        let held = add(&store, &root, "held", &[]);
        set(&store, &root, &held, TodoStatus::InProgress);
        wait(&store, &root, &waiter(), &held);
        set(&store, &root, &held, TodoStatus::Pending);
        wait(&store, &root, &AgentId::parse("late").unwrap(), &held);
        assert_eq!(waits(&scratch), 0);

        let blocker = add(&store, &root, "blocker", &[]);
        let blocked = add(&store, &root, "blocked", &[blocker.id().clone()]);
        wait(&store, &root, &waiter(), &blocked);
        store
            .claim_todo(
                &root,
                &waiter().author(),
                Some(blocked.id()),
                TodoLease::DEFAULT,
            )
            .unwrap();

        assert_eq!(waits(&scratch), 0);
    }

    /// Every agent waiting on a todo is told once.
    #[test]
    fn several_waiters_each_get_one() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        let blocker = add(&store, &root, "blocker", &[]);
        let blocked = add(&store, &root, "blocked", &[blocker.id().clone()]);
        let agents: Vec<AgentId> = ["one", "two", "three"]
            .iter()
            .map(|name| AgentId::parse(name).unwrap())
            .collect();
        for agent in &agents {
            wait(&store, &root, agent, &blocked);
        }

        let finished = set(&store, &root, &blocker, TodoStatus::Done);

        assert_eq!(finished.notices().len(), agents.len());
        for agent in &agents {
            assert_eq!(inbox(&store, agent).len(), 1);
        }
    }

    /// A wait asked as the last blocker finishes, from another process, is
    /// either answered ready or told once, never neither nor both.
    #[test]
    fn a_wait_racing_the_last_blocker_is_told_once() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        for round in 0..50 {
            let agent = AgentId::parse(&format!("racer-{round}")).unwrap();
            let blocker = add(&store, &root, "blocker", &[]);
            let blocked = add(&store, &root, "blocked", &[blocker.id().clone()]);
            let finisher = {
                let store = SqliteStore::open(&database(&scratch)).unwrap();
                let (root, blocker) = (root.clone(), blocker.clone());
                thread::spawn(move || set(&store, &root, &blocker, TodoStatus::Done))
            };
            let asked = {
                let store = SqliteStore::open(&database(&scratch)).unwrap();
                let (root, blocked, agent) = (root.clone(), blocked.clone(), agent.clone());
                thread::spawn(move || {
                    thread::sleep(Duration::from_micros(round * 20));
                    wait(&store, &root, &agent, &blocked)
                })
            };
            finisher.join().unwrap();
            let answered_ready = matches!(asked.join().unwrap(), TodoWait::Ready(_));

            let told = inbox(&store, &agent).len();
            assert_eq!(usize::from(answered_ready) + told, 1, "round {round}");
        }
    }
}
