use muster_application::MailRoom;
use muster_client::{LinkedIssueView, PageSize, TodoPage, TodoView};
use muster_domain::{
    coordination::{
        Author, ClaimState, HeldTodo, IssueKey, NewTodoTitle, NewTodoTitleError, Notice,
        TODO_DEPS_MAX, TODO_ID_MAX_CHARS, TODO_TITLE_MAX_CHARS, Todo, TodoChange, TodoDeletion,
        TodoDeps, TodoId, TodoIdError, TodoStatus, TodoUpdate,
    },
    port::{CoordinationStore, MailFlags, MailWaker, Mailbox, TrackerStore},
    value::{EpochSeconds, ProjectRoot},
};
use muster_os::clock::epoch_now;
use serde_json::json;
use typed_builder::TypedBuilder;

use crate::cli::{
    coordination::{page_cursor::PageCursor, todo_command::TodoCommand},
    failure::error::CliError,
    rows::{answer::Answer, attribution::Attribution, row::Row, row_kind::RowKind},
    tracker::{tracker_run::TrackerRun, tracker_words::TrackerWords},
};

/// What a refusal calls a todo's title.
const TODO_TITLE: &str = "todo title";
/// What a refusal calls a todo id.
const TODO_ID: &str = "todo id";
/// What a refusal calls a todo's dependencies.
const TODO_DEPS: &str = "dependency list";
/// Line printed when the project has no todos yet.
const EMPTY_NOTE: &str = "no todos; add one with `muster todo add <title>`";
/// Columns between the fields of a listed todo line.
const FIELD_GAP: &str = "  ";
/// Line printed under a page that more todos follow, before the cursor.
const MORE_NOTE: &str = "more follow; read on with `muster todo --cursor ";
/// The JSON key of the id a delete named.
const ID: &str = "id";
/// The JSON key of whether a delete found something.
const DELETED: &str = "deleted";
/// The JSON key of whether an unlink found a link.
const UNLINKED: &str = "unlinked";

/// The todos of a project, as `muster todo` reads and changes them.
#[derive(Clone, Copy, TypedBuilder)]
pub struct Todos<'a> {
    /// Where they are kept.
    store: &'a dyn CoordinationStore,
    /// The project.
    project: &'a ProjectRoot,
    /// Who a change is credited to.
    author: &'a Author,
    /// Where each todo's link to an issue is kept.
    trackers: &'a dyn TrackerStore,
    /// Where the notices a change stores are kept.
    mailbox: &'a dyn Mailbox,
    /// The flags a notice raises.
    flags: &'a dyn MailFlags,
    /// What wakes the agent a notice is for.
    waker: &'a dyn MailWaker,
}

impl Todos<'_> {
    /// Runs a `muster todo` action, returning what to print. Absent a
    /// subcommand, lists one page of `limit` todos after the todo `cursor`
    /// names.
    ///
    /// # Errors
    /// Returns [`CliError`] when a title, id or cursor is invalid, a status
    /// targets an unknown todo or one an agent holds, or the store cannot be read
    /// or written.
    pub fn run(
        &self,
        command: Option<TodoCommand>,
        limit: PageSize,
        cursor: Option<&str>,
    ) -> Result<Answer, CliError> {
        match command {
            None => self.list(limit, cursor, epoch_now()),
            Some(TodoCommand::Add { title, deps }) => self.add(&title, &deps),
            Some(TodoCommand::Status { id, status, force }) => self.set_status(&id, status, force),
            Some(TodoCommand::Link { id, issue }) => self.link(&id, &issue),
            Some(TodoCommand::Unlink { id }) => self.unlink(&id),
            Some(TodoCommand::Rm { id, force }) => self.remove(&id, HeldTodo::from_force(force)),
        }
    }

    /// Parses a user-supplied id into a validated [`TodoId`].
    ///
    /// # Errors
    /// Returns [`CliError::InvalidTodoId`] when the id is blank or whitespace-only,
    /// or [`CliError::TooLong`] past [`TODO_ID_MAX_CHARS`].
    fn id(id: &str) -> Result<TodoId, CliError> {
        TodoId::try_new(id).map_err(|error| match error {
            TodoIdError::LenCharMaxViolated => CliError::TooLong {
                what: TODO_ID,
                max: TODO_ID_MAX_CHARS,
                found: id.chars().count(),
            },
            TodoIdError::NotEmptyViolated => CliError::InvalidTodoId(id.to_string()),
        })
    }

    /// Lists one page of `limit` todos, after the position
    /// `cursor` names, as aligned `id  status  title`, one per line, with who
    /// holds it and for how long at `now` (Unix seconds), and how to read on
    /// when more follow.
    ///
    /// # Errors
    /// Returns [`CliError::InvalidCursor`] for a cursor no page printed, or a
    /// store read failure.
    fn list(
        &self,
        limit: PageSize,
        cursor: Option<&str>,
        now: EpochSeconds,
    ) -> Result<Answer, CliError> {
        let after = cursor.map(|raw| PageCursor(raw).position()).transpose()?;
        let todos = self.store.positioned_todos(self.project)?;
        let listed = &todos[TodoPage::resume(&todos, after)..];
        let page = TodoPage::of(
            listed
                .iter()
                .map(|(position, todo)| (*position, TodoView::at(todo, now))),
            limit,
        );
        let mut rows: Vec<Row> = listed
            .iter()
            .take(page.todos().len())
            .map(|(_, todo)| {
                Row::stated(
                    RowKind::Plain,
                    todo.id().as_ref(),
                    todo.effective_status(now).to_string(),
                    format!(
                        "{title}{claim}{attribution}",
                        title = todo.title().as_ref(),
                        claim = Self::claim_note(todo, now),
                        attribution = Attribution(todo.author()),
                    ),
                )
            })
            .collect();
        if todos.is_empty() {
            rows.push(Row::unlabeled(RowKind::Hint, EMPTY_NOTE));
        }
        if let Some(next) = page.cursor() {
            rows.push(Row::unlabeled(RowKind::Hint, format!("{MORE_NOTE}{next}`")));
        }
        Answer::of(rows, &page)
    }

    /// Who holds `todo` at `now`, as a suffix for its listed line: the holder and
    /// what its lease has left, or whose lease ran out.
    fn claim_note(todo: &Todo, now: EpochSeconds) -> String {
        match todo.claim_state(now) {
            ClaimState::Unclaimed => String::new(),
            ClaimState::Held { owner, expires_in } => format!(
                "{FIELD_GAP}[claimed by {owner}, {} left]",
                humantime::format_duration(expires_in)
            ),
            ClaimState::Stale { owner } => format!("{FIELD_GAP}[{owner}'s claim lapsed]"),
        }
    }

    /// Adds a new pending todo with `title` and `deps`, printing its generated id.
    ///
    /// # Errors
    /// Returns [`CliError::InvalidTodoTitle`] for a blank title,
    /// [`CliError::TooLong`] for one past [`TODO_TITLE_MAX_CHARS`],
    /// [`CliError::InvalidTodoId`] for a blank dependency id,
    /// [`CliError::TooMany`] for more than [`TODO_DEPS_MAX`] dependencies, or a
    /// store failure.
    fn add(&self, title: &str, deps: &[String]) -> Result<Answer, CliError> {
        let title = NewTodoTitle::try_new(title).map_err(|error| match error {
            NewTodoTitleError::TooLong => CliError::TooLong {
                what: TODO_TITLE,
                max: TODO_TITLE_MAX_CHARS,
                found: title.chars().count(),
            },
            NewTodoTitleError::Blank => CliError::InvalidTodoTitle(title.to_string()),
        })?;
        let ids = deps
            .iter()
            .map(|dep| Self::id(dep))
            .collect::<Result<Vec<_>, _>>()?;
        let deps = TodoDeps::try_new(ids).map_err(|_| CliError::TooMany {
            what: TODO_DEPS,
            max: TODO_DEPS_MAX,
            found: deps.len(),
        })?;
        let created = self
            .store
            .add_todo(self.project, self.author, &title, &deps)?;
        Answer::of(
            vec![Row::unlabeled(
                RowKind::Ok,
                created.id().as_ref().to_string(),
            )],
            &TodoView::at(&created, epoch_now()),
        )
    }

    /// Sets the status of the todo identified by `id`, overriding an
    /// agent's live claim when `force` is set, and tells the agents waiting
    /// on a todo the change made claimable or finished.
    ///
    /// # Errors
    /// Returns [`CliError::InvalidTodoId`] for a blank id, [`CliError::UnknownTodo`]
    /// when no todo has that id, [`CliError::HeldByOther`] when an agent holds it
    /// and `force` is off, or a store failure.
    fn set_status(&self, id: &str, status: TodoStatus, force: bool) -> Result<Answer, CliError> {
        let parsed = Self::id(id)?;
        let change = TodoChange::builder()
            .title(None)
            .status(Some(status))
            .force(force)
            .build();
        let written = self
            .store
            .update_todo(self.project, self.author, &parsed, &change)?;
        self.announce(written.notices());
        match written.outcome().clone() {
            TodoUpdate::Updated(updated) => Answer::of(
                vec![Row::unlabeled(RowKind::Ok, format!("{parsed} is {status}"))],
                &TodoView::at(&updated, epoch_now()),
            ),
            TodoUpdate::HeldBy { owner, expires_in } => {
                Err(CliError::todo_held(&parsed, &owner, expires_in))
            },
            TodoUpdate::Missing => Err(CliError::UnknownTodo(id.to_string())),
        }
    }

    /// Links the todo identified by `id` to `issue`, showing the link.
    ///
    /// # Errors
    /// Returns [`CliError::InvalidTodoId`] for a blank id,
    /// [`CliError::InvalidArgument`] for an issue key out of form, or a
    /// store failure, which a project with no tracker, an unknown todo and
    /// an issue of another team are.
    fn link(&self, id: &str, issue: &str) -> Result<Answer, CliError> {
        let parsed = Self::id(id)?;
        let issue = IssueKey::try_new(issue).map_err(|_| {
            CliError::InvalidArgument(format!("{} {issue}", TrackerWords::NotAnIssue))
        })?;
        self.trackers.link_issue(self.project, &parsed, &issue)?;
        let threads = self.trackers.linked_threads(self.project)?;
        let link = threads
            .iter()
            .find(|thread| *thread.link().todo() == parsed)
            .map(LinkedIssueView::from);
        Answer::of(link.iter().map(TrackerRun::link_row).collect(), &link)
    }

    /// Unlinks the todo identified by `id`. Unlinking one that is not linked
    /// is not an error.
    ///
    /// # Errors
    /// Returns [`CliError::InvalidTodoId`] for a blank id, or a store failure.
    fn unlink(&self, id: &str) -> Result<Answer, CliError> {
        let parsed = Self::id(id)?;
        let unlinked = self.trackers.unlink_issue(self.project, &parsed)?;
        let row = if unlinked {
            Row::unlabeled(RowKind::Ok, format!("unlinked '{parsed}'"))
        } else {
            Row::unlabeled(RowKind::Hint, format!("'{parsed}' is linked to no issue"))
        };
        Answer::of(
            vec![row],
            &json!({ ID: parsed.as_ref(), UNLINKED: unlinked }),
        )
    }

    /// Deletes the todo identified by `id`, doing with one an agent holds
    /// what `held` says, and tells its waiters and those of the todos its
    /// removal made claimable. Deleting an absent todo is not an error.
    ///
    /// # Errors
    /// Returns [`CliError::InvalidTodoId`] for a blank id,
    /// [`CliError::HeldByOther`] when an agent holds it and `held` keeps it,
    /// or a store failure.
    fn remove(&self, id: &str, held: HeldTodo) -> Result<Answer, CliError> {
        let parsed = Self::id(id)?;
        let written = self
            .store
            .delete_todo(self.project, self.author, &parsed, held)?;
        self.announce(written.notices());
        let deletion = written.outcome().clone();
        let row = match &deletion {
            TodoDeletion::Deleted => Row::unlabeled(RowKind::Ok, format!("removed '{parsed}'")),
            TodoDeletion::Missing => {
                Row::unlabeled(RowKind::Hint, format!("no todo '{parsed}' to remove"))
            },
            TodoDeletion::HeldBy { owner, expires_in } => {
                return Err(CliError::todo_held(&parsed, owner, *expires_in));
            },
        };
        Answer::of(
            vec![row],
            &json!({ ID: parsed.as_ref(), DELETED: deletion == TodoDeletion::Deleted }),
        )
    }

    /// Makes `notices` known to their agents, as a send does.
    fn announce(&self, notices: &[Notice]) {
        MailRoom::builder()
            .mailbox(self.mailbox)
            .flags(self.flags)
            .build()
            .announce(notices, self.waker);
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, sync::LazyLock, time::Duration};

    use muster_domain::{
        coordination::{
            AgentId, Claim, Message, MessageKind, TodoLease, WaitAction,
            testing::{FakeMailFlags, RecordingWaker},
        },
        port::StackStore,
    };
    use muster_store::{
        SqliteStore,
        test_support::{fresh_store, spec},
    };
    use tempfile::TempDir;

    use super::*;

    /// The todos of a project, `project`, changed by the human.
    fn todos<'a>(store: &'a SqliteStore, project: &'a ProjectRoot) -> Todos<'a> {
        static FLAGS: LazyLock<FakeMailFlags> = LazyLock::new(FakeMailFlags::default);
        static WAKER: LazyLock<RecordingWaker> = LazyLock::new(RecordingWaker::default);
        telling(store, project, &FLAGS, &WAKER)
    }

    /// The todos of `project`, changed by the human, raising `flags` and
    /// waking through `waker` for the agents a change tells.
    fn telling<'a>(
        store: &'a SqliteStore,
        project: &'a ProjectRoot,
        flags: &'a FakeMailFlags,
        waker: &'a RecordingWaker,
    ) -> Todos<'a> {
        static HUMAN: LazyLock<Author> = LazyLock::new(Author::human);
        Todos::builder()
            .store(store)
            .project(project)
            .author(&HUMAN)
            .trackers(store)
            .mailbox(store)
            .flags(flags)
            .waker(waker)
            .build()
    }

    /// A store with one registered project, and the scratch folder holding
    /// both.
    fn fixture() -> (SqliteStore, ProjectRoot, TempDir) {
        let (store, scratch) = fresh_store();
        let dir = scratch.path().join("shop");
        fs::create_dir_all(&dir).unwrap();
        let root = ProjectRoot::try_new(dir.canonicalize().unwrap()).unwrap();
        store
            .add_process(&root, &spec("web", "true"), &Author::human())
            .unwrap();
        (store, root, scratch)
    }

    /// The added id is the row detail, so a script can capture it directly.
    fn added_id(store: &SqliteStore, root: &ProjectRoot, title: &str) -> String {
        todos(store, root).add(title, &[]).unwrap().rows()[0]
            .detail()
            .clone()
    }

    /// `id`'s todo claimed by `agent` with the default lease.
    fn claim(store: &SqliteStore, root: &ProjectRoot, agent: &str, id: &str) -> Todo {
        let claim = store
            .claim_todo(
                root,
                &Author::agent(agent),
                Some(&Todos::id(id).unwrap()),
                TodoLease::DEFAULT,
            )
            .unwrap();
        let Claim::Claimed(todo) = claim else {
            panic!("the todo is free, got {claim:?}");
        };
        todo
    }

    /// The moment leases are read at.
    fn now() -> EpochSeconds {
        epoch_now()
    }

    /// Adding prints the id; listing shows it with the pending status and title.
    #[test]
    fn add_then_list() {
        let (store, root, _scratch) = fixture();
        let id = added_id(&store, &root, "wire the store");

        let listed = todos(&store, &root)
            .list(PageSize::default(), None, now())
            .unwrap();
        assert_eq!(listed.rows().len(), 1);
        assert_eq!(listed.shown(), format!("{id}  pending  wire the store"));
        assert_eq!(listed.json()["todos"][0]["id"], id.as_str());
        assert_eq!(listed.json()["todos"][0]["status"], "pending");
    }

    /// A claimed todo lists its holder and lease; once the lease lapses it
    /// lists as pending, naming whose claim ran out.
    #[test]
    fn list_shows_the_claim_and_a_lapsed_one() {
        let (store, root, _scratch) = fixture();
        let id = added_id(&store, &root, "task");
        let todo = claim(&store, &root, "claude", &id);
        let until = *todo.claim().as_ref().unwrap().claimed_until();

        let held = todos(&store, &root)
            .list(
                PageSize::default(),
                None,
                EpochSeconds::new(until.into_inner() - 90),
            )
            .unwrap();
        assert_eq!(
            held.shown(),
            format!(
                "{id}  in-progress  task  [claimed by claude, {} left]  (by claude)",
                humantime::format_duration(Duration::from_secs(90))
            )
        );
        let lapsed = todos(&store, &root)
            .list(
                PageSize::default(),
                None,
                until.after(Duration::from_secs(1)),
            )
            .unwrap();
        assert_eq!(
            lapsed.shown(),
            format!("{id}  pending  task  [claude's claim lapsed]  (by claude)")
        );
    }

    /// The agent waiting on a todo in the CLI tests.
    fn waiter() -> AgentId {
        AgentId::parse("waiter").unwrap()
    }

    /// The messages kept for the waiter.
    fn told(store: &SqliteStore) -> Vec<Message> {
        store
            .messages(Some(&waiter()), None, 10)
            .unwrap()
            .entries()
            .clone()
    }

    /// A todo waiting on two blockers, the waiter registered on it, and the
    /// blockers' ids.
    fn blocked_twice(store: &SqliteStore, root: &ProjectRoot) -> [String; 2] {
        let blockers = [
            added_id(store, root, "first"),
            added_id(store, root, "second"),
        ];
        let blocked = todos(store, root).add("blocked", &blockers).unwrap().rows()[0]
            .detail()
            .clone();
        store
            .wait_for_todo(
                root,
                &waiter(),
                &Todos::id(&blocked).unwrap(),
                WaitAction::Register,
            )
            .unwrap();
        blockers
    }

    /// Finishing the last of two blockers with `muster todo status` tells
    /// the waiter once, raising its flag and waking it.
    #[test]
    fn finishing_the_last_blocker_from_the_cli_tells_the_waiter() {
        let (store, root, _scratch) = fixture();
        let (flags, waker) = (FakeMailFlags::default(), RecordingWaker::default());
        let [first, second] = blocked_twice(&store, &root);

        telling(&store, &root, &flags, &waker)
            .set_status(&first, TodoStatus::Done, false)
            .unwrap();
        assert!(told(&store).is_empty());
        assert!(!flags.is_raised(&waiter()));
        telling(&store, &root, &flags, &waker)
            .set_status(&second, TodoStatus::Done, false)
            .unwrap();

        let told = told(&store);
        assert_eq!(told.len(), 1);
        assert_eq!(*told[0].kind(), MessageKind::TodoReady);
        assert!(told[0].sender().is_human());
        assert!(flags.is_raised(&waiter()));
        assert_eq!(waker.woken().len(), 1);
    }

    /// Removing the last blocker with `muster todo rm` tells the waiter.
    #[test]
    fn removing_the_last_blocker_from_the_cli_tells_the_waiter() {
        let (store, root, _scratch) = fixture();
        let (flags, waker) = (FakeMailFlags::default(), RecordingWaker::default());
        let [first, second] = blocked_twice(&store, &root);
        telling(&store, &root, &flags, &waker)
            .set_status(&first, TodoStatus::Done, false)
            .unwrap();

        telling(&store, &root, &flags, &waker)
            .remove(&second, HeldTodo::Keep)
            .unwrap();

        assert_eq!(*told(&store)[0].kind(), MessageKind::TodoReady);
        assert_eq!(waker.woken().len(), 1);
    }

    /// Setting a status updates the listed line; an unknown id errors.
    #[test]
    fn status_updates_and_unknown_errors() {
        let (store, root, _scratch) = fixture();
        let id = added_id(&store, &root, "task");

        let ok = todos(&store, &root)
            .set_status(&id, TodoStatus::Done, false)
            .unwrap();
        assert_eq!(ok.rows()[0].kind(), RowKind::Ok);
        assert_eq!(ok.json()["status"], "done");
        assert!(
            todos(&store, &root)
                .list(PageSize::default(), None, now())
                .unwrap()
                .shown()
                .contains("done")
        );

        let unknown = TodoId::generate().unwrap();
        assert!(matches!(
            todos(&store, &root).set_status(unknown.as_ref(), TodoStatus::Done, false),
            Err(CliError::UnknownTodo(_))
        ));
    }

    /// The human is refused a todo an agent holds, naming the agent, until
    /// they force it.
    #[test]
    fn a_held_todo_needs_force() {
        let (store, root, _scratch) = fixture();
        let id = added_id(&store, &root, "task");
        claim(&store, &root, "claude", &id);

        let refused = todos(&store, &root).set_status(&id, TodoStatus::Done, false);
        assert!(matches!(
            refused,
            Err(CliError::HeldByOther { ref owner, .. }) if owner == &Author::agent("claude")
        ));
        assert!(refused.unwrap_err().to_string().contains("--force"));

        todos(&store, &root)
            .set_status(&id, TodoStatus::Done, true)
            .unwrap();
        assert!(
            todos(&store, &root)
                .list(PageSize::default(), None, now())
                .unwrap()
                .shown()
                .contains("done")
        );
    }

    /// Deleting a todo an agent holds is refused, naming the agent and
    /// leaving the todo, until the human forces it.
    #[test]
    fn deleting_a_held_todo_needs_force() {
        let (store, root, _scratch) = fixture();
        let id = added_id(&store, &root, "task");
        claim(&store, &root, "claude", &id);

        let refused = todos(&store, &root).remove(&id, HeldTodo::Keep);
        assert!(matches!(
            refused,
            Err(CliError::HeldByOther { ref owner, .. }) if owner == &Author::agent("claude")
        ));
        assert_eq!(store.todos(&root).unwrap().len(), 1, "it is still there");

        let forced = todos(&store, &root).remove(&id, HeldTodo::Delete).unwrap();
        assert_eq!(forced.json()["deleted"], true);
        assert!(store.todos(&root).unwrap().is_empty());
    }

    /// Titles line up past the widest status, as every table does.
    #[test]
    fn list_aligns_titles_past_the_widest_status() {
        let (store, root, _scratch) = fixture();
        let started = added_id(&store, &root, "started");
        let waiting = added_id(&store, &root, "waiting");
        todos(&store, &root)
            .set_status(&started, TodoStatus::InProgress, false)
            .unwrap();

        let listed = todos(&store, &root)
            .list(PageSize::default(), None, now())
            .unwrap();
        let lines: Vec<String> = listed.shown().lines().map(str::to_string).collect();
        assert!(
            lines[0].starts_with(&format!("{started}  in-progress  started  [claimed by")),
            "{lines:?}"
        );
        assert_eq!(lines[1], format!("{waiting}  pending      waiting"));
    }

    /// Removing succeeds once, then reports absence idempotently.
    #[test]
    fn remove_is_idempotent() {
        let (store, root, _scratch) = fixture();
        let id = added_id(&store, &root, "task");

        let first = todos(&store, &root).remove(&id, HeldTodo::Keep).unwrap();
        assert_eq!(first.rows()[0].kind(), RowKind::Ok);
        assert_eq!(first.json()["deleted"], true);
        assert_eq!(
            todos(&store, &root)
                .remove(&id, HeldTodo::Keep)
                .unwrap()
                .rows()[0]
                .kind(),
            RowKind::Hint
        );
    }

    /// A blank id or title is rejected before the store is touched.
    #[test]
    fn blank_inputs_are_rejected() {
        let (store, root, _scratch) = fixture();
        assert!(matches!(
            todos(&store, &root).add("   ", &[]),
            Err(CliError::InvalidTodoTitle(_))
        ));
        assert!(matches!(
            todos(&store, &root).add(&"x".repeat(TODO_TITLE_MAX_CHARS + 1), &[]),
            Err(CliError::TooLong {
                max: TODO_TITLE_MAX_CHARS,
                ..
            })
        ));
        assert!(matches!(
            todos(&store, &root).add("task", &["  ".to_string()]),
            Err(CliError::InvalidTodoId(_))
        ));
        assert!(matches!(
            todos(&store, &root).remove("  ", HeldTodo::Keep),
            Err(CliError::InvalidTodoId(_))
        ));
    }

    /// A listing pages by cursor like `todo_list`, saying how to read on; a
    /// todo deleted where a page ended never breaks the next page, and text
    /// no page printed is refused.
    #[test]
    fn list_pages_by_cursor() {
        let (store, root, _scratch) = fixture();
        let ids: Vec<String> = ["one", "two", "three"]
            .iter()
            .map(|title| added_id(&store, &root, title))
            .collect();
        let two = PageSize::try_new(2).unwrap();

        let first = todos(&store, &root).list(two, None, now()).unwrap();
        assert_eq!(first.json()["todos"].as_array().unwrap().len(), 2);
        assert_eq!(first.json()["more"], true);
        let cursor = first.json()["cursor"].as_str().unwrap().to_string();
        assert!(
            first.rows()[2]
                .detail()
                .contains(&format!("--cursor {cursor}`")),
            "{:?}",
            first.rows()
        );
        let id = TodoId::try_new(ids[1].as_str()).unwrap();
        assert_eq!(
            *store
                .delete_todo(&root, &Author::human(), &id, HeldTodo::Keep)
                .unwrap()
                .outcome(),
            TodoDeletion::Deleted
        );

        let rest = todos(&store, &root)
            .list(two, Some(&cursor), now())
            .unwrap();
        assert_eq!(rest.json()["todos"][0]["id"], ids[2].as_str());
        assert_eq!(rest.json()["more"], false);
        assert!(rest.json().get("cursor").is_none());
        assert_eq!(rest.rows().len(), 1);

        assert!(matches!(
            todos(&store, &root).list(two, Some(&ids[0]), now()),
            Err(CliError::InvalidCursor(_))
        ));
    }

    /// An empty store lists a hint rather than nothing.
    #[test]
    fn list_reports_empty() {
        let (store, root, _scratch) = fixture();
        assert_eq!(
            todos(&store, &root)
                .list(PageSize::default(), None, now())
                .unwrap()
                .rows()[0]
                .detail(),
            EMPTY_NOTE
        );
    }
}
