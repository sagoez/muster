use muster_client::LockView;
use muster_domain::{
    coordination::{Lock, LockName},
    port::CoordinationStore,
    value::{EpochSeconds, ProjectRoot},
};
use muster_os::clock::epoch_now;
use muster_protocol::wire::WireForm;
use serde_json::json;
use typed_builder::TypedBuilder;

use crate::cli::{
    coordination::lock_command::LockCommand,
    failure::error::CliError,
    rows::{answer::Answer, row::Row, row_kind::RowKind},
};

/// Line printed when no lock is held in the project.
const EMPTY_NOTE: &str = "no locks held";
/// Columns between the fields of a listed lock line.
const FIELD_GAP: &str = "  ";
/// The JSON key of the listed locks.
const LOCKS: &str = "locks";
/// The JSON key of the lock a release named.
const NAME: &str = "name";
/// The JSON key of whether a release found the lock held.
const RELEASED: &str = "released";
/// The JSON key of who held the lock a release cleared.
const HELD_BY: &str = "held_by";

/// The locks of a project, as `muster lock` reads and changes them.
#[derive(Clone, Copy, TypedBuilder)]
pub struct Locks<'a> {
    /// Where they are kept.
    store: &'a dyn CoordinationStore,
    /// The project.
    project: &'a ProjectRoot,
}

impl Locks<'_> {
    /// Runs a `muster lock` action, returning what to print. Absent a
    /// subcommand, lists the locks held.
    ///
    /// # Errors
    /// Returns [`CliError`] when a name is invalid or the store cannot be read or
    /// written.
    pub fn run(&self, command: Option<LockCommand>) -> Result<Answer, CliError> {
        match command {
            None => self.list(epoch_now()),
            Some(LockCommand::Release { name }) => self.release(&name),
        }
    }

    /// Lists every lock held at `now` (Unix seconds) as
    /// `name  owner  <left> left  note`, one per line.
    ///
    /// # Errors
    /// Returns [`CliError`] when the store cannot be read.
    fn list(&self, now: EpochSeconds) -> Result<Answer, CliError> {
        let locks = self.store.locks(self.project)?;
        let views: Vec<LockView> = locks.iter().map(|lock| LockView::at(lock, now)).collect();
        let rows = if locks.is_empty() {
            vec![Row::unlabeled(RowKind::Hint, EMPTY_NOTE)]
        } else {
            locks.iter().map(|lock| Self::row(lock, now)).collect()
        };
        Answer::of(rows, &json!({ LOCKS: views }))
    }

    /// One listed lock at `now`: its name and holder, padded so the leases line
    /// up, then what it has left and its note.
    fn row(lock: &Lock, now: EpochSeconds) -> Row {
        let note = lock
            .note()
            .as_ref()
            .map(|note| format!("{FIELD_GAP}{note}"))
            .unwrap_or_default();
        Row::stated(
            RowKind::Plain,
            lock.name().to_string(),
            lock.owner().to_string(),
            format!(
                "{left} left{note}",
                left = humantime::format_duration(lock.expires_in(now)),
            ),
        )
    }

    /// Releases the lock `name` whoever holds it, so the human can clear one an
    /// agent left behind. Releasing a lock nobody holds is not an error.
    ///
    /// # Errors
    /// Returns [`CliError::InvalidLockName`] for a malformed name, or a store
    /// failure.
    fn release(&self, name: &str) -> Result<Answer, CliError> {
        let parsed =
            LockName::try_new(name).map_err(|_| CliError::InvalidLockName(name.to_string()))?;
        let broken = self.store.break_lock(self.project, &parsed)?;
        let row = match &broken {
            Some(lock) => Row::unlabeled(
                RowKind::Ok,
                format!("released '{parsed}' (held by {})", lock.owner()),
            ),
            None => Row::unlabeled(RowKind::Hint, format!("no lock '{parsed}' to release")),
        };
        let held_by = broken.as_ref().map(|lock| lock.owner().to_wire());
        Answer::of(
            vec![row],
            &json!({ NAME: parsed.to_string(), RELEASED: broken.is_some(), HELD_BY: held_by }),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, time::Duration};

    use muster_domain::{
        coordination::{Author, LockHolder, LockNote, LockTtl},
        port::StackStore,
    };
    use muster_store::{
        SqliteStore,
        test_support::{fresh_store, spec},
    };
    use tempfile::TempDir;

    use super::*;

    /// The locks of a project, `project`.
    fn locks<'a>(store: &'a dyn CoordinationStore, project: &'a ProjectRoot) -> Locks<'a> {
        Locks::builder().store(store).project(project).build()
    }

    /// Columns the name and holder take, padded, in the alignment test.
    const HOLDER_COLUMNS_WIDTH: usize = 20;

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

    /// A held lock lists its holder, what it has left and its note.
    #[test]
    fn list_shows_holder_lease_and_note() {
        let (store, root, _scratch) = fixture();
        assert_eq!(
            locks(&store, &root).list(epoch_now()).unwrap().rows()[0].detail(),
            EMPTY_NOTE
        );
        store
            .acquire_lock(
                &root,
                &LockHolder::fresh("claude"),
                &LockName::try_new("migrations").unwrap(),
                LockTtl::DEFAULT,
                Some(&LockNote::try_new("running 0042").unwrap()),
            )
            .unwrap();
        let lock = store.locks(&root).unwrap().remove(0);

        let listed = locks(&store, &root)
            .list(EpochSeconds::new(lock.expires_at().into_inner() - 90))
            .unwrap();

        assert_eq!(
            listed.shown(),
            format!(
                "migrations  claude  {} left  running 0042",
                humantime::format_duration(Duration::from_secs(90))
            )
        );
        assert_eq!(listed.json()["locks"][0]["name"], "migrations");
        assert_eq!(listed.json()["locks"][0]["expires_in_s"], 90);
    }

    /// Holders and leases line up past the widest name and holder, as every
    /// table does.
    #[test]
    fn list_aligns_holders_and_leases() {
        let (store, root, _scratch) = fixture();
        for (holder, name) in [("claude", "db"), ("codex", "migrations")] {
            store
                .acquire_lock(
                    &root,
                    &LockHolder::fresh(holder),
                    &LockName::try_new(name).unwrap(),
                    LockTtl::DEFAULT,
                    None,
                )
                .unwrap();
        }

        let shown = locks(&store, &root).list(epoch_now()).unwrap().shown();
        let mut lines: Vec<&str> = shown.lines().collect();
        lines.sort_unstable();
        let (columns, leases): (Vec<&str>, Vec<&str>) = lines
            .iter()
            .map(|line| line.split_at(HOLDER_COLUMNS_WIDTH))
            .unzip();
        assert_eq!(
            columns,
            ["db          claude  ", "migrations  codex   "],
            "{shown}"
        );
        assert!(
            leases
                .iter()
                .all(|lease| lease.starts_with(|first: char| first.is_ascii_digit())),
            "{shown}"
        );
    }

    /// The human releases an agent's lock; a second release says none is held.
    #[test]
    fn release_clears_anyones_lock() {
        let (store, root, _scratch) = fixture();
        let name = LockName::try_new("db-reset").unwrap();
        store
            .acquire_lock(
                &root,
                &LockHolder::fresh("claude"),
                &name,
                LockTtl::DEFAULT,
                None,
            )
            .unwrap();

        let first = locks(&store, &root).release("db-reset").unwrap();
        assert_eq!(first.rows()[0].kind(), RowKind::Ok);
        assert!(first.rows()[0].detail().contains("held by claude"));
        assert_eq!(first.json()["released"], true);
        assert!(store.locks(&root).unwrap().is_empty());
        let second = locks(&store, &root).release("db-reset").unwrap();
        assert_eq!(second.rows()[0].kind(), RowKind::Hint);
        assert_eq!(second.json()["released"], false);
        assert!(second.json()["held_by"].is_null());
    }

    /// A malformed name is refused before the store is touched.
    #[test]
    fn a_malformed_name_is_refused() {
        let (store, root, _scratch) = fixture();
        assert!(matches!(
            locks(&store, &root).release("Not A Lock"),
            Err(CliError::InvalidLockName(_))
        ));
    }
}
