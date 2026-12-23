use std::str::FromStr;

use muster_domain::{
    config::ConfigError,
    coordination::{AgentId, NoticeReason, Reach, ReachKind, WakeAttempt, WakeRecord},
};
use muster_os::clock::epoch_now;
use rusqlite::{Row, named_params};

use crate::{
    sql::{BindInteger, Field, FromRow, ReadRows},
    sqlite_store::SqliteStore,
    store_error::StoreError,
};

/// The most wakes kept; older ones go as a new one is written.
const WAKES_KEPT_MAX: i64 = 500;
/// Stores one wake.
const INSERT_WAKE: &str = "\
    INSERT INTO wake_log (at, recipient, outcome, reason, attempt) \
    VALUES (:at, :recipient, :outcome, :reason, :attempt)";
/// Drops every wake but the newest [`WAKES_KEPT_MAX`].
const PRUNE_WAKES: &str = "\
    DELETE FROM wake_log WHERE id <= (SELECT coalesce(max(id), 0) FROM wake_log) - :kept";
/// The newest wakes first.
const RECENT_WAKES: &str = "\
    SELECT at, recipient, outcome, reason, attempt FROM wake_log ORDER BY id DESC LIMIT :limit";
/// Names a wake's outcome in a corrupt-row error.
const WAKE_OUTCOME: &str = "wake outcome";
/// Names a wake's reason in a corrupt-row error.
const WAKE_REASON: &str = "wake reason";
/// Names a wake's attempt in a corrupt-row error.
const WAKE_ATTEMPT: &str = "wake attempt";
/// Names a wake's recipient in a corrupt-row error.
const WAKE_RECIPIENT: &str = "wake recipient";
/// Names a wake's time in a corrupt-row error.
const WAKE_TIME: &str = "wake time";
/// Why a recipient does not read.
const NOT_AN_AGENT_ID: &str = "it does not read as an agent id";
/// Why an outcome and reason do not make a reach.
const NO_REASON: &str = "a notice has no reason";

impl SqliteStore {
    /// Stores that a wake of `recipient` got as far as `reach` on `attempt`,
    /// pruning the oldest past the cap.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be written.
    pub(super) fn insert_wake(
        &self,
        recipient: &AgentId,
        reach: Reach,
        attempt: WakeAttempt,
    ) -> Result<(), ConfigError> {
        self.write(|conn| {
            conn.execute(INSERT_WAKE, named_params! {
                ":at": epoch_now().bound(),
                ":recipient": recipient.as_ref(),
                ":outcome": reach.kind().to_string(),
                ":reason": reach.reason().map(|reason| reason.to_string()),
                ":attempt": attempt.to_string(),
            })
            .map_err(StoreError::sqlite)?;
            conn.execute(PRUNE_WAKES, named_params! { ":kept": WAKES_KEPT_MAX })
                .map_err(StoreError::sqlite)?;
            Ok(())
        })
    }

    /// At most `limit` wakes, newest first.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read or parsed.
    pub(super) fn select_wakes(&self, limit: usize) -> Result<Vec<WakeRecord>, ConfigError> {
        self.read(|conn| {
            conn.read_rows(
                RECENT_WAKES,
                named_params! { ":limit": limit.bound() },
                WakeRecord::from_row,
            )
        })
    }
}

impl FromRow for WakeRecord {
    /// Reads a [`RECENT_WAKES`] row.
    fn from_row(row: &Row) -> Result<Self, ConfigError> {
        let outcome: String = row.get("outcome").map_err(StoreError::sqlite)?;
        let reason: Option<String> = row.get("reason").map_err(StoreError::sqlite)?;
        let attempt: String = row.get("attempt").map_err(StoreError::sqlite)?;
        let recipient: String = row.get("recipient").map_err(StoreError::sqlite)?;
        let kind =
            ReachKind::from_str(&outcome).map_err(|error| Field(WAKE_OUTCOME).corrupt(error))?;
        let reason = reason
            .map(|reason| NoticeReason::from_str(&reason))
            .transpose()
            .map_err(|error| Field(WAKE_REASON).corrupt(error))?;
        Ok(WakeRecord::builder()
            .at(Field(WAKE_TIME).epoch(row.get("at").map_err(StoreError::sqlite)?)?)
            .recipient(
                AgentId::exactly(&recipient)
                    .ok_or_else(|| Field(WAKE_RECIPIENT).corrupt(NOT_AN_AGENT_ID))?,
            )
            .reach(
                Reach::from_parts(kind, reason)
                    .ok_or_else(|| Field(WAKE_REASON).corrupt(NO_REASON))?,
            )
            .attempt(
                WakeAttempt::from_str(&attempt)
                    .map_err(|error| Field(WAKE_ATTEMPT).corrupt(error))?,
            )
            .build())
    }
}

#[cfg(test)]
mod tests {
    use muster_domain::port::Mailbox;

    use super::*;
    use crate::test_support::fresh_store;

    /// A wake is read back with its reach and reason, newest first, and a
    /// notice keeps why the user was told.
    #[test]
    fn wakes_read_back_newest_first_with_their_reason() {
        let (store, _scratch) = fresh_store();
        let agent = AgentId::exactly("claude-1").unwrap();

        store
            .record_wake(&agent, Reach::Prompted, WakeAttempt::Send)
            .unwrap();
        store
            .record_wake(
                &agent,
                Reach::NotifiedUser(NoticeReason::Focused),
                WakeAttempt::Retry,
            )
            .unwrap();

        let wakes = store.recent_wakes(10).unwrap();
        assert_eq!(wakes.len(), 2);
        assert_eq!(wakes[0].reach(), Reach::NotifiedUser(NoticeReason::Focused));
        assert_eq!(wakes[0].attempt(), WakeAttempt::Retry);
        assert_eq!(wakes[1].reach(), Reach::Prompted);
        assert_eq!(store.recent_wakes(1).unwrap().len(), 1);
    }

    /// Only the newest wakes are kept.
    #[test]
    fn the_log_keeps_only_the_newest_wakes() {
        let (store, _scratch) = fresh_store();
        let agent = AgentId::exactly("claude-1").unwrap();

        for _ in 0..(WAKES_KEPT_MAX + 5) {
            store
                .record_wake(&agent, Reach::MidTurn, WakeAttempt::Send)
                .unwrap();
        }

        assert_eq!(
            store.recent_wakes(usize::MAX).unwrap().len(),
            usize::try_from(WAKES_KEPT_MAX).unwrap()
        );
    }
}
