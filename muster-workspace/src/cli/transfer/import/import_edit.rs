use std::time::SystemTime;

use muster_application::StackEditor;
use muster_client::{
    Action, ProjectIdentityView, ProjectTarget, RemovedView, ServiceClient, SettleWatch, Settling,
};
use muster_domain::{config::ImportMode, port::StackStore};
use typed_builder::TypedBuilder;

use super::{import_view::ImportView, stack_read::StackRead};
use crate::cli::failure::error::CliError;

/// A stack file about to be written into its project.
#[derive(TypedBuilder)]
pub struct ImportEdit<'a> {
    /// Where the project's stack is read.
    store: &'a dyn StackStore,
    /// What writes it.
    editor: &'a StackEditor<'a>,
    /// The file.
    read: &'a StackRead,
    /// What it does to the processes already there.
    mode: ImportMode,
    /// The service, reached when the import removes processes.
    client: Option<&'a ServiceClient>,
}

impl ImportEdit<'_> {
    /// Applies the file in one transaction. With a client, the removed
    /// processes that run are waited for as `rm` waits; `watch` hears what
    /// is still stopping.
    ///
    /// # Errors
    /// Returns the [`CliError`] of a conflict or a refused write, or of a
    /// service that cannot be reached.
    pub fn apply(&self, watch: &mut dyn SettleWatch) -> Result<ImportView, CliError> {
        let before = match (self.client, self.read.target()) {
            (Some(client), ProjectTarget::Registered(project)) => {
                Some(client.for_project(project).status()?)
            },
            (Some(_) | None, ProjectTarget::Registered(_) | ProjectTarget::Unregistered(_)) => None,
        };
        let current = self.store.stack(self.read.target().root())?;
        let sent = SystemTime::now();
        let (registration, plan) =
            self.editor
                .import(self.read.target().root(), self.read.processes(), self.mode)?;
        let project = registration.project();
        let (removed, failed) = match (self.client, before) {
            (Some(client), Some(before)) if !plan.removed().is_empty() => {
                let report = client.for_project(project).settle(
                    Settling::builder()
                        .action(Action::Remove)
                        .before(&before)
                        .names(plan.removed())
                        .sent(sent)
                        .build(),
                    watch,
                )?;
                let removed = report.processes().iter().map(RemovedView::from).collect();
                (removed, report.failed())
            },
            (Some(_) | None, Some(_) | None) => {
                (ImportView::removals(plan.removed(), |_| false), false)
            },
        };
        let identity = ProjectIdentityView::from(project);
        Ok(ImportView::builder()
            .registered(registration.newly_registered().then(|| identity.clone()))
            .project(Some(identity))
            .would_register(*registration.newly_registered())
            .added(plan.added().clone())
            .updated(plan.updated().clone())
            .removed(removed)
            .runs(self.read.runs(current.as_ref(), &plan))
            .dry_run(false)
            .failed(failed)
            .build())
    }
}
