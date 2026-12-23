use getset::Getters;
use muster_client::ProjectIdentityView;
use serde::Serialize;
use typed_builder::TypedBuilder;

use super::registration::Registration;
use crate::cli::{
    command_line::CommandName,
    rows::{report::Report, row::Row, row_kind::RowKind},
    status::COLUMN_GAP,
};

/// Opens the line saying the folder `projects add` named was a project
/// already.
pub(super) const ALREADY_REGISTERED: &str = "already a project:";

/// What `projects add` did, as `--json` shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct ProjectAddition {
    /// The project the folder is.
    project: ProjectIdentityView,
    /// The project, when this call registered it: present only then, as on
    /// every command and tool that may register one.
    #[serde(skip_serializing_if = "Option::is_none")]
    registered: Option<ProjectIdentityView>,
}

/// The human report: the project registered, or that the folder was one
/// already, each a done line as an action already done is.
impl From<&ProjectAddition> for Report {
    fn from(addition: &ProjectAddition) -> Self {
        let row = match &addition.registered {
            Some(registered) => Registration::Done.row(registered),
            None => Row::unlabeled(
                RowKind::Ok,
                format!(
                    "{ALREADY_REGISTERED} {}{COLUMN_GAP}{}",
                    addition.project.name(),
                    addition.project.root().display()
                ),
            ),
        };
        Self::new(CommandName::Projects.invocation(), vec![row])
    }
}
