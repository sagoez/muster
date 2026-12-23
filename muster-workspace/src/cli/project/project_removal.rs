use std::path::{Path, PathBuf};

use getset::{CopyGetters, Getters};
use muster_client::ActionReport;
use muster_domain::value::{ProjectName, printable};
use muster_os::path::home_relative;
use serde::Serialize;
use typed_builder::TypedBuilder;

use crate::cli::{
    command_line::CommandName,
    rows::{report::Report, row::Row, row_kind::RowKind},
    status::{ActionRows, COLUMN_GAP},
};

/// Stands for the name of a project whose stored row does not read.
pub(super) const UNNAMED: &str = "?";
/// Said when a removed project's processes could not be stopped first.
const NOTHING_STOPPED: &str = "its stored processes did not read, so none were stopped first";
/// Opens the line saying a project was removed.
const REMOVED: &str = "removed project";

/// What `projects rm` did, as `--json` shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Getters, CopyGetters, TypedBuilder)]
pub struct ProjectRemoval {
    /// The project's name, or none when its stored row did not read.
    #[getset(get = "pub")]
    name: Option<ProjectName>,
    /// Its folder.
    #[getset(get = "pub")]
    root: PathBuf,
    /// Whether it was still registered when removed.
    #[getset(get_copy = "pub")]
    removed: bool,
    /// What became of its processes as they were stopped, or none when its
    /// stored row or processes did not read and the service could not stop
    /// them first.
    #[getset(get = "pub")]
    stopped: Option<ActionReport>,
}

impl ProjectRemoval {
    /// Whether a process it stopped did not end up stopped.
    pub fn failed(&self) -> bool {
        self.stopped.as_ref().is_some_and(ActionReport::failed)
    }

    /// The human report: what became of the processes, then the
    /// project forgotten, its folder written from `~` when it is under `home`.
    pub fn report(&self, home: Option<&Path>) -> Report {
        let mut rows: Vec<Row> = self.stopped.as_ref().map_or_else(
            || vec![Row::unlabeled(RowKind::Hint, NOTHING_STOPPED)],
            |stopped| {
                ActionRows::builder()
                    .done(stopped)
                    .home(home)
                    .build()
                    .report()
                    .rows()
                    .clone()
            },
        );
        rows.push(Row::unlabeled(
            RowKind::Ok,
            format!(
                "{REMOVED} {}{COLUMN_GAP}{}",
                self.name
                    .as_ref()
                    .map_or_else(|| UNNAMED.to_string(), ToString::to_string),
                printable(&home_relative(&self.root, home))
            ),
        ));
        Report::new(CommandName::Projects.invocation(), rows).with_failure(self.failed())
    }
}

#[cfg(test)]
mod tests {
    use muster_client::{Action, ProjectIdentityView};
    use muster_domain::{project::Project, value::ProjectRoot};

    use super::*;
    use crate::cli::rows::report::plain;

    /// A removal report writes the project's folder from `~`, both where it
    /// heads what was stopped and where it says the project was removed, as
    /// every other action report does.
    #[test]
    fn a_removal_report_shows_the_folder_from_home() {
        let project = Project::builder()
            .root(ProjectRoot::try_new(PathBuf::from("/home/me/shop")).unwrap())
            .name(ProjectName::try_new("shop").unwrap())
            .build();
        let stopped = ActionReport::builder()
            .project(ProjectIdentityView::from(&project))
            .action(Action::Down)
            .processes(Vec::new())
            .notices(Vec::new())
            .other_notices(Vec::new())
            .build();
        let removal = ProjectRemoval::builder()
            .name(Some(project.name().clone()))
            .root(project.root().as_ref().clone())
            .removed(true)
            .stopped(Some(stopped))
            .build();

        let rows = plain(&removal.report(Some(Path::new("/home/me"))));

        assert!(!rows.contains("/home/me"), "{rows}");
        assert!(rows.starts_with("~/shop"), "{rows}");
        assert!(rows.ends_with("removed project shop  ~/shop"), "{rows}");
    }
}
