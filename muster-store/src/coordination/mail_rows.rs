use std::path::PathBuf;

use muster_domain::{
    config::ConfigError,
    coordination::{
        AgentId, Audience, Author, Delivery, EntryPage, EntryPosition, MAIL_WAITING_MAX,
        MESSAGE_RETENTION, MESSAGES_KEPT_MAX, Message, MessageBody, MessageKind, Outgoing, Reach,
        SeenAgent, Sent, SentMessage, WAKE_CLAIM_LIFETIME, WakeAttempt, WakeRecord,
    },
    port::Mailbox,
    terminal_workspace::PaneAddress,
    value::{EpochSeconds, ProjectRoot, WorkspacePaneId},
};
use muster_os::clock::epoch_now;
use rusqlite::{Connection, OptionalExtension, Row, named_params};
use strum::EnumProperty;
use typed_builder::TypedBuilder;

use crate::{
    sql::{AUTHOR, BindInteger, Field, FromRow, ReadRows},
    sqlite_store::SqliteStore,
    state::project_rows::{FOLDER_NOT_ABSOLUTE, ProjectRows},
    store_error::StoreError,
};

/// Selects the message columns [`Message`] reads by name, each
/// with the root of the project it was sent from, of the messages sent at
/// or after `:kept_since`, so mail past the retention never shows even
/// when no send has pruned it yet.
const SELECT_MESSAGE: &str = "\
SELECT m.id, m.sender, m.recipient, p.root AS project, m.body, m.kind, m.audience, m.sent_at, \
m.id <= coalesce((SELECT a.delivered_up_to FROM agents a WHERE a.name = m.recipient), 0) AS read \
FROM messages m LEFT JOIN projects p ON p.id = m.project_id \
WHERE m.sent_at >= :kept_since";
/// The property holding what a [`MessageRead`] adds to [`SELECT_MESSAGE`].
const CLAUSE: &str = "clause";
/// Stores a message, answering its id.
const INSERT_MESSAGE: &str = "\
INSERT INTO messages (sender, recipient, project_id, body, kind, audience, sent_at) \
VALUES (:sender, :recipient, :project, :body, :kind, :audience, :now) RETURNING id";
/// The pane of the agent named `:name` and its server, no row when it was
/// never seen.
const AGENT_SEEN: &str = "SELECT pane, pane_server FROM agents WHERE name = :name";
/// Drops every message sent before `:cut`.
const DROP_AGED_MESSAGES: &str = "DELETE FROM messages WHERE sent_at < :cut";
/// Drops every wait last asked before `:cut`.
const DROP_AGED_WAITS: &str = "DELETE FROM todo_waiters WHERE since < :cut";
/// Drops every agent last seen before `:cut` that waits on no todo,
/// answering each one's name.
const DROP_AGED_AGENTS: &str = "\
DELETE FROM agents WHERE seen_at < :cut \
  AND name NOT IN (SELECT agent FROM todo_waiters) RETURNING name";
/// Drops every message but the newest `:keep`.
const KEEP_NEWEST: &str = "\
DELETE FROM messages WHERE id NOT IN (SELECT id FROM messages ORDER BY id DESC LIMIT :keep)";
/// Moves how far `:recipient` was delivered up to `:through`, never back,
/// and ends a wake claim taken by mail it was shown, as that mail did the
/// claim's work; a claim a later send took stands for that send's wake.
const ACKNOWLEDGE: &str = "\
UPDATE agents SET delivered_up_to = max(delivered_up_to, :through), \
    wake_claimed_at = CASE WHEN wake_claim <= :through THEN NULL ELSE wake_claimed_at END, \
    wake_claim = CASE WHEN wake_claim <= :through THEN NULL ELSE wake_claim END \
WHERE name = :recipient";
/// Claims the wake of `:name`'s unread mail for the message `:claim` at
/// `:now`, unless a claim taken after `:lapsed` stands; one stamped after
/// `:now`, as a clock set back leaves, counts as lapsed. A row answers a
/// claim taken.
const CLAIM_WAKE: &str = "\
UPDATE agents SET wake_claim = :claim, wake_claimed_at = :now \
WHERE name = :name \
    AND (wake_claim IS NULL OR wake_claimed_at <= :lapsed OR wake_claimed_at > :now) \
RETURNING 1";
/// Ends `:name`'s wake claim when the message `:claim` still holds it.
const RELEASE_WAKE: &str = "\
UPDATE agents SET wake_claim = NULL, wake_claimed_at = NULL \
WHERE name = :name AND wake_claim = :claim";
/// Whether any message to `:recipient` sent at or after `:kept_since` lies
/// past how far it was delivered.
const ANY_UNDELIVERED: &str = "\
SELECT EXISTS (SELECT 1 FROM messages m WHERE m.recipient = :recipient \
  AND m.sent_at >= :kept_since \
  AND m.id > coalesce((SELECT delivered_up_to FROM agents WHERE name = :recipient), 0))";
/// How many messages of kind `:mail` to `:recipient` sent at or after
/// `:kept_since` lie past how far it was delivered, counting at most `:cap`.
const COUNT_UNDELIVERED: &str = "\
SELECT count(*) FROM (SELECT 1 FROM messages m WHERE m.recipient = :recipient \
  AND m.kind = :mail AND m.sent_at >= :kept_since \
  AND m.id > coalesce((SELECT delivered_up_to FROM agents WHERE name = :recipient), 0) \
  LIMIT :cap)";
/// Records `:name` as seen at `:now` in `:project`, keeping the project it
/// was last seen in when this sighting has none, and how far it was
/// delivered.
const SEE: &str = "\
INSERT INTO agents (name, project_id, seen_at) VALUES (:name, :project, :now) \
ON CONFLICT (name) DO UPDATE SET \
    project_id = coalesce(excluded.project_id, agents.project_id), seen_at = excluded.seen_at";
/// Marks `:name`'s session started at `:now` in the pane `:pane` of the
/// server `:server`, both null outside one, once [`SEE`] has its row.
const START_SESSION: &str = "\
UPDATE agents SET session_started_at = :now, pane = :pane, pane_server = :server \
WHERE name = :name";
/// Forgets the pane `:pane` of `:server` for every agent but `:name`, whose
/// session now runs there, so mail for an agent that left it never wakes the
/// new one.
const LEAVE_PANE: &str = "\
UPDATE agents SET pane = NULL, pane_server = NULL \
WHERE pane = :pane AND pane_server = :server AND name <> :name";
/// When `:name`'s session started, null when none was recorded.
const SESSION_STARTED: &str = "SELECT session_started_at FROM agents WHERE name = :name";
/// The agents seen at or after `:since`, the most recently seen first, at
/// most `:limit`, each with the root of the project it was last seen in.
const SEEN_AGENTS: &str = "\
SELECT a.name, p.root AS project, a.seen_at FROM agents a \
LEFT JOIN projects p ON p.id = a.project_id \
WHERE a.seen_at >= :since ORDER BY a.seen_at DESC, a.name LIMIT :limit";
/// The agents last seen in the project with row id `:project`, at or after
/// `:since`, the most recently seen first, at most `:limit`.
const AGENTS_IN: &str = "\
SELECT a.name, p.root AS project, a.seen_at FROM agents a \
JOIN projects p ON p.id = a.project_id \
WHERE a.project_id = :project AND a.seen_at >= :since \
ORDER BY a.seen_at DESC, a.name LIMIT :limit";
/// The position a listing starts after when none is given: before every
/// message.
const PAGE_START: i64 = 0;
/// What a stored recipient or agent name is called in a refusal.
const AGENT_NAME: &str = "agent name";
/// Why a stored agent name that is not one as written is refused.
const NOT_AN_AGENT_ID: &str = "it does not read as an agent id";
/// What a stored project root is called in a refusal.
const PROJECT_ROOT: &str = "project root";
/// What a stored message id is called in a refusal.
const MESSAGE_ID: &str = "message id";
/// What a stored message body is called in a refusal.
const MESSAGE_BODY: &str = "message body";
/// What a stored message kind is called in a refusal.
const MESSAGE_KIND: &str = "message kind";
/// What a stored message audience is called in a refusal.
const MESSAGE_AUDIENCE: &str = "message audience";
/// What a stored send time is called in a refusal.
const SEND_TIME: &str = "send time";
/// What a stored time an agent was seen is called in a refusal.
const SIGHTING_TIME: &str = "sighting time";
/// What a stored session start is called in a refusal.
const SESSION_START_TIME: &str = "session start time";

/// The reads of kept messages: [`SELECT_MESSAGE`] narrowed and ordered by
/// each one's clause.
#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumProperty)]
enum MessageRead {
    /// The messages after `:after`, to `:recipient` or to anyone when it is
    /// NULL, oldest first, at most `:limit`.
    #[strum(props(clause = "\
AND m.id > :after AND (:recipient IS NULL OR m.recipient = :recipient) \
ORDER BY m.id LIMIT :limit"))]
    Page,
    /// The messages after `:after` that `:sender` sent, oldest first, at
    /// most `:limit`; mail only, never the notices muster wrote in its name.
    #[strum(props(clause = "\
AND m.id > :after AND m.sender = :sender AND m.kind = :kind ORDER BY m.id LIMIT :limit"))]
    SentBy,
    /// The newest messages to anyone, newest first, at most `:limit`.
    #[strum(props(clause = "ORDER BY m.id DESC LIMIT :limit"))]
    Latest,
    /// The messages to `:recipient` past how far it was delivered, oldest
    /// first, at most `:limit`.
    #[strum(props(clause = "\
AND m.recipient = :recipient \
AND m.id > (SELECT delivered_up_to FROM agents WHERE name = :recipient) \
ORDER BY m.id LIMIT :limit"))]
    Undelivered,
}

impl MessageRead {
    /// The whole statement.
    fn sql(self) -> String {
        format!(
            "{SELECT_MESSAGE} {}",
            self.get_str(CLAUSE).unwrap_or_default()
        )
    }
}

/// The messages and the agents seen, reached inside one transaction.
#[derive(Clone, Copy)]
pub(crate) struct MailRows<'a> {
    /// The transaction every statement runs in.
    conn: &'a Connection,
}

impl<'a> MailRows<'a> {
    /// The rows reached through `conn`.
    pub(crate) fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    /// Where `recipient`'s session runs, as last seen: none when it was never
    /// seen, and within that none outside a pane.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the agent cannot be read.
    fn seen_address(
        &self,
        recipient: &AgentId,
    ) -> Result<Option<Option<PaneAddress>>, ConfigError> {
        self.conn
            .query_row(
                AGENT_SEEN,
                named_params! { ":name": recipient.as_ref() },
                |row| Ok(Self::pane_address(row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(StoreError::sqlite)
    }

    /// Claims the wake of `recipient`'s unread mail for the message `claim`
    /// at `now`, unless a claim younger than [`WAKE_CLAIM_LIFETIME`] stands.
    /// Returns whether it did; a recipient never seen has no row to claim.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the claim cannot be written.
    fn claim_wake(
        &self,
        recipient: &AgentId,
        claim: i64,
        now: EpochSeconds,
    ) -> Result<bool, ConfigError> {
        self.conn
            .query_row(
                CLAIM_WAKE,
                named_params! {
                    ":name": recipient.as_ref(),
                    ":claim": claim,
                    ":now": now.bound(),
                    ":lapsed": now.before(WAKE_CLAIM_LIFETIME).bound(),
                },
                |_| Ok(()),
            )
            .optional()
            .map(|claimed| claimed.is_some())
            .map_err(StoreError::sqlite)
    }

    /// The row id of the project registered at `root`; none for no project or
    /// one not registered.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the projects cannot be read.
    fn project_row_id(&self, root: Option<&ProjectRoot>) -> Result<Option<i64>, ConfigError> {
        Ok(root
            .map(|root| ProjectRows::new(self.conn).find(root))
            .transpose()?
            .flatten()
            .map(|(id, _)| id))
    }

    /// Records `agent` as seen at `now` in the project `project_id`.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the agents cannot be written.
    pub(crate) fn see(
        &self,
        agent: &AgentId,
        project_id: Option<i64>,
        now: EpochSeconds,
    ) -> Result<(), ConfigError> {
        self.conn
            .execute(SEE, named_params! {
                ":name": agent.as_ref(),
                ":project": project_id,
                ":now": now.bound(),
            })
            .map_err(StoreError::sqlite)?;
        Ok(())
    }

    /// Drops every message sent, and every agent last seen, before
    /// [`MESSAGE_RETENTION`] ago, then the oldest messages past what leaves
    /// room for one more under `kept_max`, which a send passes as
    /// [`MESSAGES_KEPT_MAX`]. Answers the agents it dropped, a stored name
    /// that is not an agent id left out, as it holds no flag.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the messages or agents cannot be written.
    fn prune(&self, now: EpochSeconds, kept_max: usize) -> Result<Vec<AgentId>, ConfigError> {
        let cut = named_params! { ":cut": Self::kept_since(now) };
        self.conn
            .execute(DROP_AGED_MESSAGES, cut)
            .map_err(StoreError::sqlite)?;
        self.drop_aged_waits(now)?;
        let names: Vec<String> = self
            .conn
            .prepare(DROP_AGED_AGENTS)
            .and_then(|mut statement| {
                statement
                    .query_map(cut, |row| row.get(0))?
                    .collect::<Result<_, _>>()
            })
            .map_err(StoreError::sqlite)?;
        self.conn
            .execute(
                KEEP_NEWEST,
                named_params! { ":keep": kept_max.saturating_sub(1).bound() },
            )
            .map_err(StoreError::sqlite)?;
        Ok(names
            .iter()
            .filter_map(|name| AgentId::exactly(name))
            .collect())
    }

    /// Drops every wait last asked before [`MESSAGE_RETENTION`] ago.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the waits cannot be written.
    pub(crate) fn drop_aged_waits(&self, now: EpochSeconds) -> Result<(), ConfigError> {
        self.conn
            .execute(
                DROP_AGED_WAITS,
                named_params! { ":cut": Self::kept_since(now) },
            )
            .map_err(StoreError::sqlite)?;
        Ok(())
    }

    /// Refuses mail for `recipient` once [`MAIL_WAITING_MAX`] messages kept at
    /// `now` wait for it undelivered.
    ///
    /// # Errors
    /// Returns [`ConfigError::InboxFull`] for a full inbox, or a
    /// [`ConfigError`] if the messages cannot be read.
    fn ensure_room(&self, recipient: &AgentId, now: EpochSeconds) -> Result<(), ConfigError> {
        let waiting: i64 = self
            .conn
            .query_row(
                COUNT_UNDELIVERED,
                named_params! {
                    ":recipient": recipient.as_ref(),
                    ":kept_since": Self::kept_since(now),
                    ":cap": MAIL_WAITING_MAX.bound(),
                    ":mail": MessageKind::Mail.to_string(),
                },
                |row| row.get(0),
            )
            .map_err(StoreError::sqlite)?;
        if waiting >= MAIL_WAITING_MAX.bound() {
            return Err(ConfigError::InboxFull {
                recipient: recipient.clone(),
            });
        }
        Ok(())
    }

    /// Stores `row` and claims its recipient's wake, answering what the send
    /// came to, with `forgotten` the agents its pruning dropped.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the message or the wake claim cannot be
    /// written.
    pub(crate) fn store_message(
        &self,
        row: &MessageRow<'_>,
        forgotten: Vec<AgentId>,
    ) -> Result<Sent, ConfigError> {
        let id: i64 = self
            .conn
            .query_row(
                INSERT_MESSAGE,
                named_params! {
                    ":sender": row.sender.label(),
                    ":recipient": row.recipient.as_ref(),
                    ":project": row.project_id,
                    ":body": row.body,
                    ":kind": row.kind.to_string(),
                    ":audience": row.audience.to_string(),
                    ":now": row.now.bound(),
                },
                |row| row.get(0),
            )
            .map_err(StoreError::sqlite)?;
        let seen = self.seen_address(row.recipient)?;
        Ok(Sent::builder()
            .id(Self::message_id(id)?)
            .recipient_seen(seen.is_some())
            .recipient_address(seen.flatten())
            .claims_wake(self.claim_wake(row.recipient, id, row.now)?)
            .forgotten(forgotten)
            .build())
    }

    /// The earliest send time still kept at `now`, [`MESSAGE_RETENTION`] before
    /// it, as a seconds column holds it.
    fn kept_since(now: EpochSeconds) -> i64 {
        now.before(MESSAGE_RETENTION).bound()
    }

    /// The position a stored message `id` holds.
    ///
    /// # Errors
    /// Returns a refusal for an id no message can hold.
    fn message_id(id: i64) -> Result<EntryPosition, ConfigError> {
        EntryPosition::try_new(id).map_err(|error| Field(MESSAGE_ID).refused(&error))
    }

    /// The agent id a stored `name` holds, exactly as written.
    ///
    /// # Errors
    /// Returns a corruption error for a name that is not an agent id as written.
    fn agent_from(name: &str) -> Result<AgentId, ConfigError> {
        AgentId::exactly(name).ok_or_else(|| Field(AGENT_NAME).corrupt(NOT_AN_AGENT_ID))
    }

    /// The project a stored root names, none for a message or agent with no
    /// project.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the column does not read or holds a root
    /// that is not absolute.
    fn project_from(row: &Row) -> Result<Option<ProjectRoot>, ConfigError> {
        let root: Option<String> = row.get("project").map_err(StoreError::sqlite)?;
        root.map(|root| {
            ProjectRoot::try_new(PathBuf::from(root))
                .map_err(|_| Field(PROJECT_ROOT).corrupt(FOLDER_NOT_ABSOLUTE))
        })
        .transpose()
    }

    /// The pane a stored `pane` and `server` name, none unless both read. The
    /// address only steers a wake, so one unreadable never fails the send it
    /// rides on.
    fn pane_address(pane: Option<String>, server: Option<String>) -> Option<PaneAddress> {
        Some(
            PaneAddress::builder()
                .pane(WorkspacePaneId::try_new(pane?).ok()?)
                .server(PathBuf::from(server?))
                .build(),
        )
    }

    /// The address stored for `address`: none outside a pane, or for a server
    /// path that is not text and so cannot be stored.
    fn storable(address: Option<&PaneAddress>) -> Option<&PaneAddress> {
        address.filter(|address| address.server().to_str().is_some())
    }

    /// The author a message from `sender` is stored as: an agent by its bare
    /// id, without its client name, or the human.
    pub(crate) fn bare_sender(sender: &Author) -> Author {
        AgentId::of(sender).map_or_else(|| sender.clone(), |agent| agent.author())
    }
}

impl FromRow for Message {
    /// Reads a [`SELECT_MESSAGE`] row.
    fn from_row(row: &Row) -> Result<Self, ConfigError> {
        let id: i64 = row.get("id").map_err(StoreError::sqlite)?;
        let sender: String = row.get("sender").map_err(StoreError::sqlite)?;
        let recipient: String = row.get("recipient").map_err(StoreError::sqlite)?;
        let sent_at: i64 = row.get("sent_at").map_err(StoreError::sqlite)?;
        let body: String = row.get("body").map_err(StoreError::sqlite)?;
        let kind: String = row.get("kind").map_err(StoreError::sqlite)?;
        let audience: String = row.get("audience").map_err(StoreError::sqlite)?;
        Ok(Message::builder()
            .id(MailRows::message_id(id)?)
            .sender(Field(AUTHOR).author(&sender)?)
            .recipient(MailRows::agent_from(&recipient)?)
            .project(MailRows::project_from(row)?)
            .body(MessageBody::try_new(body).map_err(|error| Field(MESSAGE_BODY).refused(&error))?)
            .kind(
                kind.parse::<MessageKind>()
                    .map_err(|error| Field(MESSAGE_KIND).corrupt(error))?,
            )
            .audience(
                audience
                    .parse::<Audience>()
                    .map_err(|error| Field(MESSAGE_AUDIENCE).corrupt(error))?,
            )
            .sent_at(Field(SEND_TIME).epoch(sent_at)?)
            .build())
    }
}

impl FromRow for SeenAgent {
    /// Reads a [`SEEN_AGENTS`] row.
    fn from_row(row: &Row) -> Result<Self, ConfigError> {
        let name: String = row.get("name").map_err(StoreError::sqlite)?;
        let seen_at: i64 = row.get("seen_at").map_err(StoreError::sqlite)?;
        Ok(SeenAgent::builder()
            .name(MailRows::agent_from(&name)?)
            .project(MailRows::project_from(row)?)
            .seen_at(Field(SIGHTING_TIME).epoch(seen_at)?)
            .build())
    }
}

/// One message as [`MailRows::store_message`] writes it.
#[derive(TypedBuilder)]
pub(crate) struct MessageRow<'a> {
    /// Who sends it, as [`bare_sender`] stores it.
    sender: &'a Author,
    /// The agent it is for.
    recipient: &'a AgentId,
    /// The row id of the project it is sent from, if any.
    project_id: Option<i64>,
    /// What it says.
    body: &'a str,
    /// Whether a sender wrote it or muster did.
    kind: MessageKind,
    /// Whether it is for the recipient alone or a copy of a broadcast.
    audience: Audience,
    /// When it is sent.
    now: EpochSeconds,
}

impl Mailbox for SqliteStore {
    fn send(&self, message: &Outgoing) -> Result<Sent, ConfigError> {
        let (sender, recipient) = (message.sender(), message.recipient());
        let (project, body) = (message.project().as_ref(), message.body());
        let agent = AgentId::of(sender);
        let bare = MailRows::bare_sender(sender);
        self.write(|conn| {
            let now = epoch_now();
            let forgotten = MailRows::new(conn).prune(now, MESSAGES_KEPT_MAX)?;
            MailRows::new(conn).ensure_room(recipient, now)?;
            let project_id = MailRows::new(conn).project_row_id(project)?;
            if let Some(agent) = &agent {
                MailRows::new(conn).see(agent, project_id, now)?;
            }
            MailRows::new(conn).store_message(
                &MessageRow::builder()
                    .sender(&bare)
                    .recipient(recipient)
                    .project_id(project_id)
                    .body(body.as_ref())
                    .kind(MessageKind::Mail)
                    .audience(*message.audience())
                    .now(now)
                    .build(),
                forgotten,
            )
        })
    }

    fn pane_of(&self, agent: &AgentId) -> Result<Option<PaneAddress>, ConfigError> {
        self.read(|conn| MailRows::new(conn).seen_address(agent).map(Option::flatten))
    }

    fn record_wake(
        &self,
        recipient: &AgentId,
        reach: Reach,
        attempt: WakeAttempt,
    ) -> Result<(), ConfigError> {
        self.insert_wake(recipient, reach, attempt)
    }

    fn recent_wakes(&self, limit: usize) -> Result<Vec<WakeRecord>, ConfigError> {
        self.select_wakes(limit)
    }

    fn release_wake(&self, recipient: &AgentId, claim: EntryPosition) -> Result<(), ConfigError> {
        self.write(|conn| {
            conn.execute(RELEASE_WAKE, named_params! {
                ":name": recipient.as_ref(),
                ":claim": claim.into_inner(),
            })
            .map_err(StoreError::sqlite)?;
            Ok(())
        })
    }

    fn start_session(
        &self,
        agent: &AgentId,
        project: Option<&ProjectRoot>,
        address: Option<&PaneAddress>,
    ) -> Result<(), ConfigError> {
        let address = MailRows::storable(address);
        let pane = address.map(|address| address.pane().as_ref());
        let server = address.and_then(|address| address.server().to_str());
        self.write(|conn| {
            let now = epoch_now();
            let project_id = MailRows::new(conn).project_row_id(project)?;
            MailRows::new(conn).see(agent, project_id, now)?;
            conn.execute(LEAVE_PANE, named_params! {
                ":name": agent.as_ref(),
                ":pane": pane,
                ":server": server,
            })
            .map_err(StoreError::sqlite)?;
            conn.execute(START_SESSION, named_params! {
                ":name": agent.as_ref(),
                ":now": now.bound(),
                ":pane": pane,
                ":server": server,
            })
            .map_err(StoreError::sqlite)?;
            Ok(())
        })
    }

    fn unread_audience(&self, recipient: &AgentId) -> Result<Option<Audience>, ConfigError> {
        self.read(|conn| {
            let unread = conn.read_rows(
                &MessageRead::Undelivered.sql(),
                named_params! {
                    ":kept_since": MailRows::kept_since(epoch_now()),
                    ":recipient": recipient.as_ref(),
                    ":limit": MAIL_WAITING_MAX.bound(),
                },
                Message::from_row,
            )?;
            Ok(unread.iter().map(|message| *message.audience()).min())
        })
    }

    fn waiting(
        &self,
        recipient: &AgentId,
        project: Option<&ProjectRoot>,
        limit: usize,
    ) -> Result<Delivery, ConfigError> {
        self.write(|conn| {
            let now = epoch_now();
            let project_id = MailRows::new(conn).project_row_id(project)?;
            MailRows::new(conn).see(recipient, project_id, now)?;
            let mut messages = conn.read_rows(
                &MessageRead::Undelivered.sql(),
                named_params! {
                    ":kept_since": MailRows::kept_since(now),
                    ":recipient": recipient.as_ref(),
                    ":limit": limit.saturating_add(1).bound(),
                },
                Message::from_row,
            )?;
            let more = messages.len() > limit;
            messages.truncate(limit);
            let started: Option<i64> = conn
                .query_row(
                    SESSION_STARTED,
                    named_params! { ":name": recipient.as_ref() },
                    |row| row.get(0),
                )
                .map_err(StoreError::sqlite)?;
            Ok(Delivery::builder()
                .messages(messages)
                .more(more)
                .session_started(
                    started
                        .map(|secs| Field(SESSION_START_TIME).epoch(secs))
                        .transpose()?,
                )
                .build())
        })
    }

    fn acknowledge(
        &self,
        recipient: &AgentId,
        through: Option<EntryPosition>,
    ) -> Result<bool, ConfigError> {
        self.write(|conn| {
            if let Some(through) = through {
                conn.execute(ACKNOWLEDGE, named_params! {
                    ":through": through.into_inner(),
                    ":recipient": recipient.as_ref(),
                })
                .map_err(StoreError::sqlite)?;
            }
            conn.query_row(
                ANY_UNDELIVERED,
                named_params! {
                    ":recipient": recipient.as_ref(),
                    ":kept_since": MailRows::kept_since(epoch_now()),
                },
                |row| row.get(0),
            )
            .map_err(StoreError::sqlite)
        })
    }

    fn messages(
        &self,
        recipient: Option<&AgentId>,
        after: Option<EntryPosition>,
        limit: usize,
    ) -> Result<EntryPage<Message>, ConfigError> {
        self.read(|conn| {
            let rows = conn.read_rows(
                &MessageRead::Page.sql(),
                named_params! {
                    ":kept_since": MailRows::kept_since(epoch_now()),
                    ":after": after.map_or(PAGE_START, EntryPosition::into_inner),
                    ":recipient": recipient.map(AsRef::<str>::as_ref),
                    ":limit": limit.saturating_add(1).bound(),
                },
                |row| Message::from_row(row).map(|message| (*message.id(), message)),
            )?;
            Ok(EntryPage::of(rows, limit))
        })
    }

    fn sent_by(
        &self,
        sender: &Author,
        after: Option<EntryPosition>,
        limit: usize,
    ) -> Result<EntryPage<SentMessage>, ConfigError> {
        self.read(|conn| {
            let rows = conn.read_rows(
                &MessageRead::SentBy.sql(),
                named_params! {
                    ":kept_since": MailRows::kept_since(epoch_now()),
                    ":after": after.map_or(PAGE_START, EntryPosition::into_inner),
                    ":sender": MailRows::bare_sender(sender).label(),
                    ":kind": MessageKind::Mail.to_string(),
                    ":limit": limit.saturating_add(1).bound(),
                },
                |row| {
                    let message = Message::from_row(row)?;
                    let read: bool = row.get("read").map_err(StoreError::sqlite)?;
                    Ok((
                        *message.id(),
                        SentMessage::builder().message(message).read(read).build(),
                    ))
                },
            )?;
            Ok(EntryPage::of(rows, limit))
        })
    }

    fn latest_messages(&self, limit: usize) -> Result<Vec<Message>, ConfigError> {
        self.read(|conn| {
            conn.read_rows(
                &MessageRead::Latest.sql(),
                named_params! {
                    ":kept_since": MailRows::kept_since(epoch_now()),
                    ":limit": limit.bound(),
                },
                Message::from_row,
            )
        })
    }

    fn agents_in(
        &self,
        project: &ProjectRoot,
        since: EpochSeconds,
        limit: usize,
    ) -> Result<Vec<SeenAgent>, ConfigError> {
        self.read(|conn| {
            conn.read_rows(
                AGENTS_IN,
                named_params! {
                    ":project": MailRows::new(conn).project_row_id(Some(project))?,
                    ":since": since.bound(),
                    ":limit": limit.bound(),
                },
                SeenAgent::from_row,
            )
        })
    }

    fn seen_agents(
        &self,
        since: EpochSeconds,
        limit: usize,
    ) -> Result<Vec<SeenAgent>, ConfigError> {
        self.read(|conn| {
            conn.read_rows(
                SEEN_AGENTS,
                named_params! {
                    ":since": since.bound(),
                    ":limit": limit.bound(),
                },
                SeenAgent::from_row,
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use muster_domain::{coordination::Author, port::StackStore, value::ONE_DAY};
    use rusqlite::{Connection, params};
    use tempfile::TempDir;

    use super::*;
    use crate::test_support::{database, fresh_store, spec};

    /// The agent every test message is sent to.
    const RECIPIENT: &str = "herdr-pane-3";
    /// The agent sending them.
    const SENDER: &str = "agent-6b73f9b0d2a1";

    /// A moment a day past the retention, as a seconds column holds it,
    /// for a row aged out.
    fn aged() -> i64 {
        epoch_now().before(MESSAGE_RETENTION + ONE_DAY).bound()
    }

    /// The agent id `name`.
    fn agent(name: &str) -> AgentId {
        AgentId::parse(name).unwrap()
    }

    /// The body `text`.
    fn body(text: &str) -> MessageBody {
        MessageBody::try_new(text).unwrap()
    }

    /// Sends `text` from [`SENDER`] to [`RECIPIENT`] outside any project.
    fn send(store: &SqliteStore, text: &str) -> Sent {
        store
            .send(&letter(agent(SENDER).author(), RECIPIENT, None, text))
            .unwrap()
    }

    /// The message `text` from `sender` to `to`, sent from `project`.
    fn letter(sender: Author, to: &str, project: Option<&ProjectRoot>, text: &str) -> Outgoing {
        Outgoing::builder()
            .sender(sender)
            .recipient(agent(to))
            .project(project.cloned())
            .body(body(text))
            .audience(Audience::One)
            .build()
    }

    /// The bodies of `messages`.
    fn bodies(messages: &[Message]) -> Vec<&str> {
        messages
            .iter()
            .map(|message| message.body().as_str())
            .collect()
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

    /// Whether unread mail waits is read without writing, and ends once
    /// the mail is acknowledged; an agent never seen has none to wake.
    #[test]
    fn unread_mail_is_checked_without_writing() {
        let (store, _scratch) = fresh_store();
        send(&store, "before");
        assert_eq!(store.unread_audience(&agent(RECIPIENT)).unwrap(), None);
        delivered(&store, 4);

        send(&store, "after");
        assert_eq!(
            store.unread_audience(&agent(RECIPIENT)).unwrap(),
            Some(Audience::One)
        );

        delivered(&store, 4);
        assert_eq!(store.unread_audience(&agent(RECIPIENT)).unwrap(), None);
    }

    /// A message reaches its recipient once, mail sent before the recipient
    /// was ever seen included, and the send says whether it was seen.
    #[test]
    fn a_message_is_delivered_once() {
        let (store, _scratch) = fresh_store();

        assert!(!send(&store, "first").recipient_seen());
        let first = delivered(&store, 4);
        assert_eq!(bodies(first.messages()), ["first"]);
        assert_eq!(first.messages()[0].sender(), &agent(SENDER).author());
        assert!(!first.more());

        assert!(send(&store, "second").recipient_seen());
        let next = delivered(&store, 4);
        assert_eq!(bodies(next.messages()), ["second"]);
        assert!(delivered(&store, 4).messages().is_empty());
    }

    /// Mail read but never acknowledged waits for the next read, and an
    /// acknowledgement says whether more remain and never moves the mark
    /// back, so a slower hook acknowledging older mail loses nothing.
    #[test]
    fn mail_waits_until_it_is_acknowledged() {
        let (store, _scratch) = fresh_store();
        send(&store, "one");
        send(&store, "two");

        let unshown = store.waiting(&agent(RECIPIENT), None, 1).unwrap();
        assert_eq!(bodies(unshown.messages()), ["one"]);
        let again = store.waiting(&agent(RECIPIENT), None, 2).unwrap();
        assert_eq!(bodies(again.messages()), ["one", "two"]);

        assert!(
            !store
                .acknowledge(&agent(RECIPIENT), again.through())
                .unwrap()
        );
        assert!(
            !store
                .acknowledge(&agent(RECIPIENT), unshown.through())
                .unwrap()
        );
        assert!(delivered(&store, 4).messages().is_empty());

        send(&store, "three");
        assert!(store.acknowledge(&agent(RECIPIENT), None).unwrap());
    }

    /// What waits for the recipient, now shown and acknowledged.
    fn delivered(store: &SqliteStore, limit: usize) -> Delivery {
        let delivery = store.waiting(&agent(RECIPIENT), None, limit).unwrap();
        store
            .acknowledge(&agent(RECIPIENT), delivery.through())
            .unwrap();
        delivery
    }

    /// A delivery holds at most its limit, oldest first, and says more wait;
    /// the next one carries them.
    #[test]
    fn a_delivery_stops_at_its_limit() {
        let (store, _scratch) = fresh_store();
        for text in ["one", "two", "three"] {
            send(&store, text);
        }

        let first = delivered(&store, 2);
        assert_eq!(bodies(first.messages()), ["one", "two"]);
        assert!(first.more());
        let rest = delivered(&store, 2);
        assert_eq!(bodies(rest.messages()), ["three"]);
        assert!(!rest.more());
    }

    /// A listing pages by position, for one recipient or for anyone, and
    /// keeps what was delivered.
    #[test]
    fn messages_list_by_recipient_and_page() {
        let (store, _scratch) = fresh_store();
        send(&store, "one");
        store
            .send(&letter(Author::human(), "reviewer", None, "other"))
            .unwrap();
        send(&store, "two");
        delivered(&store, 4);

        let all = store.messages(None, None, 2).unwrap();
        assert_eq!(bodies(all.entries()), ["one", "other"]);
        let rest = store.messages(None, *all.next(), 2).unwrap();
        assert_eq!(bodies(rest.entries()), ["two"]);
        assert_eq!(rest.next(), &None);

        let mine = store.messages(Some(&agent(RECIPIENT)), None, 4).unwrap();
        assert_eq!(bodies(mine.entries()), ["one", "two"]);
        let theirs = store.messages(Some(&agent("reviewer")), None, 4).unwrap();
        assert_eq!(theirs.entries()[0].sender(), &Author::human());
    }

    /// A sender lists only its own messages, each marked read once its
    /// recipient's delivered mark passed it.
    #[test]
    fn a_sender_lists_its_messages_with_their_read_state() {
        let (store, _scratch) = fresh_store();
        let me = agent(SENDER).author();
        send(&store, "one");
        send(&store, "two");
        store
            .send(&letter(Author::human(), RECIPIENT, None, "not mine"))
            .unwrap();
        store.waiting(&agent(RECIPIENT), None, 1).unwrap();
        let first = store.waiting(&agent(RECIPIENT), None, 1).unwrap();
        store
            .acknowledge(&agent(RECIPIENT), first.through())
            .unwrap();

        let page = store.sent_by(&me, None, 4).unwrap();

        let listed: Vec<(&str, bool)> = page
            .entries()
            .iter()
            .map(|sent| (sent.message().body().as_str(), sent.read()))
            .collect();
        assert_eq!(listed, [("one", true), ("two", false)]);
        assert!(store.sent_by(&me, None, 1).unwrap().next().is_some());
    }

    /// A notice muster wrote in an agent's name is not a message the agent
    /// sent, so its sent list never shows it, and pages follow the cursor.
    #[test]
    fn a_sent_list_holds_mail_only_and_pages() {
        let (store, scratch) = fresh_store();
        let me = agent(SENDER).author();
        send(&store, "one");
        Connection::open(database(&scratch))
            .unwrap()
            .execute(
                "INSERT INTO messages (sender, recipient, body, kind, sent_at) \
                 VALUES (?1, ?2, 'ready', ?3, ?4)",
                params![
                    me.label(),
                    RECIPIENT,
                    MessageKind::TodoReady.to_string(),
                    epoch_now().bound()
                ],
            )
            .unwrap();
        send(&store, "two");

        let first = store.sent_by(&me, None, 1).unwrap();
        let rest = store.sent_by(&me, *first.next(), 1).unwrap();

        assert_eq!(first.entries()[0].message().body().as_str(), "one");
        assert_eq!(rest.entries()[0].message().body().as_str(), "two");
        assert!(rest.next().is_none());
    }

    /// The latest messages are the newest to anyone, newest first, at most
    /// the limit.
    #[test]
    fn the_latest_messages_are_the_newest_first() {
        let (store, _scratch) = fresh_store();
        for text in ["one", "two", "three"] {
            send(&store, text);
        }

        assert_eq!(bodies(&store.latest_messages(2).unwrap()), ["three", "two"]);
        assert_eq!(store.latest_messages(0).unwrap().len(), 0);
    }

    /// The pane `pane` of the herdr server at `server`.
    fn address(pane: &str, server: &str) -> PaneAddress {
        PaneAddress::builder()
            .pane(WorkspacePaneId::try_new(pane).unwrap())
            .server(server.into())
            .build()
    }

    /// A send answers the pane the recipient's session started in with its
    /// server, and a later session outside a pane forgets it.
    #[test]
    fn a_send_answers_the_recipient_address() {
        let (store, _scratch) = fresh_store();
        let here = address("w3:p1", "/run/herdr.sock");
        store
            .start_session(&agent(RECIPIENT), None, Some(&here))
            .unwrap();

        assert_eq!(send(&store, "in a pane").recipient_address(), &Some(here));

        store.start_session(&agent(RECIPIENT), None, None).unwrap();
        assert_eq!(send(&store, "outside").recipient_address(), &None);
    }

    /// A session starting in a pane another agent was last seen in takes it
    /// over, so mail for the one that left wakes no one there; the same pane
    /// id on another server is another pane.
    #[test]
    fn a_new_session_in_a_pane_takes_it_over() {
        let (store, _scratch) = fresh_store();
        let here = address("w3:p1", "/run/herdr.sock");
        store
            .start_session(&agent(RECIPIENT), None, Some(&here))
            .unwrap();

        store
            .start_session(
                &agent("elsewhere"),
                None,
                Some(&address("w3:p1", "/run/other.sock")),
            )
            .unwrap();
        assert_eq!(
            send(&store, "still here").recipient_address(),
            &Some(here.clone())
        );

        store
            .start_session(&agent("newcomer"), None, Some(&here))
            .unwrap();
        assert_eq!(send(&store, "for the old one").recipient_address(), &None);
    }

    /// One send claims the wake of a seen recipient's unread mail; a
    /// release by a send that no longer holds it is ignored, the holder's
    /// own frees it, and mail shown ends it.
    #[test]
    fn a_wake_is_claimed_once_per_batch() {
        let (store, _scratch) = fresh_store();
        let recipient = agent(RECIPIENT);
        assert!(!send(&store, "unseen").claims_wake());
        store.start_session(&recipient, None, None).unwrap();

        let first = send(&store, "first");
        assert!(first.claims_wake());
        assert!(!send(&store, "second").claims_wake());

        store
            .release_wake(&recipient, send(&store, "third").id())
            .unwrap();
        assert!(!send(&store, "fourth").claims_wake());
        store.release_wake(&recipient, first.id()).unwrap();
        let fifth = send(&store, "fifth");
        assert!(fifth.claims_wake());

        store.acknowledge(&recipient, Some(first.id())).unwrap();
        assert!(!send(&store, "read only up to before the claim").claims_wake());
        store.acknowledge(&recipient, Some(fifth.id())).unwrap();
        assert!(send(&store, "after reading").claims_wake());
    }

    /// A claim stamped after now, as a clock set back leaves, never keeps
    /// the agent from being woken.
    #[test]
    fn a_claim_from_the_future_counts_as_lapsed() {
        let (store, _scratch) = fresh_store();
        store.start_session(&agent(RECIPIENT), None, None).unwrap();
        assert!(send(&store, "first").claims_wake());
        let ahead = epoch_now().bound() + 3_600;
        store
            .write(|conn| {
                conn.execute("UPDATE agents SET wake_claimed_at = ?1", [ahead])
                    .map_err(StoreError::sqlite)
            })
            .unwrap();

        assert!(send(&store, "after the clock went back").claims_wake());
    }

    /// A claim older than its lifetime, as a killed sender leaves, is taken
    /// over by the next send.
    #[test]
    fn a_lapsed_wake_claim_is_taken_over() {
        let (store, _scratch) = fresh_store();
        store.start_session(&agent(RECIPIENT), None, None).unwrap();
        assert!(send(&store, "first").claims_wake());
        let lapsed = epoch_now().before(WAKE_CLAIM_LIFETIME).bound();
        store
            .write(|conn| {
                conn.execute("UPDATE agents SET wake_claimed_at = ?1", [lapsed])
                    .map_err(StoreError::sqlite)
            })
            .unwrap();

        assert!(send(&store, "after the lapse").claims_wake());
    }

    /// A stored pane that no longer reads as one leaves the send whole, with
    /// no pane to wake in.
    #[test]
    fn an_unreadable_pane_never_fails_a_send() {
        let (store, _scratch) = fresh_store();
        store
            .start_session(
                &agent(RECIPIENT),
                None,
                Some(&address("w3:p1", "/run/herdr.sock")),
            )
            .unwrap();
        store
            .write(|conn| {
                conn.execute("UPDATE agents SET pane = ''", [])
                    .map_err(StoreError::sqlite)
            })
            .unwrap();

        let sent = send(&store, "still sent");

        assert!(sent.recipient_seen());
        assert_eq!(sent.recipient_address(), &None);
    }

    /// A delivery carries when the recipient's session started, so mail
    /// sent before it reads as such and mail sent after does not; no start
    /// recorded marks nothing.
    #[test]
    fn a_delivery_tells_mail_from_before_the_session() {
        let (store, scratch) = fresh_store();
        send(&store, "for the last agent");
        let conn = Connection::open(database(&scratch)).unwrap();
        conn.execute("UPDATE messages SET sent_at = sent_at - 60", [])
            .unwrap();
        let unmarked = store.waiting(&agent(RECIPIENT), None, 4).unwrap();
        assert_eq!(*unmarked.session_started(), None);

        store.start_session(&agent(RECIPIENT), None, None).unwrap();
        send(&store, "for this one");

        let delivery = store.waiting(&agent(RECIPIENT), None, 4).unwrap();
        let earlier: Vec<bool> = delivery
            .messages()
            .iter()
            .map(|message| delivery.before_session(message))
            .collect();
        assert_eq!(earlier, [true, false]);
    }

    /// A recipient with the most undelivered mail waiting refuses more until
    /// it reads some, storing nothing; mail to another agent still goes.
    #[test]
    fn a_full_inbox_refuses_until_it_is_read() {
        let (store, _scratch) = fresh_store();
        for _ in 0..MAIL_WAITING_MAX {
            send(&store, "ping");
        }

        let refused = store
            .send(&letter(agent(SENDER).author(), RECIPIENT, None, "one more"))
            .unwrap_err();

        assert!(
            matches!(refused, ConfigError::InboxFull { .. }),
            "{refused}"
        );
        let kept = store.latest_messages(MAIL_WAITING_MAX + 1).unwrap();
        assert_eq!(kept.len(), MAIL_WAITING_MAX);
        store
            .send(&letter(agent(SENDER).author(), "other", None, "fine"))
            .unwrap();
        delivered(&store, 1);
        send(&store, "after a read");
    }

    /// Past the most messages kept, a prune drops the oldest, leaving room
    /// for the one being sent, so a sender in a loop cannot grow the store.
    #[test]
    fn a_prune_keeps_only_the_newest_past_the_cap() {
        let (store, scratch) = fresh_store();
        for text in ["one", "two", "three", "four"] {
            send(&store, text);
        }

        let conn = Connection::open(database(&scratch)).unwrap();
        MailRows::new(&conn).prune(epoch_now(), 3).unwrap();

        assert_eq!(bodies(&store.latest_messages(10).unwrap()), [
            "four", "three"
        ]);
    }

    /// Mail past the retention is never delivered, listed or counted as
    /// waiting, though no send has pruned it yet.
    #[test]
    fn mail_past_the_retention_never_shows() {
        let (store, scratch) = fresh_store();
        send(&store, "old");
        let aged = aged();
        Connection::open(database(&scratch))
            .unwrap()
            .execute("UPDATE messages SET sent_at = ?1", params![aged])
            .unwrap();

        assert!(delivered(&store, 4).messages().is_empty());
        assert!(!store.acknowledge(&agent(RECIPIENT), None).unwrap());
        assert!(store.messages(None, None, 4).unwrap().entries().is_empty());
        assert!(store.latest_messages(4).unwrap().is_empty());
    }

    /// A send drops every message and agent past the retention, and only
    /// those, and names the agents it dropped.
    #[test]
    fn a_send_prunes_what_aged_out() {
        let (store, scratch) = fresh_store();
        send(&store, "old");
        store.waiting(&agent("gone"), None, 0).unwrap();
        let conn = Connection::open(database(&scratch)).unwrap();
        let aged = aged();
        conn.execute("UPDATE messages SET sent_at = ?1", params![aged])
            .unwrap();
        conn.execute("UPDATE agents SET seen_at = ?1", params![aged])
            .unwrap();

        let sent = send(&store, "new");

        assert!(sent.forgotten().contains(&agent("gone")), "{sent:?}");
        assert_eq!(bodies(store.messages(None, None, 4).unwrap().entries()), [
            "new"
        ]);
        let seen: Vec<String> = store
            .seen_agents(EpochSeconds::new(0), 4)
            .unwrap()
            .iter()
            .map(|seen| seen.name().to_string())
            .collect();
        assert_eq!(seen, [SENDER]);
    }

    /// A message keeps the registered project it was sent from; a folder
    /// that is no project is kept as none, and an agent keeps the project
    /// it was last seen in when a later sighting has none.
    #[test]
    fn a_project_is_kept_when_registered() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch);
        let loose = ProjectRoot::try_new(scratch.path().to_path_buf()).unwrap();

        store
            .send(&letter(
                agent(SENDER).author(),
                RECIPIENT,
                Some(&root),
                "here",
            ))
            .unwrap();
        store
            .send(&letter(
                agent(SENDER).author(),
                RECIPIENT,
                Some(&loose),
                "there",
            ))
            .unwrap();
        store.waiting(&agent(SENDER), None, 0).unwrap();

        let listed = store.messages(None, None, 4).unwrap();
        assert_eq!(listed.entries()[0].project(), &Some(root.clone()));
        assert_eq!(listed.entries()[1].project(), &None);
        let [seen] = store
            .seen_agents(EpochSeconds::new(0), 4)
            .unwrap()
            .try_into()
            .unwrap();
        assert_eq!(seen.project(), &Some(root));
    }

    /// The names of the agents `store` saw since `since`.
    fn seen_names(store: &SqliteStore, since: EpochSeconds) -> Vec<String> {
        store
            .seen_agents(since, 4)
            .unwrap()
            .iter()
            .map(|seen| seen.name().to_string())
            .collect()
    }

    /// Agents list the most recently seen first and only those seen since
    /// the given moment; a sender is seen by its send, and its message
    /// names it without its client.
    #[test]
    fn agents_list_by_when_they_were_seen() {
        let (store, scratch) = fresh_store();
        store.waiting(&agent("early"), None, 0).unwrap();
        Connection::open(database(&scratch))
            .unwrap()
            .execute("UPDATE agents SET seen_at = seen_at - 100", [])
            .unwrap();
        let before_send = epoch_now();
        store
            .send(&letter(
                agent(SENDER).with_client(Some("claude-code")).author(),
                RECIPIENT,
                None,
                "hi",
            ))
            .unwrap();

        assert_eq!(seen_names(&store, EpochSeconds::new(0)), [SENDER, "early"]);
        assert_eq!(seen_names(&store, before_send), [SENDER]);
        let sent = store.messages(None, None, 4).unwrap();
        assert_eq!(sent.entries()[0].sender(), &agent(SENDER).author());
    }

    /// The names of the agents last seen in `project`.
    fn names_in(store: &SqliteStore, project: &ProjectRoot) -> Vec<String> {
        store
            .agents_in(project, EpochSeconds::new(0), 4)
            .unwrap()
            .iter()
            .map(|seen| seen.name().to_string())
            .collect()
    }

    /// A project's agents are those last seen in it, and a broadcast copy
    /// keeps its audience.
    #[test]
    fn a_projects_agents_and_a_messages_audience_are_kept() {
        let (store, scratch) = fresh_store();
        let root = ProjectRoot::try_new(scratch.path().canonicalize().unwrap()).unwrap();
        store.register(&root, &Author::human()).unwrap();
        store.waiting(&agent("here"), Some(&root), 0).unwrap();
        store.waiting(&agent("nowhere"), None, 0).unwrap();
        let unregistered = ProjectRoot::try_new("/unregistered".into()).unwrap();

        assert_eq!(names_in(&store, &root), ["here"]);
        assert!(names_in(&store, &unregistered).is_empty());

        store
            .send(
                &Outgoing::builder()
                    .sender(Author::human())
                    .recipient(agent("here"))
                    .project(Some(root))
                    .body(body("main is red"))
                    .audience(Audience::Project)
                    .build(),
            )
            .unwrap();
        let kept = store.messages(None, None, 4).unwrap();
        assert_eq!(*kept.entries()[0].audience(), Audience::Project);
        assert_eq!(
            store.unread_audience(&agent("here")).unwrap(),
            Some(Audience::Project)
        );
    }
}
