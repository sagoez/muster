//! The rows of the tracker a project's ledger is sent to, the issues its
//! todos are linked to and each entry's delivery.

use std::path::PathBuf;

use muster_domain::{
    config::ConfigError,
    coordination::{
        CommentId, DeliveryOutcome, DeliveryState, DueDelivery, FoundIssue, IssueKey, IssueLink,
        IssueUrl, JiraSite, LedgerEntry, LedgerKind, LinkedThread, PauseReason, TeamKey, TodoId,
        TokenCommand, Tracker, TrackerConnection, TrackerIssueId, TrackerKind, TrackerRefusal,
    },
    port::{DeliveryQueue, TrackerStore},
    value::{EpochSeconds, ProjectRoot, printable},
};
use muster_os::clock::epoch_now;
use rusqlite::{Connection, OptionalExtension, Row, named_params};

use crate::{
    coordination::ledger_rows::ENTRY_KIND,
    sql::{BindInteger, Field, FromRow, OUT_OF_FORM, ReadRows},
    sqlite_store::SqliteStore,
    state::project_rows::ProjectRows,
    store_error::StoreError,
};

/// Selects the columns a [`TrackerConnection`] is read from, of `:project`.
const SELECT_TRACKER: &str = "\
SELECT kind, site, team, token_command, paused FROM trackers WHERE project_id = :project";
/// Selects the root of each project that sends.
const SELECT_SENDING: &str = "\
SELECT p.root \
FROM trackers t JOIN projects p ON p.id = t.project_id \
WHERE t.paused IS NULL ORDER BY t.project_id";
/// Connects `:project`, in place of its earlier connection.
const UPSERT_TRACKER: &str = "\
INSERT INTO trackers (project_id, kind, site, team, token_command, paused) \
VALUES (:project, :kind, :site, :team, :command, :paused) \
ON CONFLICT (project_id) DO UPDATE SET kind = excluded.kind, site = excluded.site, team = excluded.team, \
    token_command = excluded.token_command, paused = excluded.paused";
/// Disconnects `:project`; its links go with it.
const DELETE_TRACKER: &str = "DELETE FROM trackers WHERE project_id = :project";
/// Lets `:project` send again if it is paused.
const RESUME_TRACKER: &str = "\
UPDATE trackers SET paused = NULL WHERE project_id = :project AND paused IS NOT NULL";
/// Pauses `:project` for `:reason` if it is not paused and still has the
/// connection given.
const PAUSE_TRACKER: &str = "\
UPDATE trackers SET paused = :reason WHERE project_id = :project AND paused IS NULL \
  AND kind = :kind AND site IS :site AND team = :team AND token_command = :command";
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
/// Keeps what looking an issue up gave, on the link that names it, while its
/// project still has the connection it was looked up over.
const KEEP_ISSUE: &str = "\
UPDATE issue_links SET issue_id = :id, url = :url \
WHERE project_id = :project AND todo_id = :todo AND issue = :issue AND EXISTS (\
    SELECT 1 FROM trackers t WHERE t.project_id = :project \
      AND t.kind = :kind AND t.site IS :site AND t.team = :team AND t.token_command = :command)";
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
/// Drops what of `:project`, or of its `:todo` when not NULL, was neither sent
/// nor ever tried.
const DELETE_UNTRIED: &str = "\
DELETE FROM ledger_deliveries \
WHERE state != :sent AND tries = 0 AND entry_id IN (\
    SELECT id FROM ledger WHERE project_id = :project AND (:todo IS NULL OR todo_id = :todo))";
/// Has what `:issue` refused of `:todo`'s thread in `:project` tried again at
/// `:now`, each under the comment id it had.
const RETRY_REFUSED: &str = "\
UPDATE ledger_deliveries SET state = :waiting, failure = NULL, due_at = :now \
WHERE state = :refused AND issue = :issue \
  AND entry_id IN (SELECT id FROM ledger WHERE project_id = :project AND todo_id = :todo)";
/// The comment ids the entry of the delivery `:comment` names was tried under
/// for another issue key, none of them known to have arrived.
const SELECT_DOUBTED: &str = "\
SELECT o.comment FROM ledger_deliveries d JOIN ledger_deliveries o \
    ON o.entry_id = d.entry_id AND o.comment != d.comment \
WHERE d.comment = :comment AND o.state != :sent AND o.tries > 0 ORDER BY o.rowid";
/// Has everything of `:project` in `:state` tried at `:now`.
const HASTEN_DELIVERIES: &str = "\
UPDATE ledger_deliveries SET due_at = :now WHERE state = :state \
  AND entry_id IN (SELECT id FROM ledger WHERE project_id = :project)";
/// Selects the oldest delivery of `:project` in `:state` due at `:now` whose
/// link stands, with its entry and link, past any issue an older one still
/// waits for. One never tried is due whatever the clock said when it was
/// queued.
const SELECT_DUE: &str = "\
WITH live AS (\
    SELECT d.rowid AS delivery, d.entry_id, d.issue, d.comment, d.tries, d.due_at, k.issue_id, k.url \
    FROM ledger_deliveries d JOIN ledger e ON e.id = d.entry_id \
    JOIN issue_links k ON k.project_id = e.project_id AND k.todo_id = e.todo_id \
        AND k.issue = d.issue \
    WHERE d.state = :state AND e.project_id = :project) \
SELECT l.id, l.agent, p.root AS project, l.todo_id, l.kind, l.detail, l.at, \
    live.delivery, live.issue, live.comment, live.tries, live.issue_id, live.url \
FROM live JOIN ledger l ON l.id = live.entry_id JOIN projects p ON p.id = l.project_id \
WHERE (live.tries = 0 OR live.due_at <= :now) AND NOT EXISTS (\
    SELECT 1 FROM live older WHERE older.issue = live.issue AND older.entry_id < live.entry_id) \
ORDER BY l.id LIMIT 1";
/// Whether the delivery `:comment` names is in `:state`, its link stands and
/// its project sends over the connection given.
const IS_WANTED: &str = "\
SELECT EXISTS (SELECT 1 FROM ledger_deliveries d JOIN ledger e ON e.id = d.entry_id \
    JOIN issue_links k ON k.project_id = e.project_id AND k.todo_id = e.todo_id \
        AND k.issue = d.issue \
    JOIN trackers t ON t.project_id = e.project_id \
    WHERE d.comment = :comment AND d.state = :state AND t.paused IS NULL \
      AND t.kind = :kind AND t.site IS :site AND t.team = :team AND t.token_command = :command)";
/// Counts a try of the delivery `:comment` names.
const COUNT_TRY: &str = "\
UPDATE ledger_deliveries SET tries = tries + 1 WHERE comment = :comment";
/// Whether the entry of the delivery `:comment` names was sent to the issue
/// the tracker knows as `:id`.
const WAS_SENT: &str = "\
SELECT EXISTS (SELECT 1 FROM ledger_deliveries d JOIN ledger_deliveries s \
    ON s.entry_id = d.entry_id WHERE d.comment = :comment AND s.issue_id = :id)";
/// Records how a try of the delivery `:comment` names ended.
const SETTLE: &str = "\
UPDATE ledger_deliveries \
SET state = :state, issue_id = :id, failure = :failure, due_at = coalesce(:due, due_at) \
WHERE comment = :comment";
/// Refuses the delivery in the row `:delivery`, whose entry does not read, for
/// `:failure`.
const REFUSE_ROW: &str = "\
UPDATE ledger_deliveries SET state = :state, failure = :failure WHERE rowid = :delivery";
/// Selects each link of `:project` with how many of its thread's entries
/// stand in each state, and why the newest that failed did.
const SELECT_THREADS: &str = "\
SELECT k.todo_id, k.issue, k.issue_id, k.url, \
    count(*) FILTER (WHERE d.state = :waiting) AS waiting, \
    count(*) FILTER (WHERE d.state = :sent) AS sent, \
    count(*) FILTER (WHERE d.state = :refused) AS refused, \
    (SELECT r.failure FROM ledger_deliveries r JOIN ledger m ON m.id = r.entry_id \
     WHERE m.project_id = k.project_id AND m.todo_id = k.todo_id AND r.issue = k.issue \
       AND r.failure IS NOT NULL ORDER BY m.id DESC LIMIT 1) AS failure \
FROM issue_links k \
LEFT JOIN ledger l ON l.project_id = k.project_id AND l.todo_id = k.todo_id \
LEFT JOIN ledger_deliveries d ON d.entry_id = l.id AND d.issue = k.issue \
WHERE k.project_id = :project GROUP BY k.todo_id ORDER BY k.todo_id";
/// What a stored tracker kind is called in a refusal.
const TRACKER_KIND: &str = "tracker kind";
/// What a stored site is called in a refusal.
const TRACKER_SITE: &str = "tracker site";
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
/// What a stored issue id is called in a refusal.
const ISSUE_ID: &str = "linked issue id";
/// What a stored issue address is called in a refusal.
const ISSUE_URL: &str = "linked issue address";

/// What the row of the oldest due entry holds.
enum DueRow {
    /// The entry, to be sent.
    Reads(Box<DueDelivery>),
    /// One that does not read, so it can never be sent.
    Unreadable {
        /// The delivery's row id, as its own values may not read.
        delivery: i64,
        /// Why it does not read.
        why: String,
    },
}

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

    /// The oldest entry due at `now`, with the connection it goes out under;
    /// none while the project is paused or connected to nothing.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read or the
    /// connection does not parse.
    fn due(&self, now: EpochSeconds) -> Result<Option<DueRow>, ConfigError> {
        let Some(connection) = self
            .connection()?
            .filter(|connection| connection.paused().is_none())
        else {
            return Ok(None);
        };
        Ok(self
            .conn
            .read_rows(
                SELECT_DUE,
                named_params! {
                    ":project": self.project,
                    ":state": DeliveryState::Waiting.to_string(),
                    ":now": now.bound(),
                },
                |row| match Self::delivery(row, &connection) {
                    Ok(delivery) => Ok(DueRow::Reads(Box::new(delivery))),
                    Err(error) => Ok(DueRow::Unreadable {
                        delivery: row.get("delivery").map_err(StoreError::sqlite)?,
                        why: printable(&error.to_string()),
                    }),
                },
            )?
            .pop())
    }

    /// The delivery a [`SELECT_DUE`] row holds, to go out under
    /// `connection`.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the row does not parse.
    fn delivery(row: &Row, connection: &TrackerConnection) -> Result<DueDelivery, ConfigError> {
        let comment: String = row.get("comment").map_err(StoreError::sqlite)?;
        let tries: i64 = row.get("tries").map_err(StoreError::sqlite)?;
        Ok(DueDelivery::builder()
            .entry(LedgerEntry::from_row(row)?)
            .comment(
                CommentId::try_new(comment).map_err(|_| Field(COMMENT_ID).corrupt(OUT_OF_FORM))?,
            )
            .link(IssueLink::from_row(row)?)
            .connection(connection.clone())
            .tries(u32::try_from(tries).map_err(|error| Field(DELIVERY_COUNT).refused(&error))?)
            .build())
    }

    /// Drops what of `todo`'s thread, or of the whole project, was never
    /// tried. An entry that was tried stays with its comment id, refused or
    /// not, since an earlier try of it may have arrived.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be written.
    fn drop_untried(&self, todo: Option<&TodoId>) -> Result<(), ConfigError> {
        self.conn
            .execute(DELETE_UNTRIED, named_params! {
                ":project": self.project,
                ":todo": todo.map(AsRef::<str>::as_ref),
                ":sent": DeliveryState::Sent.to_string(),
            })
            .map_err(StoreError::sqlite)?;
        Ok(())
    }

    /// Has what `issue` refused of `todo`'s thread tried again.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be written.
    fn retry_refused(&self, todo: &TodoId, issue: &IssueKey) -> Result<(), ConfigError> {
        self.conn
            .execute(RETRY_REFUSED, named_params! {
                ":project": self.project,
                ":todo": todo.as_ref(),
                ":issue": issue.as_ref(),
                ":refused": DeliveryState::Refused.to_string(),
                ":waiting": DeliveryState::Waiting.to_string(),
                ":now": epoch_now().bound(),
            })
            .map_err(StoreError::sqlite)?;
        Ok(())
    }
}

impl FromRow for TrackerConnection {
    /// Reads a [`SELECT_TRACKER`] row. A site, team or command that is not stored
    /// just as muster writes it is refused, since statements compare the
    /// stored text.
    fn from_row(row: &Row) -> Result<Self, ConfigError> {
        let kind: String = row.get("kind").map_err(StoreError::sqlite)?;
        let kind = kind
            .parse::<TrackerKind>()
            .map_err(|error| Field(TRACKER_KIND).corrupt(error))?;
        let site: Option<String> = row.get("site").map_err(StoreError::sqlite)?;
        let site = site
            .map(|site| Field(TRACKER_SITE).as_written(&site, JiraSite::try_new))
            .transpose()?;
        let team: String = row.get("team").map_err(StoreError::sqlite)?;
        let command: String = row.get("token_command").map_err(StoreError::sqlite)?;
        let paused: Option<String> = row.get("paused").map_err(StoreError::sqlite)?;
        Ok(TrackerConnection::builder()
            .tracker(Tracker::at(kind, site).map_err(|_| Field(TRACKER_SITE).corrupt(OUT_OF_FORM))?)
            .team(Field(TEAM_KEY).as_written(&team, TeamKey::try_new)?)
            .token_command(Field(TOKEN_COMMAND).as_written(&command, TokenCommand::try_new)?)
            .paused(
                paused
                    .map(|reason| reason.parse::<PauseReason>())
                    .transpose()
                    .map_err(|error| Field(PAUSE_REASON).corrupt(error))?,
            )
            .build())
    }
}

impl FromRow for IssueLink {
    /// Reads a [`SELECT_THREADS`] or [`SELECT_DUE`] row.
    fn from_row(row: &Row) -> Result<Self, ConfigError> {
        let todo: String = row.get("todo_id").map_err(StoreError::sqlite)?;
        let issue: String = row.get("issue").map_err(StoreError::sqlite)?;
        let id: Option<String> = row.get("issue_id").map_err(StoreError::sqlite)?;
        let url: Option<String> = row.get("url").map_err(StoreError::sqlite)?;
        let found = id
            .zip(url)
            .map(|(id, url)| -> Result<FoundIssue, ConfigError> {
                Ok(FoundIssue::builder()
                    .id(TrackerIssueId::try_new(id)
                        .map_err(|_| Field(ISSUE_ID).corrupt(OUT_OF_FORM))?)
                    .url(
                        IssueUrl::try_new(url)
                            .map_err(|_| Field(ISSUE_URL).corrupt(OUT_OF_FORM))?,
                    )
                    .build())
            })
            .transpose()?;
        Ok(IssueLink::builder()
            .todo(TodoId::try_new(todo).map_err(|error| Field(LINKED_TODO).refused(&error))?)
            .issue(IssueKey::try_new(issue).map_err(|_| Field(ISSUE_KEY).corrupt(OUT_OF_FORM))?)
            .found(found)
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
            .failure(row.get("failure").map_err(StoreError::sqlite)?)
            .build())
    }
}

impl SqliteStore {
    /// Whether `delivery` is still to be sent under its connection, as
    /// `conn` sees it.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read.
    fn still_wants(conn: &Connection, delivery: &DueDelivery) -> Result<bool, ConfigError> {
        let connection = delivery.connection();
        conn.query_row(
            IS_WANTED,
            named_params! {
                ":comment": delivery.comment().as_ref(),
                ":state": DeliveryState::Waiting.to_string(),
                ":kind": connection.tracker().kind().to_string(),
                ":site": connection.tracker().site().map(AsRef::<str>::as_ref),
                ":team": connection.team().as_ref(),
                ":command": connection.token_command().as_ref(),
            },
            |row| row.get(0),
        )
        .map_err(StoreError::sqlite)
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
                && (earlier.tracker(), earlier.team()) != (connection.tracker(), connection.team())
                && rows.has_links()?
            {
                return Err(TrackerRefusal::HasLinks(earlier.team().clone()).into());
            }
            conn.execute(UPSERT_TRACKER, named_params! {
                ":project": rows.project,
                ":kind": connection.tracker().kind().to_string(),
                ":site": connection.tracker().site().map(AsRef::<str>::as_ref),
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
            rows.drop_untried(None)?;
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
                    rows.retry_refused(todo, issue)?;
                },
            }
            rows.queue_thread(todo, issue)
        })
    }

    fn unlink_issue(&self, root: &ProjectRoot, todo: &TodoId) -> Result<bool, ConfigError> {
        self.write(|conn| {
            let rows = TrackerRows::of(conn, root)?;
            rows.drop_untried(Some(todo))?;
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
    /// A root that does not read stops no other project.
    fn sending_projects(&self) -> Result<Vec<ProjectRoot>, ConfigError> {
        let roots = self.read(|conn| {
            conn.read_rows(SELECT_SENDING, [], |row| {
                row.get::<_, String>(0).map_err(StoreError::sqlite)
            })
        })?;
        Ok(roots
            .into_iter()
            .filter_map(|root| ProjectRoot::try_new(PathBuf::from(root)).ok())
            .collect())
    }

    fn due_delivery(
        &self,
        root: &ProjectRoot,
        now: EpochSeconds,
    ) -> Result<Option<DueDelivery>, ConfigError> {
        loop {
            match self.read(|conn| TrackerRows::of(conn, root)?.due(now))? {
                None => return Ok(None),
                Some(DueRow::Reads(delivery)) => return Ok(Some(*delivery)),
                Some(DueRow::Unreadable { delivery, why }) => self.write(|conn| {
                    conn.execute(REFUSE_ROW, named_params! {
                        ":delivery": delivery,
                        ":state": DeliveryState::Refused.to_string(),
                        ":failure": why,
                    })
                    .map_err(StoreError::sqlite)?;
                    Ok(())
                })?,
            }
        }
    }

    fn is_wanted(&self, delivery: &DueDelivery) -> Result<bool, ConfigError> {
        self.read(|conn| Self::still_wants(conn, delivery))
    }

    fn count_try(&self, delivery: &DueDelivery) -> Result<bool, ConfigError> {
        self.write(|conn| {
            let wanted = Self::still_wants(conn, delivery)?;
            if wanted {
                conn.execute(COUNT_TRY, named_params! {
                    ":comment": delivery.comment().as_ref(),
                })
                .map_err(StoreError::sqlite)?;
            }
            Ok(wanted)
        })
    }

    fn was_sent(
        &self,
        delivery: &DueDelivery,
        issue: &TrackerIssueId,
    ) -> Result<bool, ConfigError> {
        self.read(|conn| {
            conn.query_row(
                WAS_SENT,
                named_params! {
                    ":comment": delivery.comment().as_ref(),
                    ":id": issue.as_ref(),
                },
                |row| row.get(0),
            )
            .map_err(StoreError::sqlite)
        })
    }

    /// An id that does not read names no comment to look for, so it is left
    /// out.
    fn doubted_comments(&self, delivery: &DueDelivery) -> Result<Vec<CommentId>, ConfigError> {
        let ids = self.read(|conn| {
            conn.read_rows(
                SELECT_DOUBTED,
                named_params! {
                    ":comment": delivery.comment().as_ref(),
                    ":sent": DeliveryState::Sent.to_string(),
                },
                |row| Ok(row.get::<_, String>(0).ok()),
            )
        })?;
        Ok(ids
            .into_iter()
            .flatten()
            .filter_map(|id| CommentId::try_new(id).ok())
            .collect())
    }

    fn settle(&self, delivery: &DueDelivery, outcome: &DeliveryOutcome) -> Result<(), ConfigError> {
        let state = match outcome {
            DeliveryOutcome::Sent(_) => DeliveryState::Sent,
            DeliveryOutcome::Refused(_) => DeliveryState::Refused,
            DeliveryOutcome::Again { .. } => DeliveryState::Waiting,
        };
        let (issue, failure, due) = match outcome {
            DeliveryOutcome::Sent(issue) => (Some(issue.as_ref()), None, None),
            DeliveryOutcome::Refused(why) => (None, Some(why), None),
            DeliveryOutcome::Again { due, why } => (None, Some(why), Some(due.bound())),
        };
        self.write(|conn| {
            conn.execute(SETTLE, named_params! {
                ":comment": delivery.comment().as_ref(),
                ":state": state.to_string(),
                ":id": issue,
                ":failure": failure,
                ":due": due,
            })
            .map_err(StoreError::sqlite)?;
            Ok(())
        })
    }

    fn keep_issue(&self, delivery: &DueDelivery, found: &FoundIssue) -> Result<(), ConfigError> {
        self.write(|conn| {
            let connection = delivery.connection();
            conn.execute(KEEP_ISSUE, named_params! {
                ":kind": connection.tracker().kind().to_string(),
                ":site": connection.tracker().site().map(AsRef::<str>::as_ref),
                ":team": connection.team().as_ref(),
                ":command": connection.token_command().as_ref(),
                ":project": TrackerRows::of(conn, delivery.entry().project())?.project,
                ":todo": delivery.link().todo().as_ref(),
                ":issue": delivery.link().issue().as_ref(),
                ":id": found.id().as_ref(),
                ":url": found.url().as_ref(),
            })
            .map_err(StoreError::sqlite)?;
            Ok(())
        })
    }

    fn pause(
        &self,
        root: &ProjectRoot,
        connection: &TrackerConnection,
        reason: PauseReason,
    ) -> Result<bool, ConfigError> {
        self.write(|conn| {
            conn.execute(PAUSE_TRACKER, named_params! {
                ":project": TrackerRows::of(conn, root)?.project,
                ":reason": reason.to_string(),
                ":kind": connection.tracker().kind().to_string(),
                ":site": connection.tracker().site().map(AsRef::<str>::as_ref),
                ":team": connection.team().as_ref(),
                ":command": connection.token_command().as_ref(),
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
        coordination::{
            AgentId, Author, HeldTodo, LedgerDetail, NewLedgerEntry, NewTodoTitle, TodoDeps,
            testing::{jira_connection, linear_connection},
        },
        port::{CoordinationStore, Ledger, StackStore},
    };
    use tempfile::TempDir;

    use super::*;
    use crate::test_support::{database, fresh_store, spec};

    /// A store with one registered project.
    struct Shop {
        /// The store.
        store: SqliteStore,
        /// The project's folder.
        root: ProjectRoot,
        /// Holds both.
        scratch: TempDir,
    }

    impl Shop {
        /// The project, connected to nothing.
        fn new() -> Self {
            let (store, scratch) = fresh_store();
            let root = Self::register(&store, &scratch, "shop");
            Self {
                store,
                root,
                scratch,
            }
        }

        /// The project, connected to team ENG.
        fn connected() -> Self {
            let shop = Self::new();
            shop.store
                .connect_tracker(&shop.root, &linear_connection("ENG", "print-token"))
                .unwrap();
            shop
        }

        /// Registers a project at the fresh folder `name` under `scratch`.
        fn register(store: &SqliteStore, scratch: &TempDir, name: &str) -> ProjectRoot {
            let dir = scratch.path().join(name);
            fs::create_dir_all(&dir).unwrap();
            let root = ProjectRoot::try_new(dir.canonicalize().unwrap()).unwrap();
            store
                .add_process(&root, &spec("web", "true"), &Author::human())
                .unwrap();
            root
        }

        /// The connection the project has.
        fn connection(&self) -> TrackerConnection {
            self.store.tracker(&self.root).unwrap().unwrap()
        }

        /// Adds a todo.
        fn todo(&self) -> TodoId {
            self.store
                .add_todo(
                    &self.root,
                    &Author::human(),
                    &NewTodoTitle::try_new("port the store").unwrap(),
                    &TodoDeps::try_new(Vec::new()).unwrap(),
                )
                .unwrap()
                .id()
                .clone()
        }

        /// Records an entry of `kind` saying `text` on `todo`.
        fn record(&self, todo: &TodoId, kind: LedgerKind, text: &str) {
            self.store
                .record(
                    &NewLedgerEntry::builder()
                        .agent(AgentId::parse("designer").unwrap())
                        .project(self.root.clone())
                        .todo(Some(todo.clone()))
                        .kind(kind)
                        .detail(LedgerDetail::try_new(text).unwrap())
                        .build(),
                )
                .unwrap();
        }

        /// What is due now.
        fn due(&self) -> Option<DueDelivery> {
            self.store.due_delivery(&self.root, epoch_now()).unwrap()
        }

        /// Sends all that is due, answering what each entry said.
        fn send_all(&self) -> Vec<String> {
            let mut said = Vec::new();
            while let Some(delivery) = self.due() {
                self.store.settle(&delivery, &sent()).unwrap();
                said.push(delivery.entry().detail().to_string());
            }
            said
        }

        /// Why linking `todo` to the issue `key` is refused.
        fn refusal(&self, todo: &TodoId, key: &str) -> TrackerRefusal {
            match self.store.link_issue(&self.root, todo, &issue(key)) {
                Err(ConfigError::Tracker(refusal)) => refusal,
                other => panic!("{other:?}"),
            }
        }
    }

    /// The issue key `key`.
    fn issue(key: &str) -> IssueKey {
        IssueKey::try_new(key).unwrap()
    }

    /// The id the tracker knows every issue here by.
    fn issue_id() -> TrackerIssueId {
        TrackerIssueId::try_new("issue-uuid").unwrap()
    }

    /// A try that went through.
    fn sent() -> DeliveryOutcome {
        DeliveryOutcome::Sent(issue_id())
    }

    /// A try whose answer was lost, to be made again at `due`.
    fn again(due: EpochSeconds) -> DeliveryOutcome {
        DeliveryOutcome::Again {
            due,
            why: "it took too long".to_string(),
        }
    }

    /// Linking sends what the thread already holds and then each new entry,
    /// in order, and never a status.
    #[test]
    fn a_linked_thread_is_sent_in_order_without_its_statuses() {
        let shop = Shop::connected();
        let id = shop.todo();
        shop.record(&id, LedgerKind::Intent, "one");
        shop.record(&id, LedgerKind::Status, "noise");
        assert_eq!(shop.due(), None);

        shop.store
            .link_issue(&shop.root, &id, &issue("ENG-1"))
            .unwrap();
        shop.record(&id, LedgerKind::Status, "more noise");
        shop.record(&id, LedgerKind::Decision, "two");

        assert_eq!(shop.send_all(), ["one", "two"]);
    }

    /// Unlinking drops what waits, and linking to the same issue again sends
    /// only what it was not sent.
    #[test]
    fn linking_again_never_sends_an_entry_twice() {
        let shop = Shop::connected();
        let id = shop.todo();
        shop.store
            .link_issue(&shop.root, &id, &issue("ENG-1"))
            .unwrap();
        shop.record(&id, LedgerKind::Intent, "one");
        assert_eq!(shop.send_all(), ["one"]);
        shop.record(&id, LedgerKind::Decision, "two");

        assert!(shop.store.unlink_issue(&shop.root, &id).unwrap());
        assert_eq!(shop.due(), None);
        shop.store
            .link_issue(&shop.root, &id, &issue("ENG-1"))
            .unwrap();

        assert_eq!(shop.send_all(), ["two"]);
    }

    /// An entry to be tried later holds back its own issue and no other,
    /// and keeps its comment id.
    #[test]
    fn a_waiting_entry_holds_back_only_its_issue() {
        let shop = Shop::connected();
        let (held, free) = (shop.todo(), shop.todo());
        shop.store
            .link_issue(&shop.root, &held, &issue("ENG-1"))
            .unwrap();
        shop.store
            .link_issue(&shop.root, &free, &issue("ENG-2"))
            .unwrap();
        shop.record(&held, LedgerKind::Intent, "held");
        shop.record(&held, LedgerKind::Decision, "behind it");
        shop.record(&free, LedgerKind::Intent, "free");

        let first = shop.due().unwrap();
        assert!(shop.store.count_try(&first).unwrap());
        let later = epoch_now().after(Duration::from_secs(60));
        shop.store.settle(&first, &again(later)).unwrap();

        assert_eq!(shop.send_all(), ["free"]);
        let again = shop.store.due_delivery(&shop.root, later).unwrap().unwrap();
        assert_eq!(again.comment(), first.comment());
        assert_eq!(*again.tries(), 1);
    }

    /// A refused entry lets the next one go and says why it was refused.
    #[test]
    fn a_refused_entry_is_counted_and_passed_over() {
        let shop = Shop::connected();
        let id = shop.todo();
        shop.store
            .link_issue(&shop.root, &id, &issue("ENG-1"))
            .unwrap();
        shop.record(&id, LedgerKind::Intent, "one");
        shop.record(&id, LedgerKind::Decision, "two");
        shop.record(&id, LedgerKind::Handover, "three");
        let first = shop.due().unwrap();
        shop.store
            .settle(&first, &DeliveryOutcome::Refused("too long".to_string()))
            .unwrap();
        let second = shop.due().unwrap();
        shop.store.settle(&second, &sent()).unwrap();

        let threads = shop.store.linked_threads(&shop.root).unwrap();
        assert_eq!(threads.len(), 1);
        let counts = (
            threads[0].waiting(),
            threads[0].sent(),
            threads[0].refused(),
        );
        assert_eq!(counts, (1, 1, 1));
        assert_eq!(threads[0].failure().as_deref(), Some("too long"));
    }

    /// Deleting a linked todo with an entry waiting drops its link and never
    /// holds back another todo on the same issue.
    #[test]
    fn a_deleted_todo_holds_nothing_back() {
        let shop = Shop::connected();
        let (gone, kept) = (shop.todo(), shop.todo());
        shop.store
            .link_issue(&shop.root, &gone, &issue("ENG-1"))
            .unwrap();
        shop.store
            .link_issue(&shop.root, &kept, &issue("ENG-1"))
            .unwrap();
        shop.record(&gone, LedgerKind::Intent, "gone");
        shop.record(&kept, LedgerKind::Intent, "kept");

        shop.store
            .delete_todo(&shop.root, &Author::human(), &gone, HeldTodo::Keep)
            .unwrap();

        assert_eq!(shop.store.linked_threads(&shop.root).unwrap().len(), 1);
        assert_eq!(shop.send_all(), ["kept"]);
    }

    /// A link is refused without a connection, outside its team, for a todo
    /// that is not there and over another issue.
    #[test]
    fn a_link_outside_the_connection_is_refused() {
        let shop = Shop::new();
        let id = shop.todo();
        assert_eq!(shop.refusal(&id, "ENG-1"), TrackerRefusal::NotConnected);
        shop.store
            .connect_tracker(&shop.root, &linear_connection("ENG", "print-token"))
            .unwrap();
        assert!(matches!(
            shop.refusal(&id, "OPS-1"),
            TrackerRefusal::OtherTeam { .. }
        ));
        let missing = TodoId::generate().unwrap();
        assert_eq!(
            shop.refusal(&missing, "ENG-1"),
            TrackerRefusal::UnknownTodo(missing.clone())
        );
        shop.store
            .link_issue(&shop.root, &id, &issue("ENG-1"))
            .unwrap();
        assert_eq!(
            shop.refusal(&id, "ENG-2"),
            TrackerRefusal::AlreadyLinked(issue("ENG-1"))
        );
        assert!(matches!(
            shop.store
                .connect_tracker(&shop.root, &linear_connection("OPS", "print-token")),
            Err(ConfigError::Tracker(TrackerRefusal::HasLinks(_)))
        ));
    }

    /// A paused project is not among those that send until it is resumed,
    /// and only the first pause says it was sending.
    #[test]
    fn a_paused_project_sends_nothing_until_resumed() {
        let shop = Shop::connected();
        assert_eq!(shop.store.sending_projects().unwrap().len(), 1);
        assert!(
            shop.store
                .pause(&shop.root, &shop.connection(), PauseReason::TokenRejected)
                .unwrap()
        );
        assert!(
            !shop
                .store
                .pause(&shop.root, &shop.connection(), PauseReason::NoToken)
                .unwrap()
        );
        assert!(shop.store.sending_projects().unwrap().is_empty());
        let paused = shop.store.tracker(&shop.root).unwrap().unwrap();
        assert_eq!(*paused.paused(), Some(PauseReason::TokenRejected));
        assert!(shop.store.resume_tracker(&shop.root).unwrap());
        assert_eq!(shop.store.sending_projects().unwrap().len(), 1);
    }

    /// Disconnecting drops the links with the connection.
    #[test]
    fn disconnecting_drops_the_links() {
        let shop = Shop::connected();
        let id = shop.todo();
        shop.store
            .link_issue(&shop.root, &id, &issue("ENG-1"))
            .unwrap();
        shop.record(&id, LedgerKind::Intent, "one");
        assert!(shop.store.disconnect_tracker(&shop.root).unwrap());
        assert_eq!(shop.store.tracker(&shop.root).unwrap(), None);
        assert!(shop.store.linked_threads(&shop.root).unwrap().is_empty());
        assert_eq!(shop.due(), None);
    }

    /// An entry whose answer was lost keeps its comment id and its tries when
    /// its todo is unlinked, or the project disconnected, and linked again,
    /// so it is looked for before it is sent.
    #[test]
    fn a_lost_answer_outlives_the_link() {
        for disconnects in [false, true] {
            let shop = Shop::connected();
            let id = shop.todo();
            shop.store
                .link_issue(&shop.root, &id, &issue("ENG-1"))
                .unwrap();
            shop.record(&id, LedgerKind::Intent, "one");
            let first = shop.due().unwrap();
            assert!(shop.store.count_try(&first).unwrap());
            shop.store.settle(&first, &again(epoch_now())).unwrap();

            if disconnects {
                shop.store.disconnect_tracker(&shop.root).unwrap();
                shop.store
                    .connect_tracker(&shop.root, &linear_connection("ENG", "print-token"))
                    .unwrap();
            } else {
                shop.store.unlink_issue(&shop.root, &id).unwrap();
            }
            assert_eq!(shop.due(), None);
            shop.store
                .link_issue(&shop.root, &id, &issue("ENG-1"))
                .unwrap();

            let second = shop.due().unwrap();
            assert_eq!(second.comment(), first.comment());
            assert_eq!(*second.tries(), 1);
        }
    }

    /// A send that goes through after its todo was unlinked is remembered.
    #[test]
    fn a_send_that_lands_after_an_unlink_is_not_repeated() {
        let shop = Shop::connected();
        let id = shop.todo();
        shop.store
            .link_issue(&shop.root, &id, &issue("ENG-1"))
            .unwrap();
        shop.record(&id, LedgerKind::Intent, "one");
        let delivery = shop.due().unwrap();
        assert!(shop.store.count_try(&delivery).unwrap());
        shop.store.unlink_issue(&shop.root, &id).unwrap();
        shop.store.settle(&delivery, &sent()).unwrap();

        shop.store
            .link_issue(&shop.root, &id, &issue("ENG-1"))
            .unwrap();
        assert_eq!(shop.due(), None);
    }

    /// Linking again sends what the tracker refused before.
    #[test]
    fn linking_again_tries_what_was_refused() {
        let shop = Shop::connected();
        let id = shop.todo();
        shop.store
            .link_issue(&shop.root, &id, &issue("ENG-1"))
            .unwrap();
        shop.record(&id, LedgerKind::Intent, "one");
        let refused = shop.due().unwrap();
        shop.store.count_try(&refused).unwrap();
        shop.store
            .settle(&refused, &DeliveryOutcome::Refused("no".to_string()))
            .unwrap();
        assert_eq!(shop.due(), None);

        shop.store.unlink_issue(&shop.root, &id).unwrap();
        shop.store
            .link_issue(&shop.root, &id, &issue("ENG-1"))
            .unwrap();
        let again = shop.due().unwrap();
        assert_eq!(again.comment(), refused.comment());
        assert_eq!(*again.tries(), 1);
        assert_eq!(shop.send_all(), ["one"]);
    }

    /// An entry whose answer was lost under one issue key names its comment id
    /// under the next, until it is known to have arrived.
    #[test]
    fn a_lost_answer_is_doubted_under_another_key() {
        let shop = Shop::connected();
        let id = shop.todo();
        shop.store
            .link_issue(&shop.root, &id, &issue("ENG-1"))
            .unwrap();
        shop.record(&id, LedgerKind::Intent, "one");
        let lost = shop.due().unwrap();
        assert!(shop.store.count_try(&lost).unwrap());
        shop.store.settle(&lost, &again(epoch_now())).unwrap();
        shop.store.disconnect_tracker(&shop.root).unwrap();
        shop.store
            .connect_tracker(&shop.root, &linear_connection("OPS", "print-token"))
            .unwrap();
        shop.store
            .link_issue(&shop.root, &id, &issue("OPS-7"))
            .unwrap();

        let moved = shop.due().unwrap();
        assert_eq!(*moved.tries(), 0);
        assert_eq!(shop.store.doubted_comments(&moved).unwrap(), [lost
            .comment()
            .clone()]);
        shop.store.settle(&lost, &sent()).unwrap();
        assert!(shop.store.doubted_comments(&moved).unwrap().is_empty());
    }

    /// A doubted comment id that does not read is passed over.
    #[test]
    fn an_unreadable_doubted_id_is_passed_over() {
        let shop = Shop::connected();
        let id = shop.todo();
        shop.store
            .link_issue(&shop.root, &id, &issue("ENG-1"))
            .unwrap();
        shop.record(&id, LedgerKind::Intent, "one");
        assert!(shop.store.count_try(&shop.due().unwrap()).unwrap());
        Connection::open(database(&shop.scratch))
            .unwrap()
            .execute("UPDATE ledger_deliveries SET comment = 'odd'", [])
            .unwrap();
        shop.store.unlink_issue(&shop.root, &id).unwrap();
        shop.store
            .link_issue(&shop.root, &id, &issue("ENG-2"))
            .unwrap();

        let next = shop.due().unwrap();
        assert!(shop.store.doubted_comments(&next).unwrap().is_empty());
    }

    /// An entry or comment id that does not read is refused with why, and the
    /// ones after it are still sent.
    #[test]
    fn an_unreadable_entry_holds_nothing_back() {
        for damage in [
            "UPDATE ledger SET agent = '' WHERE detail = 'broken'",
            "UPDATE ledger_deliveries SET comment = CAST(x'ff' AS TEXT) \
             WHERE entry_id = (SELECT id FROM ledger WHERE detail = 'broken')",
        ] {
            let shop = Shop::connected();
            let id = shop.todo();
            shop.store
                .link_issue(&shop.root, &id, &issue("ENG-1"))
                .unwrap();
            shop.record(&id, LedgerKind::Intent, "broken");
            shop.record(&id, LedgerKind::Decision, "whole");
            Connection::open(database(&shop.scratch))
                .unwrap()
                .execute(damage, [])
                .unwrap();

            assert_eq!(shop.send_all(), ["whole"]);
            let threads = shop.store.linked_threads(&shop.root).unwrap();
            assert_eq!((threads[0].sent(), threads[0].refused()), (1, 1));
            assert!(threads[0].failure().is_some());
        }
    }

    /// A Jira connection keeps its site, and another site is another
    /// connection: nothing read under the first is wanted or paused by it.
    #[test]
    fn another_site_is_another_connection() {
        let shop = Shop::new();
        let first = jira_connection("acme.atlassian.net", "SHOP");
        shop.store.connect_tracker(&shop.root, &first).unwrap();
        assert_eq!(shop.connection(), first);
        let id = shop.todo();
        shop.store
            .link_issue(&shop.root, &id, &issue("SHOP-1"))
            .unwrap();
        shop.record(&id, LedgerKind::Intent, "one");
        let old = shop.due().unwrap();
        assert!(shop.store.is_wanted(&old).unwrap());

        let second = jira_connection("other.atlassian.net", "SHOP");
        assert!(matches!(
            shop.store.connect_tracker(&shop.root, &second),
            Err(ConfigError::Tracker(TrackerRefusal::HasLinks(_)))
        ));
        shop.store.disconnect_tracker(&shop.root).unwrap();
        shop.store.connect_tracker(&shop.root, &second).unwrap();
        shop.store
            .link_issue(&shop.root, &id, &issue("SHOP-1"))
            .unwrap();
        assert!(!shop.store.is_wanted(&old).unwrap());
        let found = FoundIssue::builder()
            .id(issue_id())
            .url(IssueUrl::try_new("https://acme.atlassian.net/browse/SHOP-1").unwrap())
            .build();
        shop.store.keep_issue(&old, &found).unwrap();
        assert_eq!(*shop.due().unwrap().link().found(), None);
        assert!(
            !shop
                .store
                .pause(&shop.root, &first, PauseReason::NoToken)
                .unwrap()
        );
    }

    /// A connection stored in another form than muster writes does not read,
    /// so no entry is offered that would never count as wanted.
    #[test]
    fn a_connection_out_of_form_offers_nothing() {
        for damage in [
            "UPDATE trackers SET team = 'eng'",
            "UPDATE trackers SET token_command = 'print-token '",
        ] {
            let shop = Shop::connected();
            let id = shop.todo();
            shop.store
                .link_issue(&shop.root, &id, &issue("ENG-1"))
                .unwrap();
            shop.record(&id, LedgerKind::Intent, "one");
            Connection::open(database(&shop.scratch))
                .unwrap()
                .execute(damage, [])
                .unwrap();
            assert!(shop.store.due_delivery(&shop.root, epoch_now()).is_err());
        }

        let shop = Shop::new();
        shop.store
            .connect_tracker(&shop.root, &jira_connection("acme.atlassian.net", "SHOP"))
            .unwrap();
        Connection::open(database(&shop.scratch))
            .unwrap()
            .execute("UPDATE trackers SET site = 'ACME.atlassian.net'", [])
            .unwrap();
        assert!(shop.store.tracker(&shop.root).is_err());
    }

    /// An issue that came under another key is known by the tracker's id for
    /// what it was sent.
    #[test]
    fn an_issue_under_a_new_key_is_known_for_what_it_was_sent() {
        let shop = Shop::connected();
        let id = shop.todo();
        shop.store
            .link_issue(&shop.root, &id, &issue("ENG-1"))
            .unwrap();
        shop.record(&id, LedgerKind::Intent, "one");
        assert_eq!(shop.send_all(), ["one"]);
        shop.store.disconnect_tracker(&shop.root).unwrap();
        shop.store
            .connect_tracker(&shop.root, &linear_connection("OPS", "print-token"))
            .unwrap();
        shop.store
            .link_issue(&shop.root, &id, &issue("OPS-7"))
            .unwrap();

        let delivery = shop.due().unwrap();
        assert!(shop.store.was_sent(&delivery, &issue_id()).unwrap());
        let other = TrackerIssueId::try_new("other").unwrap();
        assert!(!shop.store.was_sent(&delivery, &other).unwrap());
    }

    /// A delivery is wanted only under the connection it was read with, while
    /// its todo is linked and its project sends, and a failure of an earlier
    /// connection pauses no later one.
    #[test]
    fn a_changed_connection_wants_nothing_of_the_old_one() {
        let shop = Shop::connected();
        let id = shop.todo();
        shop.store
            .link_issue(&shop.root, &id, &issue("ENG-1"))
            .unwrap();
        shop.record(&id, LedgerKind::Intent, "one");
        let old = shop.due().unwrap();
        assert!(shop.store.is_wanted(&old).unwrap());

        shop.store
            .connect_tracker(&shop.root, &linear_connection("ENG", "print-another"))
            .unwrap();
        assert!(!shop.store.is_wanted(&old).unwrap());
        assert!(!shop.store.count_try(&old).unwrap());
        assert!(
            !shop
                .store
                .pause(&shop.root, old.connection(), PauseReason::NoToken)
                .unwrap()
        );

        let new = shop.due().unwrap();
        assert!(shop.store.count_try(&new).unwrap());
        shop.store.unlink_issue(&shop.root, &id).unwrap();
        assert!(!shop.store.is_wanted(&new).unwrap());
    }

    /// An entry queued while the clock was ahead is due once it is set back.
    #[test]
    fn an_untried_entry_is_due_whatever_the_clock_said() {
        let shop = Shop::connected();
        let id = shop.todo();
        shop.store
            .link_issue(&shop.root, &id, &issue("ENG-1"))
            .unwrap();
        shop.record(&id, LedgerKind::Intent, "one");
        let earlier = EpochSeconds::new(1);
        assert!(
            shop.store
                .due_delivery(&shop.root, earlier)
                .unwrap()
                .is_some()
        );
    }

    /// A connection that does not read stops its own project alone.
    #[test]
    fn an_unreadable_connection_stops_no_other_project() {
        let shop = Shop::connected();
        let other = Shop::register(&shop.store, &shop.scratch, "other");
        shop.store
            .connect_tracker(&other, &linear_connection("ENG", "print-token"))
            .unwrap();
        Connection::open(database(&shop.scratch))
            .unwrap()
            .execute(
                "UPDATE trackers SET kind = 'odd' WHERE project_id = \
                 (SELECT min(project_id) FROM trackers)",
                [],
            )
            .unwrap();

        assert_eq!(shop.store.sending_projects().unwrap().len(), 2);
        assert!(shop.store.due_delivery(&shop.root, epoch_now()).is_err());
        assert_eq!(shop.store.due_delivery(&other, epoch_now()).unwrap(), None);
    }
}
