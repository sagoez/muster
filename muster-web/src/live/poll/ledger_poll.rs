use muster_domain::{port::LocalState, project::Project};

use crate::{
    floor::{LedgerReading, VIEW_LEDGER_MAX},
    live::hub_event::HubEvent,
};

/// The newest entries of `project`'s ledger: one past the
/// [`VIEW_LEDGER_MAX`] shown, so the floor can tell more are kept, with the
/// todos that name their threads. None while the ledger does not read; todos
/// that do not read leave their threads unnamed.
pub fn read_ledger(store: &dyn LocalState, project: &Project) -> Option<HubEvent> {
    let entries = store
        .latest_entries(project.root(), VIEW_LEDGER_MAX + 1)
        .ok()?;
    let threaded = entries.iter().any(|entry| entry.todo().is_some());
    let todos = if threaded {
        store.todos(project.root()).unwrap_or_default()
    } else {
        Vec::new()
    };
    Some(HubEvent::Ledger(
        LedgerReading::builder()
            .root(project.root().clone())
            .entries(entries)
            .todos(todos)
            .build(),
    ))
}
