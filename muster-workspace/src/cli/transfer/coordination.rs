use std::path::Path;

use getset::CopyGetters;
use muster_application::MailRoom;
use muster_domain::{
    coordination::{Author, ImportedEntries},
    port::{CoordinationStore, LocalState, MailFlags, MailWaker},
    text::{ListForm, ValueList},
    value::ProjectRoot,
};
use muster_os::bounded_read::read_bounded;
use serde_json::json;
use typed_builder::TypedBuilder;

use crate::{
    cli::{
        failure::error::CliError,
        rows::{answer::Answer, report::plural, row::Row, row_kind::RowKind},
        transfer::{coordination_command::CoordinationCommand, text_file::write_privately},
    },
    exchange::{CoordinationSnapshot, SNAPSHOT_VERSION},
};

/// Largest coordination snapshot import reads: room for many full notes,
/// never a whole disk.
const MAX_SNAPSHOT_BYTES: u64 = 16 * 1024 * 1024;

/// The JSON key of the snapshot file.
const FILE: &str = "file";
/// The JSON key of how many scratchpads moved.
const SCRATCHPADS: &str = "scratchpads";
/// The JSON key of how many todos moved.
const TODOS: &str = "todos";
/// The JSON key of how many values moved.
const VALUES: &str = "values";
/// Opens the line saying what an export wrote.
const EXPORTED: &str = "exported";
/// Opens the line saying what an import restored.
const IMPORTED: &str = "imported";
/// One note, counted; notes are what `muster note` calls the scratchpads.
const NOTE: &str = "note";
/// Several notes, counted.
const NOTES: &str = "notes";
/// One todo, counted.
const TODO: &str = "todo";
/// Several todos, counted.
const TODOS_COUNTED: &str = "todos";
/// One value, counted.
const VALUE: &str = "value";
/// Several values, counted.
const VALUES_COUNTED: &str = "values";

/// One `muster coordination` run: the action, the state it reads and
/// writes in its project, and the flags it raises and the waker it wakes
/// for the agents an import tells.
#[derive(CopyGetters, TypedBuilder)]
pub struct CoordinationRun<'a> {
    /// The action.
    #[getset(skip)]
    command: CoordinationCommand,
    /// The state the entries and messages are kept in.
    #[getset(get_copy = "pub")]
    state: &'a dyn LocalState,
    /// The project the entries belong to.
    #[getset(get_copy = "pub")]
    project: &'a ProjectRoot,
    /// The flags a notice raises.
    #[getset(get_copy = "pub")]
    flags: &'a dyn MailFlags,
    /// What wakes the agent a notice is for.
    #[getset(get_copy = "pub")]
    waker: &'a dyn MailWaker,
}

impl CoordinationRun<'_> {
    /// Runs the action, returning what to print.
    ///
    /// # Errors
    /// Returns [`CliError`] when the file cannot be read or written, the
    /// snapshot is not valid YAML, its version is unsupported, or the store
    /// fails.
    pub fn run(&self) -> Result<Answer, CliError> {
        match &self.command {
            CoordinationCommand::Export { file } => export(self.state(), self.project(), file),
            CoordinationCommand::Import { file } => self.import(file),
        }
    }

    /// Restores entries from `file` into this project, preserving ids,
    /// authors, and timestamps, and tells the agents waiting on a todo the
    /// import finished or made claimable. Entries merge: one sharing a key or
    /// id replaces what is there, and entries absent from the file are left
    /// alone.
    ///
    /// # Errors
    /// Returns [`CliError`] when the file cannot be read or is not a valid
    /// snapshot of this version, or the store cannot be written.
    fn import(&self, file: &Path) -> Result<Answer, CliError> {
        let snapshot = read_snapshot(file)?;
        let entries = ImportedEntries::builder()
            .scratchpads(snapshot.scratchpads().clone())
            .todos(snapshot.todos().clone())
            .values(snapshot.values().clone())
            .build();
        let written =
            CoordinationStore::import(self.state(), self.project(), &Author::human(), &entries)?;
        MailRoom::builder()
            .mailbox(self.state())
            .flags(self.flags())
            .build()
            .announce(written.notices(), self.waker());
        let summary = format!("{IMPORTED} {} from {}", counted(&snapshot), file.display());
        moved(&snapshot, file, summary)
    }
}

/// What moving `snapshot` through `file` answers: `summary` for a person,
/// the file and the counts for `--json`.
///
/// # Errors
/// Returns [`CliError::Output`] when the JSON cannot be rendered.
fn moved(
    snapshot: &CoordinationSnapshot,
    file: &Path,
    summary: String,
) -> Result<Answer, CliError> {
    Answer::of(
        vec![Row::unlabeled(RowKind::Ok, summary)],
        &json!({
            FILE: file,
            SCRATCHPADS: snapshot.scratchpads().len(),
            TODOS: snapshot.todos().len(),
            VALUES: snapshot.values().len(),
        }),
    )
}

/// Writes this project's coordination state to `file` as YAML, readable by
/// its owner alone, since notes and values may hold tokens.
///
/// # Errors
/// Returns [`CliError`] when the store cannot be read or the file written.
fn export(
    store: &dyn CoordinationStore,
    project: &ProjectRoot,
    file: &Path,
) -> Result<Answer, CliError> {
    let snapshot = CoordinationSnapshot::builder()
        .scratchpads(store.scratchpads(project)?)
        .todos(store.todos(project)?)
        .values(store.values(project)?)
        .build();
    let summary = format!("{EXPORTED} {} to {}", counted(&snapshot), file.display());
    let text = serde_yaml_ng::to_string(&snapshot).map_err(|error| CliError::SnapshotFile {
        path: file.to_path_buf(),
        reason: error.to_string(),
    })?;
    write_privately(file, &text).map_err(|source| CliError::WriteFile {
        path: file.to_path_buf(),
        source,
    })?;
    moved(&snapshot, file, summary)
}

/// The snapshot in `file`. Only a regular file of at most
/// [`MAX_SNAPSHOT_BYTES`] is read.
///
/// # Errors
/// Returns [`CliError`] when the file cannot be read, is not a regular file
/// or is too large, is not a valid snapshot, or carries an unsupported
/// version.
fn read_snapshot(file: &Path) -> Result<CoordinationSnapshot, CliError> {
    let raw = read_bounded(file, MAX_SNAPSHOT_BYTES).map_err(|source| CliError::ReadFile {
        path: file.to_path_buf(),
        source,
    })?;
    let invalid = |reason: String| CliError::SnapshotFile {
        path: file.to_path_buf(),
        reason,
    };
    let snapshot: CoordinationSnapshot =
        serde_yaml_ng::from_str(&raw).map_err(|error| invalid(error.to_string()))?;
    if snapshot.version() != SNAPSHOT_VERSION {
        return Err(invalid(format!(
            "version {} is not the version {SNAPSHOT_VERSION} this muster reads",
            snapshot.version()
        )));
    }
    Ok(snapshot)
}

/// How many notes, todos and values `snapshot` holds, each counted with its
/// singular or plural noun, as `muster export` counts processes.
fn counted(snapshot: &CoordinationSnapshot) -> String {
    ValueList::of_values(
        [
            (snapshot.scratchpads().len(), NOTE, NOTES),
            (snapshot.todos().len(), TODO, TODOS_COUNTED),
            (snapshot.values().len(), VALUE, VALUES_COUNTED),
        ]
        .into_iter()
        .map(|(count, one, many)| format!("{count} {}", plural(count, one, many))),
    )
    .written(ListForm::Commas)
}

#[cfg(test)]
mod tests {
    use std::{
        fs::{self, File, Permissions},
        os::unix::fs::PermissionsExt,
    };

    use muster_domain::{
        coordination::{
            AgentId, Author, KvKey, KvValue, MessageKind, NewTodoTitle, Todo, TodoChange, TodoDeps,
            TodoStatus, WaitAction,
            testing::{FakeMailFlags, RecordingWaker},
        },
        port::{Mailbox, StackStore},
    };
    use muster_os::test_fifo::make_fifo;
    use muster_store::{
        SqliteStore,
        test_support::{fresh_store, spec},
    };
    use tempfile::TempDir;

    use super::*;

    /// The mode bits that say who may read a file.
    const PERMISSION_BITS: u32 = 0o777;
    /// The mode `export` gives the snapshot.
    const OWNER_ONLY: u32 = 0o600;
    /// A mode anyone may read.
    const WORLD_READABLE: u32 = 0o644;

    /// How many messages a test reads back at most.
    const READ: usize = 10;

    /// What running `command` against `store` for `root` answers, with flags
    /// and a waker no test reads.
    fn run(
        command: CoordinationCommand,
        store: &SqliteStore,
        root: &ProjectRoot,
    ) -> Result<Answer, CliError> {
        let (flags, waker) = (FakeMailFlags::default(), RecordingWaker::default());
        CoordinationRun::builder()
            .command(command)
            .state(store)
            .project(root)
            .flags(&flags)
            .waker(&waker)
            .build()
            .run()
    }

    /// A store with the project `shop` registered in `scratch`, and its root.
    fn project() -> (SqliteStore, TempDir, ProjectRoot) {
        let (store, scratch) = fresh_store();
        let dir = scratch.path().join("shop");
        fs::create_dir_all(&dir).unwrap();
        let root = ProjectRoot::try_new(dir.canonicalize().unwrap()).unwrap();
        store
            .add_process(&root, &spec("web", "true"), &Author::human())
            .unwrap();
        (store, scratch, root)
    }

    /// An import refuses a FIFO without blocking on it, and a file past the
    /// cap without reading it.
    #[test]
    fn an_import_reads_only_a_bounded_regular_file() {
        let (store, scratch, root) = project();
        let fifo = scratch.path().join("snapshot.fifo");
        make_fifo(&fifo);
        let huge = scratch.path().join("huge.yml");
        File::create(&huge)
            .unwrap()
            .set_len(MAX_SNAPSHOT_BYTES + 1)
            .unwrap();

        for file in [fifo, huge] {
            let refused = run(
                CoordinationCommand::Import { file: file.clone() },
                &store,
                &root,
            )
            .unwrap_err();
            assert!(
                matches!(&refused, CliError::ReadFile { path, .. } if path == &file),
                "{refused}"
            );
        }
    }

    /// An export is readable by its owner alone, even over a file anyone
    /// could read.
    #[test]
    fn an_export_is_written_owner_only() {
        let (store, scratch, root) = project();
        let file = scratch.path().join("snapshot.yml");
        fs::write(&file, "old").unwrap();
        fs::set_permissions(&file, Permissions::from_mode(WORLD_READABLE)).unwrap();

        run(
            CoordinationCommand::Export { file: file.clone() },
            &store,
            &root,
        )
        .unwrap();

        let mode = fs::metadata(&file).unwrap().permissions().mode() & PERMISSION_BITS;
        assert_eq!(mode, OWNER_ONLY);
        run(CoordinationCommand::Import { file }, &store, &root).unwrap();
    }

    /// Both directions count notes, todos and values by the names their
    /// commands use, one in the singular.
    #[test]
    fn a_move_counts_each_kind_by_its_own_noun() {
        let (store, scratch, root) = project();
        let human = Author::human();
        store
            .add_todo(
                &root,
                &human,
                &NewTodoTitle::try_new("ship").unwrap(),
                &TodoDeps::try_new(Vec::new()).unwrap(),
            )
            .unwrap();
        for key in ["port", "host"] {
            store
                .set_value(
                    &root,
                    &human,
                    &KvKey::try_new(key).unwrap(),
                    &KvValue::try_new("x").unwrap(),
                )
                .unwrap();
        }
        let file = scratch.path().join("snapshot.yml");

        let exported = run(
            CoordinationCommand::Export { file: file.clone() },
            &store,
            &root,
        )
        .unwrap();
        assert_eq!(
            exported.rows()[0].detail(),
            &format!("exported 0 notes, 1 todo, 2 values to {}", file.display())
        );
        let imported = run(
            CoordinationCommand::Import { file: file.clone() },
            &store,
            &root,
        )
        .unwrap();
        assert_eq!(
            imported.rows()[0].detail(),
            &format!("imported 0 notes, 1 todo, 2 values from {}", file.display())
        );
    }

    /// An import that finishes a waited todo's last blocker tells the
    /// waiter, as the human, raising its flag and waking it.
    #[test]
    fn an_import_tells_and_wakes_a_waiter() {
        let (store, scratch, root) = project();
        let human = Author::human();
        let waiter = AgentId::parse("waiter").unwrap();
        let blocker = store
            .add_todo(
                &root,
                &human,
                &NewTodoTitle::try_new("blocker").unwrap(),
                &TodoDeps::try_new(Vec::new()).unwrap(),
            )
            .unwrap();
        let blocked = store
            .add_todo(
                &root,
                &human,
                &NewTodoTitle::try_new("blocked").unwrap(),
                &TodoDeps::try_new(vec![blocker.id().clone()]).unwrap(),
            )
            .unwrap();
        let file = scratch.path().join("snapshot.yml");
        set_status(&store, &root, &blocker, TodoStatus::Done);
        run(
            CoordinationCommand::Export { file: file.clone() },
            &store,
            &root,
        )
        .unwrap();
        set_status(&store, &root, &blocker, TodoStatus::Pending);
        store
            .wait_for_todo(&root, &waiter, blocked.id(), WaitAction::Register)
            .unwrap();
        let (flags, waker) = (FakeMailFlags::default(), RecordingWaker::default());

        CoordinationRun::builder()
            .command(CoordinationCommand::Import { file })
            .state(&store)
            .project(&root)
            .flags(&flags)
            .waker(&waker)
            .build()
            .run()
            .unwrap();

        let told = store.messages(Some(&waiter), None, READ).unwrap();
        assert_eq!(told.entries().len(), 1);
        assert_eq!(*told.entries()[0].kind(), MessageKind::TodoReady);
        assert!(told.entries()[0].sender().is_human());
        assert!(flags.is_raised(&waiter));
        assert_eq!(waker.woken().len(), 1);
    }

    /// Sets `todo` to `status` as the human.
    fn set_status(store: &SqliteStore, root: &ProjectRoot, todo: &Todo, status: TodoStatus) {
        store
            .update_todo(
                root,
                &Author::human(),
                todo.id(),
                &TodoChange::builder()
                    .title(None)
                    .status(Some(status))
                    .force(false)
                    .build(),
            )
            .unwrap();
    }
}
