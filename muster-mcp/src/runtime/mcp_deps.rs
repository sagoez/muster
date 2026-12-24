use std::{path::PathBuf, sync::Arc};

use getset::Getters;
use muster_application::{MailRoom, StackEditor};
use muster_client::{ProjectTarget, ServiceAccess};
use muster_domain::{
    coordination::Notice,
    port::{
        CoordinationStore, Ledger, MailFlags, MailImages, MailWaker, Mailbox, ProjectStore,
        SettingsStore, StackEditLog, StackStore, StateChangeNotifier, TerminalWorkspace,
        TrackerStore,
    },
    project::Project,
};
use typed_builder::TypedBuilder;

use crate::{
    caller::{identity::Identity, scope::Scope, served_agent::ServedAgent},
    result::tool_error::ToolError,
    runtime::{ToolName, WakesInFlight},
};

/// What the MCP server works with: where it resolves projects from, the
/// identity it was given, the service it drives, the stores and notifier
/// its tools write through, and the terminal workspace the agent runs in.
/// Cheap to clone, so a tool can carry it onto a blocking thread.
#[derive(Clone, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct McpDeps {
    /// Where each call resolves its project from.
    scope: Scope,
    /// The `--as` name, which beats every other source of the agent's id.
    agent: Option<String>,
    /// How the server reaches the muster service.
    service: Arc<dyn ServiceAccess>,
    /// The registered projects.
    projects: Arc<dyn ProjectStore + Send + Sync>,
    /// The shared notes, todos and key-values.
    coordination: Arc<dyn CoordinationStore + Send + Sync>,
    /// The messages agents send each other.
    mailbox: Arc<dyn Mailbox + Send + Sync>,
    /// The flags telling an agent's hooks mail waits.
    mail_flags: Arc<dyn MailFlags>,
    /// The copies of the images messages carry.
    mail_images: Arc<dyn MailImages>,
    /// What agents recorded about their work.
    ledger: Arc<dyn Ledger + Send + Sync>,
    /// Where each project's ledger is sent, and the issues its todos are
    /// linked to.
    trackers: Arc<dyn TrackerStore + Send + Sync>,
    /// What wakes an agent mail was sent to.
    mail_waker: Arc<dyn MailWaker + Send + Sync>,
    /// Each project's stack definition.
    stacks: Arc<dyn StackStore + Send + Sync>,
    /// The machine's settings.
    settings: Arc<dyn SettingsStore + Send + Sync>,
    /// Where each agent edit is kept for the user.
    edits: Arc<dyn StackEditLog + Send + Sync>,
    /// Told after each committed edit, so a running service picks it up.
    notifier: Arc<dyn StateChangeNotifier + Send + Sync>,
    /// The terminal workspace the agent's own pane is in, if any.
    terminal_workspace: Option<Arc<dyn TerminalWorkspace>>,
    /// The running agent this server serves, whose hooks name it; none when
    /// it cannot be identified.
    served: Option<ServedAgent>,
    /// Reads the muster binary a pane runs to attach, at each open, so one
    /// replaced since the server started is never handed to a pane.
    binary: Arc<dyn Fn() -> PathBuf + Send + Sync>,
    /// The todo writes and wakes still running, which the server waits out
    /// before it exits.
    #[builder(default)]
    wakes: WakesInFlight,
}

impl McpDeps {
    /// The stack editor over these stores.
    pub fn editor(&self) -> StackEditor<'_> {
        StackEditor::builder()
            .stacks(self.stacks.as_ref())
            .settings(self.settings.as_ref())
            .notifier(self.notifier.as_ref())
            .build()
    }

    /// The mail room over the mailbox and its flags.
    pub fn mail_room(&self) -> MailRoom<'_> {
        MailRoom::builder()
            .mailbox(self.mailbox.as_ref())
            .flags(self.mail_flags.as_ref())
            .build()
    }

    /// Raises the flags of the notices a todo write stored, then wakes
    /// their recipients on a thread of its own, so the wakes, each bounded
    /// on its own, never hold the call, outlive a dropped one and are
    /// waited for, for a bounded time, before the server exits.
    pub fn announce(&self, notices: &[Notice]) {
        if notices.is_empty() {
            return;
        }
        self.mail_room().flag(notices);
        let deps = self.clone();
        let notices = notices.to_vec();
        // A wake that cannot start leaves the raised flag for the next hook.
        self.wakes.spawn(move || {
            deps.mail_room()
                .wake_all(&notices, deps.mail_waker.as_ref());
        });
    }

    /// The registered project a call acts on, from its `project` argument.
    ///
    /// # Errors
    /// Returns the caller's mistake for a project that does not resolve, or
    /// the store's failure.
    pub fn project(&self, project: Option<&str>) -> Result<Project, ToolError> {
        self.scope.project(project, self.projects.as_ref())
    }

    /// Refuses `tool` unless the `mcp-stack-edits` setting allows agents to
    /// edit the stack, type into a process or change settings.
    ///
    /// # Errors
    /// Returns [`ToolError::StackEditsReadOnly`] naming `tool` when the
    /// setting is read-only, or the store's failure.
    pub fn allow_stack_edit(&self, tool: ToolName) -> Result<(), ToolError> {
        if self.settings.load()?.mcp_stack_edits().allows() {
            Ok(())
        } else {
            Err(ToolError::StackEditsReadOnly(tool))
        }
    }

    /// The project `process_add` adds to, registered or a folder it may
    /// register.
    ///
    /// # Errors
    /// Returns the caller's mistake for a project that does not resolve or
    /// a folder that may not be registered, or the store's failure.
    pub fn target(&self, project: Option<&str>) -> Result<ProjectTarget, ToolError> {
        self.scope
            .registering_target(project, self.projects.as_ref())
    }

    /// Releases the locks taken through `identity`'s session, and only those,
    /// as its connection ends. They lapse by their TTL when the release fails.
    pub fn release_session_locks(&self, identity: &Identity) {
        let _ = self.coordination().release_locks_of(identity.session());
    }
}
