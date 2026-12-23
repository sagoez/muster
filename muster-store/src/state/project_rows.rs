use std::path::{Path, PathBuf};

use muster_domain::{
    config::{ConfigError, Registration, UnreadableProject},
    occupancy::RegisteredProject,
    port::ProjectStore,
    project::Project,
    value::{EpochNanos, ProjectName, ProjectNameError, ProjectRoot, ProjectRootError, printable},
};
use muster_os::clock::nanos_now;
use rusqlite::{Connection, Params, Row, params};

use crate::{
    sql::{BindInteger, Field, FromRow, ReadRows},
    sqlite_store::SqliteStore,
    state::{idle_stop_kind::IdleStopKind, idle_stop_refusal::IdleStopRefusal},
    store_error::StoreError,
};

/// Selects a project's row id, root, name, idle-stop columns and
/// registration time.
const SELECT_PROJECT: &str =
    "SELECT id, root, name, idle_stop_kind, idle_stop_ms, registered_ns FROM projects";
/// What an unreadable project's refusal calls it, before its folder.
const PROJECT_AT: &str = "project at ";
/// Why a stored folder that is not absolute is refused.
pub(crate) const FOLDER_NOT_ABSOLUTE: &str = "its folder is not an absolute path";
/// Why a blank stored name is refused.
const NAME_EMPTY: &str = "its name is empty";
/// Why a stored name that could drive a terminal is refused.
const NAME_UNSAFE: &str = "its name holds a control or format character";
/// Why stored idle-stop columns that do not go together are refused.
const IDLE_STOP_MISMATCHED: &str =
    "its idle stop names a kind muster does not know, or milliseconds that kind does not take";
/// Why a stored idle stop that is not a positive duration is refused.
const IDLE_STOP_NOT_POSITIVE: &str = "its idle stop is not a positive whole number of milliseconds";

/// A stored project, or the folder of one whose row the domain refuses and
/// why.
type StoredProject = Result<ProjectRow, UnreadableProject>;

/// A project with the row id other tables key it by.
pub(super) type ProjectRow = (i64, Project);

impl FromRow for StoredProject {
    /// Reads a `SELECT_PROJECT` row: the project, or, when the domain refuses
    /// its root or name, the folder it is stored at and why.
    fn from_row(row: &Row) -> Result<Self, ConfigError> {
        let id: i64 = row.get("id").map_err(StoreError::sqlite)?;
        let root: String = row.get("root").map_err(StoreError::sqlite)?;
        let name: String = row.get("name").map_err(StoreError::sqlite)?;
        let idle_stop_kind: Option<String> =
            row.get("idle_stop_kind").map_err(StoreError::sqlite)?;
        let idle_stop_ms: Option<i64> = row.get("idle_stop_ms").map_err(StoreError::sqlite)?;
        let unreadable = |reason: &str| {
            UnreadableProject::builder()
                .root(PathBuf::from(&root))
                .reason(reason.to_string())
                .build()
        };
        let project_root = match ProjectRoot::try_new(PathBuf::from(&root)) {
            Ok(project_root) => project_root,
            Err(ProjectRootError::PredicateViolated) => {
                return Ok(Err(unreadable(FOLDER_NOT_ABSOLUTE)));
            },
        };
        let name = match ProjectName::try_new(name) {
            Ok(name) => name,
            Err(ProjectNameError::NotEmptyViolated) => return Ok(Err(unreadable(NAME_EMPTY))),
            Err(ProjectNameError::PredicateViolated) => return Ok(Err(unreadable(NAME_UNSAFE))),
        };
        let idle_stop = match idle_stop_kind
            .map(|kind| IdleStopKind::idle_stop(&kind, idle_stop_ms))
            .transpose()
        {
            Ok(idle_stop) => idle_stop,
            Err(IdleStopRefusal::Mismatched) => return Ok(Err(unreadable(IDLE_STOP_MISMATCHED))),
            Err(IdleStopRefusal::NotPositive) => {
                return Ok(Err(unreadable(IDLE_STOP_NOT_POSITIVE)));
            },
        };
        Ok(Ok((
            id,
            Project::builder()
                .root(project_root)
                .name(name)
                .idle_stop(idle_stop)
                .build(),
        )))
    }
}

/// The projects stored, reached inside one transaction.
#[derive(Clone, Copy)]
pub(crate) struct ProjectRows<'a> {
    /// The transaction every statement runs in.
    conn: &'a Connection,
}

impl<'a> ProjectRows<'a> {
    /// The rows reached through `conn`.
    pub(crate) fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    /// Every project row `sql` selects with `values`, each read or refused.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] when SQLite fails.
    fn stored_where(
        &self,
        sql: &str,
        values: impl Params,
    ) -> Result<Vec<StoredProject>, ConfigError> {
        self.conn.read_rows(sql, values, StoredProject::from_row)
    }

    /// Every project row `sql` selects with `values` that reads, the others
    /// left out.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] when SQLite fails.
    fn readable_where(
        &self,
        sql: &str,
        values: impl Params,
    ) -> Result<Vec<ProjectRow>, ConfigError> {
        Ok(self
            .stored_where(sql, values)?
            .into_iter()
            .filter_map(Result::ok)
            .collect())
    }

    /// The one project row `sql` selects with `values`, if any.
    ///
    /// # Errors
    /// Returns [`ConfigError::CorruptRow`] naming the project's folder when its
    /// row does not read, or a [`ConfigError`] when SQLite fails.
    fn one_where(&self, sql: &str, values: impl Params) -> Result<Option<ProjectRow>, ConfigError> {
        match self.stored_where(sql, values)?.pop() {
            None => Ok(None),
            Some(Ok(project)) => Ok(Some(project)),
            Some(Err(unreadable)) => Err(Self::refusal(&unreadable)),
        }
    }

    /// The project registered at `root`, if any.
    pub(crate) fn find(&self, root: &ProjectRoot) -> Result<Option<ProjectRow>, ConfigError> {
        self.one_where(&format!("{SELECT_PROJECT} WHERE root = ?1"), params![
            Self::root_text(root)?
        ])
    }

    /// The project registered at `root`.
    ///
    /// # Errors
    /// Returns [`ConfigError::UnknownProject`] when `root` is not registered.
    pub(crate) fn require(&self, root: &ProjectRoot) -> Result<ProjectRow, ConfigError> {
        self.find(root)?.ok_or_else(|| ConfigError::UnknownProject {
            root: root.as_ref().clone(),
        })
    }

    /// The project at `root`, registering it first under the first free name
    /// [`ProjectName::candidates`] yields. Runs inside the caller's write
    /// transaction, so the name stays free, and no project is registered inside
    /// `root`, until it commits: of two folders registered at once, one inside
    /// the other, the outer one is refused whichever commits first. With
    /// `alone`, a registration with no process, `root` may not lie inside a
    /// registered project either, so a parent registered since `root` was
    /// resolved still refuses it.
    ///
    /// # Errors
    /// Returns [`ConfigError::HoldsProject`] when a registered project lies
    /// inside `root`, [`ConfigError::InsideProject`] when `alone` and one lies
    /// around it, or a store failure.
    pub(crate) fn register(
        &self,
        root: &ProjectRoot,
        alone: bool,
    ) -> Result<(i64, Registration), ConfigError> {
        if let Some((id, project)) = self.find(root)? {
            return Ok((
                id,
                Registration::builder()
                    .project(project)
                    .newly_registered(false)
                    .build(),
            ));
        }
        let registered = self.readable_where(SELECT_PROJECT, [])?;
        if let Some((_, held)) = registered
            .iter()
            .find(|(_, other)| other.root().as_ref().starts_with(root.as_ref()))
        {
            return Err(ConfigError::HoldsProject {
                dir: root.as_ref().clone(),
                project: held.name().clone(),
            });
        }
        if let Some((_, parent)) = registered
            .iter()
            .find(|(_, other)| alone && other.root().contains(root.as_ref()))
        {
            return Err(ConfigError::InsideProject {
                dir: root.as_ref().clone(),
                project: parent.name().clone(),
            });
        }
        let mut taken = self
            .conn
            .prepare("SELECT 1 FROM projects WHERE name = ?1")
            .map_err(StoreError::sqlite)?;
        let mut name = None;
        for candidate in ProjectName::candidates(root) {
            if !taken
                .exists(params![candidate.as_ref()])
                .map_err(StoreError::sqlite)?
            {
                name = Some(candidate);
                break;
            }
        }
        let name =
            name.ok_or_else(|| Field("project names").corrupt("every candidate is taken"))?;
        let id = self
            .conn
            .query_row(
                "INSERT INTO projects (root, name, registered_ns) VALUES (?1, ?2, ?3) RETURNING id",
                params![Self::root_text(root)?, name.as_ref(), nanos_now().bound()],
                |row| row.get(0),
            )
            .map_err(StoreError::sqlite)?;
        let project = Project::builder().root(root.clone()).name(name).build();
        Ok((
            id,
            Registration::builder()
                .project(project)
                .newly_registered(true)
                .build(),
        ))
    }

    /// The refusal of the project `unreadable`, naming its folder.
    fn refusal(unreadable: &UnreadableProject) -> ConfigError {
        Field(&format!(
            "{PROJECT_AT}{}",
            printable(&unreadable.root().to_string_lossy())
        ))
        .corrupt(unreadable.reason())
    }

    /// The text a project root is stored as.
    ///
    /// # Errors
    /// Returns [`ConfigError::RootNotUtf8`] for a root that is not UTF-8, which
    /// `path::project_root` never builds.
    pub(crate) fn root_text(root: &ProjectRoot) -> Result<&str, ConfigError> {
        root.as_ref()
            .to_str()
            .ok_or_else(|| ConfigError::RootNotUtf8 {
                path: root.as_ref().clone(),
            })
    }

    /// When a `SELECT_PROJECT` row's project was registered, `None` when its
    /// stored time is no moment.
    fn registered(row: &Row) -> Option<EpochNanos> {
        row.get::<_, i64>("registered_ns")
            .ok()
            .and_then(|nanos| u64::try_from(nanos).ok())
            .map(EpochNanos::new)
    }
}

impl ProjectStore for SqliteStore {
    fn projects(&self) -> Result<Vec<Project>, ConfigError> {
        self.read(|conn| {
            Ok(ProjectRows::new(conn)
                .readable_where(&format!("{SELECT_PROJECT} ORDER BY name"), [])?
                .into_iter()
                .map(|(_, project)| project)
                .collect())
        })
    }

    fn unreadable_projects(&self) -> Result<Vec<UnreadableProject>, ConfigError> {
        self.read(|conn| {
            Ok(ProjectRows::new(conn)
                .stored_where(&format!("{SELECT_PROJECT} ORDER BY root"), [])?
                .into_iter()
                .filter_map(Result::err)
                .collect())
        })
    }

    fn project_at(&self, root: &ProjectRoot) -> Result<Option<Project>, ConfigError> {
        self.read(|conn| {
            Ok(ProjectRows::new(conn)
                .find(root)?
                .map(|(_, project)| project))
        })
    }

    fn project_named(&self, name: &ProjectName) -> Result<Option<Project>, ConfigError> {
        self.read(|conn| {
            Ok(ProjectRows::new(conn)
                .one_where(&format!("{SELECT_PROJECT} WHERE name = ?1"), params![
                    name.as_ref()
                ])?
                .map(|(_, project)| project))
        })
    }

    /// One query reads the projects and their registration times; a time
    /// that does not read leaves its project readable, registered at no
    /// known moment.
    fn registered_project_containing(
        &self,
        dir: &Path,
    ) -> Result<Option<RegisteredProject>, ConfigError> {
        self.read(|conn| {
            let deepest = conn
                .read_rows(SELECT_PROJECT, [], |row| {
                    Ok((StoredProject::from_row(row)?, ProjectRows::registered(row)))
                })?
                .into_iter()
                .filter(|(stored, _)| match stored {
                    Ok((_, project)) => project.root().contains(dir),
                    Err(unreadable) => dir.starts_with(unreadable.root()),
                })
                .max_by_key(|(stored, _)| match stored {
                    Ok((_, project)) => project.root().as_ref().components().count(),
                    Err(unreadable) => unreadable.root().components().count(),
                });
            match deepest {
                None => Ok(None),
                Some((Ok((_, project)), registered)) => Ok(Some(
                    RegisteredProject::builder()
                        .project(project)
                        .registered(registered)
                        .build(),
                )),
                Some((Err(unreadable), _)) => Err(ProjectRows::refusal(&unreadable)),
            }
        })
    }

    fn remove_project(&self, root: &ProjectRoot) -> Result<bool, ConfigError> {
        self.write(|conn| {
            let removed = conn
                .execute("DELETE FROM projects WHERE root = ?1", params![
                    ProjectRows::root_text(root)?
                ])
                .map_err(StoreError::sqlite)?;
            Ok(removed > 0)
        })
    }

    fn remove_unreadable_project(&self, stored: &Path) -> Result<bool, ConfigError> {
        let Some(text) = stored.to_str() else {
            return Ok(false);
        };
        self.write(|conn| {
            let still_unreadable = ProjectRows::new(conn)
                .stored_where(&format!("{SELECT_PROJECT} WHERE root = ?1"), params![text])?
                .iter()
                .any(Result::is_err);
            if !still_unreadable {
                return Ok(false);
            }
            let removed = conn
                .execute("DELETE FROM projects WHERE root = ?1", params![text])
                .map_err(StoreError::sqlite)?;
            Ok(removed > 0)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, sync::Barrier, thread, time::Duration};

    use muster_domain::{
        config::Environment,
        coordination::{Author, KvKey, KvValue},
        port::{CoordinationStore, StackReader, StackStore},
        value::{EnvName, EnvValue, IdleStop, PositiveDuration},
    };
    use tempfile::TempDir;

    use super::*;
    use crate::test_support::{database, fresh_store, spec};

    /// How many times the registration race is run.
    const RACES: usize = 20;

    /// A real folder under `scratch`, as a project root.
    fn folder(scratch: &TempDir, relative: &str) -> ProjectRoot {
        let dir = scratch.path().join(relative);
        fs::create_dir_all(&dir).unwrap();
        ProjectRoot::try_new(dir.canonicalize().unwrap()).unwrap()
    }

    /// Rows of `table` left in the database.
    fn rows_in(store: &SqliteStore, table: &str) -> i64 {
        store
            .read(|conn| {
                conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .map_err(StoreError::sqlite)
            })
            .unwrap()
    }

    #[test]
    fn the_first_add_registers_the_folder_under_its_name() {
        let (store, scratch) = fresh_store();
        let root = folder(&scratch, "shop");

        let first = store
            .add_process(&root, &spec("web", "npm run dev"), &Author::human())
            .unwrap();
        let second = store
            .add_process(&root, &spec("api", "cargo run"), &Author::human())
            .unwrap();

        assert!(*first.newly_registered());
        assert!(!*second.newly_registered());
        assert_eq!(first.project().name().as_ref(), "shop");
        assert_eq!(
            store.project_at(&root).unwrap().as_ref(),
            Some(first.project())
        );
        assert_eq!(
            store
                .project_named(first.project().name())
                .unwrap()
                .as_ref(),
            Some(first.project())
        );
    }

    /// Two folders with one name get distinct project names.
    #[test]
    fn a_colliding_folder_name_is_suffixed() {
        let (store, scratch) = fresh_store();
        let names: Vec<String> = ["a/shop", "b/shop", "c/shop"]
            .into_iter()
            .map(|relative| {
                store
                    .add_process(
                        &folder(&scratch, relative),
                        &spec("web", "true"),
                        &Author::human(),
                    )
                    .unwrap()
                    .project()
                    .name()
                    .to_string()
            })
            .collect();

        assert_eq!(names, ["shop", "shop-2", "shop-3"]);
        let listed: Vec<String> = store
            .projects()
            .unwrap()
            .iter()
            .map(|project| project.name().to_string())
            .collect();
        assert_eq!(listed, ["shop", "shop-2", "shop-3"], "listed by name");
    }

    /// A folder holding a project, which a caller's earlier check missed
    /// when the project inside it registered in between, is refused in the
    /// write itself, naming that project, and nothing of it is written; a
    /// sibling sharing a name prefix is not inside it.
    #[test]
    fn registering_a_folder_holding_a_project_is_refused_in_the_write() {
        let (store, scratch) = fresh_store();
        let outer = folder(&scratch, "a");
        let inner = folder(&scratch, "a/b");
        store
            .add_process(&inner, &spec("web", "true"), &Author::human())
            .unwrap();

        let refused = store
            .add_process(&outer, &spec("web", "true"), &Author::human())
            .unwrap_err();

        assert!(
            matches!(&refused, ConfigError::HoldsProject { dir, project }
                if dir == outer.as_ref() && project.as_ref() == "b"),
            "{refused:?}"
        );
        assert_eq!(store.project_at(&outer).unwrap(), None);
        assert_eq!(rows_in(&store, "processes"), 1);
        store
            .add_process(
                &folder(&scratch, "ab"),
                &spec("web", "true"),
                &Author::human(),
            )
            .unwrap();
    }

    /// A row whose stored root is not absolute is listed under that text and
    /// removed by it, with its processes; a readable project is never removed
    /// that way.
    #[test]
    fn an_unreadable_row_is_removed_by_the_text_it_is_listed_under() {
        let (store, scratch) = fresh_store();
        let shop = folder(&scratch, "shop");
        let blog = folder(&scratch, "blog");
        for root in [&shop, &blog] {
            store
                .add_process(root, &spec("web", "true"), &Author::human())
                .unwrap();
        }
        store
            .write(|conn| {
                conn.execute(
                    "UPDATE projects SET root = 'relative/blog' WHERE name = 'blog'",
                    [],
                )
                .map_err(StoreError::sqlite)
            })
            .unwrap();

        let unreadable = store.unreadable_projects().unwrap();
        assert_eq!(unreadable.len(), 1);
        let stored = unreadable[0].root().clone();
        assert_eq!(stored, PathBuf::from("relative/blog"));
        assert_eq!(unreadable[0].reason(), FOLDER_NOT_ABSOLUTE);

        assert!(!store.remove_unreadable_project(shop.as_ref()).unwrap());
        assert!(store.remove_unreadable_project(&stored).unwrap());
        assert!(!store.remove_unreadable_project(&stored).unwrap());
        assert!(store.unreadable_projects().unwrap().is_empty());
        assert_eq!(rows_in(&store, "processes"), 1);
        assert!(store.project_at(&shop).unwrap().is_some());
    }

    /// A project row whose name the domain refuses is left out of the
    /// listing and of other folders' lookups, named by its folder when looked
    /// up itself, listed as unreadable, and removable by its folder.
    #[test]
    fn a_corrupt_project_row_is_skipped_and_named_by_its_folder() {
        let (store, scratch) = fresh_store();
        let shop = folder(&scratch, "shop");
        let blog = folder(&scratch, "blog");
        for root in [&shop, &blog] {
            store
                .add_process(root, &spec("web", "true"), &Author::human())
                .unwrap();
        }
        store
            .write(|conn| {
                conn.execute("UPDATE projects SET name = 'x\u{7}' WHERE name = 'blog'", [
                ])
                .map_err(StoreError::sqlite)
            })
            .unwrap();

        let listed: Vec<String> = store
            .projects()
            .unwrap()
            .iter()
            .map(|project| project.name().to_string())
            .collect();
        assert_eq!(listed, ["shop"]);
        assert_eq!(
            store
                .project_containing(&shop.as_ref().join("src"))
                .unwrap(),
            store.project_at(&shop).unwrap()
        );
        for refused in [
            store.project_at(&blog).map(|_| ()),
            store
                .project_containing(&blog.as_ref().join("src"))
                .map(|_| ()),
        ] {
            let message = refused.unwrap_err().to_string();
            assert!(
                message.contains(&blog.as_ref().display().to_string()),
                "{message}"
            );
            assert!(!message.contains('\u{7}'), "{message}");
        }
        let unreadable = store.unreadable_projects().unwrap();
        assert_eq!(unreadable.len(), 1);
        assert_eq!(unreadable[0].root(), blog.as_ref());
        assert_eq!(unreadable[0].reason(), NAME_UNSAFE);

        assert!(store.remove_project(&blog).unwrap());
        assert!(store.unreadable_projects().unwrap().is_empty());
    }

    /// Adds racing to register a folder and one inside it never leave the
    /// outer folder registered after the inner one: whichever registers
    /// second, holding the other, is refused.
    #[test]
    fn concurrent_adds_never_register_a_folder_around_a_project() {
        for _ in 0..RACES {
            let (store, scratch) = fresh_store();
            let outer = folder(&scratch, "a");
            let inner = folder(&scratch, "a/b");
            let other = SqliteStore::open(&database(&scratch)).unwrap();
            let barrier = Barrier::new(2);
            let (outer_added, inner_added) = thread::scope(|scope| {
                let outer_add = scope.spawn(|| {
                    barrier.wait();
                    store.add_process(&outer, &spec("web", "true"), &Author::human())
                });
                let inner_add = scope.spawn(|| {
                    barrier.wait();
                    other.add_process(&inner, &spec("web", "true"), &Author::human())
                });
                (outer_add.join().unwrap(), inner_add.join().unwrap())
            });

            assert!(inner_added.is_ok(), "{inner_added:?}");
            if outer_added.is_ok() {
                let id = |root: &ProjectRoot| {
                    store
                        .read(|conn| Ok(ProjectRows::new(conn).require(root)?.0))
                        .unwrap()
                };
                assert!(
                    id(&outer) < id(&inner),
                    "the outer folder registered second"
                );
            } else {
                assert!(matches!(outer_added, Err(ConfigError::HoldsProject { .. })));
            }
        }
    }

    /// A project is stamped, to the nanosecond, with when it was
    /// registered, on its first registration only, and found with that time
    /// from any folder inside it.
    #[test]
    fn registering_stamps_the_project_with_its_time() {
        let (store, scratch) = fresh_store();
        let shop = folder(&scratch, "shop");
        let before = nanos_now();
        store
            .add_process(&shop, &spec("web", "true"), &Author::human())
            .unwrap();
        let after = nanos_now();
        store
            .add_process(&shop, &spec("api", "true"), &Author::human())
            .unwrap();

        let found = store
            .registered_project_containing(&shop.as_ref().join("src"))
            .unwrap()
            .unwrap();
        assert_eq!(found.project().root(), &shop);
        let at = found.registered().unwrap();
        assert!((before..=after).contains(&at), "{at}");
        assert_eq!(
            store
                .registered_project_containing(folder(&scratch, "docs").as_ref())
                .unwrap(),
            None
        );
    }

    /// CR-4: a registration time that does not read leaves its project
    /// found, registered at no known moment, rather than refusing the
    /// lookup.
    #[test]
    fn a_corrupt_registration_time_leaves_the_project_found() {
        let (store, scratch) = fresh_store();
        let shop = folder(&scratch, "shop");
        store
            .add_process(&shop, &spec("web", "true"), &Author::human())
            .unwrap();

        for corrupt in ["-5", "'soon'"] {
            store
                .write(|conn| {
                    conn.execute(&format!("UPDATE projects SET registered_ns = {corrupt}"), [
                    ])
                    .map_err(StoreError::sqlite)
                })
                .unwrap();

            let found = store
                .registered_project_containing(shop.as_ref())
                .unwrap()
                .unwrap();
            assert_eq!(found.project().root(), &shop, "{corrupt}");
            assert_eq!(found.registered(), None, "{corrupt}");
        }
    }

    /// The deepest registered ancestor wins, and containment is by whole
    /// components.
    #[test]
    fn project_containing_picks_the_deepest_root_by_components() {
        let (store, scratch) = fresh_store();
        let outer = folder(&scratch, "a");
        let inner = folder(&scratch, "a/b");
        store
            .add_process(&outer, &spec("web", "true"), &Author::human())
            .unwrap();
        store
            .add_process(&inner, &spec("web", "true"), &Author::human())
            .unwrap();
        let inside = |relative: &str| scratch.path().canonicalize().unwrap().join(relative);

        let found = |dir: PathBuf| {
            store
                .project_containing(&dir)
                .unwrap()
                .map(|project| project.root().clone())
        };
        assert_eq!(found(inside("a/b/src")), Some(inner.clone()));
        assert_eq!(found(inside("a/b")), Some(inner));
        assert_eq!(
            found(inside("a/bc")),
            Some(outer.clone()),
            "a/bc is not inside a/b"
        );
        assert_eq!(found(inside("a")), Some(outer));
        assert_eq!(found(inside("z")), None);
    }

    /// A project whose idle-stop columns were left at odds past the schema
    /// reads as unreadable, named by its folder and the idle stop; one too
    /// long to store is refused and writes nothing.
    #[test]
    fn a_corrupt_or_unstorable_project_idle_stop_is_refused() {
        let (store, scratch) = fresh_store();
        let shop = folder(&scratch, "shop");
        store
            .add_process(&shop, &spec("web", "true"), &Author::human())
            .unwrap();
        let endless =
            IdleStop::After(PositiveDuration::try_new(Duration::from_millis(u64::MAX)).unwrap());

        let refused = store.set_idle_stop(&shop, Some(endless)).unwrap_err();

        assert!(matches!(refused, ConfigError::TooLarge { .. }), "{refused}");
        assert_eq!(*store.project_at(&shop).unwrap().unwrap().idle_stop(), None);
        let hand_edited = |columns: &str| {
            store
                .write(|conn| {
                    conn.execute_batch(&format!(
                        "PRAGMA ignore_check_constraints = ON;
                         UPDATE projects SET {columns};
                         PRAGMA ignore_check_constraints = OFF;"
                    ))
                    .map_err(StoreError::sqlite)
                })
                .unwrap();
            let unreadable = store.unreadable_projects().unwrap();
            assert_eq!(unreadable.len(), 1);
            assert_eq!(unreadable[0].root(), shop.as_ref());
            (
                store.project_at(&shop).unwrap_err().to_string(),
                unreadable[0].reason().clone(),
            )
        };

        let (message, reason) = hand_edited("idle_stop_kind = 'after', idle_stop_ms = NULL");
        assert!(message.contains(IDLE_STOP_MISMATCHED), "{message}");
        assert_eq!(reason, IDLE_STOP_MISMATCHED);
        for not_positive in ["0", "-5"] {
            let (_, reason) = hand_edited(&format!(
                "idle_stop_kind = 'after', idle_stop_ms = {not_positive}"
            ));
            assert_eq!(reason, IDLE_STOP_NOT_POSITIVE, "{not_positive}");
        }
    }

    /// Removing a project takes its processes, environment and coordination
    /// with it, and leaves other projects alone.
    #[test]
    fn remove_project_cascades() {
        let (store, scratch) = fresh_store();
        let root = folder(&scratch, "shop");
        let other = folder(&scratch, "other");
        let with_port = spec("web", "true").with_environment(Environment::empty().with_var(
            EnvName::try_new("PORT").unwrap(),
            EnvValue::try_new("3000").unwrap(),
        ));
        store
            .add_process(&root, &with_port, &Author::human())
            .unwrap();
        store
            .add_process(&other, &with_port, &Author::human())
            .unwrap();
        store
            .set_value(
                &root,
                &Author::human(),
                &KvKey::try_new("port").unwrap(),
                &KvValue::try_new("3000").unwrap(),
            )
            .unwrap();
        store
            .set_value(
                &other,
                &Author::human(),
                &KvKey::try_new("port").unwrap(),
                &KvValue::try_new("4000").unwrap(),
            )
            .unwrap();

        assert!(store.remove_project(&root).unwrap());
        assert!(!store.remove_project(&root).unwrap());

        assert_eq!(store.project_at(&root).unwrap(), None);
        assert_eq!(store.stack(&root).unwrap(), None);
        assert_eq!(rows_in(&store, "processes"), 1);
        assert_eq!(rows_in(&store, "process_env"), 1);
        assert_eq!(rows_in(&store, "kv"), 1);
        assert_eq!(store.values(&other).unwrap().len(), 1);
    }
}
