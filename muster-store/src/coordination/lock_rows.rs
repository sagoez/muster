use muster_domain::{
    config::ConfigError,
    coordination::{
        LOCK_TTL_MAX, LOCKS_PER_SESSION_MAX, Lock, LockAttempt, LockHolder, LockName, LockNote,
        LockRelease, LockTtl, SessionId,
    },
    value::EpochSeconds,
};
use rusqlite::{Connection, OptionalExtension, Row, named_params, params};

use crate::{
    sql::{AUTHOR, BindInteger, Field, FromRow, ReadRows},
    store_error::StoreError,
};

/// The columns [`Lock`] reads, in order.
const LOCK_COLUMNS: &str = "name, owner, note, expires_at";

/// Takes the lock for `me` when it is free, expired or already `me`'s through
/// the same session, in one upsert whose `RETURNING` yields no row when
/// someone else holds it.
const ACQUIRE: &str = "\
INSERT INTO locks (project_id, name, owner, session, note, expires_at) \
VALUES (:project, :name, :me, :session, :note, :until) \
ON CONFLICT (project_id, name) DO UPDATE SET \
    owner = excluded.owner, session = excluded.session, note = excluded.note, \
    expires_at = excluded.expires_at \
WHERE locks.expires_at < :now \
    OR (locks.owner = excluded.owner AND locks.session = excluded.session) \
RETURNING expires_at";

impl FromRow for Lock {
    /// Reads a lock row selected as [`LOCK_COLUMNS`].
    fn from_row(row: &Row) -> Result<Self, ConfigError> {
        let name: String = row.get("name").map_err(StoreError::sqlite)?;
        let owner: String = row.get("owner").map_err(StoreError::sqlite)?;
        let note: Option<String> = row.get("note").map_err(StoreError::sqlite)?;
        let expires_at: i64 = row.get("expires_at").map_err(StoreError::sqlite)?;
        Ok(Lock::builder()
            .name(LockName::try_new(name).map_err(|error| Field("lock name").refused(&error))?)
            .owner(Field(AUTHOR).author(&owner)?)
            .note(
                note.map(LockNote::try_new)
                    .transpose()
                    .map_err(|error| Field("lock note").refused(&error))?,
            )
            .expires_at(Field("lock expiry").epoch(expires_at)?)
            .build())
    }
}

/// One project's locks, reached inside one transaction.
#[derive(Clone, Copy)]
pub(super) struct LockRows<'a> {
    /// The transaction every statement runs in.
    conn: &'a Connection,
    /// The row id of the project.
    project_id: i64,
}

impl<'a> LockRows<'a> {
    /// The rows reached through `conn` of the project `project_id`.
    pub(super) fn new(conn: &'a Connection, project_id: i64) -> Self {
        Self { conn, project_id }
    }

    /// The lock `name` of the project, live or expired.
    fn find(&self, name: &LockName) -> Result<Option<Lock>, ConfigError> {
        Ok(self
            .conn
            .read_rows(
                &format!("SELECT {LOCK_COLUMNS} FROM locks WHERE project_id = ?1 AND name = ?2"),
                params![self.project_id, name.as_ref()],
                Lock::from_row,
            )?
            .pop())
    }

    /// The lock `name` of the project while someone other than `me`'s
    /// session holds it live at `now`: exactly the lock [`ACQUIRE`] would not
    /// take.
    fn held_by_another(
        &self,
        me: &LockHolder,
        name: &LockName,
        now: EpochSeconds,
    ) -> Result<Option<Lock>, ConfigError> {
        Ok(self
            .conn
            .read_rows(
                &format!(
                    "SELECT {LOCK_COLUMNS} FROM locks WHERE project_id = :project AND name = :name \
                 AND expires_at >= :now AND NOT (owner = :me AND session = :session)"
                ),
                named_params! {
                    ":project": self.project_id,
                    ":name": name.as_ref(),
                    ":now": now.bound(),
                    ":me": me.author().label(),
                    ":session": me.session().as_ref(),
                },
                Lock::from_row,
            )?
            .pop())
    }

    /// How many live locks `me`'s session holds at `now` in any project, the
    /// lock `name` of the project aside, so renewing it never counts.
    fn other_live_locks(
        &self,
        me: &LockHolder,
        name: &LockName,
        now: EpochSeconds,
    ) -> Result<usize, ConfigError> {
        let count: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM locks WHERE session = :session AND expires_at >= :now \
                 AND NOT (project_id = :project AND name = :name)",
                named_params! {
                    ":session": me.session().as_ref(),
                    ":now": now.bound(),
                    ":project": self.project_id,
                    ":name": name.as_ref(),
                },
                |row| row.get(0),
            )
            .map_err(StoreError::sqlite)?;
        usize::try_from(count).map_err(|error| Field("lock count").refused(&error))
    }

    /// Takes the lock `name` of the project for `me` for `ttl` at `now`,
    /// unless `me`'s session already ended: an acquire still running when its
    /// connection closed can then never commit a lock nobody releases. A lock
    /// someone else holds is answered with its holder before the session's cap
    /// is checked, so a caller at the cap still learns who holds it.
    ///
    /// # Errors
    /// Returns [`ConfigError::TooManyLocks`] when the lock is free to take but
    /// the session already holds [`LOCKS_PER_SESSION_MAX`] other live locks,
    /// and a [`ConfigError`] when SQLite fails or a stored row is invalid.
    pub(super) fn acquire(
        &self,
        me: &LockHolder,
        name: &LockName,
        ttl: LockTtl,
        note: Option<&LockNote>,
        now: EpochSeconds,
    ) -> Result<LockAttempt, ConfigError> {
        if Self::has_ended(self.conn, me.session())? {
            return Ok(LockAttempt::SessionEnded);
        }
        if let Some(holder) = self.held_by_another(me, name, now)? {
            return Ok(Self::held_by(&holder, now));
        }
        if self.other_live_locks(me, name, now)? >= LOCKS_PER_SESSION_MAX {
            return Err(ConfigError::TooManyLocks);
        }
        let until = now.after(*ttl.as_ref());
        let taken: Option<i64> = self
            .conn
            .query_row(
                ACQUIRE,
                named_params! {
                    ":project": self.project_id,
                    ":name": name.as_ref(),
                    ":me": me.author().label(),
                    ":session": me.session().as_ref(),
                    ":note": note.map(AsRef::<str>::as_ref),
                    ":until": until.bound(),
                    ":now": now.bound(),
                },
                |row| row.get(0),
            )
            .optional()
            .map_err(StoreError::sqlite)?;
        if taken.is_some() {
            return Ok(LockAttempt::Acquired {
                expires_in: *ttl.as_ref(),
            });
        }
        let holder = self
            .find(name)?
            .ok_or_else(|| StoreError::LockVanished(name.to_string()))?;
        Ok(Self::held_by(&holder, now))
    }

    /// Releases the lock `name` of the project when `me` holds it
    /// through the same session.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] when SQLite fails or a stored row is invalid.
    pub(super) fn release(
        &self,
        me: &LockHolder,
        name: &LockName,
        now: EpochSeconds,
    ) -> Result<LockRelease, ConfigError> {
        let removed = self
            .conn
            .execute(
                "DELETE FROM locks WHERE project_id = ?1 AND name = ?2 AND owner = ?3 \
                 AND session = ?4",
                params![
                    self.project_id,
                    name.as_ref(),
                    me.author().label(),
                    me.session().as_ref()
                ],
            )
            .map_err(StoreError::sqlite)?;
        if removed > 0 {
            return Ok(LockRelease::Released);
        }
        Ok(match self.find(name)? {
            Some(lock) if lock.is_live(now) => LockRelease::HeldBy {
                owner: lock.owner().clone(),
            },
            _ => LockRelease::NotHeld,
        })
    }

    /// Removes the lock `name` of the project whoever holds it.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] when SQLite fails or a stored row is invalid.
    pub(super) fn break_lock(&self, name: &LockName) -> Result<Option<Lock>, ConfigError> {
        Ok(self
            .conn
            .read_rows(
                &format!(
                    "DELETE FROM locks WHERE project_id = ?1 AND name = ?2 RETURNING {LOCK_COLUMNS}"
                ),
                params![self.project_id, name.as_ref()],
                Lock::from_row,
            )?
            .pop())
    }

    /// Every lock of the project live at `now`, by name.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] when SQLite fails or a stored row is invalid.
    pub(super) fn live(&self, now: EpochSeconds) -> Result<Vec<Lock>, ConfigError> {
        self.conn.read_rows(
            &format!(
                "SELECT {LOCK_COLUMNS} FROM locks WHERE project_id = ?1 AND expires_at >= ?2 \
                 ORDER BY name"
            ),
            params![self.project_id, now.bound()],
            Lock::from_row,
        )
    }

    /// The answer that `holder` holds the lock, at `now`.
    fn held_by(holder: &Lock, now: EpochSeconds) -> LockAttempt {
        LockAttempt::HeldBy {
            expires_in: holder.expires_in(now),
            owner: holder.owner().clone(),
            note: holder.note().clone(),
        }
    }

    /// Whether `session` already ended and had its locks released.
    fn has_ended(conn: &Connection, session: &SessionId) -> Result<bool, ConfigError> {
        conn.prepare_cached("SELECT 1 FROM ended_sessions WHERE session = ?1")
            .and_then(|mut statement| statement.exists(params![session.as_ref()]))
            .map_err(StoreError::sqlite)
    }

    /// Ends `session` at `now`: removes every lock taken through it in any
    /// project and records it as ended, so no acquire still in flight takes
    /// another; sessions ended longer ago than any lock lives are forgotten.
    /// Returns how many locks went.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] when SQLite fails.
    pub(super) fn release_all_of(
        conn: &Connection,
        session: &SessionId,
        now: EpochSeconds,
    ) -> Result<usize, ConfigError> {
        let kept = i64::try_from(LOCK_TTL_MAX.as_secs()).unwrap_or(i64::MAX);
        conn.execute("DELETE FROM ended_sessions WHERE ended_at < ?1", params![
            now.bound().saturating_sub(kept)
        ])
        .map_err(StoreError::sqlite)?;
        conn.execute(
            "INSERT OR REPLACE INTO ended_sessions (session, ended_at) VALUES (?1, ?2)",
            params![session.as_ref(), now.bound()],
        )
        .map_err(StoreError::sqlite)?;
        conn.execute("DELETE FROM locks WHERE session = ?1", params![
            session.as_ref()
        ])
        .map_err(StoreError::sqlite)
    }
}
