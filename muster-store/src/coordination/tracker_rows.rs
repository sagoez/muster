//! The rows of the tracker a project's ledger is sent to, the issues its
//! todos are linked to and each entry's delivery.

use std::path::PathBuf;

use muster_domain::{
    config::ConfigError,
    coordination::{
        CommentId, ConnectedProject, DeliveryOutcome, DeliveryState, DueDelivery, IssueKey,
        IssueLink, LedgerEntry, LedgerKind, LinkedThread, PauseReason, TeamKey, TodoId,
        TokenCommand, TrackedIssue, TrackerConnection, TrackerKind, TrackerRefusal,
    },
    port::{DeliveryQueue, TrackerStore},
    value::{EpochSeconds, ProjectRoot},
};
use muster_os::clock::epoch_now;
use rusqlite::{Connection, OptionalExtension, Row, named_params};

use crate::{
    sql::{BindInteger, Field, FromRow, ReadRows},
    sqlite_store::SqliteStore,
    state::project_rows::{FOLDER_NOT_ABSOLUTE, ProjectRows},
    store_error::StoreError,
};

/// Selects the columns a [`TrackerConnection`] is read from, of `:project`.
const SELECT_TRACKER: &str = "\
SELECT kind, team, token_command, paused FROM trackers WHERE project_id = :project";
/// Selects each project that sends, by its root, with its connection.
const SELECT_SENDING: &str = "\
SELECT p.root AS project, t.kind, t.team, t.token_command, t.paused \
FROM trackers t JOIN projects p ON p.id = t.project_id \
WHERE t.paused IS NULL ORDER BY t.project_id";
/// Connects `:project`, in place of its earlier connection.
const UPSERT_TRACKER: &str = "\
INSERT INTO trackers (project_id, kind, team, token_command, paused) \
VALUES (:project, :kind, :team, :command, :paused) \
ON CONFLICT (project_id) DO UPDATE SET kind = excluded.kind, team = excluded.team, \
    token_command = excluded.token_command, paused = excluded.paused";
/// Disconnects `:project`; its links go with it.
const DELETE_TRACKER: &str = "DELETE FROM trackers WHERE project_id = :project";
/// Lets `:project` send again if it is paused.
const RESUME_TRACKER: &str = "\
UPDATE trackers SET paused = NULL WHERE project_id = :project AND paused IS NOT NULL";
/// Pauses `:project` for `:reason` if it is not paused.
const PAUSE_TRACKER: &str = "\
UPDATE trackers SET paused = :reason WHERE project_id = :project AND paused IS NULL";
/// Whether `:project` links any todo.
const HAS_LINKS: &str = "SELECT EXISTS (SELECT 1 FROM issue_links WHERE project_id = :project)";
/// Whether `:project` has the todo `:todo`.
const HAS_TODO: &str = "\
SELECT EXISTS (SELECT 1 FROM todos WHERE project_id = :project AND id = :todo)";
/// The issue `:todo` of `:project` is linked to.
const SELECT_ISSUE: &str = "\
SELECT issue FROM issue_links WHERE project_id = :project AND todo_id = :todo";
/// Links `:todo` of `:project` to `:issue`.
const INSERT_LINK: &str = "\
INSERT INTO issue_links (project_id, todo_id, issue) VALUES (:project, :todo, :issue)";
/// Unlinks `:todo` of `:project`.
const DELETE_LINK: &str = "\
DELETE FROM issue_links WHERE project_id = :project AND todo_id = :todo";
/// Keeps what looking an issue up gave, on the link that names it.
const KEEP_ISSUE: &str = "\
UPDATE issue_links SET issue_id = :id, url = :url \
WHERE project_id = :project AND todo_id = :todo AND issue = :issue";
/// The entries of `:todo` of `:project` with no delivery to `:issue`.
const SELECT_UNQUEUED: &str = "\
SELECT l.id, l.kind FROM ledger l WHERE l.project_id = :project AND l.todo_id = :todo \
  AND NOT EXISTS (SELECT 1 FROM ledger_deliveries d \
                  WHERE d.entry_id = l.id AND d.issue = :issue) \
ORDER BY l.id";
/// Has an entry sent to `:issue`.
const INSERT_DELIVERY: &str = "\
INSERT INTO ledger_deliveries (entry_id, issue, comment, state, due_at) \
VALUES (:entry, :issue, :comment, :state, :now)";
/// Drops what of `:project`, or of its `:todo` when not NULL, is in `:state`.
const DELETE_DELIVERIES: &str = "\
DELETE FROM ledger_deliveries WHERE state = :state AND entry_id IN (\
    SELECT id FROM ledger WHERE project_id = :project AND (:todo IS NULL OR todo_id = :todo))";
/// Has everything of `:project` in `:state` tried at `:now`.
const HASTEN_DELIVERIES: &str = "\
UPDATE ledger_deliveries SET due_at = :now WHERE state = :state \
  AND entry_id IN (SELECT id FROM ledger WHERE project_id = :project)";
/// Selects the oldest delivery of `:project` in `:state` due at `:now` whose
/// link stands, with its entry and link, past any issue an older one still
/// waits for.
const SELECT_DUE: &str = "\
WITH live AS (\
    SELECT d.entry_id, d.issue, d.comment, d.tries, d.due_at, k.issue_id, k.url \
    FROM ledger_deliveries d JOIN ledger e ON e.id = d.entry_id \
    JOIN issue_links k ON k.project_id = e.project_id AND k.todo_id = e.todo_id \
        AND k.issue = d.issue \
    WHERE d.state = :state AND e.project_id = :project) \
SELECT l.id, l.agent, p.root AS project, l.todo_id, l.kind, l.detail, l.at, \
    live.issue, live.comment, live.tries, live.issue_id, live.url \
FROM live JOIN ledger l ON l.id = live.entry_id JOIN projects p ON p.id = l.project_id \
WHERE live.due_at <= :now AND NOT EXISTS (\
    SELECT 1 FROM live older WHERE older.issue = live.issue AND older.entry_id < live.entry_id) \
ORDER BY l.id LIMIT 1";
/// Counts a try of the delivery `:comment` names while it is in `:state`.
const COUNT_TRY: &str = "\
UPDATE ledger_deliveries SET tries = tries + 1 WHERE comment = :comment AND state = :state";
/// Records how a try of the delivery `:comment` names ended.
const SETTLE: &str = "\
UPDATE ledger_deliveries \
SET state = :state, refusal = :refusal, due_at = coalesce(:due, due_at) \
WHERE comment = :comment";
/// Selects each link of `:project` with how many of its thread's entries
/// stand in each state, and why its newest refused one was.
const SELECT_THREADS: &str = "\
SELECT k.todo_id, k.issue, k.issue_id, k.url, \
    count(*) FILTER (WHERE d.state = :waiting) AS waiting, \
    count(*) FILTER (WHERE d.state = :sent) AS sent, \
    count(*) FILTER (WHERE d.state = :refused) AS refused, \
    (SELECT r.refusal FROM ledger_deliveries r JOIN ledger m ON m.id = r.entry_id \
     WHERE m.project_id = k.project_id AND m.todo_id = k.todo_id AND r.issue = k.issue \
       AND r.state = :refused ORDER BY m.id DESC LIMIT 1) AS refusal \
FROM issue_links k \
LEFT JOIN ledger l ON l.project_id = k.project_id AND l.todo_id = k.todo_id \
LEFT JOIN ledger_deliveries d ON d.entry_id = l.id AND d.issue = k.issue \
WHERE k.project_id = :project GROUP BY k.todo_id ORDER BY k.todo_id";
/// What a stored project root is called in a refusal.
const PROJECT_ROOT: &str = "project root";
/// What a stored tracker kind is called in a refusal.
const TRACKER_KIND: &str = "tracker kind";
/// What a stored team key is called in a refusal.
const TEAM_KEY: &str = "tracker team";
/// What a stored token command is called in a refusal.
const TOKEN_COMMAND: &str = "tracker token command";
/// What a stored pause reason is called in a refusal.
const PAUSE_REASON: &str = "tracker pause reason";
/// What a linked todo's id is called in a refusal.
const LINKED_TODO: &str = "linked todo id";
/// What a stored issue key is called in a refusal.
const ISSUE_KEY: &str = "linked issue key";
/// What a stored comment id is called in a refusal.
const COMMENT_ID: &str = "delivery comment id";
/// What a stored count is called in a refusal.
const DELIVERY_COUNT: &str = "delivery count";
/// What a stored entry kind is called in a refusal.
const ENTRY_KIND: &str = "ledger entry kind";
/// Why a stored value that does not read as its type is refused.
const OUT_OF_FORM: &str = "it is not in the form muster writes";

/// The tracker rows of one project.
pub(super) struct TrackerRows<'a> {
    /// The connection the rows are read and written through.
    conn: &'a Connection,
    /// The project's row id.
    project: i64,
}

impl<'a> TrackerRows<'a> {
    /// The rows of the project whose row id is `project`.
    pub(super) fn new(conn: &'a Connection, project: i64) -> Self {
        Self { conn, project }
    }

    /// The rows of the project registered at `root`.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if it is not registered.
    fn of(conn: &'a Connection, root: &ProjectRoot) -> Result<Self, ConfigError> {
        Ok(Self::new(conn, ProjectRows::new(conn).require(root)?.0))
    }

    /// Has `entry`, just written on `todo`, sent when the todo is linked.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read or written.
    pub(super) fn queue_entry(&self, entry: i64, todo: &TodoId) -> Result<(), ConfigError> {
        match self.issue_of(todo)? {
            Some(issue) => self.queue(entry, &issue),
            None => Ok(()),
        }
    }

    /// Has the ledger entry `entry` sent to `issue`.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be written.
    fn queue(&self, entry: i64, issue: &IssueKey) -> Result<(), ConfigError> {
        let comment = CommentId::generate()
            .map_err(|error| ConfigError::CoordinationId(error.to_string()))?;
        self.conn
            .execute(INSERT_DELIVERY, named_params! {
                ":entry": entry,
                ":issue": issue.as_ref(),
                ":comment": comment.as_ref(),
                ":state": DeliveryState::Waiting.to_string(),
                ":now": epoch_now().bound(),
            })
            .map_err(StoreError::sqlite)?;
        Ok(())
    }

    /// Has each entry `todo`'s thread already holds sent to `issue`, but
    /// those of a kind that is not sent and those it has a delivery for.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read or written.
    fn queue_thread(&self, todo: &TodoId, issue: &IssueKey) -> Result<(), ConfigError> {
        let entries = self.conn.read_rows(
            SELECT_UNQUEUED,
            named_params! {
                ":project": self.project,
                ":todo": todo.as_ref(),
                ":issue": issue.as_ref(),
            },
            |row| {
                let id: i64 = row.get("id").map_err(StoreError::sqlite)?;
                let kind: String = row.get("kind").map_err(StoreError::sqlite)?;
                let kind = kind
                    .parse::<LedgerKind>()
                    .map_err(|error| Field(ENTRY_KIND).corrupt(error))?;
                Ok((id, kind))
            },
        )?;
        entries
            .into_iter()
            .filter(|(_, kind)| kind.is_sent())
            .try_for_each(|(id, _)| self.queue(id, issue))
    }

    /// The tracker the project is connected to.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read or parsed.
    fn connection(&self) -> Result<Option<TrackerConnection>, ConfigError> {
        Ok(self
            .conn
            .read_rows(
                SELECT_TRACKER,
                named_params! { ":project": self.project },
                TrackerConnection::from_row,
            )?
            .pop())
    }

    /// The issue `todo` is linked to.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read or parsed.
    fn issue_of(&self, todo: &TodoId) -> Result<Option<IssueKey>, ConfigError> {
        self.conn
            .query_row(
                SELECT_ISSUE,
                named_params! { ":project": self.project, ":todo": todo.as_ref() },
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(StoreError::sqlite)?
            .map(|issue| {
                IssueKey::try_new(issue).map_err(|_| Field(ISSUE_KEY).corrupt(OUT_OF_FORM))
            })
            .transpose()
    }

    /// Whether any todo of the project is linked.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read.
    fn has_links(&self) -> Result<bool, ConfigError> {
        self.conn
            .query_row(
                HAS_LINKS,
                named_params! { ":project": self.project },
                |row| row.get(0),
            )
            .map_err(StoreError::sqlite)
    }

    /// Whether the project has `todo`.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read.
    fn has_todo(&self, todo: &TodoId) -> Result<bool, ConfigError> {
        self.conn
            .query_row(
                HAS_TODO,
                named_params! { ":project": self.project, ":todo": todo.as_ref() },
                |row| row.get(0),
            )
            .map_err(StoreError::sqlite)
    }

    /// Drops what still waits of `todo`'s thread, or of the whole project.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be written.
    fn drop_waiting(&self, todo: Option<&TodoId>) -> Result<(), ConfigError> {
        self.conn
            .execute(DELETE_DELIVERIES, named_params! {
                ":project": self.project,
                ":todo": todo.map(AsRef::<str>::as_ref),
                ":state": DeliveryState::Waiting.to_string(),
            })
            .map_err(StoreError::sqlite)?;
        Ok(())
    }
}

impl FromRow for TrackerConnection {
    /// Reads a [`SELECT_TRACKER`] or [`SELECT_SENDING`] row.
    fn from_row(row: &Row) -> Result<Self, ConfigError> {
        let kind: String = row.get("kind").map_err(StoreError::sqlite)?;
        let team: String = row.get("team").map_err(StoreError::sqlite)?;
        let command: String = row.get("token_command").map_err(StoreError::sqlite)?;
        let paused: Option<String> = row.get("paused").map_err(StoreError::sqlite)?;
        Ok(TrackerConnection::builder()
            .kind(
                kind.parse::<TrackerKind>()
                    .map_err(|error| Field(TRACKER_KIND).corrupt(error))?,
            )
            .team(TeamKey::try_new(team).map_err(|_| Field(TEAM_KEY).corrupt(OUT_OF_FORM))?)
            .token_command(
                TokenCommand::try_new(command)
                    .map_err(|_| Field(TOKEN_COMMAND).corrupt(OUT_OF_FORM))?,
            )
            .paused(
                paused
                    .map(|reason| reason.parse::<PauseReason>())
                    .transpose()
                    .map_err(|error| Field(PAUSE_REASON).corrupt(error))?,
            )
            .build())
    }
}

impl FromRow for ConnectedProject {
    /// Reads a [`SELECT_SENDING`] row.
    fn from_row(row: &Row) -> Result<Self, ConfigError> {
        let root: String = row.get("project").map_err(StoreError::sqlite)?;
        Ok(ConnectedProject::builder()
            .root(
                ProjectRoot::try_new(PathBuf::from(root))
                    .map_err(|_| Field(PROJECT_ROOT).corrupt(FOLDER_NOT_ABSOLUTE))?,
            )
            .connection(TrackerConnection::from_row(row)?)
            .build())
    }
}

impl FromRow for IssueLink {
    /// Reads a [`SELECT_THREADS`] or [`SELECT_DUE`] row.
    fn from_row(row: &Row) -> Result<Self, ConfigError> {
        let todo: String = row.get("todo_id").map_err(StoreError::sqlite)?;
        let issue: String = row.get("issue").map_err(StoreError::sqlite)?;
        Ok(IssueLink::builder()
            .todo(TodoId::try_new(todo).map_err(|error| Field(LINKED_TODO).refused(&error))?)
            .issue(IssueKey::try_new(issue).map_err(|_| Field(ISSUE_KEY).corrupt(OUT_OF_FORM))?)
            .issue_id(row.get("issue_id").map_err(StoreError::sqlite)?)
            .url(row.get("url").map_err(StoreError::sqlite)?)
            .build())
    }
}

impl FromRow for LinkedThread {
    /// Reads a [`SELECT_THREADS`] row.
    fn from_row(row: &Row) -> Result<Self, ConfigError> {
        let waiting: i64 = row.get("waiting").map_err(StoreError::sqlite)?;
        let sent: i64 = row.get("sent").map_err(StoreError::sqlite)?;
        let refused: i64 = row.get("refused").map_err(StoreError::sqlite)?;
        Ok(LinkedThread::builder()
            .link(IssueLink::from_row(row)?)
            .waiting(
                usize::try_from(waiting).map_err(|error| Field(DELIVERY_COUNT).refused(&error))?,
            )
            .sent(usize::try_from(sent).map_err(|error| Field(DELIVERY_COUNT).refused(&error))?)
            .refused(
                usize::try_from(refused).map_err(|error| Field(DELIVERY_COUNT).refused(&error))?,
            )
            .refusal(row.get("refusal").map_err(StoreError::sqlite)?)
            .build())
    }
}

impl FromRow for DueDelivery {
    /// Reads a [`SELECT_DUE`] row.
    fn from_row(row: &Row) -> Result<Self, ConfigError> {
        let comment: String = row.get("comment").map_err(StoreError::sqlite)?;
        let tries: i64 = row.get("tries").map_err(StoreError::sqlite)?;
        Ok(DueDelivery::builder()
            .entry(LedgerEntry::from_row(row)?)
            .comment(
                CommentId::try_new(comment).map_err(|_| Field(COMMENT_ID).corrupt(OUT_OF_FORM))?,
            )
            .link(IssueLink::from_row(row)?)
            .tries(u32::try_from(tries).map_err(|error| Field(DELIVERY_COUNT).refused(&error))?)
            .build())
    }
}

impl TrackerStore for SqliteStore {
    fn tracker(&self, root: &ProjectRoot) -> Result<Option<TrackerConnection>, ConfigError> {
        self.read(|conn| TrackerRows::of(conn, root)?.connection())
    }

    fn connect_tracker(
        &self,
        root: &ProjectRoot,
        connection: &TrackerConnection,
    ) -> Result<(), ConfigError> {
        self.write(|conn| {
            let rows = TrackerRows::of(conn, root)?;
            if let Some(earlier) = rows.connection()?
                && (earlier.kind(), earlier.team()) != (connection.kind(), connection.team())
                && rows.has_links()?
            {
                return Err(TrackerRefusal::HasLinks(earlier.team().clone()).into());
            }
            conn.execute(UPSERT_TRACKER, named_params! {
                ":project": rows.project,
                ":kind": connection.kind().to_string(),
                ":team": connection.team().as_ref(),
                ":command": connection.token_command().as_ref(),
                ":paused": connection.paused().map(|reason| reason.to_string()),
            })
            .map_err(StoreError::sqlite)?;
            Ok(())
        })
    }

    fn disconnect_tracker(&self, root: &ProjectRoot) -> Result<bool, ConfigError> {
        self.write(|conn| {
            let rows = TrackerRows::of(conn, root)?;
            rows.drop_waiting(None)?;
            conn.execute(DELETE_TRACKER, named_params! { ":project": rows.project })
                .map(|dropped| dropped > 0)
                .map_err(StoreError::sqlite)
        })
    }

    fn resume_tracker(&self, root: &ProjectRoot) -> Result<bool, ConfigError> {
        self.write(|conn| {
            let rows = TrackerRows::of(conn, root)?;
            conn.execute(HASTEN_DELIVERIES, named_params! {
                ":project": rows.project,
                ":state": DeliveryState::Waiting.to_string(),
                ":now": epoch_now().bound(),
            })
            .map_err(StoreError::sqlite)?;
            conn.execute(RESUME_TRACKER, named_params! { ":project": rows.project })
                .map(|resumed| resumed > 0)
                .map_err(StoreError::sqlite)
        })
    }

    fn link_issue(
        &self,
        root: &ProjectRoot,
        todo: &TodoId,
        issue: &IssueKey,
    ) -> Result<(), ConfigError> {
        self.write(|conn| {
            let rows = TrackerRows::of(conn, root)?;
            let connection = rows.connection()?.ok_or(TrackerRefusal::NotConnected)?;
            if !issue.belongs_to(connection.team()) {
                return Err(TrackerRefusal::OtherTeam {
                    issue: issue.clone(),
                    team: connection.team().clone(),
                }
                .into());
            }
            if !rows.has_todo(todo)? {
                return Err(TrackerRefusal::UnknownTodo(todo.clone()).into());
            }
            match rows.issue_of(todo)? {
                Some(linked) if linked != *issue => {
                    return Err(TrackerRefusal::AlreadyLinked(linked).into());
                },
                Some(_) => {},
                None => {
                    conn.execute(INSERT_LINK, named_params! {
                        ":project": rows.project,
                        ":todo": todo.as_ref(),
                        ":issue": issue.as_ref(),
                    })
                    .map_err(StoreError::sqlite)?;
                },
            }
            rows.queue_thread(todo, issue)
        })
    }

    fn unlink_issue(&self, root: &ProjectRoot, todo: &TodoId) -> Result<bool, ConfigError> {
        self.write(|conn| {
            let rows = TrackerRows::of(conn, root)?;
            rows.drop_waiting(Some(todo))?;
            conn.execute(DELETE_LINK, named_params! {
                ":project": rows.project,
                ":todo": todo.as_ref(),
            })
            .map(|dropped| dropped > 0)
            .map_err(StoreError::sqlite)
        })
    }

    fn linked_threads(&self, root: &ProjectRoot) -> Result<Vec<LinkedThread>, ConfigError> {
        self.read(|conn| {
            conn.read_rows(
                SELECT_THREADS,
                named_params! {
                    ":project": TrackerRows::of(conn, root)?.project,
                    ":waiting": DeliveryState::Waiting.to_string(),
                    ":sent": DeliveryState::Sent.to_string(),
                    ":refused": DeliveryState::Refused.to_string(),
                },
                LinkedThread::from_row,
            )
        })
    }
}

impl DeliveryQueue for SqliteStore {
    fn sending_projects(&self) -> Result<Vec<ConnectedProject>, ConfigError> {
        self.read(|conn| conn.read_rows(SELECT_SENDING, [], ConnectedProject::from_row))
    }

    fn due_delivery(
        &self,
        root: &ProjectRoot,
        now: EpochSeconds,
    ) -> Result<Option<DueDelivery>, ConfigError> {
        self.read(|conn| {
            Ok(conn
                .read_rows(
                    SELECT_DUE,
                    named_params! {
                        ":project": TrackerRows::of(conn, root)?.project,
                        ":state": DeliveryState::Waiting.to_string(),
                        ":now": now.bound(),
                    },
                    DueDelivery::from_row,
                )?
                .pop())
        })
    }

    fn count_try(&self, delivery: &DueDelivery) -> Result<bool, ConfigError> {
        self.write(|conn| {
            conn.execute(COUNT_TRY, named_params! {
                ":comment": delivery.comment().as_ref(),
                ":state": DeliveryState::Waiting.to_string(),
            })
            .map(|counted| counted > 0)
            .map_err(StoreError::sqlite)
        })
    }

    fn settle(&self, delivery: &DueDelivery, outcome: &DeliveryOutcome) -> Result<(), ConfigError> {
        let (state, refusal, due) = match outcome {
            DeliveryOutcome::Sent => (DeliveryState::Sent, None, None),
            DeliveryOutcome::Refused(why) => (DeliveryState::Refused, Some(why), None),
            DeliveryOutcome::Again(due) => (DeliveryState::Waiting, None, Some(due.bound())),
        };
        self.write(|conn| {
            conn.execute(SETTLE, named_params! {
                ":comment": delivery.comment().as_ref(),
                ":state": state.to_string(),
                ":refusal": refusal,
                ":due": due,
            })
            .map_err(StoreError::sqlite)?;
            Ok(())
        })
    }

    fn keep_issue(
        &self,
        root: &ProjectRoot,
        link: &IssueLink,
        issue: &TrackedIssue,
    ) -> Result<(), ConfigError> {
        self.write(|conn| {
            conn.execute(KEEP_ISSUE, named_params! {
                ":project": TrackerRows::of(conn, root)?.project,
                ":todo": link.todo().as_ref(),
                ":issue": link.issue().as_ref(),
                ":id": issue.id(),
                ":url": issue.url(),
            })
            .map_err(StoreError::sqlite)?;
            Ok(())
        })
    }

    fn pause(&self, root: &ProjectRoot, reason: PauseReason) -> Result<bool, ConfigError> {
        self.write(|conn| {
            conn.execute(PAUSE_TRACKER, named_params! {
                ":project": TrackerRows::of(conn, root)?.project,
                ":reason": reason.to_string(),
            })
            .map(|paused| paused > 0)
            .map_err(StoreError::sqlite)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, time::Duration};

    use muster_domain::{
        coordination::{AgentId, Author, LedgerDetail, NewLedgerEntry, NewTodoTitle, TodoDeps},
        port::{CoordinationStore, Ledger, StackStore},
    };
    use tempfile::TempDir;

    use super::*;
    use crate::test_support::{fresh_store, spec};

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

    /// A store whose one project is connected to team ENG.
    fn connected() -> (SqliteStore, TempDir, ProjectRoot) {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch);
        store.connect_tracker(&root, &connection("ENG")).unwrap();
        (store, scratch, root)
    }

    /// A connection to `team`.
    fn connection(team: &str) -> TrackerConnection {
        TrackerConnection::builder()
            .kind(TrackerKind::Linear)
            .team(TeamKey::try_new(team).unwrap())
            .token_command(TokenCommand::try_new("print-token").unwrap())
            .paused(None)
            .build()
    }

    /// The issue key `key`.
    fn issue(key: &str) -> IssueKey {
        IssueKey::try_new(key).unwrap()
    }

    /// Adds a todo to `root`.
    fn todo(store: &SqliteStore, root: &ProjectRoot) -> TodoId {
        store
            .add_todo(
                root,
                &Author::human(),
                &NewTodoTitle::try_new("port the store").unwrap(),
                &TodoDeps::try_new(Vec::new()).unwrap(),
            )
            .unwrap()
            .id()
            .clone()
    }

    /// Records an entry of `kind` saying `text` on `todo`.
    fn record(
        store: &SqliteStore,
        root: &ProjectRoot,
        todo: &TodoId,
        kind: LedgerKind,
        text: &str,
    ) {
        store
            .record(
                &NewLedgerEntry::builder()
                    .agent(AgentId::parse("designer").unwrap())
                    .project(root.clone())
                    .todo(Some(todo.clone()))
                    .kind(kind)
                    .detail(LedgerDetail::try_new(text).unwrap())
                    .build(),
            )
            .unwrap();
    }

    /// What is due in `root` now.
    fn due(store: &SqliteStore, root: &ProjectRoot) -> Option<DueDelivery> {
        store.due_delivery(root, epoch_now()).unwrap()
    }

    /// Sends all that is due in `root`, answering what each entry said.
    fn send_all(store: &SqliteStore, root: &ProjectRoot) -> Vec<String> {
        let mut said = Vec::new();
        while let Some(delivery) = due(store, root) {
            store.settle(&delivery, &DeliveryOutcome::Sent).unwrap();
            said.push(delivery.entry().detail().to_string());
        }
        said
    }

    /// Why linking `todo` to the issue `key` is refused.
    fn refusal(
        store: &SqliteStore,
        root: &ProjectRoot,
        todo: &TodoId,
        key: &str,
    ) -> TrackerRefusal {
        match store.link_issue(root, todo, &issue(key)) {
            Err(ConfigError::Tracker(refusal)) => refusal,
            other => panic!("{other:?}"),
        }
    }

    /// Linking sends what the thread already holds and then each new entry,
    /// in order, and never a status.
    #[test]
    fn a_linked_thread_is_sent_in_order_without_its_statuses() {
        let (store, _scratch, root) = connected();
        let id = todo(&store, &root);
        record(&store, &root, &id, LedgerKind::Intent, "one");
        record(&store, &root, &id, LedgerKind::Status, "noise");
        assert_eq!(due(&store, &root), None);

        store.link_issue(&root, &id, &issue("ENG-1")).unwrap();
        record(&store, &root, &id, LedgerKind::Status, "more noise");
        record(&store, &root, &id, LedgerKind::Decision, "two");

        assert_eq!(send_all(&store, &root), ["one", "two"]);
    }

    /// Unlinking drops what waits, and linking to the same issue again sends
    /// only what it was not sent.
    #[test]
    fn linking_again_never_sends_an_entry_twice() {
        let (store, _scratch, root) = connected();
        let id = todo(&store, &root);
        store.link_issue(&root, &id, &issue("ENG-1")).unwrap();
        record(&store, &root, &id, LedgerKind::Intent, "one");
        assert_eq!(send_all(&store, &root), ["one"]);
        record(&store, &root, &id, LedgerKind::Decision, "two");

        assert!(store.unlink_issue(&root, &id).unwrap());
        assert_eq!(due(&store, &root), None);
        store.link_issue(&root, &id, &issue("ENG-1")).unwrap();

        assert_eq!(send_all(&store, &root), ["two"]);
    }

    /// An entry to be tried later holds back its own issue and no other,
    /// and keeps its comment id.
    #[test]
    fn a_waiting_entry_holds_back_only_its_issue() {
        let (store, _scratch, root) = connected();
        let (held, free) = (todo(&store, &root), todo(&store, &root));
        store.link_issue(&root, &held, &issue("ENG-1")).unwrap();
        store.link_issue(&root, &free, &issue("ENG-2")).unwrap();
        record(&store, &root, &held, LedgerKind::Intent, "held");
        record(&store, &root, &held, LedgerKind::Decision, "behind it");
        record(&store, &root, &free, LedgerKind::Intent, "free");

        let first = due(&store, &root).unwrap();
        assert!(store.count_try(&first).unwrap());
        let later = epoch_now().after(Duration::from_secs(60));
        store
            .settle(&first, &DeliveryOutcome::Again(later))
            .unwrap();

        assert_eq!(send_all(&store, &root), ["free"]);
        let again = store.due_delivery(&root, later).unwrap().unwrap();
        assert_eq!(again.comment(), first.comment());
        assert_eq!(*again.tries(), 1);
    }

    /// A refused entry lets the next one go and says why it was refused.
    #[test]
    fn a_refused_entry_is_counted_and_passed_over() {
        let (store, _scratch, root) = connected();
        let id = todo(&store, &root);
        store.link_issue(&root, &id, &issue("ENG-1")).unwrap();
        record(&store, &root, &id, LedgerKind::Intent, "one");
        record(&store, &root, &id, LedgerKind::Decision, "two");
        record(&store, &root, &id, LedgerKind::Handover, "three");
        let first = due(&store, &root).unwrap();
        store
            .settle(&first, &DeliveryOutcome::Refused("too long".to_string()))
            .unwrap();
        let second = due(&store, &root).unwrap();
        store.settle(&second, &DeliveryOutcome::Sent).unwrap();

        let threads = store.linked_threads(&root).unwrap();
        assert_eq!(threads.len(), 1);
        let counts = (
            threads[0].waiting(),
            threads[0].sent(),
            threads[0].refused(),
        );
        assert_eq!(counts, (1, 1, 1));
        assert_eq!(threads[0].refusal().as_deref(), Some("too long"));
    }

    /// Deleting a linked todo with an entry waiting drops its link and never
    /// holds back another todo on the same issue.
    #[test]
    fn a_deleted_todo_holds_nothing_back() {
        let (store, _scratch, root) = connected();
        let (gone, kept) = (todo(&store, &root), todo(&store, &root));
        store.link_issue(&root, &gone, &issue("ENG-1")).unwrap();
        store.link_issue(&root, &kept, &issue("ENG-1")).unwrap();
        record(&store, &root, &gone, LedgerKind::Intent, "gone");
        record(&store, &root, &kept, LedgerKind::Intent, "kept");

        store.delete_todo(&root, &Author::human(), &gone).unwrap();

        assert_eq!(store.linked_threads(&root).unwrap().len(), 1);
        assert_eq!(send_all(&store, &root), ["kept"]);
    }

    /// A link is refused without a connection, outside its team, for a todo
    /// that is not there and over another issue.
    #[test]
    fn a_link_outside_the_connection_is_refused() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch);
        let id = todo(&store, &root);
        assert_eq!(
            refusal(&store, &root, &id, "ENG-1"),
            TrackerRefusal::NotConnected
        );
        store.connect_tracker(&root, &connection("ENG")).unwrap();
        assert!(matches!(
            refusal(&store, &root, &id, "OPS-1"),
            TrackerRefusal::OtherTeam { .. }
        ));
        let missing = TodoId::generate().unwrap();
        assert_eq!(
            refusal(&store, &root, &missing, "ENG-1"),
            TrackerRefusal::UnknownTodo(missing.clone())
        );
        store.link_issue(&root, &id, &issue("ENG-1")).unwrap();
        assert_eq!(
            refusal(&store, &root, &id, "ENG-2"),
            TrackerRefusal::AlreadyLinked(issue("ENG-1"))
        );
        assert!(matches!(
            store.connect_tracker(&root, &connection("OPS")),
            Err(ConfigError::Tracker(TrackerRefusal::HasLinks(_)))
        ));
    }

    /// A paused project is not among those that send until it is resumed,
    /// and only the first pause says it was sending.
    #[test]
    fn a_paused_project_sends_nothing_until_resumed() {
        let (store, _scratch, root) = connected();
        assert_eq!(store.sending_projects().unwrap().len(), 1);
        assert!(store.pause(&root, PauseReason::TokenRejected).unwrap());
        assert!(!store.pause(&root, PauseReason::NoToken).unwrap());
        assert!(store.sending_projects().unwrap().is_empty());
        let paused = store.tracker(&root).unwrap().unwrap();
        assert_eq!(*paused.paused(), Some(PauseReason::TokenRejected));
        assert!(store.resume_tracker(&root).unwrap());
        assert_eq!(store.sending_projects().unwrap().len(), 1);
    }

    /// Disconnecting drops the links with the connection.
    #[test]
    fn disconnecting_drops_the_links() {
        let (store, _scratch, root) = connected();
        let id = todo(&store, &root);
        store.link_issue(&root, &id, &issue("ENG-1")).unwrap();
        record(&store, &root, &id, LedgerKind::Intent, "one");
        assert!(store.disconnect_tracker(&root).unwrap());
        assert_eq!(store.tracker(&root).unwrap(), None);
        assert!(store.linked_threads(&root).unwrap().is_empty());
        assert_eq!(due(&store, &root), None);
    }
}
