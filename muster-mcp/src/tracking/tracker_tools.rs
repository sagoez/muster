//! The tracker tools: an agent links todos to issues, never the project to a
//! tracker, as the token command that takes runs in the service.

use muster_client::TrackerStatus;
use muster_domain::coordination::IssueKey;
use rmcp::{handler::server::wrapper::Parameters, tool, tool_router};

use super::{
    todo_link_arg::TodoLinkArg, todo_unlinked_view::TodoUnlinkedView,
    tracker_status_arg::TrackerStatusArg,
};
use crate::{
    coordination::TodoIdArg,
    result::tool_result::{ToolResult, structured},
    runtime::{arg_field::ArgField, server::MusterMcp},
};

/// The form an issue key is written in.
const ISSUE_FORM: &str = "an issue key, such as ENG-123";

#[tool_router(router = tracker_router, vis = "pub(crate)")]
impl MusterMcp {
    /// Links a todo to an issue.
    #[tool(
        description = "Link a todo to an existing issue of the tracker the user connected this \
            project to (tracker_status shows it), so its ledger entries of kind <sent-ledger-kinds>, \
            those already recorded included, are posted as comments on the issue, \
            where everyone who can read the issue reads them. Link one only when the user named \
            that issue for the work or the branch carries its key, never by a similar title. Entries are sent in the background. \
            Returns {todo, issue, url, sent, waiting, refused, failure}; \
            failure says why the newest entry that failed did."
    )]
    pub(super) async fn todo_link(&self, Parameters(arg): Parameters<TodoLinkArg>) -> ToolResult {
        let id = ArgField::Id.todo_id(arg.id())?;
        let issue = IssueKey::try_new(arg.issue().as_str())
            .map_err(|_| ArgField::Issue.invalid(ISSUE_FORM, arg.issue()))?;
        let status = {
            let id = id.clone();
            self.blocking(move |deps| {
                let project = deps.project(arg.project().as_deref())?;
                deps.require_todo(project.root(), &id)?;
                deps.trackers().link_issue(project.root(), &id, &issue)?;
                Ok(TrackerStatus::read(
                    deps.trackers().as_ref(),
                    project.root(),
                )?)
            })
            .await?
        };
        structured(
            &status
                .links()
                .iter()
                .find(|link| link.todo() == id.as_ref()),
        )
    }

    /// Unlinks a todo from its issue.
    #[tool(
        description = "Unlink a todo from its issue: later ledger entries, and those not sent \
            yet, stay on this machine. Comments already posted stay. Returns {id, unlinked}; \
            unlinked is false when it was linked to none."
    )]
    pub(super) async fn todo_unlink(&self, Parameters(arg): Parameters<TodoIdArg>) -> ToolResult {
        let id = ArgField::Id.todo_id(arg.id())?;
        let unlinked = {
            let id = id.clone();
            self.blocking(move |deps| {
                let project = deps.project(arg.project().as_deref())?;
                Ok(deps.trackers().unlink_issue(project.root(), &id)?)
            })
            .await?
        };
        structured(
            &TodoUnlinkedView::builder()
                .id(id.to_string())
                .unlinked(unlinked)
                .build(),
        )
    }

    /// Shows the project's tracker and its linked todos.
    #[tool(
        description = "Show where this project's ledger is sent: {tracker: {kind, site, team, \
            paused}, links: [{todo, issue, url, sent, waiting, refused, failure}]}. site is null for a \
            tracker with one address. tracker is null when \
            the ledger stays on this machine; when the user asks to connect one, run `muster \
            tracker connect` in a shell. paused says why nothing is sent until the user fixes it and runs `muster \
            tracker resume`."
    )]
    pub(super) async fn tracker_status(
        &self,
        Parameters(arg): Parameters<TrackerStatusArg>,
    ) -> ToolResult {
        let status = self
            .blocking(move |deps| {
                let project = deps.project(arg.project().as_deref())?;
                Ok(TrackerStatus::read(
                    deps.trackers().as_ref(),
                    project.root(),
                )?)
            })
            .await?;
        structured(&status)
    }
}

#[cfg(test)]
mod tests {
    use muster_domain::{
        coordination::{Author, NewTodoTitle, TodoDeps, testing::linear_connection},
        port::{CoordinationStore, TrackerStore},
    };

    use super::*;
    use crate::runtime::test_support::{Fixture, content, fixture, refusal, register, runtime};

    /// A fixture whose project is connected to the team `ENG`.
    fn connected() -> Fixture {
        let fixture = fixture();
        register(&fixture);
        fixture
            .store()
            .connect_tracker(fixture.root(), &linear_connection("ENG", "echo lin_secret"))
            .unwrap();
        fixture
    }

    /// The id of a todo added to `fixture`.
    fn todo(fixture: &Fixture) -> String {
        fixture
            .store()
            .add_todo(
                fixture.root(),
                &Author::human(),
                &NewTodoTitle::try_new("ship it").unwrap(),
                &TodoDeps::try_new(Vec::new()).unwrap(),
            )
            .unwrap()
            .id()
            .to_string()
    }

    /// Links `id` to `issue`.
    fn link(fixture: &Fixture, id: &str, issue: &str) -> ToolResult {
        runtime().block_on(
            fixture.server().todo_link(Parameters(
                TodoLinkArg::builder()
                    .id(id.to_string())
                    .issue(issue.to_string())
                    .build(),
            )),
        )
    }

    /// A linked todo shows in the status, which never shows the token
    /// command, until it is unlinked.
    #[test]
    fn a_link_shows_until_it_is_undone() {
        let fixture = connected();
        let id = todo(&fixture);
        assert_eq!(content(link(&fixture, &id, "eng-1"))["issue"], "ENG-1");

        let status = content(
            runtime().block_on(
                fixture
                    .server()
                    .tracker_status(Parameters(TrackerStatusArg::builder().build())),
            ),
        );
        assert_eq!(status["tracker"]["team"], "ENG");
        assert_eq!(status["links"][0]["todo"], id.as_str());
        assert!(!status.to_string().contains("lin_secret"));

        let undone = content(
            runtime().block_on(
                fixture
                    .server()
                    .todo_unlink(Parameters(TodoIdArg::builder().id(id).build())),
            ),
        );
        assert_eq!(undone["unlinked"], true);
    }

    /// An issue out of form or of another team, an unknown todo and a
    /// project with no tracker are each refused.
    #[test]
    fn a_link_the_project_does_not_allow_is_refused() {
        let fixture = connected();
        let id = todo(&fixture);
        assert!(refusal(link(&fixture, &id, "not an issue")).contains("issue"));
        assert!(refusal(link(&fixture, &id, "OPS-1")).contains("ENG"));
        assert!(refusal(link(&fixture, "no-such-todo", "ENG-1")).contains("no-such-todo"));

        fixture.store().disconnect_tracker(fixture.root()).unwrap();
        assert!(refusal(link(&fixture, &id, "ENG-1")).contains("muster tracker connect"));
    }
}
