use muster_domain::{
    config::ImportMode,
    port::{ProjectStore, StackStore},
    project::Project,
    value::{IdleStop, ProjectRoot},
};
use muster_store::{
    SqliteStore,
    test_support::{fresh_store, spec},
};
use tempfile::TempDir;

/// A store holding the project `shop` with one process, in a scratch
/// directory, and the project as stored.
pub fn shop_store() -> (SqliteStore, Project, TempDir) {
    let (store, scratch) = fresh_store();
    let root = ProjectRoot::try_new(scratch.path().join("shop")).unwrap();
    store
        .import(&root, &[spec("api", "true")], ImportMode::Strict)
        .unwrap();
    let project = store.project_at(&root).unwrap().unwrap();
    (store, project, scratch)
}

/// `idle_stop` as written.
pub fn idle(raw: &str) -> IdleStop {
    raw.parse().unwrap()
}
