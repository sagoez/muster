//! The projects, todos and changes the store's coordination tests share.

use std::fs;

use muster_domain::{
    coordination::{
        Author, ImportedEntries, NewTodoTitle, Todo, TodoChange, TodoDeps, TodoId, TodoStatus,
    },
    port::{CoordinationStore, StackStore},
    value::ProjectRoot,
};
use tempfile::TempDir;

use crate::{SqliteStore, test_support::spec};

/// Registers a project at a fresh folder under `scratch`.
pub fn project(store: &SqliteStore, scratch: &TempDir, relative: &str) -> ProjectRoot {
    let dir = scratch.path().join(relative);
    fs::create_dir_all(&dir).unwrap();
    let root = ProjectRoot::try_new(dir.canonicalize().unwrap()).unwrap();
    store
        .add_process(&root, &spec("web", "true"), &Author::human())
        .unwrap();
    root
}

/// The agent every entry is written by.
pub fn author() -> Author {
    Author::agent("tester")
}

/// A change that sets only `status`, forced or not.
pub fn status(status: TodoStatus, force: bool) -> TodoChange {
    TodoChange::builder()
        .title(None)
        .status(Some(status))
        .force(force)
        .build()
}

/// A forced change that sets only the title, to `title`.
pub fn retitle(title: &str) -> TodoChange {
    TodoChange::builder()
        .title(Some(NewTodoTitle::try_new(title).unwrap()))
        .status(None)
        .force(true)
        .build()
}

/// `todo` as an export taken once it was done would hold it.
pub fn finished(todo: &Todo) -> Todo {
    Todo::builder()
        .id(todo.id().clone())
        .title(todo.title().clone())
        .status(TodoStatus::Done)
        .deps(todo.deps().clone())
        .claim(None)
        .author(todo.author().clone())
        .updated_at(*todo.updated_at())
        .build()
}

/// An import of `todos` alone.
pub fn imported(todos: Vec<Todo>) -> ImportedEntries {
    ImportedEntries::builder()
        .scratchpads(Vec::new())
        .todos(todos)
        .values(Vec::new())
        .build()
}

/// `ids` as a todo's dependencies.
pub fn deps(ids: &[TodoId]) -> TodoDeps {
    TodoDeps::try_new(ids.to_vec()).unwrap()
}

/// A pending todo titled `title` under `root`, depending on `ids`.
pub fn add(store: &SqliteStore, root: &ProjectRoot, title: &str, ids: &[TodoId]) -> Todo {
    store
        .add_todo(
            root,
            &author(),
            &NewTodoTitle::try_new(title).unwrap(),
            &deps(ids),
        )
        .unwrap()
}
