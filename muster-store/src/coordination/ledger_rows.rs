use std::path::PathBuf;

use muster_domain::{
    config::ConfigError,
    coordination::{
        AgentId, EntryPage, EntryPosition, LEDGER_KEPT_MAX, LEDGER_RETENTION, LedgerDetail,
        LedgerEntry, LedgerKind, LedgerQuery, NewLedgerEntry, TodoId,
    },
    port::Ledger,
    value::ProjectRoot,
};
use muster_os::clock::epoch_now;
use rusqlite::{Row, named_params};

use crate::{
    coordination::tracker_rows::TrackerRows,
    sql::{BindInteger, Field, FromRow, ReadRows},
    sqlite_store::SqliteStore,
    state::project_rows::{FOLDER_NOT_ABSOLUTE, ProjectRows},
    store_error::StoreError,
};

/// Selects the entry columns a [`LedgerEntry`] is read from by name, each with
/// the root of its project, of the entries of `:project` after `:after`
/// that `:todo`, `:agent` and `:kind` leave in when they are not NULL.
const SELECT_ENTRIES: &str = "\
SELECT l.id, l.agent, p.root AS project, l.todo_id, l.kind, l.detail, l.at \
FROM ledger l JOIN projects p ON p.id = l.project_id \
WHERE l.project_id = :project AND l.id > :after \
  AND (:todo IS NULL OR l.todo_id = :todo) \
  AND (:agent IS NULL OR l.agent = :agent) \
  AND (:kind IS NULL OR l.kind = :kind) \
ORDER BY l.id LIMIT :limit";
/// Selects the entry columns a [`LedgerEntry`] is read from, of the newest
/// `:limit` entries of `:project`, newest first.
const SELECT_LATEST: &str = "\
SELECT l.id, l.agent, p.root AS project, l.todo_id, l.kind, l.detail, l.at \
FROM ledger l JOIN projects p ON p.id = l.project_id \
WHERE l.project_id = :project ORDER BY l.id DESC LIMIT :limit";
/// Stores an entry, answering its id.
const INSERT_ENTRY: &str = "\
INSERT INTO ledger (project_id, agent, todo_id, kind, detail, at) \
VALUES (:project, :agent, :todo, :kind, :detail, :now) RETURNING id";
/// Drops the entries of `:project` written before `:cut`, but those of a
/// thread whose todo is in progress under a claim still live at `:now`.
const DELETE_AGED: &str = "\
DELETE FROM ledger WHERE project_id = :project AND at < :cut AND NOT (todo_id IS NOT NULL \
    AND EXISTS (SELECT 1 FROM todos t WHERE t.project_id = ledger.project_id \
        AND t.id = ledger.todo_id AND t.status = 'in-progress' AND t.claimed_until >= :now))";
/// Drops all but the newest `:keep` entries of `:project`, open threads
/// included, so no agent grows the database.
const DELETE_SURPLUS: &str = "\
DELETE FROM ledger WHERE project_id = :project AND id NOT IN (\
    SELECT id FROM ledger WHERE project_id = :project ORDER BY id DESC LIMIT :keep)";
/// Selects the entry columns a [`LedgerEntry`] is read from, the newest entry of
/// each thread of `:project` whose todo is not done, newest first.
const SELECT_THREADS: &str = "\
SELECT l.id, l.agent, p.root AS project, l.todo_id, l.kind, l.detail, l.at \
FROM ledger l JOIN projects p ON p.id = l.project_id \
WHERE l.project_id = :project AND l.todo_id IS NOT NULL \
  AND l.id = (SELECT MAX(m.id) FROM ledger m \
              WHERE m.project_id = l.project_id AND m.todo_id = l.todo_id) \
  AND EXISTS (SELECT 1 FROM todos t WHERE t.project_id = l.project_id \
              AND t.id = l.todo_id AND t.status != 'done') \
ORDER BY l.id DESC LIMIT :limit";
/// The position a read starts after when none is given: before every entry.
const PAGE_START: i64 = 0;
/// What a stored agent name is called in a refusal.
const AGENT_NAME: &str = "agent name";
/// Why a stored agent name that is not one as written is refused.
const NOT_AN_AGENT_ID: &str = "it does not read as an agent id";
/// What a stored project root is called in a refusal.
const PROJECT_ROOT: &str = "project root";
/// What a stored entry id is called in a refusal.
const ENTRY_ID: &str = "ledger entry id";
/// What a stored todo id is called in a refusal.
const TODO_ID: &str = "ledger todo id";
/// What a stored entry kind is called in a refusal.
pub(super) const ENTRY_KIND: &str = "ledger entry kind";
/// What a stored entry detail is called in a refusal.
const ENTRY_DETAIL: &str = "ledger entry detail";
/// What a stored write time is called in a refusal.
const WRITE_TIME: &str = "ledger write time";

impl FromRow for LedgerEntry {
    /// Reads a [`SELECT_ENTRIES`] row.
    fn from_row(row: &Row) -> Result<Self, ConfigError> {
        let id: i64 = row.get("id").map_err(StoreError::sqlite)?;
        let agent: String = row.get("agent").map_err(StoreError::sqlite)?;
        let root: String = row.get("project").map_err(StoreError::sqlite)?;
        let todo: Option<String> = row.get("todo_id").map_err(StoreError::sqlite)?;
        let kind: String = row.get("kind").map_err(StoreError::sqlite)?;
        let detail: String = row.get("detail").map_err(StoreError::sqlite)?;
        let at: i64 = row.get("at").map_err(StoreError::sqlite)?;
        Ok(LedgerEntry::builder()
            .position(EntryPosition::try_new(id).map_err(|error| Field(ENTRY_ID).refused(&error))?)
            .at(Field(WRITE_TIME).epoch(at)?)
            .agent(
                AgentId::exactly(&agent)
                    .ok_or_else(|| Field(AGENT_NAME).corrupt(NOT_AN_AGENT_ID))?,
            )
            .project(
                ProjectRoot::try_new(PathBuf::from(root))
                    .map_err(|_| Field(PROJECT_ROOT).corrupt(FOLDER_NOT_ABSOLUTE))?,
            )
            .todo(
                todo.map(|todo| {
                    TodoId::try_new(todo).map_err(|error| Field(TODO_ID).refused(&error))
                })
                .transpose()?,
            )
            .kind(
                kind.parse::<LedgerKind>()
                    .map_err(|error| Field(ENTRY_KIND).corrupt(error))?,
            )
            .detail(
                LedgerDetail::try_new(detail)
                    .map_err(|error| Field(ENTRY_DETAIL).refused(&error))?,
            )
            .build())
    }
}

impl SqliteStore {
    /// At most `limit` entries of `project` that `select` picks, a row that
    /// does not read as one standing as its own error.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the project is not registered or the
    /// store cannot be read.
    fn entry_rows(
        &self,
        select: &str,
        project: &ProjectRoot,
        limit: usize,
    ) -> Result<Vec<Result<LedgerEntry, ConfigError>>, ConfigError> {
        self.read(|conn| {
            let project = ProjectRows::new(conn).require(project)?.0;
            conn.read_rows(
                select,
                named_params! { ":project": project, ":limit": limit.bound() },
                |row| Ok(LedgerEntry::from_row(row)),
            )
        })
    }
}

impl Ledger for SqliteStore {
    fn record(&self, entry: &NewLedgerEntry) -> Result<EntryPosition, ConfigError> {
        self.write(|conn| {
            let now = epoch_now();
            let project = ProjectRows::new(conn).require(entry.project())?.0;
            conn.execute(DELETE_AGED, named_params! {
                ":project": project,
                ":cut": now.before(LEDGER_RETENTION).bound(),
                ":now": now.bound(),
            })
            .map_err(StoreError::sqlite)?;
            conn.execute(DELETE_SURPLUS, named_params! {
                ":project": project,
                ":keep": LEDGER_KEPT_MAX.saturating_sub(1).bound(),
            })
            .map_err(StoreError::sqlite)?;
            let id: i64 = conn
                .query_row(
                    INSERT_ENTRY,
                    named_params! {
                        ":project": project,
                        ":agent": entry.agent().as_ref(),
                        ":todo": entry.todo().as_ref().map(AsRef::<str>::as_ref),
                        ":kind": entry.kind().to_string(),
                        ":detail": entry.detail().as_ref(),
                        ":now": now.bound(),
                    },
                    |row| row.get(0),
                )
                .map_err(StoreError::sqlite)?;
            if let Some(todo) = entry.todo()
                && entry.kind().is_sent()
            {
                TrackerRows::new(conn, project).queue_entry(id, todo)?;
            }
            EntryPosition::try_new(id).map_err(|error| Field(ENTRY_ID).refused(&error))
        })
    }

    fn latest_entries(
        &self,
        project: &ProjectRoot,
        limit: usize,
    ) -> Result<Vec<Result<LedgerEntry, ConfigError>>, ConfigError> {
        self.entry_rows(SELECT_LATEST, project, limit)
    }

    fn open_threads(
        &self,
        project: &ProjectRoot,
        limit: usize,
    ) -> Result<Vec<Result<LedgerEntry, ConfigError>>, ConfigError> {
        self.entry_rows(SELECT_THREADS, project, limit)
    }

    fn entries(
        &self,
        query: &LedgerQuery,
        after: Option<EntryPosition>,
        limit: usize,
    ) -> Result<EntryPage<LedgerEntry>, ConfigError> {
        self.read(|conn| {
            let project = ProjectRows::new(conn).require(query.project())?.0;
            let rows = conn.read_rows(
                SELECT_ENTRIES,
                named_params! {
                    ":project": project,
                    ":after": after.map_or(PAGE_START, EntryPosition::into_inner),
                    ":todo": query.todo().as_ref().map(AsRef::<str>::as_ref),
                    ":agent": query.agent().as_ref().map(AsRef::<str>::as_ref),
                    ":kind": query.kind().map(|kind| kind.to_string()),
                    ":limit": limit.saturating_add(1).bound(),
                },
                |row| LedgerEntry::from_row(row).map(|entry| (*entry.position(), entry)),
            )?;
            Ok(EntryPage::of(rows, limit))
        })
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use muster_domain::{
        coordination::{Author, NewTodoTitle, TodoDeps, TodoLease},
        port::{CoordinationStore, StackStore},
        value::ONE_DAY,
    };
    use rusqlite::{Connection, params};
    use tempfile::TempDir;

    use super::*;
    use crate::test_support::{database, fresh_store, spec};

    /// The agent every test entry is written by.
    const AGENT: &str = "agent-6b73f9b0d2a1";
    /// Another agent.
    const OTHER: &str = "designer";

    /// The agent id `name`.
    fn agent(name: &str) -> AgentId {
        AgentId::parse(name).unwrap()
    }

    /// Registers a project at a fresh folder under `scratch`.
    fn project(store: &SqliteStore, scratch: &TempDir) -> ProjectRoot {
        let dir = scratch.path().join("shop");
        fs::create_dir_all(&dir).unwrap();
        let root = ProjectRoot::try_new(dir.canonicalize().unwrap()).unwrap();
        store
            .add_process(&root, &spec("web", "true"), &Author::human())
            .unwrap();
        root
    }

    /// An entry of `kind` by `who` in `root` saying `text`, on `todo`.
    fn entry(
        root: &ProjectRoot,
        who: &str,
        todo: Option<&TodoId>,
        kind: LedgerKind,
        text: &str,
    ) -> NewLedgerEntry {
        NewLedgerEntry::builder()
            .agent(agent(who))
            .project(root.clone())
            .todo(todo.cloned())
            .kind(kind)
            .detail(LedgerDetail::try_new(text).unwrap())
            .build()
    }

    /// Adds a todo to `root` and claims it for the agent, so its thread is
    /// open.
    fn open_thread(store: &SqliteStore, root: &ProjectRoot) -> TodoId {
        let me = agent(AGENT).author();
        let todo = store
            .add_todo(
                root,
                &me,
                &NewTodoTitle::try_new("port the store").unwrap(),
                &TodoDeps::try_new(Vec::new()).unwrap(),
            )
            .unwrap();
        store
            .claim_todo(root, &me, Some(todo.id()), TodoLease::DEFAULT)
            .unwrap();
        todo.id().clone()
    }

    /// Ages every entry of the database at `path` past the retention.
    fn age_all(path: &Path) {
        let aged = epoch_now().before(LEDGER_RETENTION + ONE_DAY).bound();
        Connection::open(path)
            .unwrap()
            .execute("UPDATE ledger SET at = ?1", params![aged])
            .unwrap();
    }

    /// The details `page` holds, oldest first.
    fn details(page: &EntryPage<LedgerEntry>) -> Vec<String> {
        page.entries()
            .iter()
            .map(|entry| entry.detail().to_string())
            .collect()
    }

    /// The latest entries come newest first, at most as many as asked for,
    /// and only of the project named.
    #[test]
    fn the_latest_entries_are_the_newest_of_their_project() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch);
        for text in ["one", "two", "three"] {
            store
                .record(&entry(&root, AGENT, None, LedgerKind::Status, text))
                .unwrap();
        }
        let dir = scratch.path().join("blog");
        fs::create_dir_all(&dir).unwrap();
        let other = ProjectRoot::try_new(dir.canonicalize().unwrap()).unwrap();
        store
            .add_process(&other, &spec("api", "true"), &Author::human())
            .unwrap();
        store
            .record(&entry(&other, AGENT, None, LedgerKind::Status, "elsewhere"))
            .unwrap();

        let latest = store.latest_entries(&root, 2).unwrap();

        let read: Vec<String> = latest
            .iter()
            .map(|entry| entry.as_ref().unwrap().detail().to_string())
            .collect();
        assert_eq!(read, ["three", "two"]);
    }

    /// One entry that does not read is an error in its place and hides no
    /// other.
    #[test]
    fn an_unreadable_entry_hides_no_other() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch);
        for text in ["one", "two", "three"] {
            store
                .record(&entry(&root, AGENT, None, LedgerKind::Status, text))
                .unwrap();
        }
        Connection::open(database(&scratch))
            .unwrap()
            .execute("UPDATE ledger SET agent = '' WHERE detail = 'two'", [])
            .unwrap();

        let latest = store.latest_entries(&root, 3).unwrap();

        let read: Vec<bool> = latest.iter().map(Result::is_ok).collect();
        assert_eq!(read, [true, false, true]);
    }

    /// An entry reads back whole, in the order written, and a query keeps
    /// only its thread, agent or kind.
    #[test]
    fn entries_read_back_in_order_and_a_query_narrows_them() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch);
        let thread = open_thread(&store, &root);
        store
            .record(&entry(
                &root,
                AGENT,
                Some(&thread),
                LedgerKind::Intent,
                "port it",
            ))
            .unwrap();
        store
            .record(&entry(&root, OTHER, None, LedgerKind::Status, "waiting"))
            .unwrap();
        store
            .record(&entry(
                &root,
                AGENT,
                Some(&thread),
                LedgerKind::Handover,
                "left off",
            ))
            .unwrap();
        let all = LedgerQuery::builder().project(root.clone()).build();

        let page = store.entries(&all, None, 10).unwrap();
        let mine = LedgerQuery::builder()
            .project(root.clone())
            .agent(Some(agent(AGENT)))
            .build();
        let thread_only = LedgerQuery::builder()
            .project(root.clone())
            .todo(Some(thread.clone()))
            .kind(Some(LedgerKind::Handover))
            .build();

        assert_eq!(details(&page), ["port it", "waiting", "left off"]);
        assert_eq!(page.entries()[0].todo().as_ref(), Some(&thread));
        assert_eq!(page.entries()[0].kind(), &LedgerKind::Intent);
        assert_eq!(page.entries()[0].agent(), &agent(AGENT));
        assert_eq!(details(&store.entries(&mine, None, 10).unwrap()), [
            "port it", "left off"
        ]);
        assert_eq!(details(&store.entries(&thread_only, None, 10).unwrap()), [
            "left off"
        ]);
    }

    /// A read resumes after the position a page ended at, and a project's
    /// entries never show in another's.
    #[test]
    fn a_read_pages_and_stays_in_its_project() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch);
        for text in ["one", "two", "three"] {
            store
                .record(&entry(&root, AGENT, None, LedgerKind::Status, text))
                .unwrap();
        }
        let all = LedgerQuery::builder().project(root).build();

        let first = store.entries(&all, None, 2).unwrap();
        let second = store.entries(&all, *first.next(), 2).unwrap();

        assert_eq!(details(&first), ["one", "two"]);
        assert_eq!(details(&second), ["three"]);
        assert_eq!(second.next(), &None);
    }

    /// An unregistered project is refused, on a write and on a read.
    #[test]
    fn an_unregistered_project_is_refused() {
        let (store, scratch) = fresh_store();
        let nowhere = ProjectRoot::try_new(scratch.path().join("nowhere")).unwrap();

        let written = store.record(&entry(&nowhere, AGENT, None, LedgerKind::Status, "x"));
        let read = store.entries(&LedgerQuery::builder().project(nowhere).build(), None, 1);

        assert!(matches!(written, Err(ConfigError::UnknownProject { .. })));
        assert!(matches!(read, Err(ConfigError::UnknownProject { .. })));
    }

    /// An aged entry of a closed thread is dropped by the next write, one
    /// of a thread whose todo is in progress is kept however old.
    #[test]
    fn aged_entries_go_unless_their_thread_is_open() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch);
        let thread = open_thread(&store, &root);
        store
            .record(&entry(
                &root,
                AGENT,
                Some(&thread),
                LedgerKind::Intent,
                "open",
            ))
            .unwrap();
        store
            .record(&entry(&root, AGENT, None, LedgerKind::Status, "closed"))
            .unwrap();
        age_all(&database(&scratch));

        store
            .record(&entry(&root, AGENT, None, LedgerKind::Status, "fresh"))
            .unwrap();
        let page = store
            .entries(&LedgerQuery::builder().project(root).build(), None, 10)
            .unwrap();

        assert_eq!(details(&page), ["open", "fresh"]);
    }

    /// Past the most entries kept per project the oldest go, an open
    /// thread's included, so no agent grows the database.
    #[test]
    fn the_newest_entries_are_kept_past_the_cap() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch);
        let thread = open_thread(&store, &root);
        for index in 0..LEDGER_KEPT_MAX + 2 {
            store
                .record(&entry(
                    &root,
                    AGENT,
                    Some(&thread),
                    LedgerKind::Status,
                    &format!("n{index}"),
                ))
                .unwrap();
        }

        let page = store
            .entries(
                &LedgerQuery::builder().project(root).build(),
                None,
                LEDGER_KEPT_MAX + 2,
            )
            .unwrap();

        assert_eq!(page.entries().len(), LEDGER_KEPT_MAX);
        assert_eq!(details(&page)[0], "n2");
    }

    /// A thread whose claim lapsed is no longer open: its aged entries go.
    #[test]
    fn a_lapsed_claim_keeps_no_entries() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch);
        let thread = open_thread(&store, &root);
        store
            .record(&entry(
                &root,
                AGENT,
                Some(&thread),
                LedgerKind::Intent,
                "old",
            ))
            .unwrap();
        age_all(&database(&scratch));
        Connection::open(database(&scratch))
            .unwrap()
            .execute("UPDATE todos SET claimed_until = 1", [])
            .unwrap();

        store
            .record(&entry(&root, AGENT, None, LedgerKind::Status, "fresh"))
            .unwrap();
        let page = store
            .entries(&LedgerQuery::builder().project(root).build(), None, 10)
            .unwrap();

        assert_eq!(details(&page), ["fresh"]);
    }

    /// Removing a project removes its ledger.
    #[test]
    fn a_removed_project_takes_its_ledger() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch);
        store
            .record(&entry(&root, AGENT, None, LedgerKind::Status, "x"))
            .unwrap();
        let conn = Connection::open(database(&scratch)).unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        conn.execute("DELETE FROM projects", []).unwrap();

        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM ledger", [], |row| row.get(0))
            .unwrap();

        assert_eq!(count, 0);
    }

    /// Each todo that is not done shows its newest entry, newest first; a
    /// done todo and a note on no todo show none.
    #[test]
    fn open_threads_show_the_newest_entry_of_each_unfinished_todo() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch);
        let thread = open_thread(&store, &root);
        store
            .record(&entry(
                &root,
                AGENT,
                Some(&thread),
                LedgerKind::Intent,
                "start",
            ))
            .unwrap();
        store
            .record(&entry(
                &root,
                AGENT,
                Some(&thread),
                LedgerKind::Handover,
                "left off",
            ))
            .unwrap();
        store
            .record(&entry(&root, AGENT, None, LedgerKind::Status, "loose"))
            .unwrap();

        let open = store.open_threads(&root, 10).unwrap();
        Connection::open(database(&scratch))
            .unwrap()
            .execute(
                "UPDATE todos SET status = 'done', owner = NULL, claimed_until = NULL",
                [],
            )
            .unwrap();
        let closed = store.open_threads(&root, 10).unwrap();

        assert_eq!(open.len(), 1);
        assert_eq!(open[0].as_ref().unwrap().detail().to_string(), "left off");
        assert!(closed.is_empty());
    }
}
