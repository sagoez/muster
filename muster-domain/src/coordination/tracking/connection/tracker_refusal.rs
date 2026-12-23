use thiserror::Error;

use crate::coordination::{IssueKey, TeamKey, TodoId, TrackerKind};

/// Why a project's tracker connection or a todo's link was not changed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TrackerRefusal {
    /// The project is connected to no tracker.
    #[error("this project is connected to no tracker; `muster tracker connect` connects it")]
    NotConnected,
    /// The tracker has one site per customer and none was named.
    #[error("{} needs --site, such as acme.atlassian.net", .0.name())]
    NeedsSite(TrackerKind),
    /// The tracker has one address for everyone and a site was named.
    #[error("{} takes no --site", .0.name())]
    TakesNoSite(TrackerKind),
    /// The issue is outside the team the project is connected to.
    #[error("{issue} is not an issue of {team}, the team this project is connected to")]
    OtherTeam {
        /// The issue refused.
        issue: IssueKey,
        /// The connected team.
        team: TeamKey,
    },
    /// No todo of the project has the id.
    #[error("no todo '{0}' in this project")]
    UnknownTodo(TodoId),
    /// The todo is linked to another issue already.
    #[error("the todo is linked to {0} already; unlink it first")]
    AlreadyLinked(IssueKey),
    /// Todos are still linked to issues of the team connected now.
    #[error("todos are still linked to issues of {0}; disconnect the tracker first")]
    HasLinks(TeamKey),
}
