use std::str;

use muster_domain::{
    config::ConfigError,
    coordination::{
        AgentId, Author, Claim, ClaimState, EntryPage, EntryPosition, HeldTodo, ImportedEntries,
        KeyValue, KvKey, KvValue, Lock, LockAttempt, LockHolder, LockName, LockNote, LockRelease,
        LockTtl, NewTodoTitle, NoteBody, NoteBodyBytes, NoteHeader, NotePreview, Scratchpad,
        ScratchpadKey, SessionId, Todo, TodoChange, TodoClaim, TodoDeletion, TodoDeps, TodoId,
        TodoLease, TodoNoticeReason, TodoStatus, TodoTitle, TodoUpdate, TodoWait, WaitAction,
        Written,
    },
    port::CoordinationStore,
    value::{EpochSeconds, ProjectRoot},
};
use muster_os::clock::epoch_now;
use rusqlite::{Connection, OptionalExtension, Row, named_params, params};

use crate::{
    coordination::{
        lock_rows::LockRows,
        waiter_rows::{NoticeScope, WaiterRows},
    },
    sql::{AUTHOR, BindInteger, Field, FromRow, ReadRows},
    sqlite_store::SqliteStore,
    state::project_rows::ProjectRows,
    store_error::StoreError,
};

/// Selects the scratchpad columns [`Scratchpad`] reads by name.
const SELECT_SCRATCHPAD: &str = "SELECT key, body, author, updated_at FROM scratchpads";
/// One page of a project's note headers by write order after a position:
/// `:project`, `:after` and `:limit` bind it.
const SCRATCHPAD_PAGE: &str = "\
SELECT rowid AS position, key, author, updated_at FROM scratchpads \
WHERE project_id = :project AND rowid > :after ORDER BY rowid LIMIT :limit";
/// One page of a project's key-values by write order after a position:
/// `:project`, `:after` and `:limit` bind it.
const KV_PAGE: &str = "\
SELECT rowid AS position, key, value, author, updated_at FROM kv \
WHERE project_id = :project AND rowid > :after ORDER BY rowid LIMIT :limit";
/// At most `:limit` of a project's notes, the most recently written first,
/// each with the first `:bytes` bytes of its body and the whole body's
/// length in bytes, both read as a blob, as SQLite's text functions stop at
/// a NUL: `:project`, `:limit` and `:bytes` bind it. The subquery sorts
/// every note of the project and picks the rows first, so only those are
/// cut and measured. An empty body's start is an empty blob, as SQLite's
/// `substr` of one is NULL. Of notes written within one second, the clock's
/// grain, the one first written later comes first.
const RECENT_NOTES: &str = "\
SELECT key, coalesce(substr(CAST(body AS BLOB), 1, :bytes), x'') AS body_start, \
length(CAST(body AS BLOB)) AS body_bytes, author, updated_at FROM scratchpads \
WHERE rowid IN (SELECT rowid FROM scratchpads WHERE project_id = :project \
ORDER BY updated_at DESC, rowid DESC LIMIT :limit) \
ORDER BY updated_at DESC, rowid DESC";
/// The most bytes a character takes in UTF-8.
const MAX_CHAR_BYTES: usize = 4;
/// What a stored note body is called in a refusal.
const NOTE_BODY: &str = "note body";
/// What a stored note body's length is called in a refusal.
const NOTE_BODY_LENGTH: &str = "note body length";
/// What a stored note key is called in a refusal.
const SCRATCHPAD_KEY: &str = "scratchpad key";
/// Picks at most `:limit` of a project's todos not done, in creation order,
/// after the [`TODO_COLUMNS`] selected: `:project` and `:limit` bind it.
const OPEN_TODOS: &str =
    "FROM todos WHERE project_id = :project AND status <> 'done' ORDER BY rowid LIMIT :limit";
/// The position a page starts after when none is given: before every row.
const PAGE_START: i64 = 0;
/// The columns [`Todo`] reads, in order.
const TODO_COLUMNS: &str = "id, title, status, deps, author, updated_at, owner, claimed_until";
/// Selects the key-value columns [`KeyValue`] reads by name.
const SELECT_KV: &str = "SELECT key, value, author, updated_at FROM kv";
/// Claims the todo `:id` for `:me` when it is pending, its lease ran out, or
/// `:me` already holds it; run with `RETURNING` [`TODO_COLUMNS`].
const CLAIM_BY_ID: &str = "\
UPDATE todos SET status = 'in-progress', owner = :me, claimed_until = :until, \
    updated_at = :now, author = :me \
WHERE project_id = :project AND id = :id \
  AND (status = 'pending' \
       OR (status = 'in-progress' AND (owner = :me OR claimed_until < :now)))";
/// The oldest todo of `:project` claimable without naming it: pending or with
/// a lapsed lease, and no dependency that exists and is not done. Mirrors
/// [`claimable`](muster_domain::coordination::claimable).
const NEXT_CLAIMABLE: &str = "\
SELECT t.id FROM todos t \
WHERE t.project_id = :project \
  AND (t.status = 'pending' OR (t.status = 'in-progress' AND t.claimed_until < :now)) \
  AND NOT EXISTS ( \
      SELECT 1 FROM json_each(t.deps) d \
      JOIN todos dep ON dep.project_id = t.project_id AND dep.id = d.value \
      WHERE dep.status <> 'done') \
ORDER BY t.rowid LIMIT 1";

impl FromRow for Scratchpad {
    /// Reads a [`SELECT_SCRATCHPAD`] row.
    fn from_row(row: &Row) -> Result<Self, ConfigError> {
        let key: String = row.get("key").map_err(StoreError::sqlite)?;
        let body: String = row.get("body").map_err(StoreError::sqlite)?;
        let author: String = row.get("author").map_err(StoreError::sqlite)?;
        Ok(Scratchpad::builder()
            .key(
                ScratchpadKey::try_new(key)
                    .map_err(|error| Field(SCRATCHPAD_KEY).refused(&error))?,
            )
            .body(body)
            .author(Field(AUTHOR).author(&author)?)
            .updated_at(EntryRows::updated_at(row)?)
            .build())
    }
}

impl FromRow for Todo {
    /// Reads a todo row selected as [`TODO_COLUMNS`].
    fn from_row(row: &Row) -> Result<Self, ConfigError> {
        let id: String = row.get("id").map_err(StoreError::sqlite)?;
        let title: String = row.get("title").map_err(StoreError::sqlite)?;
        let status: String = row.get("status").map_err(StoreError::sqlite)?;
        let deps: String = row.get("deps").map_err(StoreError::sqlite)?;
        let author: String = row.get("author").map_err(StoreError::sqlite)?;
        let owner: Option<String> = row.get("owner").map_err(StoreError::sqlite)?;
        let claimed_until: Option<i64> = row.get("claimed_until").map_err(StoreError::sqlite)?;
        let claim = match owner.zip(claimed_until) {
            Some((owner, until)) => Some(
                TodoClaim::builder()
                    .owner(Field(AUTHOR).author(&owner)?)
                    .claimed_until(Field("todo lease").epoch(until)?)
                    .build(),
            ),
            None => None,
        };
        Ok(Todo::builder()
            .id(TodoId::try_new(id).map_err(|error| Field("todo id").refused(&error))?)
            .title(TodoTitle::try_new(title).map_err(|error| Field("todo title").refused(&error))?)
            .status(
                status
                    .parse()
                    .map_err(|error| Field("todo status").refused(&error))?,
            )
            .deps(serde_json::from_str(&deps).map_err(|error| Field("todo deps").corrupt(error))?)
            .claim(claim)
            .author(Field(AUTHOR).author(&author)?)
            .updated_at(EntryRows::updated_at(row)?)
            .build())
    }
}

impl FromRow for KeyValue {
    /// Reads a [`SELECT_KV`] row.
    fn from_row(row: &Row) -> Result<Self, ConfigError> {
        let key: String = row.get("key").map_err(StoreError::sqlite)?;
        let value: String = row.get("value").map_err(StoreError::sqlite)?;
        let author: String = row.get("author").map_err(StoreError::sqlite)?;
        Ok(KeyValue::builder()
            .key(KvKey::try_new(key).map_err(|error| Field("kv key").refused(&error))?)
            .value(value)
            .author(Field(AUTHOR).author(&author)?)
            .updated_at(EntryRows::updated_at(row)?)
            .build())
    }
}

impl FromRow for (EntryPosition, NoteHeader) {
    /// Reads a [`SCRATCHPAD_PAGE`] row.
    fn from_row(row: &Row) -> Result<Self, ConfigError> {
        let key: String = row.get("key").map_err(StoreError::sqlite)?;
        let author: String = row.get("author").map_err(StoreError::sqlite)?;
        Ok((
            EntryRows::position(row)?,
            NoteHeader::builder()
                .key(
                    ScratchpadKey::try_new(key)
                        .map_err(|error| Field(SCRATCHPAD_KEY).refused(&error))?,
                )
                .author(Field(AUTHOR).author(&author)?)
                .updated_at(EntryRows::updated_at(row)?)
                .build(),
        ))
    }
}

/// One project's notes, key-value entries and todos, reached inside one
/// transaction.
#[derive(Clone, Copy)]
pub(super) struct EntryRows<'a> {
    /// The transaction every statement runs in.
    conn: &'a Connection,
    /// The row id of the project.
    project_id: i64,
}

impl<'a> EntryRows<'a> {
    /// The rows reached through `conn` of the project `project_id`.
    pub(super) fn new(conn: &'a Connection, project_id: i64) -> Self {
        Self { conn, project_id }
    }

    /// The rows of the project registered at `root`.
    ///
    /// # Errors
    /// Returns [`ConfigError::UnknownProject`] when `root` is not registered.
    fn of(conn: &'a Connection, root: &ProjectRoot) -> Result<Self, ConfigError> {
        let (project_id, _) = ProjectRows::new(conn).require(root)?;
        Ok(Self::new(conn, project_id))
    }

    /// Writes a scratchpad with the author and time it carries; a rewrite keeps
    /// the note's place in write order, so a listing cursor stays valid.
    fn put_scratchpad(&self, note: &Scratchpad) -> Result<(), ConfigError> {
        self.conn
            .execute(
                "INSERT INTO scratchpads (project_id, key, body, author, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT (project_id, key) DO UPDATE SET \
             body = excluded.body, author = excluded.author, updated_at = excluded.updated_at",
                params![
                    self.project_id,
                    note.key().as_ref(),
                    note.body(),
                    note.author().label(),
                    (*note.updated_at()).bound()
                ],
            )
            .map_err(StoreError::sqlite)?;
        Ok(())
    }

    /// Writes a todo with the author, time and claim it carries; a rewrite keeps
    /// the todo's place in creation order, so a re-import never reorders todos.
    fn put_todo(&self, todo: &Todo) -> Result<(), ConfigError> {
        let (owner, claimed_until) = Self::claim_columns(todo);
        self.conn
            .execute(
                "INSERT INTO todos \
             (project_id, id, title, status, deps, author, updated_at, owner, claimed_until) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) \
             ON CONFLICT (project_id, id) DO UPDATE SET \
             title = excluded.title, status = excluded.status, deps = excluded.deps, \
             author = excluded.author, updated_at = excluded.updated_at, owner = excluded.owner, \
             claimed_until = excluded.claimed_until",
                params![
                    self.project_id,
                    todo.id().as_ref(),
                    todo.title().as_ref(),
                    todo.status().to_string(),
                    Self::deps_json(todo.deps())?,
                    todo.author().label(),
                    (*todo.updated_at()).bound(),
                    owner,
                    claimed_until
                ],
            )
            .map_err(StoreError::sqlite)?;
        Ok(())
    }

    /// Rewrites the mutable fields of a stored todo in place, keeping its place
    /// in creation order.
    fn rewrite_todo(&self, todo: &Todo) -> Result<(), ConfigError> {
        let (owner, claimed_until) = Self::claim_columns(todo);
        self.conn.execute(
            "UPDATE todos SET title = ?1, status = ?2, author = ?3, updated_at = ?4, owner = ?5, \
             claimed_until = ?6 WHERE project_id = ?7 AND id = ?8",
            params![
                todo.title().as_ref(),
                todo.status().to_string(),
                todo.author().label(),
                (*todo.updated_at()).bound(),
                owner,
                claimed_until,
                self.project_id,
                todo.id().as_ref()
            ],
        )
        .map_err(StoreError::sqlite)?;
        Ok(())
    }

    /// The todo `id` of the project, if present.
    pub(super) fn find_todo(&self, id: &TodoId) -> Result<Option<Todo>, ConfigError> {
        self.read_todo(id)?.transpose()
    }

    /// The todo `id` of the project, a row that does not read as one
    /// standing as its own error.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the table cannot be read.
    fn read_todo(&self, id: &TodoId) -> Result<Option<Result<Todo, ConfigError>>, ConfigError> {
        Ok(self
            .conn
            .read_rows(
                &format!("SELECT {TODO_COLUMNS} FROM todos WHERE project_id = ?1 AND id = ?2"),
                params![self.project_id, id.as_ref()],
                |row| Ok(Todo::from_row(row)),
            )?
            .pop())
    }

    /// Every todo of the project, in creation order.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the todos cannot be read.
    pub(super) fn project_todos(&self) -> Result<Vec<Todo>, ConfigError> {
        self.conn.read_rows(
            &format!("SELECT {TODO_COLUMNS} FROM todos WHERE project_id = ?1 ORDER BY rowid"),
            params![self.project_id],
            Todo::from_row,
        )
    }

    /// Claims the todo `id` of the project for `me` until `until`, or
    /// says why it cannot be.
    fn claim_by_id(
        &self,
        me: &Author,
        id: &TodoId,
        until: EpochSeconds,
        now: EpochSeconds,
    ) -> Result<Claim, ConfigError> {
        let claimed = self
            .conn
            .read_rows(
                &format!("{CLAIM_BY_ID} RETURNING {TODO_COLUMNS}"),
                named_params! {
                    ":project": self.project_id,
                    ":id": id.as_ref(),
                    ":me": me.label(),
                    ":until": until.bound(),
                    ":now": now.bound(),
                },
                Todo::from_row,
            )?
            .pop();
        if let Some(todo) = claimed {
            return Ok(Claim::Claimed(todo));
        }
        let Some(todo) = self.find_todo(id)? else {
            return Ok(Claim::Missing);
        };
        Ok(match todo.claim_state(now) {
            ClaimState::Held { owner, expires_in } => Claim::HeldBy {
                owner: owner.clone(),
                expires_in,
            },
            ClaimState::Unclaimed | ClaimState::Stale { .. } => Claim::Unavailable(todo),
        })
    }

    /// Claims the oldest todo of the project claimable without naming it for
    /// `me` until `until`, or says nothing is.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the todos cannot be read or written.
    fn claim_next(
        &self,
        me: &Author,
        until: EpochSeconds,
        now: EpochSeconds,
    ) -> Result<Claim, ConfigError> {
        let next: Option<String> = self
            .conn
            .query_row(
                NEXT_CLAIMABLE,
                named_params! { ":project": self.project_id, ":now": now.bound() },
                |row| row.get(0),
            )
            .optional()
            .map_err(StoreError::sqlite)?;
        match next {
            None => Ok(Claim::NothingClaimable),
            Some(next) => {
                let next =
                    TodoId::try_new(next).map_err(|error| Field("todo id").refused(&error))?;
                self.claim_by_id(me, &next, until, now)
            },
        }
    }

    /// Writes a key-value with the author and time it carries; a rewrite keeps
    /// the entry's place in write order, so a listing cursor stays valid.
    fn put_value(&self, entry: &KeyValue) -> Result<(), ConfigError> {
        self.conn
            .execute(
                "INSERT INTO kv (project_id, key, value, author, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT (project_id, key) DO UPDATE SET \
             value = excluded.value, author = excluded.author, updated_at = excluded.updated_at",
                params![
                    self.project_id,
                    entry.key().as_ref(),
                    entry.value(),
                    entry.author().label(),
                    (*entry.updated_at()).bound()
                ],
            )
            .map_err(StoreError::sqlite)?;
        Ok(())
    }

    /// Serializes a todo's dependency ids to the JSON stored in `deps`.
    fn deps_json(deps: &[TodoId]) -> Result<String, ConfigError> {
        Ok(serde_json::to_string(deps).map_err(StoreError::Encode)?)
    }

    /// A todo's claim as its `owner` and `claimed_until` columns.
    fn claim_columns(todo: &Todo) -> (Option<&str>, Option<i64>) {
        todo.claim().as_ref().map_or((None, None), |claim| {
            (
                Some(claim.owner().label()),
                Some((*claim.claimed_until()).bound()),
            )
        })
    }

    /// A row's stored write time, which the store only ever stamps from the
    /// clock.
    fn updated_at(row: &Row) -> Result<EpochSeconds, ConfigError> {
        Field("write time").epoch(row.get("updated_at").map_err(StoreError::sqlite)?)
    }

    /// Reads a [`RECENT_NOTES`] row, its body cut to its first `chars`
    /// characters.
    ///
    /// # Errors
    /// Returns a corrupt-row failure for a body that is not UTF-8, or any field
    /// that does not read.
    fn note_preview_from_row(row: &Row, chars: usize) -> Result<NotePreview, ConfigError> {
        let key: String = row.get("key").map_err(StoreError::sqlite)?;
        let start: Vec<u8> = row.get("body_start").map_err(StoreError::sqlite)?;
        let body_bytes: i64 = row.get("body_bytes").map_err(StoreError::sqlite)?;
        let author: String = row.get("author").map_err(StoreError::sqlite)?;
        let body_bytes =
            usize::try_from(body_bytes).map_err(|error| Field(NOTE_BODY_LENGTH).refused(&error))?;
        let text = match str::from_utf8(&start) {
            Ok(text) => text,
            Err(error) if error.error_len().is_none() && start.len() < body_bytes => {
                str::from_utf8(&start[..error.valid_up_to()])
                    .map_err(|error| Field(NOTE_BODY).corrupt(error))?
            },
            Err(error) => return Err(Field(NOTE_BODY).corrupt(error)),
        };
        let end = text
            .char_indices()
            .nth(chars)
            .map_or(text.len(), |(index, _)| index);
        Ok(NotePreview::builder()
            .key(
                ScratchpadKey::try_new(key)
                    .map_err(|error| Field(SCRATCHPAD_KEY).refused(&error))?,
            )
            .body_start(
                NoteBody::try_new(&text[..end])
                    .map_err(|error| Field(NOTE_BODY).refused(&error))?,
            )
            .body_bytes(NoteBodyBytes::new(body_bytes))
            .author(Field(AUTHOR).author(&author)?)
            .updated_at(Self::updated_at(row)?)
            .build())
    }

    /// The stored write-order position of a [`SCRATCHPAD_PAGE`] or [`KV_PAGE`]
    /// row.
    fn position(row: &Row) -> Result<EntryPosition, ConfigError> {
        let position: i64 = row.get("position").map_err(StoreError::sqlite)?;
        EntryPosition::try_new(position).map_err(|error| Field("entry position").refused(&error))
    }

    /// One page of `sql` ([`SCRATCHPAD_PAGE`] or [`KV_PAGE`]) for the project
    /// after `after`, read one past `limit`, mapped with `map`.
    fn page<T>(
        &self,
        sql: &str,
        after: Option<EntryPosition>,
        limit: usize,
        map: impl Fn(&Row) -> Result<(EntryPosition, T), ConfigError>,
    ) -> Result<EntryPage<T>, ConfigError> {
        let rows = self.conn.read_rows(
            sql,
            named_params! {
                ":project": self.project_id,
                ":after": after.map_or(PAGE_START, EntryPosition::into_inner),
                ":limit": limit.saturating_add(1).bound(),
            },
            map,
        )?;
        Ok(EntryPage::of(rows, limit))
    }

    /// The key column of every row `sql` selects for the project, each
    /// checked by `parse`.
    fn keys<K>(
        &self,
        sql: &str,
        parse: impl Fn(String) -> Result<K, ConfigError>,
    ) -> Result<Vec<K>, ConfigError> {
        self.conn.read_rows(sql, params![self.project_id], |row| {
            parse(row.get("key").map_err(StoreError::sqlite)?)
        })
    }

    /// Deletes the row `sql` names by project and key. Returns whether one went.
    fn delete_one(&self, sql: &str, key: &str) -> Result<bool, ConfigError> {
        let removed = self
            .conn
            .execute(sql, params![self.project_id, key])
            .map_err(StoreError::sqlite)?;
        Ok(removed > 0)
    }
}

impl CoordinationStore for SqliteStore {
    fn scratchpads(&self, project: &ProjectRoot) -> Result<Vec<Scratchpad>, ConfigError> {
        self.read(|conn| {
            let entries = EntryRows::of(conn, project)?;
            conn.read_rows(
                &format!("{SELECT_SCRATCHPAD} WHERE project_id = ?1 ORDER BY rowid"),
                params![entries.project_id],
                Scratchpad::from_row,
            )
        })
    }

    fn scratchpad_page(
        &self,
        project: &ProjectRoot,
        after: Option<EntryPosition>,
        limit: usize,
    ) -> Result<EntryPage<NoteHeader>, ConfigError> {
        self.read(|conn| {
            let entries = EntryRows::of(conn, project)?;
            entries.page(
                SCRATCHPAD_PAGE,
                after,
                limit,
                <(EntryPosition, NoteHeader)>::from_row,
            )
        })
    }

    fn recent_notes(
        &self,
        project: &ProjectRoot,
        limit: usize,
        body_chars: usize,
    ) -> Result<Vec<Result<NotePreview, ConfigError>>, ConfigError> {
        self.read(|conn| {
            let entries = EntryRows::of(conn, project)?;
            conn.read_rows(
                RECENT_NOTES,
                named_params! {
                    ":project": entries.project_id,
                    ":limit": limit.bound(),
                    ":bytes": body_chars.saturating_mul(MAX_CHAR_BYTES).bound(),
                },
                |row| Ok(EntryRows::note_preview_from_row(row, body_chars)),
            )
        })
    }

    fn scratchpad_keys(&self, project: &ProjectRoot) -> Result<Vec<ScratchpadKey>, ConfigError> {
        self.read(|conn| {
            let entries = EntryRows::of(conn, project)?;
            entries.keys(
                "SELECT key FROM scratchpads WHERE project_id = ?1 ORDER BY rowid",
                |key| {
                    ScratchpadKey::try_new(key)
                        .map_err(|error| Field(SCRATCHPAD_KEY).refused(&error))
                },
            )
        })
    }

    fn scratchpad(
        &self,
        project: &ProjectRoot,
        key: &ScratchpadKey,
    ) -> Result<Option<Scratchpad>, ConfigError> {
        self.read(|conn| {
            let entries = EntryRows::of(conn, project)?;
            Ok(conn
                .read_rows(
                    &format!("{SELECT_SCRATCHPAD} WHERE project_id = ?1 AND key = ?2"),
                    params![entries.project_id, key.as_ref()],
                    Scratchpad::from_row,
                )?
                .pop())
        })
    }

    fn set_scratchpad(
        &self,
        project: &ProjectRoot,
        author: &Author,
        key: &ScratchpadKey,
        body: &NoteBody,
    ) -> Result<(), ConfigError> {
        self.write(|conn| {
            let entries = EntryRows::of(conn, project)?;
            let note = Scratchpad::builder()
                .key(key.clone())
                .body(body.to_string())
                .author(author.clone())
                .updated_at(epoch_now())
                .build();
            entries.put_scratchpad(&note)
        })
    }

    fn delete_scratchpad(
        &self,
        project: &ProjectRoot,
        key: &ScratchpadKey,
    ) -> Result<bool, ConfigError> {
        self.write(|conn| {
            let entries = EntryRows::of(conn, project)?;
            entries.delete_one(
                "DELETE FROM scratchpads WHERE project_id = ?1 AND key = ?2",
                key.as_ref(),
            )
        })
    }

    fn todos(&self, project: &ProjectRoot) -> Result<Vec<Todo>, ConfigError> {
        self.read(|conn| {
            let entries = EntryRows::of(conn, project)?;
            entries.project_todos()
        })
    }

    fn todo(
        &self,
        project: &ProjectRoot,
        id: &TodoId,
    ) -> Result<Option<Result<Todo, ConfigError>>, ConfigError> {
        self.read(|conn| {
            let entries = EntryRows::of(conn, project)?;
            entries.read_todo(id)
        })
    }

    fn open_todos(
        &self,
        project: &ProjectRoot,
        limit: usize,
    ) -> Result<Vec<Result<Todo, ConfigError>>, ConfigError> {
        self.read(|conn| {
            let entries = EntryRows::of(conn, project)?;
            conn.read_rows(
                &format!("SELECT {TODO_COLUMNS} {OPEN_TODOS}"),
                named_params! {
                    ":project": entries.project_id,
                    ":limit": limit.bound(),
                },
                |row| Ok(Todo::from_row(row)),
            )
        })
    }

    fn positioned_todos(
        &self,
        project: &ProjectRoot,
    ) -> Result<Vec<(EntryPosition, Todo)>, ConfigError> {
        self.read(|conn| {
            let entries = EntryRows::of(conn, project)?;
            conn.read_rows(
                &format!(
                    "SELECT rowid AS position, {TODO_COLUMNS} FROM todos WHERE project_id = ?1 \
                     ORDER BY rowid"
                ),
                params![entries.project_id],
                |row| Ok((EntryRows::position(row)?, Todo::from_row(row)?)),
            )
        })
    }

    fn add_todo(
        &self,
        project: &ProjectRoot,
        author: &Author,
        title: &NewTodoTitle,
        deps: &TodoDeps,
    ) -> Result<Todo, ConfigError> {
        let todo = Todo::builder()
            .id(TodoId::generate()
                .map_err(|error| ConfigError::CoordinationId(error.to_string()))?)
            .title(title.title().clone())
            .status(TodoStatus::Pending)
            .deps(deps.as_ref().clone())
            .claim(None)
            .author(author.clone())
            .updated_at(epoch_now())
            .build();
        self.write(|conn| {
            let entries = EntryRows::of(conn, project)?;
            entries.put_todo(&todo)
        })?;
        Ok(todo)
    }

    fn update_todo(
        &self,
        project: &ProjectRoot,
        me: &Author,
        id: &TodoId,
        change: &TodoChange,
    ) -> Result<Written<TodoUpdate>, ConfigError> {
        self.write(|conn| {
            let entries = EntryRows::of(conn, project)?;
            let Some(todo) = entries.find_todo(id)? else {
                return Ok(Written::quiet(TodoUpdate::Missing));
            };
            let now = epoch_now();
            let update = todo.changed(me, change, now);
            let TodoUpdate::Updated(changed) = &update else {
                return Ok(Written::quiet(update));
            };
            entries.rewrite_todo(changed)?;
            let waiters = WaiterRows::new(conn, entries.project_id);
            let taken = *changed.status() != TodoStatus::Pending;
            if let (true, Some(agent)) = (taken, AgentId::of(me)) {
                waiters.cancel(&agent, id)?;
            }
            let scope = NoticeScope { by: me, now };
            let notices = waiters.noticed(|waiters| waiters.notify_waiters(scope))?;
            Ok(Written::builder().outcome(update).notices(notices).build())
        })
    }

    fn claim_todo(
        &self,
        project: &ProjectRoot,
        me: &Author,
        id: Option<&TodoId>,
        lease: TodoLease,
    ) -> Result<Claim, ConfigError> {
        self.write(|conn| {
            let entries = EntryRows::of(conn, project)?;
            let now = epoch_now();
            let until = now.after(*lease.as_ref());
            let claim = match id {
                Some(id) => entries.claim_by_id(me, id, until, now)?,
                None => entries.claim_next(me, until, now)?,
            };
            if let (Claim::Claimed(todo), Some(agent)) = (&claim, AgentId::of(me)) {
                WaiterRows::new(conn, entries.project_id).cancel(&agent, todo.id())?;
            }
            Ok(claim)
        })
    }

    fn delete_todo(
        &self,
        project: &ProjectRoot,
        me: &Author,
        id: &TodoId,
        held: HeldTodo,
    ) -> Result<Written<TodoDeletion>, ConfigError> {
        self.write(|conn| {
            let entries = EntryRows::of(conn, project)?;
            let Some(todo) = entries.find_todo(id)? else {
                return Ok(Written::quiet(TodoDeletion::Missing));
            };
            let now = epoch_now();
            let deletion = todo.deletion(me, held, now);
            if matches!(deletion, TodoDeletion::HeldBy { .. }) {
                return Ok(Written::quiet(deletion));
            }
            let waiters = WaiterRows::new(conn, entries.project_id);
            let scope = NoticeScope { by: me, now };
            let mut notices = waiters
                .noticed(|waiters| waiters.notify(scope, &todo, TodoNoticeReason::Deleted))?;
            entries.delete_one(
                "DELETE FROM todos WHERE project_id = ?1 AND id = ?2",
                id.as_ref(),
            )?;
            notices.extend(waiters.noticed(|waiters| waiters.notify_waiters(scope))?);
            Ok(Written::builder()
                .outcome(deletion)
                .notices(notices)
                .build())
        })
    }

    fn wait_for_todo(
        &self,
        project: &ProjectRoot,
        agent: &AgentId,
        id: &TodoId,
        action: WaitAction,
    ) -> Result<TodoWait, ConfigError> {
        self.write(|conn| {
            let entries = EntryRows::of(conn, project)?;
            match action {
                WaitAction::Register => {
                    WaiterRows::new(conn, entries.project_id).register(agent, id, epoch_now())
                },
                WaitAction::Cancel => WaiterRows::new(conn, entries.project_id).withdraw(agent, id),
            }
        })
    }

    fn values(&self, project: &ProjectRoot) -> Result<Vec<KeyValue>, ConfigError> {
        self.read(|conn| {
            let entries = EntryRows::of(conn, project)?;
            conn.read_rows(
                &format!("{SELECT_KV} WHERE project_id = ?1 ORDER BY rowid"),
                params![entries.project_id],
                KeyValue::from_row,
            )
        })
    }

    fn value_page(
        &self,
        project: &ProjectRoot,
        after: Option<EntryPosition>,
        limit: usize,
    ) -> Result<EntryPage<KeyValue>, ConfigError> {
        self.read(|conn| {
            let entries = EntryRows::of(conn, project)?;
            entries.page(KV_PAGE, after, limit, |row| {
                Ok((EntryRows::position(row)?, KeyValue::from_row(row)?))
            })
        })
    }

    fn value_keys(&self, project: &ProjectRoot) -> Result<Vec<KvKey>, ConfigError> {
        self.read(|conn| {
            let entries = EntryRows::of(conn, project)?;
            entries.keys(
                "SELECT key FROM kv WHERE project_id = ?1 ORDER BY rowid",
                |key| KvKey::try_new(key).map_err(|error| Field("kv key").refused(&error)),
            )
        })
    }

    fn value(&self, project: &ProjectRoot, key: &KvKey) -> Result<Option<KeyValue>, ConfigError> {
        self.read(|conn| {
            let entries = EntryRows::of(conn, project)?;
            Ok(conn
                .read_rows(
                    &format!("{SELECT_KV} WHERE project_id = ?1 AND key = ?2"),
                    params![entries.project_id, key.as_ref()],
                    KeyValue::from_row,
                )?
                .pop())
        })
    }

    fn set_value(
        &self,
        project: &ProjectRoot,
        author: &Author,
        key: &KvKey,
        value: &KvValue,
    ) -> Result<(), ConfigError> {
        self.write(|conn| {
            let entries = EntryRows::of(conn, project)?;
            let entry = KeyValue::builder()
                .key(key.clone())
                .value(value.to_string())
                .author(author.clone())
                .updated_at(epoch_now())
                .build();
            entries.put_value(&entry)
        })
    }

    fn delete_value(&self, project: &ProjectRoot, key: &KvKey) -> Result<bool, ConfigError> {
        self.write(|conn| {
            let entries = EntryRows::of(conn, project)?;
            entries.delete_one(
                "DELETE FROM kv WHERE project_id = ?1 AND key = ?2",
                key.as_ref(),
            )
        })
    }

    fn acquire_lock(
        &self,
        project: &ProjectRoot,
        me: &LockHolder,
        name: &LockName,
        ttl: LockTtl,
        note: Option<&LockNote>,
    ) -> Result<LockAttempt, ConfigError> {
        self.write(|conn| {
            let entries = EntryRows::of(conn, project)?;
            LockRows::new(conn, entries.project_id).acquire(me, name, ttl, note, epoch_now())
        })
    }

    fn release_lock(
        &self,
        project: &ProjectRoot,
        me: &LockHolder,
        name: &LockName,
    ) -> Result<LockRelease, ConfigError> {
        self.write(|conn| {
            let entries = EntryRows::of(conn, project)?;
            LockRows::new(conn, entries.project_id).release(me, name, epoch_now())
        })
    }

    fn break_lock(
        &self,
        project: &ProjectRoot,
        name: &LockName,
    ) -> Result<Option<Lock>, ConfigError> {
        self.write(|conn| {
            let entries = EntryRows::of(conn, project)?;
            LockRows::new(conn, entries.project_id).break_lock(name)
        })
    }

    fn release_locks_of(&self, session: &SessionId) -> Result<usize, ConfigError> {
        self.write(|conn| LockRows::release_all_of(conn, session, epoch_now()))
    }

    fn locks(&self, project: &ProjectRoot) -> Result<Vec<Lock>, ConfigError> {
        self.read(|conn| {
            let entries = EntryRows::of(conn, project)?;
            LockRows::new(conn, entries.project_id).live(epoch_now())
        })
    }

    fn import(
        &self,
        project: &ProjectRoot,
        me: &Author,
        imported: &ImportedEntries,
    ) -> Result<Written<()>, ConfigError> {
        self.write(|conn| {
            let entries = EntryRows::of(conn, project)?;
            for note in imported.scratchpads() {
                entries.put_scratchpad(note)?;
            }
            for todo in imported.todos() {
                entries.put_todo(todo)?;
            }
            for entry in imported.values() {
                entries.put_value(entry)?;
            }
            let waiters = WaiterRows::new(conn, entries.project_id);
            let scope = NoticeScope {
                by: me,
                now: epoch_now(),
            };
            let notices = waiters.noticed(|waiters| waiters.notify_waiters(scope))?;
            Ok(Written::builder().outcome(()).notices(notices).build())
        })
    }
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, slice, thread, time::Duration};

    use muster_domain::coordination::{LOCKS_PER_SESSION_MAX, TODO_TITLE_MAX_CHARS, claimable};

    use super::*;
    use crate::{
        coordination::todo_fixtures::{add, author, deps, imported, project, status},
        test_support::{database, fresh_store},
    };

    /// The todo `id` under `root`, read back through the listing.
    fn stored_todo(store: &SqliteStore, root: &ProjectRoot, id: &TodoId) -> Option<Todo> {
        store
            .todos(root)
            .unwrap()
            .into_iter()
            .find(|todo| todo.id() == id)
    }

    /// A scratchpad key named `name`.
    fn key(name: &str) -> ScratchpadKey {
        ScratchpadKey::try_new(name).unwrap()
    }

    /// Writing a scratchpad twice replaces it and stamps the writer.
    #[test]
    fn writes_and_replaces_a_scratchpad() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");

        store
            .set_scratchpad(
                &root,
                &author(),
                &key("plan"),
                &NoteBody::try_new("first").unwrap(),
            )
            .unwrap();
        store
            .set_scratchpad(
                &root,
                &author(),
                &key("plan"),
                &NoteBody::try_new("second").unwrap(),
            )
            .unwrap();

        let all = store.scratchpads(&root).unwrap();
        assert_eq!(all.len(), 1, "the same key is replaced, not duplicated");
        assert_eq!(all[0].body(), "second");
        assert_eq!(all[0].author(), &author());
    }

    /// Entries are keyed by project, so one key holds a value per project.
    #[test]
    fn coordination_is_keyed_by_project() {
        let (store, scratch) = fresh_store();
        let one = project(&store, &scratch, "one");
        let two = project(&store, &scratch, "two");

        store
            .set_scratchpad(
                &one,
                &Author::human(),
                &key("plan"),
                &NoteBody::try_new("one").unwrap(),
            )
            .unwrap();
        store
            .set_scratchpad(
                &two,
                &Author::human(),
                &key("plan"),
                &NoteBody::try_new("two").unwrap(),
            )
            .unwrap();

        assert_eq!(store.scratchpads(&one).unwrap().len(), 1);
        assert_eq!(
            store
                .scratchpad(&two, &key("plan"))
                .unwrap()
                .unwrap()
                .body(),
            "two"
        );
        assert!(store.delete_scratchpad(&one, &key("plan")).unwrap());
        assert!(!store.delete_scratchpad(&one, &key("plan")).unwrap());
        assert!(store.scratchpad(&two, &key("plan")).unwrap().is_some());
    }

    /// Every operation on a folder that is not a project names it.
    #[test]
    fn an_unregistered_project_is_refused() {
        let (store, _scratch) = fresh_store();
        let ghost = ProjectRoot::try_new(PathBuf::from("/nowhere/at/all")).unwrap();

        let refused = |result: Result<(), ConfigError>| matches!(result, Err(ConfigError::UnknownProject { root }) if &root == ghost.as_ref());
        assert!(refused(store.scratchpads(&ghost).map(|_| ())));
        assert!(refused(store.set_scratchpad(
            &ghost,
            &author(),
            &key("k"),
            &NoteBody::try_new("v").unwrap()
        )));
        assert!(refused(store.todos(&ghost).map(|_| ())));
        assert!(refused(
            store
                .add_todo(
                    &ghost,
                    &author(),
                    &NewTodoTitle::try_new("t").unwrap(),
                    &deps(&[])
                )
                .map(|_| ())
        ));
        assert!(refused(store.set_value(
            &ghost,
            &author(),
            &KvKey::try_new("k").unwrap(),
            &KvValue::try_new("v").unwrap()
        )));
        assert!(refused(
            CoordinationStore::import(&store, &ghost, &author(), &imported(Vec::new()))
                .map(Written::into_outcome)
        ));
        assert!(refused(
            store
                .claim_todo(&ghost, &author(), None, TodoLease::DEFAULT)
                .map(|_| ())
        ));
        let lock = LockName::try_new("migrations").unwrap();
        assert!(refused(
            store
                .acquire_lock(
                    &ghost,
                    &LockHolder::fresh("tester"),
                    &lock,
                    LockTtl::DEFAULT,
                    None
                )
                .map(|_| ())
        ));
        assert!(refused(store.locks(&ghost).map(|_| ())));
    }

    /// A todo round-trips add, status update and delete.
    #[test]
    fn todos_round_trip_add_status_and_delete() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        let dep = TodoId::generate().unwrap();

        let created = store
            .add_todo(
                &root,
                &author(),
                &NewTodoTitle::try_new("wire the store").unwrap(),
                &deps(slice::from_ref(&dep)),
            )
            .unwrap();
        assert_eq!(*created.status(), TodoStatus::Pending);
        assert_eq!(
            stored_todo(&store, &root, created.id()).as_ref(),
            Some(&created)
        );

        let TodoUpdate::Updated(updated) = store
            .update_todo(
                &root,
                &Author::human(),
                created.id(),
                &status(TodoStatus::Done, false),
            )
            .unwrap()
            .outcome()
            .clone()
        else {
            panic!("an unclaimed todo updates");
        };
        let reread = stored_todo(&store, &root, created.id()).unwrap();
        assert_eq!(reread, updated, "the result is what was stored");
        assert_eq!(*reread.status(), TodoStatus::Done);
        assert_eq!(
            reread.author(),
            &Author::human(),
            "status stamps the writer"
        );
        assert_eq!(reread.deps(), &vec![dep]);

        for expected in [TodoDeletion::Deleted, TodoDeletion::Missing] {
            assert_eq!(
                *store
                    .delete_todo(&root, &author(), created.id(), HeldTodo::Keep)
                    .unwrap()
                    .outcome(),
                expected
            );
        }
        assert_eq!(
            store
                .update_todo(
                    &root,
                    &author(),
                    created.id(),
                    &status(TodoStatus::Done, false)
                )
                .unwrap()
                .outcome()
                .clone(),
            TodoUpdate::Missing
        );
    }

    /// The recent notes come newest written first, a later write moving a
    /// note up, and the open todos skip done ones in creation order; each
    /// read stops at its limit. A body is read as bytes, so a NUL in it hides
    /// nothing after it and a character the read cuts in two is left off,
    /// and a body that is not UTF-8 is refused while the rest still read.
    #[test]
    fn recent_notes_and_open_todos_stop_at_their_limit() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        for name in ["a", "b", "c"] {
            store
                .set_scratchpad(
                    &root,
                    &author(),
                    &key(name),
                    &NoteBody::try_new(name).unwrap(),
                )
                .unwrap();
        }
        let notes = |limit, chars| store.recent_notes(&root, limit, chars).unwrap();
        let keys = |limit| -> Vec<String> {
            notes(limit, 1)
                .into_iter()
                .map(|note| note.unwrap().key().to_string())
                .collect()
        };
        assert_eq!(keys(2), ["c", "b"]);
        let plan: Vec<String> = store
            .read(|conn| {
                conn.read_rows(
                    &format!("EXPLAIN QUERY PLAN {RECENT_NOTES}"),
                    named_params! { ":project": 1, ":limit": 1, ":bytes": 1 },
                    |row| row.get::<_, String>("detail").map_err(StoreError::sqlite),
                )
            })
            .unwrap();
        assert!(
            plan.iter().any(|step| step.contains("LIST SUBQUERY")),
            "the rows are picked before any body is cut: {plan:?}"
        );
        store
            .set_scratchpad(
                &root,
                &author(),
                &key("long"),
                &NoteBody::try_new("é".repeat(10)).unwrap(),
            )
            .unwrap();
        let long = notes(1, 3).remove(0).unwrap();
        assert_eq!(long.body_start().as_ref(), "ééé", "only the start is read");
        assert_eq!(long.body_bytes().into_inner(), 20, "the whole body's bytes");
        assert_eq!(long.unread_bytes(), 14);
        assert!(!long.is_whole());
        let nul = "hello\0secret tail";
        let rewrite = |body: &[u8]| {
            store
                .write(|conn| {
                    conn.execute(
                        "UPDATE scratchpads SET body = CAST(?1 AS TEXT) WHERE key = 'long'",
                        params![body],
                    )
                    .map_err(StoreError::sqlite)?;
                    Ok(())
                })
                .unwrap();
        };
        rewrite("aaaé".as_bytes());
        assert_eq!(
            notes(1, 1).remove(0).unwrap().body_start().as_ref(),
            "a",
            "the read's four bytes cut the last character in two, which is left off"
        );
        rewrite(b"");
        let empty = notes(1, 1).remove(0).unwrap();
        assert!(
            empty.body_start().as_ref().is_empty() && empty.is_whole(),
            "an empty body reads as one"
        );
        store
            .set_scratchpad(
                &root,
                &author(),
                &key("long"),
                &NoteBody::try_new(nul).unwrap(),
            )
            .unwrap();
        let whole = notes(1, 100).remove(0).unwrap();
        assert_eq!(whole.body_start().as_ref(), nul, "a NUL ends nothing");
        assert_eq!(whole.body_bytes().into_inner(), nul.len());
        assert!(whole.is_whole());
        rewrite(b"\xffspoiled");
        let read = notes(10, 3);
        assert!(
            matches!(read[0], Err(ConfigError::CorruptRow { .. })),
            "a body that is not UTF-8 is refused"
        );
        assert_eq!(
            read.iter().filter(|note| note.is_ok()).count(),
            3,
            "the bad row stands alone and the rest still read"
        );
        store.delete_scratchpad(&root, &key("long")).unwrap();
        store
            .write(|conn| {
                conn.execute(
                    "UPDATE scratchpads SET updated_at = ?1 WHERE key = 'a'",
                    params![epoch_now().bound() + 3600],
                )
                .map_err(StoreError::sqlite)?;
                Ok(())
            })
            .unwrap();
        assert_eq!(keys(10), ["a", "c", "b"]);

        let first = add(&store, &root, "first", &[]);
        let second = add(&store, &root, "second", &[]);
        let third = add(&store, &root, "third", &[]);
        store
            .update_todo(
                &root,
                &author(),
                second.id(),
                &status(TodoStatus::Done, false),
            )
            .unwrap();
        let open = |limit| -> Vec<TodoId> {
            store
                .open_todos(&root, limit)
                .unwrap()
                .into_iter()
                .map(|todo| todo.unwrap().id().clone())
                .collect()
        };
        assert_eq!(open(10), [first.id().clone(), third.id().clone()]);
        assert_eq!(open(1), [first.id().clone()]);
    }

    /// Runs the lease of todo `id` out, as if its holder went away an hour ago.
    fn lapse(store: &SqliteStore, id: &TodoId) {
        store
            .write(|conn| {
                conn.execute(
                    "UPDATE todos SET claimed_until = ?1 WHERE id = ?2",
                    params![epoch_now().bound() - 3600, id.as_ref()],
                )
                .map_err(StoreError::sqlite)
            })
            .unwrap();
    }

    /// A title stored past the write cap, as one written before the cap
    /// existed, still lists: the cap binds writes, never reads.
    #[test]
    fn a_stored_title_past_the_write_cap_still_lists() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        let todo = add(&store, &root, "short", &[]);
        let long = "x".repeat(TODO_TITLE_MAX_CHARS + 1);
        store
            .write(|conn| {
                conn.execute("UPDATE todos SET title = ?1 WHERE id = ?2", params![
                    long,
                    todo.id().as_ref()
                ])
                .map_err(StoreError::sqlite)
            })
            .unwrap();

        let listed = store.todos(&root).unwrap();

        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].title().as_ref(), long);
    }

    /// A stored author label is trimmed and `human` reads in any case; a
    /// blank one is a corrupt row, not an agent.
    #[test]
    fn a_stored_author_label_reads_trimmed_and_a_blank_one_is_corrupt() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        store
            .set_scratchpad(
                &root,
                &author(),
                &key("plan"),
                &NoteBody::try_new("b").unwrap(),
            )
            .unwrap();
        let relabel = |label: &str| {
            store
                .write(|conn| {
                    conn.execute("UPDATE scratchpads SET author = ?1", params![label])
                        .map_err(StoreError::sqlite)
                })
                .unwrap();
        };

        relabel(" HUMAN ");
        let read = store.scratchpad(&root, &key("plan")).unwrap().unwrap();
        assert_eq!(read.author(), &Author::Human);

        relabel("   ");
        let refused = store.scratchpad(&root, &key("plan")).unwrap_err();
        assert!(
            matches!(refused, ConfigError::CorruptRow { ref what, .. } if what == "author"),
            "{refused:?}"
        );
    }

    /// The todo `claim` took, or a panic naming what it came to.
    fn claimed(claim: Claim) -> Todo {
        match claim {
            Claim::Claimed(todo) => todo,
            other => panic!("expected a claim, got {other:?}"),
        }
    }

    /// Claiming by id takes a pending todo, renews for its owner, answers
    /// another agent with the holder, and lets anyone take a lapsed lease.
    #[test]
    fn claiming_by_id_respects_the_lease() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        let task = add(&store, &root, "task", &[]);
        let claude = Author::agent("claude");
        let codex = Author::agent("codex");
        let lease = TodoLease::DEFAULT;

        let held = claimed(
            store
                .claim_todo(&root, &claude, Some(task.id()), lease)
                .unwrap(),
        );
        assert_eq!(*held.status(), TodoStatus::InProgress);
        assert_eq!(held.claim().as_ref().unwrap().owner(), &claude);
        assert_eq!(held.author(), &claude);
        assert_eq!(stored_todo(&store, &root, task.id()).unwrap(), held);

        let Claim::HeldBy { owner, expires_in } = store
            .claim_todo(&root, &codex, Some(task.id()), lease)
            .unwrap()
        else {
            panic!("another agent's live lease holds");
        };
        assert_eq!(owner, claude);
        assert!(expires_in <= *lease.as_ref() && expires_in > Duration::ZERO);

        lapse(&store, task.id());
        let renewed = claimed(
            store
                .claim_todo(&root, &claude, Some(task.id()), lease)
                .unwrap(),
        );
        assert!(
            renewed.claim().as_ref().unwrap().is_live(epoch_now()),
            "renewal extends it"
        );

        lapse(&store, task.id());
        let taken = claimed(
            store
                .claim_todo(&root, &codex, Some(task.id()), lease)
                .unwrap(),
        );
        assert_eq!(taken.claim().as_ref().unwrap().owner(), &codex);
    }

    /// A done todo, an unowned in-progress one and an unknown id are not
    /// claimable by id.
    #[test]
    fn claiming_by_id_refuses_what_it_cannot_take() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        let done = add(&store, &root, "done", &[]);
        let busy = add(&store, &root, "busy", &[]);
        let me = Author::agent("claude");
        let lease = TodoLease::DEFAULT;
        store
            .update_todo(
                &root,
                &Author::human(),
                done.id(),
                &status(TodoStatus::Done, false),
            )
            .unwrap();
        store
            .update_todo(
                &root,
                &Author::human(),
                busy.id(),
                &status(TodoStatus::InProgress, false),
            )
            .unwrap();

        assert!(matches!(
            store.claim_todo(&root, &me, Some(done.id()), lease).unwrap(),
            Claim::Unavailable(found) if found.id() == done.id()
        ));
        assert!(
            matches!(
                store.claim_todo(&root, &me, Some(busy.id()), lease).unwrap(),
                Claim::HeldBy { owner, .. } if owner == Author::human()
            ),
            "setting in-progress claimed it for the human"
        );
        assert_eq!(
            store
                .claim_todo(&root, &me, Some(&TodoId::generate().unwrap()), lease)
                .unwrap(),
            Claim::Missing
        );
    }

    /// Without an id, the oldest todo whose dependencies are done is taken,
    /// lapsed leases included, and the choice agrees with the domain's.
    #[test]
    fn claiming_the_next_todo_follows_deps_and_age() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        let first = add(&store, &root, "first", &[]);
        let blocked = add(&store, &root, "blocked", slice::from_ref(first.id()));
        let orphan = add(&store, &root, "orphan", &[TodoId::generate().unwrap()]);
        let claude = Author::agent("claude");
        let codex = Author::agent("codex");
        let lease = TodoLease::DEFAULT;
        let next_by_domain = |store: &SqliteStore| {
            claimable(&store.todos(&root).unwrap(), epoch_now())
                .next()
                .map(|todo| todo.id().clone())
        };

        assert_eq!(next_by_domain(&store).as_ref(), Some(first.id()));
        let one = claimed(store.claim_todo(&root, &claude, None, lease).unwrap());
        assert_eq!(one.id(), first.id());

        assert_eq!(next_by_domain(&store).as_ref(), Some(orphan.id()));
        let two = claimed(store.claim_todo(&root, &codex, None, lease).unwrap());
        assert_eq!(
            two.id(),
            orphan.id(),
            "a vanished dependency does not block"
        );

        assert_eq!(next_by_domain(&store), None);
        assert_eq!(
            store.claim_todo(&root, &codex, None, lease).unwrap(),
            Claim::NothingClaimable,
            "the blocked one waits on an unfinished dependency"
        );

        lapse(&store, first.id());
        assert_eq!(next_by_domain(&store).as_ref(), Some(first.id()));
        let three = claimed(store.claim_todo(&root, &codex, None, lease).unwrap());
        assert_eq!(three.id(), first.id(), "a lapsed lease is claimable again");

        store
            .update_todo(&root, &codex, first.id(), &status(TodoStatus::Done, false))
            .unwrap();
        let four = claimed(store.claim_todo(&root, &claude, None, lease).unwrap());
        assert_eq!(four.id(), blocked.id());
    }

    /// Two stores on one file racing for the next todo never both win it.
    #[test]
    fn concurrent_claims_take_distinct_todos() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        add(&store, &root, "only", &[]);
        let racers: Vec<_> = (0..4)
            .map(|index| {
                let store = SqliteStore::open(&database(&scratch)).unwrap();
                let root = root.clone();
                thread::spawn(move || {
                    store
                        .claim_todo(
                            &root,
                            &Author::agent(&format!("agent-{index}")),
                            None,
                            TodoLease::DEFAULT,
                        )
                        .unwrap()
                })
            })
            .collect();

        let wins = racers
            .into_iter()
            .map(|racer| racer.join().unwrap())
            .filter(|claim| matches!(claim, Claim::Claimed(_)))
            .count();

        assert_eq!(wins, 1);
    }

    /// A held todo refuses another agent's change unless forced; finishing or
    /// releasing drops the claim, so the schema's claim invariant holds.
    #[test]
    fn updating_respects_the_lease_and_drops_the_claim() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        let task = add(&store, &root, "task", &[]);
        let claude = Author::agent("claude");
        store
            .claim_todo(&root, &claude, Some(task.id()), TodoLease::DEFAULT)
            .unwrap();

        assert!(matches!(
            store
                .update_todo(&root, &Author::human(), task.id(), &status(TodoStatus::Done, false))
                .unwrap().outcome().clone(),
            TodoUpdate::HeldBy { owner, .. } if owner == claude
        ));
        let TodoUpdate::Updated(released) = store
            .update_todo(
                &root,
                &claude,
                task.id(),
                &status(TodoStatus::Pending, false),
            )
            .unwrap()
            .outcome()
            .clone()
        else {
            panic!("the owner releases");
        };
        assert_eq!(released.claim(), &None);

        store
            .claim_todo(&root, &claude, Some(task.id()), TodoLease::DEFAULT)
            .unwrap();
        let TodoUpdate::Updated(forced) = store
            .update_todo(
                &root,
                &Author::human(),
                task.id(),
                &status(TodoStatus::Done, true),
            )
            .unwrap()
            .outcome()
            .clone()
        else {
            panic!("force overrides the lease");
        };
        assert_eq!(*forced.status(), TodoStatus::Done);
        assert_eq!(
            stored_todo(&store, &root, task.id()).unwrap().claim(),
            &None
        );
    }

    /// Taking a lock is exclusive until released or expired; the holder
    /// renews it; another caller hears who holds it and why.
    #[test]
    fn a_lock_is_exclusive_until_released_or_expired() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        let name = LockName::try_new("migrations").unwrap();
        let note = LockNote::try_new("running 0042").unwrap();
        let claude = LockHolder::fresh("claude");
        let codex = LockHolder::fresh("codex");
        let ttl = LockTtl::DEFAULT;

        assert_eq!(
            store
                .acquire_lock(&root, &claude, &name, ttl, Some(&note))
                .unwrap(),
            LockAttempt::Acquired {
                expires_in: *ttl.as_ref()
            }
        );
        let LockAttempt::HeldBy {
            owner,
            note: held_note,
            expires_in,
        } = store.acquire_lock(&root, &codex, &name, ttl, None).unwrap()
        else {
            panic!("the lock is held");
        };
        assert_eq!((owner, held_note), (claude.author().clone(), Some(note)));
        assert!(expires_in <= *ttl.as_ref());
        assert!(matches!(
            store
                .acquire_lock(&root, &claude, &name, ttl, None)
                .unwrap(),
            LockAttempt::Acquired { .. }
        ));
        assert_eq!(
            store.locks(&root).unwrap()[0].note(),
            &None,
            "renewal replaces the note"
        );

        assert_eq!(
            store.release_lock(&root, &codex, &name).unwrap(),
            LockRelease::HeldBy {
                owner: claude.author().clone()
            }
        );
        assert_eq!(
            store.release_lock(&root, &claude, &name).unwrap(),
            LockRelease::Released
        );
        assert_eq!(
            store.release_lock(&root, &claude, &name).unwrap(),
            LockRelease::NotHeld
        );

        store
            .acquire_lock(&root, &claude, &name, ttl, None)
            .unwrap();
        expire_locks(&store);
        assert!(
            store.locks(&root).unwrap().is_empty(),
            "an expired lock is not listed"
        );
        assert_eq!(
            store.release_lock(&root, &codex, &name).unwrap(),
            LockRelease::NotHeld
        );
        assert!(matches!(
            store.acquire_lock(&root, &codex, &name, ttl, None).unwrap(),
            LockAttempt::Acquired { .. }
        ));
        assert_eq!(store.locks(&root).unwrap()[0].owner(), codex.author());
    }

    /// Two connections under one label are two holders: neither renews,
    /// releases nor, on disconnect, drops the other's lock.
    #[test]
    fn a_lock_belongs_to_its_session_not_its_label() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        let name = LockName::try_new("migrations").unwrap();
        let first = LockHolder::fresh("claude");
        let second = LockHolder::fresh("claude");
        let ended = LockHolder::fresh("claude");
        let ttl = LockTtl::DEFAULT;

        store.acquire_lock(&root, &first, &name, ttl, None).unwrap();
        assert!(matches!(
            store
                .acquire_lock(&root, &second, &name, ttl, None)
                .unwrap(),
            LockAttempt::HeldBy { .. }
        ));
        assert!(matches!(
            store.release_lock(&root, &second, &name).unwrap(),
            LockRelease::HeldBy { .. }
        ));
        assert_eq!(store.release_locks_of(ended.session()).unwrap(), 0);
        assert_eq!(store.locks(&root).unwrap().len(), 1);

        assert_eq!(store.release_locks_of(first.session()).unwrap(), 1);
        assert!(matches!(
            store
                .acquire_lock(&root, &second, &name, ttl, None)
                .unwrap(),
            LockAttempt::Acquired { .. }
        ));
        assert_eq!(store.release_locks_of(first.session()).unwrap(), 0);
        assert_eq!(store.locks(&root).unwrap().len(), 1);
    }

    /// One connection holds at most the maximum live locks across projects:
    /// one more is refused naming the limit, while renewing a held lock,
    /// another connection's lock and one taken after a release all land.
    #[test]
    fn a_connection_holds_at_most_the_maximum_locks() {
        let (store, scratch) = fresh_store();
        let shop = project(&store, &scratch, "shop");
        let blog = project(&store, &scratch, "blog");
        let me = LockHolder::fresh("claude");
        let ttl = LockTtl::DEFAULT;
        let lock = |index: usize| LockName::try_new(format!("l{index}")).unwrap();
        for index in 0..LOCKS_PER_SESSION_MAX {
            let root = if index % 2 == 0 { &shop } else { &blog };
            store
                .acquire_lock(root, &me, &lock(index), ttl, None)
                .unwrap();
        }

        let refused = store
            .acquire_lock(&shop, &me, &lock(LOCKS_PER_SESSION_MAX), ttl, None)
            .unwrap_err();

        assert!(matches!(refused, ConfigError::TooManyLocks), "{refused}");
        assert!(
            refused
                .to_string()
                .contains(&LOCKS_PER_SESSION_MAX.to_string())
        );
        assert!(matches!(
            store.acquire_lock(&shop, &me, &lock(0), ttl, None).unwrap(),
            LockAttempt::Acquired { .. }
        ));
        let other = LockHolder::fresh("claude");
        assert!(matches!(
            store
                .acquire_lock(&shop, &other, &lock(LOCKS_PER_SESSION_MAX), ttl, None)
                .unwrap(),
            LockAttempt::Acquired { .. }
        ));
        store.release_lock(&shop, &me, &lock(0)).unwrap();
        assert!(matches!(
            store
                .acquire_lock(&blog, &me, &lock(LOCKS_PER_SESSION_MAX + 1), ttl, None)
                .unwrap(),
            LockAttempt::Acquired { .. }
        ));
    }

    /// A connection at the cap asking for a lock another agent holds learns
    /// who holds it, as anyone would, rather than that it holds too many.
    #[test]
    fn a_lock_held_by_another_is_answered_before_the_cap() {
        let (store, scratch) = fresh_store();
        let shop = project(&store, &scratch, "shop");
        let me = LockHolder::fresh("claude");
        let codex = LockHolder::fresh("codex");
        let ttl = LockTtl::DEFAULT;
        let lock = |index: usize| LockName::try_new(format!("l{index}")).unwrap();
        for index in 0..LOCKS_PER_SESSION_MAX {
            store
                .acquire_lock(&shop, &me, &lock(index), ttl, None)
                .unwrap();
        }
        let taken = LockName::try_new("deploy").unwrap();
        store
            .acquire_lock(&shop, &codex, &taken, ttl, None)
            .unwrap();

        let answered = store.acquire_lock(&shop, &me, &taken, ttl, None).unwrap();

        assert!(
            matches!(&answered, LockAttempt::HeldBy { owner, .. } if owner == codex.author()),
            "{answered:?}"
        );
    }

    /// Runs every lock out, as if their holders went away an hour ago.
    fn expire_locks(store: &SqliteStore) {
        store
            .write(|conn| {
                conn.execute("UPDATE locks SET expires_at = ?1", params![
                    epoch_now().bound() - 3600
                ])
                .map_err(StoreError::sqlite)
            })
            .unwrap();
    }

    /// Locks are per project; an exiting agent releases its own everywhere;
    /// the human breaks anyone's.
    #[test]
    fn locks_are_per_project_and_released_by_owner() {
        let (store, scratch) = fresh_store();
        let one = project(&store, &scratch, "one");
        let two = project(&store, &scratch, "two");
        let name = LockName::try_new("db-reset").unwrap();
        let other = LockName::try_new("deploy").unwrap();
        let claude = LockHolder::fresh("claude");
        let codex = LockHolder::fresh("codex");
        let ttl = LockTtl::DEFAULT;

        store.acquire_lock(&one, &claude, &name, ttl, None).unwrap();
        assert!(matches!(
            store.acquire_lock(&two, &codex, &name, ttl, None).unwrap(),
            LockAttempt::Acquired { .. }
        ));
        store
            .acquire_lock(&two, &claude, &other, ttl, None)
            .unwrap();

        assert_eq!(store.release_locks_of(claude.session()).unwrap(), 2);
        assert!(store.locks(&one).unwrap().is_empty());
        let left: Vec<_> = store
            .locks(&two)
            .unwrap()
            .into_iter()
            .map(|lock| lock.owner().clone())
            .collect();
        assert_eq!(left, vec![codex.author().clone()]);

        let broken = store.break_lock(&two, &name).unwrap().unwrap();
        assert_eq!(broken.owner(), codex.author());
        assert_eq!(store.break_lock(&two, &name).unwrap(), None);
    }

    /// An acquire that commits after its session ended and released its
    /// locks, as one still running when its connection closed would, takes
    /// nothing; another session still acquires, and an ended session is
    /// forgotten once no lock could outlive it.
    #[test]
    fn an_ended_session_takes_no_lock() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        let name = LockName::try_new("migrations").unwrap();
        let gone = LockHolder::fresh("claude");
        let ttl = LockTtl::DEFAULT;

        store.release_locks_of(gone.session()).unwrap();

        assert_eq!(
            store.acquire_lock(&root, &gone, &name, ttl, None).unwrap(),
            LockAttempt::SessionEnded
        );
        assert!(store.locks(&root).unwrap().is_empty());
        assert!(matches!(
            store
                .acquire_lock(&root, &LockHolder::fresh("claude"), &name, ttl, None)
                .unwrap(),
            LockAttempt::Acquired { .. }
        ));

        let ended = |store: &SqliteStore| -> i64 {
            store
                .read(|conn| {
                    conn.query_row("SELECT count(*) FROM ended_sessions", [], |row| row.get(0))
                        .map_err(StoreError::sqlite)
                })
                .unwrap()
        };
        store
            .write(|conn| {
                conn.execute("UPDATE ended_sessions SET ended_at = 0", [])
                    .map_err(StoreError::sqlite)
            })
            .unwrap();
        store
            .release_locks_of(LockHolder::fresh("codex").session())
            .unwrap();
        assert_eq!(ended(&store), 1, "only the fresh end is kept");
    }

    #[test]
    fn key_values_round_trip() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        let k = KvKey::try_new("port").unwrap();

        store
            .set_value(&root, &author(), &k, &KvValue::try_new("3000").unwrap())
            .unwrap();
        store
            .set_value(&root, &author(), &k, &KvValue::try_new("4000").unwrap())
            .unwrap();

        assert_eq!(store.values(&root).unwrap().len(), 1);
        assert_eq!(store.value(&root, &k).unwrap().unwrap().value(), "4000");
        assert!(store.delete_value(&root, &k).unwrap());
        assert!(!store.delete_value(&root, &k).unwrap());
    }

    /// A snapshot restores verbatim: ids, authors and timestamps survive.
    #[test]
    fn import_restores_entries_verbatim() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        let note = Scratchpad::builder()
            .key(key("plan"))
            .body("# plan\n- step".to_string())
            .author(Author::human())
            .updated_at(EpochSeconds::new(99))
            .build();
        let todo = Todo::builder()
            .id(TodoId::generate().unwrap())
            .title(TodoTitle::try_new("ship").unwrap())
            .status(TodoStatus::Done)
            .deps(vec![TodoId::generate().unwrap()])
            .claim(None)
            .author(Author::agent("claude"))
            .updated_at(EpochSeconds::new(1234))
            .build();
        let held = Todo::builder()
            .id(TodoId::generate().unwrap())
            .title(TodoTitle::try_new("review").unwrap())
            .status(TodoStatus::InProgress)
            .deps(vec![])
            .claim(Some(
                TodoClaim::builder()
                    .owner(Author::agent("codex"))
                    .claimed_until(EpochSeconds::new(5678))
                    .build(),
            ))
            .author(Author::agent("codex"))
            .updated_at(EpochSeconds::new(1200))
            .build();
        let entry = KeyValue::builder()
            .key(KvKey::try_new("port").unwrap())
            .value("3000".to_string())
            .author(Author::agent("codex"))
            .updated_at(EpochSeconds::new(7))
            .build();

        let restored = ImportedEntries::builder()
            .scratchpads(vec![note.clone()])
            .todos(vec![todo.clone(), held.clone()])
            .values(vec![entry.clone()])
            .build();
        CoordinationStore::import(&store, &root, &author(), &restored).unwrap();

        assert_eq!(store.scratchpads(&root).unwrap(), vec![note]);
        assert_eq!(store.todos(&root).unwrap(), vec![todo, held]);
        assert_eq!(store.values(&root).unwrap(), vec![entry]);
    }

    /// Re-importing a snapshot into the same project keeps every todo where
    /// it stood, so a todo added after the export stays last and
    /// `todo_claim` without an id still takes the oldest.
    #[test]
    fn a_re_import_keeps_todo_order() {
        let (store, scratch) = fresh_store();
        let root = project(&store, &scratch, "shop");
        add(&store, &root, "y", &[]);
        add(&store, &root, "z", &[]);
        let exported = store.todos(&root).unwrap();
        add(&store, &root, "w", &[]);

        CoordinationStore::import(&store, &root, &author(), &imported(exported)).unwrap();

        let titles: Vec<String> = store
            .todos(&root)
            .unwrap()
            .iter()
            .map(|todo| todo.title().to_string())
            .collect();
        assert_eq!(titles, ["y", "z", "w"]);
    }

    /// A second connection to the file sees committed writes, as the CLI,
    /// MCP server and service rely on.
    #[test]
    fn a_second_connection_sees_committed_writes() {
        let (writer, scratch) = fresh_store();
        let root = project(&writer, &scratch, "shop");
        writer
            .set_scratchpad(
                &root,
                &Author::agent("claude"),
                &key("progress"),
                &NoteBody::try_new("started").unwrap(),
            )
            .unwrap();

        let reader = SqliteStore::open(&database(&scratch)).unwrap();

        let notes = reader.scratchpads(&root).unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].author(), &Author::agent("claude"));
    }
}
