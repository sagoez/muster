use std::time::UNIX_EPOCH;

use muster_domain::{
    config::ConfigError,
    port::RunHistory,
    process::{EndedRun, UnreadyRun},
    pty::{ExitCause, ExitOutcome, SignalName},
    value::{Pid, ProcessName, ProjectRoot},
};
use rusqlite::{Connection, Row, params};

use crate::{
    sql::{Field, FromRow, ReadRows},
    sqlite_store::SqliteStore,
    state::project_rows::ProjectRows,
    store_error::StoreError,
};

/// The column naming the process a run belongs to.
const NAME: &str = "name";
/// The column holding an exit status.
const EXIT_STATUS: &str = "exit_status";
/// The column holding the signal that ended a run.
const EXIT_SIGNAL: &str = "exit_signal";
/// The column holding when a run ended, in Unix milliseconds.
const ENDED_AT_MS: &str = "ended_at_ms";
/// The column holding the child of a run that has not passed its readiness
/// check.
const CHILD_PID: &str = "child_pid";
/// What a run's end time is called in a refusal.
const ENDED_AT: &str = "run end time";

impl FromRow for EndedRun {
    /// Reads one `process_runs` row joined to its process's name.
    fn from_row(row: &Row) -> Result<Self, ConfigError> {
        let name: String = row.get(NAME).map_err(StoreError::sqlite)?;
        let status: Option<i64> = row.get(EXIT_STATUS).map_err(StoreError::sqlite)?;
        let signal: Option<String> = row.get(EXIT_SIGNAL).map_err(StoreError::sqlite)?;
        let ended_ms: i64 = row.get(ENDED_AT_MS).map_err(StoreError::sqlite)?;
        let outcome = match (status, signal) {
            (Some(0), None) => ExitOutcome::Succeeded,
            (Some(status), None) => ExitOutcome::Failed(ExitCause::Status(
                u32::try_from(status).map_err(|error| Field(EXIT_STATUS).refused(&error))?,
            )),
            (None, Some(signal)) => ExitOutcome::Failed(ExitCause::Signal(
                SignalName::try_new(signal).map_err(|error| Field(EXIT_SIGNAL).refused(&error))?,
            )),
            (None, None) => ExitOutcome::FAILED_UNKNOWN,
            (Some(_), Some(_)) => return Err(Field(EXIT_SIGNAL).corrupt("a status and a signal")),
        };
        Ok(EndedRun::builder()
            .process(ProcessName::try_new(name).map_err(|error| Field(NAME).refused(&error))?)
            .outcome(outcome)
            .at(UNIX_EPOCH + Field(ENDED_AT).duration(ended_ms)?)
            .build())
    }
}

impl FromRow for UnreadyRun {
    /// Reads one `unready_runs` row joined to its process's name.
    fn from_row(row: &Row) -> Result<Self, ConfigError> {
        let name: String = row.get(NAME).map_err(StoreError::sqlite)?;
        let pid: u32 = row.get(CHILD_PID).map_err(StoreError::sqlite)?;
        Ok(UnreadyRun::builder()
            .process(ProcessName::try_new(name).map_err(|error| Field(NAME).refused(&error))?)
            .child_pid(Pid::try_new(pid).map_err(|error| Field(CHILD_PID).corrupt(error))?)
            .build())
    }
}

impl SqliteStore {
    /// Forgets that the run of `process` of the project `project_id` had not
    /// passed its readiness check.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] when the write fails.
    fn forget_unready(
        conn: &Connection,
        project_id: i64,
        process: &ProcessName,
    ) -> Result<(), ConfigError> {
        conn.execute(
            "DELETE FROM unready_runs WHERE process_id IN \
             (SELECT id FROM processes WHERE project_id = ?1 AND name_key = ?2)",
            params![project_id, process.key()],
        )
        .map_err(StoreError::sqlite)?;
        Ok(())
    }

    /// The status and signal columns `outcome` is stored as.
    fn outcome_columns(outcome: &ExitOutcome) -> (Option<u32>, Option<&str>) {
        match outcome {
            ExitOutcome::Succeeded => (Some(0), None),
            ExitOutcome::Failed(ExitCause::Status(status)) => (Some(*status), None),
            ExitOutcome::Failed(ExitCause::Signal(signal)) => (None, Some(signal.as_ref())),
            ExitOutcome::Failed(ExitCause::Unknown) => (None, None),
        }
    }
}

impl RunHistory for SqliteStore {
    fn ended_runs(&self, root: &ProjectRoot) -> Result<Vec<EndedRun>, ConfigError> {
        self.read(|conn| {
            let Some((project_id, _)) = ProjectRows::new(conn).find(root)? else {
                return Ok(Vec::new());
            };
            let mut statement = conn
                .prepare(
                    "SELECT processes.name, exit_status, exit_signal, ended_at_ms \
                     FROM process_runs JOIN processes ON processes.id = process_runs.process_id \
                     WHERE processes.project_id = ?1 ORDER BY processes.id",
                )
                .map_err(StoreError::sqlite)?;
            let mut rows = statement
                .query(params![project_id])
                .map_err(StoreError::sqlite)?;
            let mut runs = Vec::new();
            while let Some(row) = rows.next().map_err(StoreError::sqlite)? {
                runs.push(EndedRun::from_row(row)?);
            }
            Ok(runs)
        })
    }

    fn record_end(&self, root: &ProjectRoot, run: &EndedRun) -> Result<(), ConfigError> {
        let (status, signal) = Self::outcome_columns(run.outcome());
        let ended_ms =
            Field(ENDED_AT).millis(run.at().duration_since(UNIX_EPOCH).unwrap_or_default())?;
        self.write(|conn| {
            let Some((project_id, _)) = ProjectRows::new(conn).find(root)? else {
                return Ok(());
            };
            conn.execute(
                "INSERT INTO process_runs (process_id, exit_status, exit_signal, ended_at_ms) \
                 SELECT id, ?3, ?4, ?5 FROM processes WHERE project_id = ?1 AND name_key = ?2 \
                 ON CONFLICT (process_id) DO UPDATE SET exit_status = excluded.exit_status, \
                 exit_signal = excluded.exit_signal, ended_at_ms = excluded.ended_at_ms",
                params![
                    project_id,
                    run.process().key(),
                    status
                        .map(|status| Field(EXIT_STATUS).integer(status))
                        .transpose()?,
                    signal,
                    ended_ms
                ],
            )
            .map_err(StoreError::sqlite)?;
            Self::forget_unready(conn, project_id, run.process())
        })
    }

    fn clear_end(&self, root: &ProjectRoot, process: &ProcessName) -> Result<(), ConfigError> {
        self.write(|conn| {
            let Some((project_id, _)) = ProjectRows::new(conn).find(root)? else {
                return Ok(());
            };
            conn.execute(
                "DELETE FROM process_runs WHERE process_id IN \
                 (SELECT id FROM processes WHERE project_id = ?1 AND name_key = ?2)",
                params![project_id, process.key()],
            )
            .map_err(StoreError::sqlite)?;
            Self::forget_unready(conn, project_id, process)
        })
    }

    fn unready_runs(&self, root: &ProjectRoot) -> Result<Vec<UnreadyRun>, ConfigError> {
        self.read(|conn| {
            let Some((project_id, _)) = ProjectRows::new(conn).find(root)? else {
                return Ok(Vec::new());
            };
            conn.read_rows(
                "SELECT processes.name, child_pid \
                 FROM unready_runs JOIN processes ON processes.id = unready_runs.process_id \
                 WHERE processes.project_id = ?1 ORDER BY processes.id",
                params![project_id],
                UnreadyRun::from_row,
            )
        })
    }

    fn record_unready(&self, root: &ProjectRoot, run: &UnreadyRun) -> Result<(), ConfigError> {
        self.write(|conn| {
            let Some((project_id, _)) = ProjectRows::new(conn).find(root)? else {
                return Ok(());
            };
            conn.execute(
                "INSERT INTO unready_runs (process_id, child_pid) \
                 SELECT id, ?3 FROM processes WHERE project_id = ?1 AND name_key = ?2 \
                 ON CONFLICT (process_id) DO UPDATE SET child_pid = excluded.child_pid",
                params![
                    project_id,
                    run.process().key(),
                    run.child_pid().into_inner()
                ],
            )
            .map_err(StoreError::sqlite)?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        time::{Duration, SystemTime},
    };

    use muster_domain::{coordination::Author, port::StackStore};

    use super::*;
    use crate::test_support::{fresh_store, spec};

    /// The process name `raw`.
    fn name(raw: &str) -> ProcessName {
        ProcessName::try_new(raw).unwrap()
    }

    /// The run of `process` that ended with `outcome`, at a fixed moment.
    fn ended(process: &str, outcome: ExitOutcome) -> EndedRun {
        EndedRun::builder()
            .process(name(process))
            .outcome(outcome)
            .at(UNIX_EPOCH + Duration::from_millis(1_700_000_000_123))
            .build()
    }

    /// Every exit shape reads back as it was recorded, a newer end replaces
    /// the older, and a cleared or removed process has none.
    #[test]
    fn an_ended_run_reads_back_until_cleared_or_removed() {
        let (store, scratch) = fresh_store();
        let dir = scratch.path().join("shop");
        fs::create_dir_all(&dir).unwrap();
        let root = ProjectRoot::try_new(dir).unwrap();
        let human = Author::human();
        for process in ["api", "web", "worker", "db"] {
            store
                .add_process(&root, &spec(process, "true"), &human)
                .unwrap();
        }
        let signal = SignalName::try_new("sigkill").unwrap();
        let runs = [
            ended("api", ExitOutcome::Failed(ExitCause::Status(3))),
            ended("web", ExitOutcome::Failed(ExitCause::Signal(signal))),
            ended("worker", ExitOutcome::Succeeded),
            ended("db", ExitOutcome::FAILED_UNKNOWN),
        ];
        store
            .record_end(&root, &ended("api", ExitOutcome::Succeeded))
            .unwrap();
        for run in &runs {
            store.record_end(&root, run).unwrap();
        }

        assert_eq!(store.ended_runs(&root).unwrap(), runs);

        store.clear_end(&root, &name("api")).unwrap();
        store.remove_process(&root, &name("web"), &human).unwrap();
        let left: Vec<String> = store
            .ended_runs(&root)
            .unwrap()
            .iter()
            .map(|run| run.process().to_string())
            .collect();
        assert_eq!(left, ["worker", "db"]);
        assert!(*store.ended_runs(&root).unwrap()[0].at() <= SystemTime::now());
    }

    /// A run that has not passed its readiness check reads back with its
    /// newest child, until it is cleared, ends or its process is removed.
    #[test]
    fn an_unready_run_reads_back_until_the_run_is_over() {
        let (store, scratch) = fresh_store();
        let dir = scratch.path().join("shop");
        fs::create_dir_all(&dir).unwrap();
        let root = ProjectRoot::try_new(dir).unwrap();
        let human = Author::human();
        for process in ["api", "web", "worker", "db"] {
            store
                .add_process(&root, &spec(process, "true"), &human)
                .unwrap();
            for pid in [40, 41] {
                store.record_unready(&root, &unready(process, pid)).unwrap();
            }
        }
        assert_eq!(
            store.unready_runs(&root).unwrap(),
            ["api", "web", "worker", "db"].map(|process| unready(process, 41))
        );

        store.clear_end(&root, &name("api")).unwrap();
        store
            .record_end(&root, &ended("web", ExitOutcome::Succeeded))
            .unwrap();
        store
            .remove_process(&root, &name("worker"), &human)
            .unwrap();
        store.record_unready(&root, &unready("gone", 42)).unwrap();

        assert_eq!(store.unready_runs(&root).unwrap(), [unready("db", 41)]);
    }

    /// The run of `process` as the child `pid` that has not passed its check.
    fn unready(process: &str, pid: u32) -> UnreadyRun {
        UnreadyRun::builder()
            .process(name(process))
            .child_pid(Pid::try_new(pid).unwrap())
            .build()
    }
}
