use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
};

use muster_domain::{
    config::{
        AppliedChange, ConfigError, DeclaredPorts, Environment, ImportMode, ImportPlan,
        ProcessChange, ProcessSpec, Registration, Stack, StackEdit, StartAfter, StartOrderError,
    },
    coordination::Author,
    port::{StackReader, StackStore},
    process::{ReadyCheck, ReadyProbe, StopPolicy},
    project::Project,
    value::{
        CommandLine, Description, EnvName, EnvValue, IdleStop, LocalPort, ProcessName, ProjectRoot,
        StackRevision,
    },
};
use rusqlite::{Connection, Error as SqliteError, OptionalExtension, Row, ffi, params};

use crate::{
    history::edit_log_rows::EditLogRows,
    sql::{ColumnForm, Field, RowValues, SqlList},
    sqlite_store::SqliteStore,
    state::{
        idle_stop_kind::IdleStopKind, process_column::ProcessColumn, process_row::ProcessRow,
        project_rows::ProjectRows,
    },
    store_error::StoreError,
};

/// The table a project's processes are stored in.
const PROCESSES: &str = "processes";
/// A process's stop grace, as its errors name it.
const STOP_GRACE: &str = "stop grace";
/// A process's readiness timeout, as its errors name it.
const READY_TIMEOUT: &str = "readiness timeout";
/// A port a process declares, as its errors name it.
const DECLARED_PORT: &str = "declared port";
/// A process another starts after, as its errors name it.
const AFTER_TARGET: &str = "after target";

/// What a project's processes hold in tables of their own, by process row id.
struct ProcessParts {
    /// Each one's variables.
    environments: HashMap<i64, Environment>,
    /// Each one's declared ports.
    ports: HashMap<i64, DeclaredPorts>,
    /// Each one's start order.
    after: HashMap<i64, StartAfter>,
}

impl ProcessParts {
    /// Reads a [`StackRows::select_process`] row, taking its variables, its
    /// ports and its start order from these. A working directory that leaves
    /// the root, or a name, variables or ports past a cap, read as stored, so
    /// the process can be changed, removed or exported;
    /// [`ProcessSpec::stored_problem`] keeps it from starting.
    fn process(&mut self, row: &Row) -> Result<ProcessSpec, ConfigError> {
        let id: i64 = row
            .get(ProcessColumn::Id.as_ref())
            .map_err(StoreError::sqlite)?;
        let name: String = row
            .get(ProcessColumn::Name.as_ref())
            .map_err(StoreError::sqlite)?;
        let command: String = row
            .get(ProcessColumn::Command.as_ref())
            .map_err(StoreError::sqlite)?;
        let working_dir: Option<String> = row
            .get(ProcessColumn::WorkingDir.as_ref())
            .map_err(StoreError::sqlite)?;
        let description: Option<String> = row
            .get(ProcessColumn::Description.as_ref())
            .map_err(StoreError::sqlite)?;
        let icon: Option<String> = row
            .get(ProcessColumn::Icon.as_ref())
            .map_err(StoreError::sqlite)?;
        let autostart: bool = row
            .get(ProcessColumn::Autostart.as_ref())
            .map_err(StoreError::sqlite)?;
        let restart: String = row
            .get(ProcessColumn::Restart.as_ref())
            .map_err(StoreError::sqlite)?;
        let stop_signal: String = row
            .get(ProcessColumn::StopSignal.as_ref())
            .map_err(StoreError::sqlite)?;
        let stop_grace_ms: i64 = row
            .get(ProcessColumn::StopGraceMs.as_ref())
            .map_err(StoreError::sqlite)?;
        let ready_kind: Option<String> = row
            .get(ProcessColumn::ReadyKind.as_ref())
            .map_err(StoreError::sqlite)?;
        let ready_target: Option<String> = row
            .get(ProcessColumn::ReadyTarget.as_ref())
            .map_err(StoreError::sqlite)?;
        let ready_timeout_ms: Option<i64> = row
            .get(ProcessColumn::ReadyTimeoutMs.as_ref())
            .map_err(StoreError::sqlite)?;
        let ready = match (ready_kind, ready_target, ready_timeout_ms) {
            (Some(kind), Some(target), Some(timeout_ms)) => Some(
                ReadyCheck::builder()
                    .probe(
                        ReadyProbe::from_stored(&kind, &target)
                            .map_err(|error| Field("readiness check").corrupt(error))?,
                    )
                    .timeout(Field(READY_TIMEOUT).positive(timeout_ms)?)
                    .build(),
            ),
            _ => None,
        };
        let name =
            ProcessName::try_new(name).map_err(|error| Field("process name").refused(&error))?;
        Ok(ProcessSpec::builder()
            .name(name)
            .command(
                CommandLine::try_new(command).map_err(|error| Field("command").refused(&error))?,
            )
            .working_dir(working_dir.map(PathBuf::from))
            .description(
                description
                    .map(Description::try_new)
                    .transpose()
                    .map_err(|error| Field("description").refused(&error))?,
            )
            .icon(
                icon.map(|name| name.parse())
                    .transpose()
                    .map_err(|error| Field("icon").refused(&error))?,
            )
            .environment(
                self.environments
                    .remove(&id)
                    .unwrap_or_else(Environment::empty),
            )
            .autostart(autostart)
            .restart(
                restart
                    .parse()
                    .map_err(|error| Field("restart policy").refused(&error))?,
            )
            .stop(
                StopPolicy::builder()
                    .signal(
                        stop_signal
                            .parse()
                            .map_err(|error| Field("stop signal").refused(&error))?,
                    )
                    .grace_period(Field(STOP_GRACE).grace(stop_grace_ms)?)
                    .build(),
            )
            .ready(ready)
            .ports(self.ports.remove(&id).unwrap_or_default())
            .after(self.after.remove(&id).unwrap_or_default())
            .build())
    }
}

/// One project's processes, reached inside one transaction.
#[derive(Clone, Copy)]
pub(super) struct StackRows<'a> {
    /// The transaction every statement runs in.
    conn: &'a Connection,
    /// The row id of the project.
    project_id: i64,
}

impl<'a> StackRows<'a> {
    /// The rows reached through `conn` of the project.
    pub(super) fn new(conn: &'a Connection, project_id: i64) -> Self {
        Self { conn, project_id }
    }

    /// Every start order of the project's processes, by process row id, each in
    /// the order it was listed, read in one query.
    ///
    /// # Errors
    /// Returns a database failure, or the refusal of a stored target that is
    /// not a usable name.
    fn after_of(&self) -> Result<HashMap<i64, StartAfter>, ConfigError> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT pa.process_id, pa.target FROM process_after pa \
                 JOIN processes p ON p.id = pa.process_id WHERE p.project_id = ?1 \
                 ORDER BY pa.process_id, pa.position",
            )
            .map_err(StoreError::sqlite)?;
        let mut rows = statement
            .query(params![self.project_id])
            .map_err(StoreError::sqlite)?;
        let mut targets: HashMap<i64, Vec<ProcessName>> = HashMap::new();
        while let Some(row) = rows.next().map_err(StoreError::sqlite)? {
            let process_id: i64 = row.get("process_id").map_err(StoreError::sqlite)?;
            let target: String = row.get("target").map_err(StoreError::sqlite)?;
            let target = ProcessName::try_new(target)
                .map_err(|error| Field(AFTER_TARGET).refused(&error))?;
            targets.entry(process_id).or_default().push(target);
        }
        Ok(targets
            .into_iter()
            .map(|(process_id, names)| (process_id, StartAfter::stored(names)))
            .collect())
    }

    /// Every declared port of the project's processes, by process row id, read in
    /// one query; a process holding more than it may declare reads as stored.
    fn ports_of(&self) -> Result<HashMap<i64, DeclaredPorts>, ConfigError> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT pp.process_id, pp.port FROM process_ports pp \
                 JOIN processes p ON p.id = pp.process_id WHERE p.project_id = ?1",
            )
            .map_err(StoreError::sqlite)?;
        let mut rows = statement
            .query(params![self.project_id])
            .map_err(StoreError::sqlite)?;
        let mut ports: HashMap<i64, BTreeSet<LocalPort>> = HashMap::new();
        while let Some(row) = rows.next().map_err(StoreError::sqlite)? {
            let process_id: i64 = row.get("process_id").map_err(StoreError::sqlite)?;
            let port: i64 = row.get("port").map_err(StoreError::sqlite)?;
            let port = u16::try_from(port)
                .map_err(|error| Field(DECLARED_PORT).refused(&error))
                .and_then(|port| {
                    LocalPort::try_new(port).map_err(|error| Field(DECLARED_PORT).refused(&error))
                })?;
            ports.entry(process_id).or_default().insert(port);
        }
        Ok(ports
            .into_iter()
            .map(|(process_id, ports)| (process_id, DeclaredPorts::stored(ports)))
            .collect())
    }

    /// Every variable of the project's processes, by process row id, read in one
    /// query.
    fn environments_of(&self) -> Result<HashMap<i64, Environment>, ConfigError> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT e.process_id, e.name, e.value FROM process_env e \
                 JOIN processes p ON p.id = e.process_id WHERE p.project_id = ?1",
            )
            .map_err(StoreError::sqlite)?;
        let mut rows = statement
            .query(params![self.project_id])
            .map_err(StoreError::sqlite)?;
        let mut environments: HashMap<i64, Environment> = HashMap::new();
        while let Some(row) = rows.next().map_err(StoreError::sqlite)? {
            let process_id: i64 = row.get("process_id").map_err(StoreError::sqlite)?;
            let name: String = row.get("name").map_err(StoreError::sqlite)?;
            let value: String = row.get("value").map_err(StoreError::sqlite)?;
            let name =
                EnvName::try_new(name).map_err(|error| Field("variable name").refused(&error))?;
            let value = EnvValue::try_new(value)
                .map_err(|error| Field("variable value").refused(&error))?;
            let environment = environments
                .remove(&process_id)
                .unwrap_or_else(Environment::empty)
                .with_var(name, value);
            environments.insert(process_id, environment);
        }
        Ok(environments)
    }

    /// How many processes the project holds, readable or not.
    fn process_count(&self) -> Result<usize, ConfigError> {
        let count: i64 = self
            .conn
            .query_row(
                &format!(
                    "SELECT COUNT(*) FROM {PROCESSES} WHERE {} = ?1",
                    ProcessColumn::ProjectId.as_ref()
                ),
                params![self.project_id],
                |row| row.get(0),
            )
            .map_err(StoreError::sqlite)?;
        usize::try_from(count).map_err(|error| Field("process count").refused(&error))
    }

    /// Inserts `spec` into the project.
    ///
    /// # Errors
    /// Returns [`ConfigError::DuplicateProcessName`] when its name's key is taken.
    fn insert_process(&self, spec: &ProcessSpec) -> Result<(), ConfigError> {
        let written = ProcessColumn::written();
        let process_id: i64 = self
            .conn
            .query_row(
                &format!(
                    "INSERT INTO {PROCESSES} ({}) VALUES ({}) RETURNING {}",
                    written.written(ColumnForm::Name, SqlList::Commas),
                    written.written(ColumnForm::Param, SqlList::Commas),
                    ProcessColumn::Id.as_ref()
                ),
                self.process_values(spec)?.params().as_slice(),
                |row| row.get(0),
            )
            .map_err(|error| {
                if Self::is_unique_violation(&error) {
                    ConfigError::DuplicateProcessName {
                        name: spec.name().clone(),
                    }
                } else {
                    StoreError::sqlite(error)
                }
            })?;
        self.insert_environment(process_id, spec)?;
        self.insert_ports(process_id, spec)?;
        self.insert_after(process_id, spec)
    }

    /// Overwrites the definition of the process whose name shares `spec`'s key,
    /// keeping its row id, so its place in the stack stays.
    fn update_process(&self, spec: &ProcessSpec) -> Result<(), ConfigError> {
        let process_id: i64 = self
            .conn
            .query_row(
                &format!(
                    "UPDATE {PROCESSES} SET {} WHERE {} RETURNING {}",
                    ProcessColumn::definition().written(ColumnForm::Equals, SqlList::Commas),
                    ProcessColumn::row_key().written(ColumnForm::Equals, SqlList::And),
                    ProcessColumn::Id.as_ref()
                ),
                self.process_values(spec)?.params().as_slice(),
                |row| row.get(0),
            )
            .map_err(StoreError::sqlite)?;
        self.conn
            .execute("DELETE FROM process_env WHERE process_id = ?1", params![
                process_id
            ])
            .map_err(StoreError::sqlite)?;
        self.conn
            .execute("DELETE FROM process_ports WHERE process_id = ?1", params![
                process_id
            ])
            .map_err(StoreError::sqlite)?;
        self.conn
            .execute("DELETE FROM process_after WHERE process_id = ?1", params![
                process_id
            ])
            .map_err(StoreError::sqlite)?;
        self.insert_environment(process_id, spec)?;
        self.insert_ports(process_id, spec)?;
        self.insert_after(process_id, spec)
    }

    /// Deletes the process whose name shares `name`'s key; its variables cascade.
    fn delete_process(&self, name: &ProcessName) -> Result<(), ConfigError> {
        self.conn
            .execute(
                &format!(
                    "DELETE FROM {PROCESSES} WHERE {} = ?1 AND {} = ?2",
                    ProcessColumn::ProjectId.as_ref(),
                    ProcessColumn::NameKey.as_ref()
                ),
                params![self.project_id, name.key()],
            )
            .map_err(StoreError::sqlite)?;
        Ok(())
    }

    /// Moves the stack of the project to the store's next revision,
    /// inside the caller's write transaction.
    ///
    /// # Errors
    /// Returns a storage failure when the revision cannot be written.
    fn bump_revision(&self) -> Result<(), ConfigError> {
        self.conn
            .execute(
                "UPDATE stack_revision_counter SET value = value + 1 WHERE id = 1",
                [],
            )
            .map_err(StoreError::sqlite)?;
        self.conn
            .execute(
                "UPDATE projects SET stack_revision = \
             (SELECT value FROM stack_revision_counter WHERE id = 1) WHERE id = ?1",
                params![self.project_id],
            )
            .map_err(StoreError::sqlite)?;
        Ok(())
    }

    /// Whether `error` is a `UNIQUE` constraint failure.
    fn is_unique_violation(error: &SqliteError) -> bool {
        error.sqlite_extended_error_code() == Some(ffi::SQLITE_CONSTRAINT_UNIQUE)
    }

    /// The spec in `processes` whose name shares `name`'s key.
    fn named<'s>(processes: &'s [ProcessSpec], name: &ProcessName) -> Option<&'s ProcessSpec> {
        let key = name.key();
        processes.iter().find(|spec| spec.name().key() == key)
    }

    /// The text a path column holds.
    ///
    /// # Errors
    /// Returns a storage failure for a path that is not UTF-8.
    fn path_text(path: &Path) -> Result<&str, ConfigError> {
        path.to_str()
            .ok_or_else(|| StoreError::NotUtf8(path.to_path_buf()).into())
    }

    /// Selects the columns [`ProcessParts::process`] reads by name.
    fn select_process() -> String {
        format!(
            "SELECT {} FROM {PROCESSES}",
            ProcessColumn::read().written(ColumnForm::Name, SqlList::Commas)
        )
    }

    /// Writes `spec`'s start order for the process row `process_id`.
    ///
    /// # Errors
    /// Returns a database failure.
    fn insert_after(&self, process_id: i64, spec: &ProcessSpec) -> Result<(), ConfigError> {
        let mut statement = self
            .conn
            .prepare("INSERT INTO process_after (process_id, position, target) VALUES (?1, ?2, ?3)")
            .map_err(StoreError::sqlite)?;
        for (position, target) in spec.after().iter().enumerate() {
            let position =
                i64::try_from(position).map_err(|error| Field(AFTER_TARGET).refused(&error))?;
            statement
                .execute(params![process_id, position, target.as_ref()])
                .map_err(StoreError::sqlite)?;
        }
        Ok(())
    }

    /// Writes `spec`'s declared ports for the process row `process_id`.
    fn insert_ports(&self, process_id: i64, spec: &ProcessSpec) -> Result<(), ConfigError> {
        let mut statement = self
            .conn
            .prepare("INSERT INTO process_ports (process_id, port) VALUES (?1, ?2)")
            .map_err(StoreError::sqlite)?;
        for port in spec.ports() {
            statement
                .execute(params![process_id, port.into_inner()])
                .map_err(StoreError::sqlite)?;
        }
        Ok(())
    }

    /// Writes `spec`'s variables for the process row `process_id`.
    fn insert_environment(&self, process_id: i64, spec: &ProcessSpec) -> Result<(), ConfigError> {
        let mut statement = self
            .conn
            .prepare("INSERT INTO process_env (process_id, name, value) VALUES (?1, ?2, ?3)")
            .map_err(StoreError::sqlite)?;
        for (name, value) in spec.environment().vars() {
            statement
                .execute(params![process_id, name.as_ref(), value.as_ref()])
                .map_err(StoreError::sqlite)?;
        }
        Ok(())
    }

    /// The row `spec` is stored as in the project.
    ///
    /// # Errors
    /// Returns a storage failure for a working directory that is not UTF-8, or
    /// [`ConfigError::TooLarge`] for a duration too long to store.
    fn process_row(&self, spec: &ProcessSpec) -> Result<ProcessRow, ConfigError> {
        let working_dir = spec
            .working_dir()
            .as_deref()
            .map(Self::path_text)
            .transpose()?
            .map(str::to_owned);
        let ready = spec
            .ready()
            .as_ref()
            .map(|check| {
                let (kind, target) = check.probe().stored();
                Field(READY_TIMEOUT)
                    .millis(check.timeout().into_inner())
                    .map(|timeout| (kind.to_string(), target, timeout))
            })
            .transpose()?;
        let (ready_kind, ready_target, ready_timeout_ms) = match ready {
            Some((kind, target, timeout)) => (Some(kind), Some(target), Some(timeout)),
            None => (None, None, None),
        };
        Ok(ProcessRow::builder()
            .project_id(self.project_id)
            .name_key(spec.name().key())
            .name(spec.name().to_string())
            .command(spec.command().clone().into_inner())
            .working_dir(working_dir)
            .description(spec.description().clone().map(Description::into_inner))
            .autostart(*spec.autostart())
            .restart(spec.restart().to_string())
            .stop_signal(spec.stop().signal().to_string())
            .stop_grace_ms(Field(STOP_GRACE).millis(spec.stop().grace_period().into_inner())?)
            .ready_kind(ready_kind)
            .ready_target(ready_target)
            .ready_timeout_ms(ready_timeout_ms)
            .icon(spec.icon().map(|icon| icon.to_string()))
            .build())
    }

    /// What an insert or update of `spec` binds: a value for every column it
    /// writes, the row key and the definition.
    ///
    /// # Errors
    /// Returns what [`Self::process_row`] does.
    fn process_values(&self, spec: &ProcessSpec) -> Result<RowValues, ConfigError> {
        Ok(RowValues::of(
            &ProcessColumn::written(),
            &self.process_row(spec)?,
        ))
    }

    /// Writes `idle_stop` as the project's own, or clears it.
    ///
    /// # Errors
    /// Returns [`ConfigError::TooLarge`] for a duration too long to store, or a
    /// storage failure.
    fn store_idle_stop(&self, idle_stop: Option<&IdleStop>) -> Result<(), ConfigError> {
        let (kind, millis) = match idle_stop.map(IdleStopKind::columns).transpose()? {
            Some((kind, millis)) => (Some(kind.to_string()), millis),
            None => (None, None),
        };
        self.conn
            .execute(
                "UPDATE projects SET idle_stop_kind = ?1, idle_stop_ms = ?2 WHERE id = ?3",
                params![kind, millis, self.project_id],
            )
            .map_err(StoreError::sqlite)?;
        Ok(())
    }

    /// The stack of these processes, in `project`, in insertion order.
    fn stack_of(&self, project: Project) -> Result<Stack, ConfigError> {
        let mut parts = ProcessParts {
            environments: self.environments_of()?,
            ports: self.ports_of()?,
            after: self.after_of()?,
        };
        let mut statement = self
            .conn
            .prepare(&format!(
                "{} WHERE {} = ?1 ORDER BY {}",
                Self::select_process(),
                ProcessColumn::ProjectId.as_ref(),
                ProcessColumn::Id.as_ref()
            ))
            .map_err(StoreError::sqlite)?;
        let mut rows = statement
            .query(params![self.project_id])
            .map_err(StoreError::sqlite)?;
        let mut processes = Vec::new();
        while let Some(row) = rows.next().map_err(StoreError::sqlite)? {
            processes.push(parts.process(row)?);
        }
        Ok(Stack::builder()
            .project(project)
            .processes(processes)
            .build())
    }

    /// Refuses a write that leaves `project`'s start order broken, read back
    /// inside the caller's transaction, which a refusal rolls back.
    ///
    /// # Errors
    /// Returns the [`StartOrderError`] the stack's order breaks with.
    fn check_order(&self, project: Project) -> Result<(), ConfigError> {
        Ok(self.stack_of(project)?.check_order()?)
    }
}

impl StackReader for SqliteStore {
    fn stack(&self, root: &ProjectRoot) -> Result<Option<Stack>, ConfigError> {
        self.read(|conn| {
            ProjectRows::new(conn)
                .find(root)?
                .map(|(project_id, project)| StackRows::new(conn, project_id).stack_of(project))
                .transpose()
        })
    }

    fn stack_revision(&self, root: &ProjectRoot) -> Result<Option<StackRevision>, ConfigError> {
        self.read(|conn| {
            conn.query_row(
                "SELECT stack_revision FROM projects WHERE root = ?1",
                params![ProjectRows::root_text(root)?],
                |row| row.get(0),
            )
            .optional()
            .map(|revision| revision.map(StackRevision::new))
            .map_err(StoreError::sqlite)
        })
    }
}

impl StackStore for SqliteStore {
    /// A new project's revision moves too, so one removed and registered
    /// again never comes back at a revision it had.
    fn register(&self, root: &ProjectRoot, author: &Author) -> Result<Registration, ConfigError> {
        self.write(|conn| {
            let (project_id, registration) = ProjectRows::new(conn).register(root, true)?;
            let rows = StackRows::new(conn, project_id);
            if !*registration.newly_registered() {
                return Ok(registration);
            }
            rows.bump_revision()?;
            let project = registration.project();
            EditLogRows::new(conn).record_edit(project_id, &StackEdit::Registered {
                author: author.clone(),
                name: project.name().clone(),
                root: project.root().clone(),
            })?;
            Ok(registration)
        })
    }

    fn add_process(
        &self,
        root: &ProjectRoot,
        spec: &ProcessSpec,
        author: &Author,
    ) -> Result<Registration, ConfigError> {
        self.write(|conn| {
            spec.check_caps()?;
            let (project_id, registration) = ProjectRows::new(conn).register(root, false)?;
            let rows = StackRows::new(conn, project_id);
            Stack::check_count(rows.process_count()? + 1)?;
            rows.insert_process(spec)?;
            rows.check_order(registration.project().clone())?;
            rows.bump_revision()?;
            EditLogRows::new(conn).record_edit(project_id, &StackEdit::Added {
                author: author.clone(),
                spec: spec.clone(),
            })?;
            Ok(registration)
        })
    }

    fn change_process(
        &self,
        root: &ProjectRoot,
        name: &ProcessName,
        change: &ProcessChange,
        author: &Author,
    ) -> Result<AppliedChange, ConfigError> {
        self.write(|conn| {
            let (project_id, project) = ProjectRows::new(conn).require(root)?;
            let rows = StackRows::new(conn, project_id);
            let before = rows.stack_of(project.clone())?.require(name)?.clone();
            let changed = before.clone().with_change(change)?;
            let fields = before.differing_fields(&changed);
            if fields.is_empty() {
                return Ok(AppliedChange::builder()
                    .spec(changed)
                    .changed(false)
                    .build());
            }
            rows.update_process(&changed)?;
            rows.check_order(project)?;
            rows.bump_revision()?;
            EditLogRows::new(conn).record_edit(project_id, &StackEdit::Changed {
                author: author.clone(),
                fields,
                spec: changed.clone(),
            })?;
            Ok(AppliedChange::builder().spec(changed).changed(true).build())
        })
    }

    fn remove_process(
        &self,
        root: &ProjectRoot,
        name: &ProcessName,
        author: &Author,
    ) -> Result<ProcessSpec, ConfigError> {
        self.write(|conn| {
            let (project_id, project) = ProjectRows::new(conn).require(root)?;
            let rows = StackRows::new(conn, project_id);
            let stack = rows.stack_of(project)?;
            let removed = stack.require(name)?.clone();
            let dependents = stack.dependents_of(name);
            if !dependents.is_empty() {
                return Err(StartOrderError::Needed {
                    name: removed.name().clone(),
                    dependents,
                }
                .into());
            }
            rows.delete_process(name)?;
            rows.bump_revision()?;
            EditLogRows::new(conn).record_edit(project_id, &StackEdit::Removed {
                author: author.clone(),
                name: removed.name().clone(),
            })?;
            Ok(removed)
        })
    }

    fn import(
        &self,
        root: &ProjectRoot,
        processes: &[ProcessSpec],
        mode: ImportMode,
    ) -> Result<(Registration, ImportPlan), ConfigError> {
        self.write(|conn| {
            let (project_id, registration) = ProjectRows::new(conn).register(root, false)?;
            let rows = StackRows::new(conn, project_id);
            let project: Project = registration.project().clone();
            let plan = rows
                .stack_of(project.clone())?
                .plan_import(processes, mode)?;
            for name in plan.removed() {
                rows.delete_process(name)?;
            }
            for name in plan.updated() {
                if let Some(spec) = StackRows::named(processes, name) {
                    rows.update_process(spec)?;
                }
            }
            for name in plan.added() {
                if let Some(spec) = StackRows::named(processes, name) {
                    rows.insert_process(spec)?;
                }
            }
            rows.check_order(project)?;
            rows.bump_revision()?;
            Ok((registration, plan))
        })
    }

    fn set_idle_stop(
        &self,
        root: &ProjectRoot,
        idle_stop: Option<IdleStop>,
    ) -> Result<Project, ConfigError> {
        self.write(|conn| {
            let (project_id, _) = ProjectRows::new(conn).require(root)?;
            let rows = StackRows::new(conn, project_id);
            rows.store_idle_stop(idle_stop.as_ref())?;
            rows.bump_revision()?;
            Ok(ProjectRows::new(conn).require(root)?.1)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, time::Duration};

    use muster_domain::{
        config::{DECLARED_PORTS_MAX, ENV_VARS_MAX, FieldEdit, OverCap, PROCESSES_MAX},
        port::{ProjectStore, SettingsReader, StackEditLog},
        process::{ProcessIcon, RestartPolicy, StopSignal},
        value::{ENV_VALUE_MAX_CHARS, PROCESS_NAME_MAX_CHARS, PositiveDuration},
    };
    use tempfile::TempDir;

    use super::*;
    use crate::test_support::{fresh_store, spec};

    /// `café` with a precomposed `é`.
    const CAFE_COMPOSED: &str = "caf\u{e9}";
    /// `café` with `e` and a combining acute accent.
    const CAFE_DECOMPOSED: &str = "cafe\u{301}";

    /// The `shop` folder under `scratch`, created, as a project root.
    fn root(scratch: &TempDir) -> ProjectRoot {
        let dir = scratch.path().join("shop");
        fs::create_dir_all(&dir).unwrap();
        ProjectRoot::try_new(dir.canonicalize().unwrap()).unwrap()
    }

    /// The process name `raw`.
    fn name(raw: &str) -> ProcessName {
        ProcessName::try_new(raw).unwrap()
    }

    /// A `web` process with every optional field set.
    fn full_spec() -> ProcessSpec {
        spec("web", "npm run dev")
            .with_working_dir(Some(PathBuf::from("frontend")))
            .with_description(Some(Description::try_new("Vite dev server").unwrap()))
            .with_icon(Some(ProcessIcon::Vite))
            .with_environment(
                Environment::empty()
                    .with_var(
                        EnvName::try_new("PORT").unwrap(),
                        EnvValue::try_new("5173").unwrap(),
                    )
                    .with_var(
                        EnvName::try_new("EMPTY").unwrap(),
                        EnvValue::try_new("").unwrap(),
                    ),
            )
            .with_autostart(true)
            .with_restart(RestartPolicy::OnFailure)
            .with_ports(DeclaredPorts::of([LocalPort::try_new(5173).unwrap()]).unwrap())
    }

    /// The names of `stack`'s processes, in stack order.
    fn names_of(stack: &Stack) -> Vec<String> {
        stack.names().iter().map(ToString::to_string).collect()
    }

    /// A readiness check on local port 3000.
    fn port_check() -> ReadyCheck {
        ReadyCheck::builder()
            .probe(ReadyProbe::from_stored("port", "3000").unwrap())
            .timeout(Field(READY_TIMEOUT).positive(30_000).unwrap())
            .build()
    }

    /// The readiness target stored for `process`, read straight from its row.
    fn ready_target(store: &SqliteStore, process: &str) -> Option<String> {
        store
            .read(|conn| {
                conn.query_row(
                    "SELECT ready_target FROM processes WHERE name = ?1",
                    params![process],
                    |row| row.get(0),
                )
                .map_err(StoreError::sqlite)
            })
            .unwrap()
    }

    #[test]
    fn a_definition_round_trips_in_insertion_order() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);
        assert_eq!(store.stack(&root).unwrap(), None, "not registered yet");

        store
            .add_process(&root, &full_spec(), &Author::human())
            .unwrap();
        store
            .add_process(&root, &spec("api", "cargo run"), &Author::human())
            .unwrap();
        store
            .add_process(&root, &spec("db", "postgres"), &Author::human())
            .unwrap();

        let stack = store.stack(&root).unwrap().unwrap();
        assert_eq!(names_of(&stack), ["web", "api", "db"]);
        assert_eq!(stack.processes()[0], full_spec());
        assert_eq!(stack.project().root(), &root);
    }

    /// A stored relative working directory that climbs out of the root, as a
    /// hand edit makes, leaves the project readable: that process reads as
    /// unconfined, its neighbour as stored, and a change or a removal of it
    /// lands.
    #[test]
    fn a_stored_working_dir_climbing_out_of_the_root_reads_unconfined() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);
        store
            .add_process(&root, &full_spec(), &Author::human())
            .unwrap();
        store
            .add_process(&root, &spec("api", "cargo run"), &Author::human())
            .unwrap();
        let stored = |dir: &str| {
            store
                .write(|conn| {
                    conn.execute(
                        "UPDATE processes SET working_dir = ?1 WHERE name = 'web'",
                        params![dir],
                    )
                    .map_err(StoreError::sqlite)
                })
                .unwrap();
            store.stack(&root).unwrap().unwrap()
        };

        for escaping in ["../../../../etc", "a/../..", ""] {
            let stack = stored(escaping);
            let web = stack.process(&name("web")).unwrap();
            assert_eq!(
                web.unconfined_dir().map(|dir| dir.dir().clone()),
                Some(PathBuf::from(escaping))
            );
            assert_eq!(stack.process(&name("api")).unwrap().unconfined_dir(), None);
        }
        for reads in ["frontend/../src", "/srv/elsewhere"] {
            assert_eq!(
                stored(reads).processes()[0].unconfined_dir(),
                None,
                "{reads}"
            );
        }

        stored("../..");
        let cleared = ProcessChange::builder()
            .working_dir(FieldEdit::Clear)
            .build();
        let changed = store
            .change_process(&root, &name("web"), &cleared, &Author::human())
            .unwrap();
        assert!(changed.changed());
        assert_eq!(changed.spec().unconfined_dir(), None);
        stored("../..");
        store
            .remove_process(&root, &name("web"), &Author::human())
            .unwrap();
        assert_eq!(names_of(&store.stack(&root).unwrap().unwrap()), ["api"]);
    }

    /// Rows written before the caps, as raw SQL stands in for here, keep the
    /// project readable: a value past 8 KiB, more than the most variables
    /// and a name past the cap each read as stored with the cap named, the
    /// neighbour reads clean, an unrelated change and a repairing one land,
    /// and the over-long name is removed by that name.
    #[test]
    fn rows_stored_past_a_cap_read_and_repair() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);
        for process in ["web", "crowded", "api"] {
            store
                .add_process(&root, &spec(process, "true"), &Author::human())
                .unwrap();
        }
        let overlong = "n".repeat(PROCESS_NAME_MAX_CHARS + 1);
        store
            .write(|conn| {
                let id_of = |process: &str| -> Result<i64, ConfigError> {
                    conn.query_row(
                        "SELECT id FROM processes WHERE name = ?1",
                        params![process],
                        |row| row.get(0),
                    )
                    .map_err(StoreError::sqlite)
                };
                let insert = |id: i64, var: &str, value: &str| {
                    conn.execute(
                        "INSERT INTO process_env (process_id, name, value) VALUES (?1, ?2, ?3)",
                        params![id, var, value],
                    )
                    .map_err(StoreError::sqlite)
                };
                insert(id_of("web")?, "CERT", &"v".repeat(ENV_VALUE_MAX_CHARS + 1))?;
                let crowded = id_of("crowded")?;
                for index in 0..=ENV_VARS_MAX {
                    insert(crowded, &format!("V{index}"), "1")?;
                }
                conn.execute(
                    "UPDATE processes SET name = ?1, name_key = ?1 WHERE name = 'api'",
                    params![overlong],
                )
                .map_err(StoreError::sqlite)
            })
            .unwrap();

        let stack = store.stack(&root).unwrap().unwrap();
        let over = |process: &str| stack.process(&name(process)).unwrap().over_cap();
        assert!(matches!(over("web"), Some(OverCap::VarValue { .. })));
        assert!(
            matches!(over("crowded"), Some(OverCap::Vars { found }) if found == ENV_VARS_MAX + 1)
        );
        assert!(matches!(over(&overlong), Some(OverCap::Name { .. })));

        let described = ProcessChange::builder()
            .description(FieldEdit::Set(Description::try_new("kept").unwrap()))
            .build();
        let kept = store
            .change_process(&root, &name("web"), &described, &Author::human())
            .unwrap();
        assert!(kept.changed());
        assert!(matches!(
            kept.spec().over_cap(),
            Some(OverCap::VarValue { .. })
        ));
        let unset = ProcessChange::builder()
            .unset_env(vec![EnvName::try_new("CERT").unwrap()])
            .build();
        let repaired = store
            .change_process(&root, &name("web"), &unset, &Author::human())
            .unwrap();
        assert_eq!(repaired.spec().over_cap(), None);
        let grow = ProcessChange::builder()
            .set_env(vec![(
                EnvName::try_new("EXTRA").unwrap(),
                EnvValue::try_new("1").unwrap(),
            )])
            .build();
        assert!(matches!(
            store.change_process(&root, &name("crowded"), &grow, &Author::human()),
            Err(ConfigError::OverCap { .. })
        ));
        store
            .remove_process(&root, &name(&overlong), &Author::human())
            .unwrap();
        assert_eq!(names_of(&store.stack(&root).unwrap().unwrap()), [
            "web", "crowded"
        ]);
    }

    /// A new process past a cap is refused, by an add or an import, naming
    /// the process and the cap, and nothing is written.
    #[test]
    fn a_new_process_past_a_cap_is_refused() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);
        let long = spec("web", "true").with_environment(Environment::of([(
            EnvName::try_new("CERT").unwrap(),
            EnvValue::try_new("v".repeat(ENV_VALUE_MAX_CHARS + 1)).unwrap(),
        )]));

        let added = store
            .add_process(&root, &long, &Author::human())
            .unwrap_err();
        let imported = store.import(&root, &[long], ImportMode::Merge).unwrap_err();

        for refused in [added, imported] {
            assert!(
                refused
                    .to_string()
                    .starts_with("'web': variable 'CERT' is 8193 characters"),
                "{refused}"
            );
        }
        assert!(store.stack(&root).unwrap().is_none());
    }

    /// A hand-edited row a validator's own rule refuses names that rule in
    /// words when the stack is read.
    #[test]
    fn a_hand_edited_row_names_the_rule_it_breaks() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);
        store
            .add_process(&root, &full_spec(), &Author::human())
            .unwrap();
        let read_after = |sql: &str| {
            store
                .write(|conn| conn.execute_batch(sql).map_err(StoreError::sqlite))
                .unwrap();
            store.stack(&root).unwrap_err().to_string()
        };

        assert_eq!(
            read_after("UPDATE process_env SET name = 'MUSTER_' || name"),
            "stored variable name is invalid: it is empty, holds '=' or NUL, or starts with \
             MUSTER_"
        );
        assert_eq!(
            read_after("DELETE FROM process_env; UPDATE processes SET name = 'web' || char(7)"),
            "stored process name is invalid: it holds a control or format character"
        );
    }

    /// A declared port the schema check was bypassed for is refused on read
    /// with a sentence naming the rule.
    #[test]
    fn a_hand_edited_port_past_the_schema_names_the_rule() {
        for (port, reason) in [
            ("0", "it is not a port from 1 to 65535"),
            ("70000", "it is out of range"),
        ] {
            let (store, scratch) = fresh_store();
            let root = root(&scratch);
            store
                .add_process(&root, &full_spec(), &Author::human())
                .unwrap();
            store
                .write(|conn| {
                    conn.execute_batch(&format!(
                        "PRAGMA ignore_check_constraints = ON;
                         UPDATE process_ports SET port = {port};
                         PRAGMA ignore_check_constraints = OFF;"
                    ))
                    .map_err(StoreError::sqlite)
                })
                .unwrap();

            assert_eq!(
                store.stack(&root).unwrap_err().to_string(),
                format!("stored declared port is invalid: {reason}"),
                "{port}"
            );
        }
    }

    /// More declared ports than a process may have, written past muster,
    /// read as stored: the project still reads, only that process names the
    /// cap, and replacing its ports repairs it.
    #[test]
    fn a_hand_edited_port_count_past_the_limit_refuses_only_its_process() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);
        for spec in [full_spec(), spec("api", "cargo run")] {
            store.add_process(&root, &spec, &Author::human()).unwrap();
        }
        let added = DECLARED_PORTS_MAX + 1;
        store
            .write(|conn| {
                conn.execute(
                    "WITH RECURSIVE n(port) AS (SELECT 1 UNION ALL SELECT port + 1 FROM n \
                     WHERE port < ?1) INSERT INTO process_ports (process_id, port) \
                     SELECT (SELECT id FROM processes WHERE name = 'web'), port FROM n",
                    params![i64::try_from(added).unwrap()],
                )
                .map_err(StoreError::sqlite)
            })
            .unwrap();

        let stack = store.stack(&root).unwrap().unwrap();
        let over = |process: &str| stack.process(&name(process)).unwrap().over_cap();
        assert_eq!(
            over("web"),
            Some(OverCap::Ports { found: added + 1 }),
            "the full spec's own port counts too"
        );
        assert_eq!(over("api"), None);

        let cleared = ProcessChange::builder()
            .ports(Some(DeclaredPorts::default()))
            .build();
        let repaired = store
            .change_process(&root, &name("web"), &cleared, &Author::human())
            .unwrap();
        assert_eq!(repaired.spec().over_cap(), None);
    }

    #[test]
    fn a_name_taken_by_nfc_key_is_refused() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);
        store
            .add_process(&root, &spec(CAFE_COMPOSED, "true"), &Author::human())
            .unwrap();

        let error = store
            .add_process(&root, &spec(CAFE_DECOMPOSED, "false"), &Author::human())
            .unwrap_err();

        assert!(matches!(
            error,
            ConfigError::DuplicateProcessName { name } if name.as_ref() == CAFE_DECOMPOSED
        ));
        assert_eq!(store.stack(&root).unwrap().unwrap().processes().len(), 1);
    }

    /// A change rewrites the definition in place: its order, its variables
    /// and its readiness check stay where the change does not touch them.
    #[test]
    fn a_change_keeps_order_and_readiness() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);
        store
            .add_process(
                &root,
                &full_spec().with_ready(Some(port_check())),
                &Author::human(),
            )
            .unwrap();
        store
            .add_process(&root, &spec("api", "cargo run"), &Author::human())
            .unwrap();
        let change = ProcessChange::builder()
            .command(Some(CommandLine::try_new("pnpm dev").unwrap()))
            .working_dir(FieldEdit::Clear)
            .unset_env(vec![EnvName::try_new("EMPTY").unwrap()])
            .stop_signal(Some(StopSignal::Interrupt))
            .build();

        let applied = store
            .change_process(&root, &name("web"), &change, &Author::human())
            .unwrap();
        let changed = applied.spec().clone();

        assert!(applied.changed());
        assert_eq!(
            changed,
            full_spec()
                .with_ready(Some(port_check()))
                .with_change(&change)
                .unwrap()
        );
        let stack = store.stack(&root).unwrap().unwrap();
        assert_eq!(names_of(&stack), ["web", "api"]);
        assert_eq!(stack.processes()[0], changed);
        assert_eq!(ready_target(&store, "web").as_deref(), Some("3000"));
    }

    /// Each readiness probe is written and read back, and a change sets,
    /// replaces and clears it.
    #[test]
    fn a_readiness_check_is_stored_and_changed() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);
        let check = |kind: &str, target: &str| {
            ReadyCheck::builder()
                .probe(ReadyProbe::from_stored(kind, target).unwrap())
                .timeout(Field(READY_TIMEOUT).positive(60_000).unwrap())
                .build()
        };
        let regex = check("regex", r"ready in \d+ms");
        store
            .add_process(
                &root,
                &spec("web", "npm run dev").with_ready(Some(regex.clone())),
                &Author::human(),
            )
            .unwrap();
        assert_eq!(
            store.stack(&root).unwrap().unwrap().processes()[0].ready(),
            &Some(regex)
        );

        let http = check("http", "http://localhost:3000/health");
        let set = ProcessChange::builder()
            .ready(FieldEdit::Set(http.clone()))
            .build();
        assert_eq!(
            store
                .change_process(&root, &name("web"), &set, &Author::human())
                .unwrap()
                .spec()
                .ready(),
            &Some(http)
        );

        let clear = ProcessChange::builder().ready(FieldEdit::Clear).build();
        store
            .change_process(&root, &name("web"), &clear, &Author::human())
            .unwrap();
        assert_eq!(
            store.stack(&root).unwrap().unwrap().processes()[0].ready(),
            &None
        );
        assert_eq!(ready_target(&store, "web"), None);
    }

    /// An icon change sets and clears the stored icon, and a process stored
    /// with none reads with none.
    #[test]
    fn an_icon_change_sets_and_clears_the_stored_icon() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);
        store
            .add_process(&root, &spec("web", "npm run dev"), &Author::human())
            .unwrap();
        let icon_of = || *store.stack(&root).unwrap().unwrap().processes()[0].icon();
        assert_eq!(icon_of(), None);

        let set = ProcessChange::builder()
            .icon(FieldEdit::Set(ProcessIcon::Nodedotjs))
            .build();
        let changed = store
            .change_process(&root, &name("web"), &set, &Author::human())
            .unwrap();
        assert_eq!(*changed.spec().icon(), Some(ProcessIcon::Nodedotjs));
        assert_eq!(icon_of(), Some(ProcessIcon::Nodedotjs));

        let clear = ProcessChange::builder().icon(FieldEdit::Clear).build();
        store
            .change_process(&root, &name("web"), &clear, &Author::human())
            .unwrap();
        assert_eq!(icon_of(), None);
    }

    /// An icon name this binary does not know is refused on read, naming the
    /// column, rather than shown as none.
    #[test]
    fn a_stored_icon_this_binary_does_not_know_is_refused() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);
        store
            .add_process(&root, &spec("web", "npm run dev"), &Author::human())
            .unwrap();
        store
            .write(|conn| {
                conn.execute("UPDATE processes SET icon = 'cobol'", [])
                    .map_err(StoreError::sqlite)
            })
            .unwrap();

        let error = store.stack(&root).unwrap_err();

        assert!(
            matches!(&error, ConfigError::CorruptRow { what, .. } if what == "icon"),
            "{error}"
        );
    }

    /// A readiness timeout too long for a millisecond column is refused as
    /// the caller's input rather than wrapped, and writes nothing.
    #[test]
    fn a_readiness_timeout_too_large_to_store_is_refused() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);
        let endless = ReadyCheck::builder()
            .probe(ReadyProbe::from_stored("port", "3000").unwrap())
            .timeout(PositiveDuration::try_new(Duration::from_millis(u64::MAX)).unwrap())
            .build();

        let error = store
            .add_process(
                &root,
                &spec("web", "npm run dev").with_ready(Some(endless)),
                &Author::human(),
            )
            .unwrap_err();

        assert!(matches!(error, ConfigError::TooLarge { .. }), "{error}");
        assert!(store.stack(&root).unwrap().is_none());
    }

    #[test]
    fn changing_or_removing_an_unknown_process_names_the_valid_ones() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);
        let change = ProcessChange::builder().autostart(Some(true)).build();
        assert!(matches!(
            store.change_process(&root, &name("web"), &change, &Author::human()),
            Err(ConfigError::UnknownProject { root: refused }) if &refused == root.as_ref()
        ));
        store
            .add_process(&root, &spec("api", "cargo run"), &Author::human())
            .unwrap();

        for error in [
            store
                .change_process(&root, &name("web"), &change, &Author::human())
                .unwrap_err(),
            store
                .remove_process(&root, &name("web"), &Author::human())
                .unwrap_err(),
        ] {
            assert!(matches!(
                error,
                ConfigError::UnknownProcess { valid, .. } if valid == vec![name("api")]
            ));
        }
    }

    #[test]
    fn remove_returns_the_definition_and_keeps_the_project() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);
        store
            .add_process(&root, &full_spec(), &Author::human())
            .unwrap();

        let removed = store
            .remove_process(&root, &name("web"), &Author::human())
            .unwrap();

        assert_eq!(removed, full_spec());
        assert!(store.stack(&root).unwrap().unwrap().processes().is_empty());
        assert!(store.project_at(&root).unwrap().is_some());
    }

    /// A refused strict import writes nothing, not even the registration.
    #[test]
    fn a_strict_conflict_writes_nothing() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);

        let error = store
            .import(
                &root,
                &[spec("web", "a"), spec("web", "b")],
                ImportMode::Strict,
            )
            .unwrap_err();
        assert!(matches!(error, ConfigError::DuplicateProcessName { .. }));
        assert_eq!(store.project_at(&root).unwrap(), None);

        store
            .add_process(&root, &spec("web", "npm run dev"), &Author::human())
            .unwrap();
        let error = store
            .import(
                &root,
                &[spec("worker", "w"), spec("web", "x")],
                ImportMode::Strict,
            )
            .unwrap_err();
        assert!(
            matches!(error, ConfigError::ImportConflict { names } if names == vec![name("web")])
        );
        assert_eq!(names_of(&store.stack(&root).unwrap().unwrap()), ["web"]);
    }

    /// A project holds at most the maximum processes: one more add, or an
    /// import that would leave more, is refused naming the count, and nothing
    /// is written; a replace that leaves fewer still lands.
    #[test]
    fn a_project_holds_at_most_the_maximum_processes() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);
        let numbered = |index: usize| spec(&format!("p{index}"), "true");
        for index in 0..PROCESSES_MAX {
            store
                .add_process(&root, &numbered(index), &Author::human())
                .unwrap();
        }

        let added = store
            .add_process(&root, &numbered(PROCESSES_MAX), &Author::human())
            .unwrap_err();
        let imported = store
            .import(&root, &[numbered(PROCESSES_MAX)], ImportMode::Merge)
            .unwrap_err();

        for refused in [&added, &imported] {
            assert!(
                matches!(refused, ConfigError::TooManyProcesses { found } if *found == PROCESSES_MAX + 1),
                "{refused}"
            );
            assert!(refused.to_string().contains(&PROCESSES_MAX.to_string()));
        }
        assert_eq!(
            store.stack(&root).unwrap().unwrap().processes().len(),
            PROCESSES_MAX
        );
        store
            .import(&root, &[numbered(PROCESSES_MAX)], ImportMode::Replace)
            .unwrap();
        assert_eq!(names_of(&store.stack(&root).unwrap().unwrap()), [format!(
            "p{PROCESSES_MAX}"
        )]);
    }

    #[test]
    fn a_strict_import_registers_a_new_folder() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);

        let (registration, plan) = store
            .import(
                &root,
                &[full_spec(), spec("api", "cargo run")],
                ImportMode::Strict,
            )
            .unwrap();

        assert!(*registration.newly_registered());
        assert_eq!(*plan.added(), vec![name("web"), name("api")]);
        let stack = store.stack(&root).unwrap().unwrap();
        assert_eq!(stack.processes(), &vec![
            full_spec(),
            spec("api", "cargo run")
        ]);
    }

    /// Registering makes an empty project at a fresh revision, keeping an
    /// agent's registration in its edit log; registering it again finds it
    /// and writes nothing. The human's registration is not logged.
    #[test]
    fn registering_makes_an_empty_project_once() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);
        let agent = Author::agent("claude");

        let first = store.register(&root, &agent).unwrap();
        let revision = store.stack_revision(&root).unwrap();
        let again = store.register(&root, &agent).unwrap();

        assert!(*first.newly_registered());
        assert!(!*again.newly_registered());
        assert_eq!(again.project(), first.project());
        assert!(store.stack(&root).unwrap().unwrap().processes().is_empty());
        assert!(revision.is_some_and(|revision| revision.into_inner() > 0));
        assert_eq!(store.stack_revision(&root).unwrap(), revision);
        let messages: Vec<String> = store
            .edits(&root)
            .unwrap()
            .iter()
            .map(|edit| edit.message().clone())
            .collect();
        assert_eq!(messages, vec![format!(
            "agent claude registered {} as the project shop",
            root.as_ref().display()
        )]);

        let human = ProjectRoot::try_new(scratch.path().canonicalize().unwrap()).unwrap();
        assert!(matches!(
            store.register(&human, &Author::human()),
            Err(ConfigError::HoldsProject { .. })
        ));
        let other_dir = scratch.path().join("other");
        fs::create_dir_all(&other_dir).unwrap();
        let other = ProjectRoot::try_new(other_dir.canonicalize().unwrap()).unwrap();
        assert!(
            *store
                .register(&other, &Author::human())
                .unwrap()
                .newly_registered()
        );
        assert!(store.edits(&other).unwrap().is_empty());
    }

    /// A registration with no process re-checks in its own transaction that
    /// no project lies around its folder: a parent registered after the
    /// child was resolved refuses it, while an add still nests a project
    /// there on purpose.
    #[test]
    fn registering_inside_a_project_is_refused_in_the_write() {
        let (store, scratch) = fresh_store();
        let parent = root(&scratch);
        let child_dir = parent.as_ref().join("web");
        fs::create_dir_all(&child_dir).unwrap();
        let child = ProjectRoot::try_new(child_dir).unwrap();

        store.register(&parent, &Author::human()).unwrap();
        let refused = store.register(&child, &Author::human());

        assert!(
            matches!(&refused, Err(ConfigError::InsideProject { project, .. }) if project.as_ref() == "shop"),
            "{refused:?}"
        );
        assert!(store.stack(&child).unwrap().is_none());
        assert!(
            *store
                .add_process(&child, &spec("web", "true"), &Author::human())
                .unwrap()
                .newly_registered()
        );
    }

    /// Merge replaces same-named definitions in place, readiness included,
    /// and keeps the rest.
    #[test]
    fn a_merge_import_updates_in_place() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);
        store
            .add_process(
                &root,
                &spec("web", "npm run dev").with_ready(Some(port_check())),
                &Author::human(),
            )
            .unwrap();
        store
            .add_process(&root, &spec("api", "cargo run"), &Author::human())
            .unwrap();

        let (registration, plan) = store
            .import(
                &root,
                &[full_spec(), spec("worker", "bin/worker")],
                ImportMode::Merge,
            )
            .unwrap();

        assert!(!*registration.newly_registered());
        assert_eq!(*plan.updated(), vec![name("web")]);
        assert_eq!(*plan.added(), vec![name("worker")]);
        let stack = store.stack(&root).unwrap().unwrap();
        assert_eq!(names_of(&stack), ["web", "api", "worker"]);
        assert_eq!(stack.processes()[0], full_spec());
        assert_eq!(ready_target(&store, "web"), None);
    }

    /// Every write to a stack moves its revision, and a project removed and
    /// registered again never comes back at a revision it had.
    #[test]
    fn every_stack_write_moves_the_revision() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);
        assert_eq!(store.stack_revision(&root).unwrap(), None);
        let mut seen = Vec::new();
        let mut moved = |store: &SqliteStore| {
            let revision = store.stack_revision(&root).unwrap().unwrap();
            assert!(!seen.contains(&revision), "{revision} repeated");
            seen.push(revision);
        };

        store
            .add_process(&root, &spec("web", "npm run dev"), &Author::human())
            .unwrap();
        moved(&store);
        store
            .change_process(
                &root,
                &name("web"),
                &ProcessChange::builder()
                    .working_dir(FieldEdit::Set(PathBuf::from("frontend")))
                    .build(),
                &Author::human(),
            )
            .unwrap();
        moved(&store);
        store
            .import(&root, &[spec("api", "cargo run")], ImportMode::Merge)
            .unwrap();
        moved(&store);
        store
            .remove_process(&root, &name("api"), &Author::human())
            .unwrap();
        moved(&store);
        assert!(store.remove_project(&root).unwrap());
        assert_eq!(store.stack_revision(&root).unwrap(), None);
        store
            .add_process(&root, &spec("web", "npm run dev"), &Author::human())
            .unwrap();
        moved(&store);
    }

    /// A change that leaves every value as it was writes nothing: the
    /// revision stays and the edit log keeps no entry; a change that also
    /// moves one field logs only that one.
    #[test]
    fn a_change_logs_only_what_it_changed() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);
        let agent = Author::agent("claude");
        store
            .add_process(&root, &spec("web", "npm run dev"), &agent)
            .unwrap();
        let revision = store.stack_revision(&root).unwrap();
        let logged = store.edits(&root).unwrap().len();

        let same = ProcessChange::builder()
            .command(Some(CommandLine::try_new("npm run dev").unwrap()))
            .working_dir(FieldEdit::Clear)
            .build();
        let unchanged = store
            .change_process(&root, &name("web"), &same, &agent)
            .unwrap();
        assert!(!unchanged.changed());
        assert_eq!(store.stack_revision(&root).unwrap(), revision);
        assert_eq!(store.edits(&root).unwrap().len(), logged);

        let one = ProcessChange::builder()
            .command(Some(CommandLine::try_new("npm run dev").unwrap()))
            .autostart(Some(true))
            .build();
        assert!(
            store
                .change_process(&root, &name("web"), &one, &agent)
                .unwrap()
                .changed()
        );
        assert_ne!(store.stack_revision(&root).unwrap(), revision);
        assert_eq!(
            store.edits(&root).unwrap().last().unwrap().message(),
            "agent claude changed autostart of 'web'"
        );
    }

    /// The port `raw`.
    fn port(raw: u16) -> LocalPort {
        LocalPort::try_new(raw).unwrap()
    }

    /// The `process_ports` rows left in the database.
    fn port_rows(store: &SqliteStore) -> i64 {
        store
            .read(|conn| {
                conn.query_row("SELECT count(*) FROM process_ports", [], |row| row.get(0))
                    .map_err(StoreError::sqlite)
            })
            .unwrap()
    }

    /// A project's own idle stop is set, replaced and cleared, each write
    /// moving the revision; cleared, the project follows the setting.
    #[test]
    fn set_idle_stop_bumps_the_stack_revision_and_none_follows_the_setting() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);
        store
            .add_process(&root, &spec("web", "true"), &Author::human())
            .unwrap();
        let five: IdleStop = "5m".parse().unwrap();

        for idle_stop in [Some(five), Some(IdleStop::Never), None] {
            let before = store.stack_revision(&root).unwrap();

            let project = store.set_idle_stop(&root, idle_stop).unwrap();

            assert_eq!(*project.idle_stop(), idle_stop);
            assert_eq!(store.project_at(&root).unwrap().unwrap(), project);
            assert_eq!(
                store.stack(&root).unwrap().unwrap().project(),
                &project,
                "the stack carries it"
            );
            assert_ne!(store.stack_revision(&root).unwrap(), before);
        }
        let setting = *store.load().unwrap().idle_stop();
        assert_eq!(
            store
                .project_at(&root)
                .unwrap()
                .unwrap()
                .idle_stop_or(setting),
            setting
        );
    }

    #[test]
    fn set_idle_stop_on_an_unregistered_root_is_unknown_project() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);

        let refused = store.set_idle_stop(&root, Some(IdleStop::Never));

        assert!(
            matches!(&refused, Err(ConfigError::UnknownProject { root: refused }) if refused == root.as_ref()),
            "{refused:?}"
        );
        assert_eq!(store.project_at(&root).unwrap(), None);
    }

    /// The start order naming `raw`, in that order.
    fn after(raw: &[&str]) -> StartAfter {
        StartAfter::listed(raw.iter().map(|target| name(target))).unwrap()
    }

    /// The `process_after` rows left in the database.
    fn after_rows(store: &SqliteStore) -> i64 {
        store
            .read(|conn| {
                conn.query_row("SELECT count(*) FROM process_after", [], |row| row.get(0))
                    .map_err(StoreError::sqlite)
            })
            .unwrap()
    }

    /// The start order of the process `process` in the project at `root`.
    fn after_of_process(store: &SqliteStore, root: &ProjectRoot, process: &str) -> StartAfter {
        store
            .stack(root)
            .unwrap()
            .unwrap()
            .require(&name(process))
            .unwrap()
            .after()
            .clone()
    }

    /// A start order reads back in the order it was listed; a change
    /// replaces it, an empty one clears it, and its rows go with the process.
    #[test]
    fn a_start_order_round_trips_in_its_order_and_goes_with_its_process() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);
        for (process, waits_on) in [("db", &[][..]), ("cache", &[]), ("api", &["db", "cache"])] {
            store
                .add_process(
                    &root,
                    &spec(process, "true").with_after(after(waits_on)),
                    &Author::human(),
                )
                .unwrap();
        }
        assert_eq!(
            after_of_process(&store, &root, "api"),
            after(&["db", "cache"])
        );
        assert_eq!(after_rows(&store), 2);

        let reorder = ProcessChange::builder()
            .after(Some(after(&["cache", "db"])))
            .build();
        store
            .change_process(&root, &name("api"), &reorder, &Author::human())
            .unwrap();
        assert_eq!(
            after_of_process(&store, &root, "api"),
            after(&["cache", "db"])
        );

        let clear = ProcessChange::builder()
            .after(Some(StartAfter::default()))
            .build();
        assert!(
            store
                .change_process(&root, &name("api"), &clear, &Author::human())
                .unwrap()
                .changed()
        );
        assert!(after_of_process(&store, &root, "api").is_empty());
        assert_eq!(after_rows(&store), 0);

        store
            .change_process(&root, &name("api"), &reorder, &Author::human())
            .unwrap();
        assert!(store.remove_project(&root).unwrap());
        assert_eq!(after_rows(&store), 0);
    }

    /// A write naming a process the project lacks, or closing a loop, is
    /// refused and leaves the stack as it was; a process others start after
    /// is not removed while they name it, nor dropped by an import.
    #[test]
    fn a_write_breaking_the_start_order_is_refused_and_rolled_back() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);
        store
            .add_process(&root, &spec("db", "true"), &Author::human())
            .unwrap();
        store
            .add_process(
                &root,
                &spec("api", "true").with_after(after(&["db"])),
                &Author::human(),
            )
            .unwrap();

        let unknown = store
            .add_process(
                &root,
                &spec("web", "true").with_after(after(&["dbb"])),
                &Author::human(),
            )
            .unwrap_err();
        assert!(
            matches!(
                unknown,
                ConfigError::StartOrder(StartOrderError::Unknown { .. })
            ),
            "{unknown:?}"
        );
        assert_eq!(store.stack(&root).unwrap().unwrap().names(), [
            name("db"),
            name("api")
        ]);

        let looped = ProcessChange::builder()
            .after(Some(after(&["api"])))
            .build();
        let refused = store
            .change_process(&root, &name("db"), &looped, &Author::human())
            .unwrap_err();
        assert!(
            matches!(&refused, ConfigError::StartOrder(StartOrderError::Cycle { names }) if names == &[name("db"), name("api")]),
            "{refused:?}"
        );
        assert!(after_of_process(&store, &root, "db").is_empty());

        let needed = store
            .remove_process(&root, &name("db"), &Author::human())
            .unwrap_err();
        assert_eq!(
            needed.to_string(),
            "'db' is in the after of 'api'; take it out of there before removing it"
        );
        let dropped = store
            .import(
                &root,
                &[spec("api", "true").with_after(after(&["db"]))],
                ImportMode::Replace,
            )
            .unwrap_err();
        assert!(
            matches!(
                dropped,
                ConfigError::StartOrder(StartOrderError::Unknown { .. })
            ),
            "{dropped:?}"
        );
        assert_eq!(store.stack(&root).unwrap().unwrap().names(), [
            name("db"),
            name("api")
        ]);
    }

    /// Declared ports read back ascending whatever order they were given in,
    /// and their rows go with their process, removed alone or with its
    /// project.
    #[test]
    fn ports_round_trip_in_order_and_go_with_their_process() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);
        let ports = DeclaredPorts::of([port(5173), port(3000), port(8080)]).unwrap();
        store
            .add_process(
                &root,
                &spec("web", "npm run dev").with_ports(ports.clone()),
                &Author::human(),
            )
            .unwrap();
        store
            .add_process(
                &root,
                &spec("api", "cargo run").with_ports(DeclaredPorts::of([port(3000)]).unwrap()),
                &Author::human(),
            )
            .unwrap();

        let stack = store.stack(&root).unwrap().unwrap();
        assert_eq!(stack.processes()[0].ports(), &ports);
        assert_eq!(
            stack.processes()[0]
                .ports()
                .iter()
                .map(|port| port.into_inner())
                .collect::<Vec<_>>(),
            [3000, 5173, 8080]
        );
        assert_eq!(port_rows(&store), 4);

        store
            .remove_process(&root, &name("web"), &Author::human())
            .unwrap();
        assert_eq!(port_rows(&store), 1);
        assert!(store.remove_project(&root).unwrap());
        assert_eq!(port_rows(&store), 0);
    }

    /// A ports change replaces the rows and an empty set clears them, each
    /// logged as a change to the ports field; an import carries ports in.
    #[test]
    fn a_ports_change_replaces_the_rows_and_an_import_carries_ports() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);
        let agent = Author::agent("claude");
        store
            .add_process(
                &root,
                &spec("web", "npm run dev")
                    .with_ports(DeclaredPorts::of([port(3000), port(5173)]).unwrap()),
                &agent,
            )
            .unwrap();
        let ports_of_web = |store: &SqliteStore| {
            store.stack(&root).unwrap().unwrap().processes()[0]
                .ports()
                .clone()
        };

        let replace = ProcessChange::builder()
            .ports(Some(DeclaredPorts::of([port(8080)]).unwrap()))
            .build();
        store
            .change_process(&root, &name("web"), &replace, &agent)
            .unwrap();
        assert_eq!(
            ports_of_web(&store),
            DeclaredPorts::of([port(8080)]).unwrap()
        );
        assert_eq!(port_rows(&store), 1);
        assert_eq!(
            store.edits(&root).unwrap().last().unwrap().message(),
            "agent claude changed ports of 'web'"
        );

        let clear = ProcessChange::builder()
            .ports(Some(DeclaredPorts::default()))
            .build();
        store
            .change_process(&root, &name("web"), &clear, &agent)
            .unwrap();
        assert!(ports_of_web(&store).is_empty());
        assert_eq!(port_rows(&store), 0);

        let imported =
            spec("web", "npm run dev").with_ports(DeclaredPorts::of([port(4000)]).unwrap());
        let added =
            spec("worker", "bin/worker").with_ports(DeclaredPorts::of([port(9000)]).unwrap());
        store
            .import(&root, &[imported.clone(), added.clone()], ImportMode::Merge)
            .unwrap();
        let stack = store.stack(&root).unwrap().unwrap();
        assert_eq!(stack.processes(), &vec![imported, added]);
        assert_eq!(port_rows(&store), 2);
    }

    #[test]
    fn a_replace_import_leaves_exactly_the_file() {
        let (store, scratch) = fresh_store();
        let root = root(&scratch);
        store
            .add_process(&root, &spec("web", "npm run dev"), &Author::human())
            .unwrap();
        store
            .add_process(&root, &spec("api", "cargo run"), &Author::human())
            .unwrap();

        let (_, plan) = store
            .import(
                &root,
                &[
                    spec("api", "cargo run --release"),
                    spec("worker", "bin/worker"),
                ],
                ImportMode::Replace,
            )
            .unwrap();

        assert_eq!(*plan.removed(), vec![name("web")]);
        let stack = store.stack(&root).unwrap().unwrap();
        assert_eq!(stack.processes(), &vec![
            spec("api", "cargo run --release"),
            spec("worker", "bin/worker")
        ]);
    }
}
