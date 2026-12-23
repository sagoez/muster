use std::collections::{HashMap, HashSet};

use muster_client::TrackerView;
use muster_domain::{
    coordination::{LedgerEntry, LinkedThread, Todo, TodoId},
    port::LocalState,
    project::Project,
    value::ProjectRoot,
};

use crate::{
    floor::{LedgerReading, VIEW_LEDGER_MAX},
    live::hub_event::HubEvent,
};

/// The newest [`VIEW_LEDGER_MAX`] entries of `project`'s ledger, whether more
/// are kept, the tracker it is sent to with the todos linked there, and the
/// todos that name each thread. An entry that does not
/// read is left out. None while the ledger, the tracker or a todo cannot be looked up, so
/// the last good reading stands.
pub fn read_ledger(store: &dyn LocalState, project: &Project) -> Option<HubEvent> {
    let rows = store
        .latest_entries(project.root(), VIEW_LEDGER_MAX + 1)
        .ok()?;
    let more = rows.len() > VIEW_LEDGER_MAX;
    let entries: Vec<LedgerEntry> = rows
        .into_iter()
        .take(VIEW_LEDGER_MAX)
        .filter_map(Result::ok)
        .collect();
    let tracker = store.tracker(project.root()).ok()?;
    let links = store.linked_threads(project.root()).ok()?;
    let threads = read_threads(store, project.root(), &entries, &links)?;
    Some(HubEvent::Ledger(
        LedgerReading::builder()
            .root(project.root().clone())
            .entries(entries)
            .threads(threads)
            .more(more)
            .tracker(tracker.as_ref().map(TrackerView::from))
            .links(links)
            .build(),
    ))
}

/// The todo of each thread of `entries` and `links`, none for one deleted; a todo that
/// does not read is left out. None when one cannot be looked up.
fn read_threads(
    store: &dyn LocalState,
    root: &ProjectRoot,
    entries: &[LedgerEntry],
    links: &[LinkedThread],
) -> Option<HashMap<TodoId, Option<Todo>>> {
    let ids: HashSet<&TodoId> = entries
        .iter()
        .filter_map(|entry| entry.todo().as_ref())
        .chain(links.iter().map(|linked| linked.link().todo()))
        .collect();
    ids.into_iter()
        .filter_map(|id| match store.todo(root, id) {
            Ok(Some(Ok(todo))) => Some(Some((id.clone(), Some(todo)))),
            Ok(Some(Err(_))) => None,
            Ok(None) => Some(Some((id.clone(), None))),
            Err(_) => Some(None),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use muster_domain::{
        coordination::{
            AgentId, Author, IssueKey, LedgerDetail, LedgerKind, NewLedgerEntry, NewTodoTitle,
            TeamKey, TodoDeps, TokenCommand, TrackerConnection, TrackerKind,
        },
        port::{CoordinationStore, Ledger, ProjectStore, StackStore, TrackerStore},
    };
    use muster_store::{
        SqliteStore,
        test_support::{corrupt_todo, database, fresh_store, spec},
    };

    use super::*;

    /// Registers the folder `dir` as a project.
    fn project(store: &SqliteStore, dir: &Path) -> Project {
        let root = ProjectRoot::try_new(dir.canonicalize().unwrap()).unwrap();
        store
            .add_process(&root, &spec("web", "true"), &Author::human())
            .unwrap();
        store.projects().unwrap().remove(0)
    }

    /// Adds a todo called `title` with one entry on its thread.
    fn thread(store: &SqliteStore, root: &ProjectRoot, title: &str) -> TodoId {
        let author = Author::agent("builder");
        let todo = store
            .add_todo(
                root,
                &author,
                &NewTodoTitle::try_new(title).unwrap(),
                &TodoDeps::try_new(Vec::new()).unwrap(),
            )
            .unwrap();
        store
            .record(
                &NewLedgerEntry::builder()
                    .agent(AgentId::parse("builder").unwrap())
                    .project(root.clone())
                    .todo(Some(todo.id().clone()))
                    .kind(LedgerKind::Status)
                    .detail(LedgerDetail::try_new("under way").unwrap())
                    .build(),
            )
            .unwrap();
        todo.id().clone()
    }

    /// A todo that does not read leaves its own thread without one and names
    /// the others still, and a deleted one is told apart from it.
    #[test]
    fn an_unreadable_todo_hides_no_other() {
        let (store, scratch) = fresh_store();
        let project = project(&store, scratch.path());
        let good = thread(&store, project.root(), "port the store");
        let bad = thread(&store, project.root(), "broken");
        let gone = thread(&store, project.root(), "deleted");
        corrupt_todo(&database(&scratch), &bad);
        store
            .delete_todo(project.root(), &Author::human(), &gone)
            .unwrap();

        let Some(HubEvent::Ledger(reading)) = read_ledger(&store, &project) else {
            panic!("the ledger did not read");
        };

        assert_eq!(reading.entries().len(), 3);
        assert!(reading.threads()[&good].is_some());
        assert!(reading.threads()[&gone].is_none());
        assert!(!reading.threads().contains_key(&bad));
    }

    /// A linked todo is read and named though nothing was recorded on it.
    #[test]
    fn a_linked_todo_is_read_without_an_entry() {
        let (store, scratch) = fresh_store();
        let project = project(&store, scratch.path());
        let linked = thread(&store, project.root(), "port the store");
        store
            .connect_tracker(
                project.root(),
                &TrackerConnection::builder()
                    .kind(TrackerKind::Linear)
                    .team(TeamKey::try_new("ENG").unwrap())
                    .token_command(TokenCommand::try_new("true").unwrap())
                    .paused(None)
                    .build(),
            )
            .unwrap();
        store
            .link_issue(
                project.root(),
                &linked,
                &IssueKey::try_new("ENG-1").unwrap(),
            )
            .unwrap();
        let links = store.linked_threads(project.root()).unwrap();

        let threads = read_threads(&store, project.root(), &[], &links).unwrap();

        assert!(threads[&linked].is_some());
    }
}
