use std::{
    cmp::Ordering,
    fs::{OpenOptions, Permissions},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::Path,
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

use muster_domain::config::ConfigError;
use muster_os::private_dir::{prepare_state_dir, state_dir};
use rusqlite::{Connection, ErrorCode, OpenFlags, Result as SqliteResult, TransactionBehavior};

use super::{StoreError, existing_database::ExistingDatabase, sql::Field};

/// The database file under muster's state directory.
pub const DATABASE_FILE: &str = "muster.db";
/// How long a connection waits for another process's write lock before
/// failing.
pub(crate) const BUSY_TIMEOUT: Duration = Duration::from_millis(5000);
/// Pause before switching a fresh file to WAL again after another opener
/// held its lock.
const BUSY_RETRY: Duration = Duration::from_millis(10);
/// Mode of the database file, which SQLite gives its `-wal` and `-shm` too:
/// its owner's alone.
const PRIVATE_DB_MODE: u32 = 0o600;
/// Pragmas every connection runs once the busy timeout is set. WAL lets the
/// service read while a CLI or MCP process writes.
const CONNECTION_PRAGMAS: &str = "\
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA foreign_keys = ON;";
/// The schema pragma recording how many migrations have been applied.
const USER_VERSION: &str = "user_version";
/// Every schema migration, in order. A shipped migration is never edited; a
/// change is a new file appended here.
const MIGRATIONS: &[&str] = &[
    include_str!("migrations/0001_initial.sql"),
    include_str!("migrations/0002_stack_revision.sql"),
    include_str!("migrations/0003_mcp_stack_edits.sql"),
    include_str!("migrations/0004_stack_edit_log.sql"),
    include_str!("migrations/0005_setting_edits.sql"),
    include_str!("migrations/0006_lock_sessions.sql"),
    include_str!("migrations/0007_service_records.sql"),
    include_str!("migrations/0008_ended_sessions.sql"),
    include_str!("migrations/0009_idle_stop_and_ports.sql"),
    include_str!("migrations/0010_pending_idle_stops.sql"),
    include_str!("migrations/0011_registered_ns.sql"),
    include_str!("migrations/0012_process_icon.sql"),
    include_str!("migrations/0013_process_after.sql"),
    include_str!("migrations/0014_mailbox.sql"),
    include_str!("migrations/0015_mail_wake.sql"),
    include_str!("migrations/0016_todo_waiters.sql"),
    include_str!("migrations/0017_ledger.sql"),
    include_str!("migrations/0018_wake_log.sql"),
    include_str!("migrations/0019_message_audience.sql"),
    include_str!("migrations/0020_ledger_sync.sql"),
    include_str!("migrations/0021_jira_site.sql"),
    include_str!("migrations/0022_unready_runs.sql"),
];

/// The one SQLite database holding projects, processes, settings and
/// coordination. Clones share one connection; every write is one
/// `BEGIN IMMEDIATE` transaction, so writers in other processes serialize on
/// SQLite's lock.
#[derive(Clone, Debug)]
pub struct SqliteStore {
    conn: Arc<Mutex<Connection>>,
}

impl SqliteStore {
    /// Opens the database in muster's state directory, creating it if absent.
    ///
    /// # Errors
    /// Returns a [`StoreError::NoStateDir`] storage failure without a state
    /// directory, or what [`SqliteStore::open`] returns.
    pub fn open_default() -> Result<Self, ConfigError> {
        let dir = state_dir().map_err(StoreError::from)?;
        Self::open(&dir.join(DATABASE_FILE))
    }

    /// Opens (creating if needed) the database at `path` and migrates it to the
    /// latest schema. The parent directory is readied owner-only and the file
    /// is created 0600.
    ///
    /// # Errors
    /// Returns a [`StoreError::Prepare`] storage failure when the directory or
    /// file cannot be prepared, [`ConfigError::UnsupportedSchema`] for a
    /// database a newer muster wrote, or a storage failure when SQLite fails.
    pub fn open(path: &Path) -> Result<Self, ConfigError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            prepare_state_dir(parent).map_err(|source| StoreError::Prepare {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        OpenOptions::new()
            .create(true)
            .append(true)
            .mode(PRIVATE_DB_MODE)
            .open(path)
            .and_then(|file| file.set_permissions(Permissions::from_mode(PRIVATE_DB_MODE)))
            .map_err(|source| StoreError::Prepare {
                path: path.to_path_buf(),
                source,
            })?;
        let mut conn = Connection::open(path).map_err(StoreError::sqlite)?;
        conn.busy_timeout(BUSY_TIMEOUT)
            .map_err(StoreError::sqlite)?;
        Self::switch_to_wal(&conn).map_err(StoreError::sqlite)?;
        Self::migrate(&mut conn)?;
        Ok(Self::over(conn))
    }

    /// What the database at `path` holds, opened read-only when it is at the
    /// current schema, creating no database and migrating nothing; SQLite may
    /// still leave its `-wal` and `-shm` files beside a WAL database.
    ///
    /// # Errors
    /// Returns [`ConfigError::UnsupportedSchema`] for a database a newer
    /// muster wrote, or a storage failure when SQLite fails.
    pub fn existing(path: &Path) -> Result<ExistingDatabase, ConfigError> {
        if !path.is_file() {
            return Ok(ExistingDatabase::Absent);
        }
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(StoreError::sqlite)?;
        conn.busy_timeout(BUSY_TIMEOUT)
            .map_err(StoreError::sqlite)?;
        if Self::pending_from(&conn)?.is_some() {
            return Ok(ExistingDatabase::Older);
        }
        Ok(ExistingDatabase::Current(Self::over(conn)))
    }

    /// Applies every pending migration in one immediate transaction, so two
    /// processes opening a fresh database serialize and the second sees the
    /// version the first wrote. A current database is only read, so an open never
    /// waits on another process's write.
    ///
    /// # Errors
    /// Returns [`ConfigError::UnsupportedSchema`] when the database is newer than
    /// [`MIGRATIONS`], or a storage failure when a migration fails.
    fn migrate(conn: &mut Connection) -> Result<(), ConfigError> {
        if Self::pending_from(conn)?.is_none() {
            return Ok(());
        }
        let transaction = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(StoreError::sqlite)?;
        let Some(applied) = Self::pending_from(&transaction)? else {
            return Ok(());
        };
        for (index, migration) in MIGRATIONS.iter().enumerate().skip(applied) {
            transaction
                .execute_batch(migration)
                .map_err(StoreError::sqlite)?;
            transaction
                .pragma_update(None, USER_VERSION, Field(USER_VERSION).integer(index + 1)?)
                .map_err(StoreError::sqlite)?;
        }
        transaction.commit().map_err(StoreError::sqlite)
    }

    /// How many migrations `conn`'s database has applied when some are pending,
    /// or `None` when it is current.
    ///
    /// # Errors
    /// Returns [`ConfigError::UnsupportedSchema`] when the database is newer than
    /// [`MIGRATIONS`], or a storage failure when the version cannot be
    /// read.
    fn pending_from(conn: &Connection) -> Result<Option<usize>, ConfigError> {
        let latest = MIGRATIONS.len();
        let found: u32 = conn
            .pragma_query_value(None, USER_VERSION, |row| row.get(0))
            .map_err(StoreError::sqlite)?;
        let applied =
            usize::try_from(found).map_err(|error| Field(USER_VERSION).refused(&error))?;
        match applied.cmp(&latest) {
            Ordering::Less => Ok(Some(applied)),
            Ordering::Equal => Ok(None),
            Ordering::Greater => Err(ConfigError::UnsupportedSchema {
                found,
                supported: u32::try_from(latest)
                    .map_err(|error| Field(USER_VERSION).refused(&error))?,
            }),
        }
    }

    /// Runs [`CONNECTION_PRAGMAS`], retrying while another opener holds the lock
    /// for at most [`BUSY_TIMEOUT`]. Two connections switching one fresh file to
    /// WAL at once deadlock on its lock, so SQLite fails one of them busy at once
    /// rather than calling the busy handler.
    ///
    /// # Errors
    /// Returns the driver's error, or the busy error once the time is up.
    fn switch_to_wal(conn: &Connection) -> SqliteResult<()> {
        let deadline = Instant::now() + BUSY_TIMEOUT;
        loop {
            match conn.execute_batch(CONNECTION_PRAGMAS) {
                Err(error)
                    if error.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
                        && Instant::now() < deadline =>
                {
                    thread::sleep(BUSY_RETRY);
                },
                outcome => return outcome,
            }
        }
    }

    /// The store sharing `conn`.
    fn over(conn: Connection) -> Self {
        Self {
            conn: Arc::new(Mutex::new(conn)),
        }
    }

    /// Runs `work` in a read transaction, so its queries see one snapshot.
    ///
    /// # Errors
    /// Returns what `work` returns, or a storage failure when the
    /// transaction cannot begin.
    pub(super) fn read<T>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T, ConfigError>,
    ) -> Result<T, ConfigError> {
        let mut conn = self.lock()?;
        let transaction = conn.transaction().map_err(StoreError::sqlite)?;
        work(&transaction)
    }

    /// Runs `work` in one `BEGIN IMMEDIATE` transaction, committing when it
    /// succeeds and rolling back otherwise.
    ///
    /// # Errors
    /// Returns what `work` returns, or a storage failure when the
    /// transaction cannot begin or commit.
    pub(super) fn write<T>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T, ConfigError>,
    ) -> Result<T, ConfigError> {
        let mut conn = self.lock()?;
        let transaction = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(StoreError::sqlite)?;
        let value = work(&transaction)?;
        transaction.commit().map_err(StoreError::sqlite)?;
        Ok(value)
    }

    /// Locks the shared connection for one operation.
    ///
    /// # Errors
    /// Returns a [`StoreError::Poisoned`] storage failure when a previous
    /// holder panicked.
    fn lock(&self) -> Result<MutexGuard<'_, Connection>, ConfigError> {
        Ok(self.conn.lock().map_err(|_| StoreError::Poisoned)?)
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, thread};

    use muster_domain::{
        config::SettingChange,
        coordination::{Author, MessageKind},
        port::{
            CoordinationStore, Mailbox, ProjectStore, RaisedEdits, RunHistory, SettingsReader,
            SettingsStore, StackEditLog, StackReader, StackStore,
        },
        value::{EpochNanos, ProjectRoot, StackRevision},
    };
    use muster_os::clock::epoch_now;
    use tempfile::TempDir;

    use super::*;
    use crate::{sql::BindInteger, test_support::spec};

    /// The schema version the stack edit log shipped at, the last before the
    /// setting edits, lock sessions and service records.
    const EDIT_LOG_SCHEMA: usize = 4;
    /// The schema version mail wakes shipped at, the last before todo waits.
    const MAIL_WAKE_SCHEMA: usize = 15;
    /// The schema version the ended sessions shipped at, the last before idle
    /// stop and declared ports.
    const ENDED_SESSIONS_SCHEMA: usize = 8;
    /// The schema version the pending idle stops shipped at, the last before
    /// registration times in nanoseconds.
    const PENDING_IDLE_STOPS_SCHEMA: usize = 10;
    /// The schema version the registration times in nanoseconds shipped at,
    /// the last before process icons.
    const REGISTERED_NS_SCHEMA: usize = 11;

    /// The database at `path` opened read-only when it is at the current
    /// schema; none when it is absent or older.
    fn current(path: &Path) -> Option<SqliteStore> {
        match SqliteStore::existing(path).unwrap() {
            ExistingDatabase::Current(store) => Some(store),
            ExistingDatabase::Absent | ExistingDatabase::Older => None,
        }
    }

    /// Mode bits a permission check compares.
    const PERMISSION_BITS: u32 = 0o777;
    /// The mode of a directory only its owner can enter.
    const OWNER_DIR: u32 = 0o700;
    /// A directory mode other users can enter.
    const SHARED_DIR: u32 = 0o755;
    /// Suffixes of the files SQLite keeps beside a WAL database.
    const SIDE_FILES: [&str; 2] = ["-wal", "-shm"];
    /// Openers racing on one fresh database.
    const RACING_OPENERS: usize = 8;

    /// The permission bits of the file at `path`.
    fn mode_of(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & PERMISSION_BITS
    }

    /// The schema version of the database at `path`.
    fn user_version(path: &Path) -> u32 {
        Connection::open(path)
            .unwrap()
            .pragma_query_value(None, USER_VERSION, |row| row.get(0))
            .unwrap()
    }

    /// The database, its WAL and shared-memory files, and the state directory
    /// are their owner's alone, whether the directory is created fresh or
    /// found open to other users.
    #[test]
    fn the_database_its_side_files_and_directory_are_private() {
        for existing in [false, true] {
            let scratch = TempDir::new().unwrap();
            let dir = scratch.path().join("muster");
            if existing {
                fs::create_dir(&dir).unwrap();
                fs::set_permissions(&dir, Permissions::from_mode(SHARED_DIR)).unwrap();
            }
            let path = dir.join(DATABASE_FILE);

            let store = SqliteStore::open(&path).unwrap();
            store.load().unwrap();

            assert_eq!(mode_of(&dir), OWNER_DIR, "existing: {existing}");
            assert_eq!(mode_of(&path), PRIVATE_DB_MODE, "existing: {existing}");
            for suffix in SIDE_FILES {
                let side = dir.join(format!("{DATABASE_FILE}{suffix}"));
                assert_eq!(mode_of(&side), PRIVATE_DB_MODE, "{}", side.display());
            }
        }
    }

    /// A fresh database migrates to the latest version; reopening applies
    /// nothing twice.
    #[test]
    fn migrates_from_empty_and_reopens_idempotently() {
        let scratch = TempDir::new().unwrap();
        let path = scratch.path().join(DATABASE_FILE);

        SqliteStore::open(&path).unwrap();
        assert_eq!(user_version(&path), MIGRATIONS.len() as u32);
        let store = SqliteStore::open(&path).unwrap();

        assert_eq!(user_version(&path), MIGRATIONS.len() as u32);
        assert!(store.load().is_ok(), "the seeded settings row survives");
    }

    /// A database at the first schema, with a project in it, is not read
    /// before it migrates, then migrates forward keeping the project, whose
    /// stack starts at revision zero and moves on its next write.
    #[test]
    fn a_first_schema_database_migrates_forward_keeping_its_projects() {
        let scratch = TempDir::new().unwrap();
        let path = scratch.path().join(DATABASE_FILE);
        let dir = scratch.path().join("shop");
        fs::create_dir(&dir).unwrap();
        let root = ProjectRoot::try_new(dir.canonicalize().unwrap()).unwrap();
        let first = Connection::open(&path).unwrap();
        first.execute_batch(MIGRATIONS[0]).unwrap();
        first.pragma_update(None, USER_VERSION, 1).unwrap();
        first
            .execute(
                "INSERT INTO projects (root, name, created_at) VALUES (?1, 'shop', 0)",
                [root.as_ref().to_str().unwrap()],
            )
            .unwrap();
        drop(first);

        assert!(current(&path).is_none());
        assert!(matches!(
            SqliteStore::existing(&path).unwrap(),
            ExistingDatabase::Older
        ));
        let store = SqliteStore::open(&path).unwrap();

        assert_eq!(user_version(&path), MIGRATIONS.len() as u32);
        assert_eq!(store.projects().unwrap().len(), 1);
        assert_eq!(
            store.stack_revision(&root).unwrap(),
            Some(StackRevision::new(0))
        );
        store
            .add_process(&root, &spec("web", "npm run dev"), &Author::human())
            .unwrap();
        assert_eq!(
            store.stack_revision(&root).unwrap(),
            Some(StackRevision::new(1))
        );
        assert!(current(&path).is_some());
    }

    /// A database at the mail wake schema migrates to todo waits, its mail
    /// read back as mail.
    #[test]
    fn a_mail_wake_schema_database_migrates_its_messages_as_mail() {
        let scratch = TempDir::new().unwrap();
        let path = scratch.path().join(DATABASE_FILE);
        let before = Connection::open(&path).unwrap();
        for migration in &MIGRATIONS[..MAIL_WAKE_SCHEMA] {
            before.execute_batch(migration).unwrap();
        }
        before
            .pragma_update(None, USER_VERSION, MAIL_WAKE_SCHEMA as u32)
            .unwrap();
        before
            .execute(
                "INSERT INTO messages (sender, recipient, body, sent_at) \
                 VALUES ('human', 'waiter', 'hi', ?1)",
                [epoch_now().bound()],
            )
            .unwrap();
        drop(before);

        let store = SqliteStore::open(&path).unwrap();

        assert_eq!(user_version(&path), MIGRATIONS.len() as u32);
        let kept = store.messages(None, None, 10).unwrap();
        assert_eq!(kept.entries().len(), 1);
        assert_eq!(*kept.entries()[0].kind(), MessageKind::Mail);
    }

    /// A database at the schema the stack edit log shipped with migrates
    /// through the setting edits, lock sessions and service records, keeping
    /// its edit log and its locks, which belong to no session.
    #[test]
    fn an_edit_log_schema_database_migrates_forward_keeping_its_edits_and_locks() {
        let scratch = TempDir::new().unwrap();
        let path = scratch.path().join(DATABASE_FILE);
        let dir = scratch.path().join("shop");
        fs::create_dir(&dir).unwrap();
        let root = ProjectRoot::try_new(dir.canonicalize().unwrap()).unwrap();
        let shipped = Connection::open(&path).unwrap();
        for migration in &MIGRATIONS[..EDIT_LOG_SCHEMA] {
            shipped.execute_batch(migration).unwrap();
        }
        shipped
            .pragma_update(None, USER_VERSION, EDIT_LOG_SCHEMA as u32)
            .unwrap();
        shipped
            .execute(
                "INSERT INTO projects (root, name, created_at) VALUES (?1, 'shop', 0)",
                [root.as_ref().to_str().unwrap()],
            )
            .unwrap();
        shipped
            .execute_batch(
                "INSERT INTO stack_edits (project_id, at_ms, process, message)
                     VALUES (1, 5, 'web', 'agent claude added web');
                 INSERT INTO locks (project_id, name, owner, note, expires_at)
                     VALUES (1, 'deploy', 'claude', NULL, 4102444800);",
            )
            .unwrap();
        drop(shipped);

        let store = SqliteStore::open(&path).unwrap();

        assert_eq!(user_version(&path), MIGRATIONS.len() as u32);
        let edits = store.edits(&root).unwrap();
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].process().as_ref().unwrap().as_ref(), "web");
        assert_eq!(edits[0].message(), "agent claude added web");
        assert_eq!(store.locks(&root).unwrap().len(), 1);
        assert_eq!(store.raised_through(&root).unwrap(), None);
        assert!(store.ended_runs(&root).unwrap().is_empty());
    }

    /// A database at the schema before idle stop and ports, holding a
    /// changed setting and a project with a process, migrates to an idle
    /// stop of 30 minutes, keeps every row, and leaves the project following
    /// the setting with no ports declared.
    #[test]
    fn the_idle_stop_migration_seeds_30m_and_keeps_existing_rows() {
        let scratch = TempDir::new().unwrap();
        let path = scratch.path().join(DATABASE_FILE);
        let dir = scratch.path().join("shop");
        fs::create_dir(&dir).unwrap();
        let root = ProjectRoot::try_new(dir.canonicalize().unwrap()).unwrap();
        let shipped = Connection::open(&path).unwrap();
        for migration in &MIGRATIONS[..ENDED_SESSIONS_SCHEMA] {
            shipped.execute_batch(migration).unwrap();
        }
        shipped
            .pragma_update(None, USER_VERSION, ENDED_SESSIONS_SCHEMA as u32)
            .unwrap();
        shipped
            .execute(
                "INSERT INTO projects (root, name, created_at) VALUES (?1, 'shop', 0)",
                [root.as_ref().to_str().unwrap()],
            )
            .unwrap();
        shipped
            .execute_batch(
                "UPDATE settings SET scrollback_lines = 5;
                 INSERT INTO processes (project_id, name_key, name, command, autostart, \
                     restart, stop_signal, stop_grace_ms) \
                     VALUES (1, 'web', 'web', 'npm run dev', 1, 'never', 'terminate', 5000);",
            )
            .unwrap();
        drop(shipped);

        let store = SqliteStore::open(&path).unwrap();

        assert_eq!(user_version(&path), MIGRATIONS.len() as u32);
        let settings = store.load().unwrap();
        assert_eq!(settings.idle_stop().to_string(), "30m");
        assert_eq!(settings.scrollback().into_inner(), 5);
        let project = store.project_at(&root).unwrap().unwrap();
        assert_eq!(*project.idle_stop(), None);
        let stack = store.stack(&root).unwrap().unwrap();
        assert_eq!(stack.processes().len(), 1);
        assert!(stack.processes()[0].ports().is_empty());
    }

    /// A process stored before icons reads with no icon after the icon
    /// migration, and can then be given one.
    #[test]
    fn a_process_stored_before_icons_reads_with_none() {
        let scratch = TempDir::new().unwrap();
        let path = scratch.path().join(DATABASE_FILE);
        let dir = scratch.path().join("shop");
        fs::create_dir(&dir).unwrap();
        let root = ProjectRoot::try_new(dir.canonicalize().unwrap()).unwrap();
        let shipped = Connection::open(&path).unwrap();
        for migration in &MIGRATIONS[..REGISTERED_NS_SCHEMA] {
            shipped.execute_batch(migration).unwrap();
        }
        shipped
            .pragma_update(None, USER_VERSION, REGISTERED_NS_SCHEMA as u32)
            .unwrap();
        shipped
            .execute(
                "INSERT INTO projects (root, name, registered_ns) VALUES (?1, 'shop', 0)",
                [root.as_ref().to_str().unwrap()],
            )
            .unwrap();
        shipped
            .execute_batch(
                "INSERT INTO processes (project_id, name_key, name, command, autostart, \
                     restart, stop_signal, stop_grace_ms) \
                     VALUES (1, 'web', 'web', 'npm run dev', 1, 'never', 'terminate', 5000);",
            )
            .unwrap();
        drop(shipped);

        let store = SqliteStore::open(&path).unwrap();

        assert_eq!(user_version(&path), MIGRATIONS.len() as u32);
        let stack = store.stack(&root).unwrap().unwrap();
        assert_eq!(*stack.processes()[0].icon(), None);
    }

    /// The registration time migration keeps each project's registration
    /// second, now counted in nanoseconds.
    #[test]
    fn the_registration_time_migration_keeps_each_project_s_second() {
        let scratch = TempDir::new().unwrap();
        let path = scratch.path().join(DATABASE_FILE);
        let dir = scratch.path().join("shop");
        fs::create_dir(&dir).unwrap();
        let root = ProjectRoot::try_new(dir.canonicalize().unwrap()).unwrap();
        let shipped = Connection::open(&path).unwrap();
        for migration in &MIGRATIONS[..PENDING_IDLE_STOPS_SCHEMA] {
            shipped.execute_batch(migration).unwrap();
        }
        shipped
            .pragma_update(None, USER_VERSION, PENDING_IDLE_STOPS_SCHEMA as u32)
            .unwrap();
        shipped
            .execute(
                "INSERT INTO projects (root, name, created_at) VALUES (?1, 'shop', 7)",
                [root.as_ref().to_str().unwrap()],
            )
            .unwrap();
        drop(shipped);

        let store = SqliteStore::open(&path).unwrap();

        assert_eq!(user_version(&path), MIGRATIONS.len() as u32);
        let found = store
            .registered_project_containing(root.as_ref())
            .unwrap()
            .unwrap();
        assert_eq!(found.registered(), Some(EpochNanos::new(7_000_000_000)));
    }

    /// A database a newer muster wrote is refused, and left untouched.
    #[test]
    fn refuses_a_newer_schema() {
        let scratch = TempDir::new().unwrap();
        let path = scratch.path().join(DATABASE_FILE);
        let newer = MIGRATIONS.len() as u32 + 1;
        Connection::open(&path)
            .unwrap()
            .pragma_update(None, USER_VERSION, newer)
            .unwrap();

        let error = SqliteStore::open(&path).err().unwrap();

        assert!(matches!(
            error,
            ConfigError::UnsupportedSchema { found, supported }
                if found == newer && supported == MIGRATIONS.len() as u32
        ));
        assert_eq!(user_version(&path), newer);
    }

    /// Opening a current database and reading it never wait on another
    /// process holding the write lock.
    #[test]
    fn an_open_and_a_read_never_wait_on_a_writer() {
        let scratch = TempDir::new().unwrap();
        let path = scratch.path().join(DATABASE_FILE);
        SqliteStore::open(&path).unwrap();
        let mut writer = Connection::open(&path).unwrap();
        let held = writer
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();
        held.execute("UPDATE settings SET scrollback_lines = 5", [])
            .unwrap();
        let started = Instant::now();

        let store = SqliteStore::open(&path).unwrap();
        let settings = store.load().unwrap();
        let existing = current(&path).unwrap();

        assert!(started.elapsed() < BUSY_TIMEOUT, "{:?}", started.elapsed());
        assert_eq!(settings.scrollback().into_inner(), 1000);
        assert_eq!(existing.load().unwrap(), settings);
        drop(held);
    }

    /// A read-only open of a missing database creates nothing.
    #[test]
    fn a_read_only_open_creates_nothing() {
        let scratch = TempDir::new().unwrap();
        let path = scratch.path().join("state").join(DATABASE_FILE);

        assert!(current(&path).is_none());

        assert!(!path.exists());
        assert!(!scratch.path().join("state").exists());
    }

    /// A read-only open sees a current database's projects and refuses to
    /// write.
    #[test]
    fn a_read_only_open_reads_and_never_writes() {
        let scratch = TempDir::new().unwrap();
        let path = scratch.path().join(DATABASE_FILE);
        SqliteStore::open(&path).unwrap();

        let store = current(&path).unwrap();

        assert!(store.load().is_ok());
        assert!(
            store
                .apply(
                    &SettingChange::DesktopNotifications(false),
                    &Author::human()
                )
                .is_err()
        );
    }

    /// Processes opening one fresh database at once all succeed, and the
    /// migration runs exactly once.
    #[test]
    fn concurrent_first_opens_migrate_once() {
        let scratch = TempDir::new().unwrap();
        let path = scratch.path().join(DATABASE_FILE);

        let openers: Vec<_> = (0..RACING_OPENERS)
            .map(|_| {
                let path = path.clone();
                thread::spawn(move || SqliteStore::open(&path).map(|_| ()))
            })
            .collect();
        for opener in openers {
            opener.join().unwrap().unwrap();
        }

        assert_eq!(user_version(&path), MIGRATIONS.len() as u32);
        let rows: i64 = Connection::open(&path)
            .unwrap()
            .query_row("SELECT count(*) FROM settings", [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, 1);
    }
}
