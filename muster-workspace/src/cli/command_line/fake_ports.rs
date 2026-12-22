use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use muster_client::{
    OpenedState, ServiceAccess, fake_service::FakeService, recording_notifier::RecordingNotifier,
    recording_workspace::RecordingWorkspace,
};
use muster_domain::{
    config::ConfigError,
    coordination::testing::{FakeMailFlags, FakePaneOccupant, RecordingWaker},
    port::{
        AgentMarkers, LocalState, MailFlags, MailWaker, PaneOccupant, SettingsReader,
        ShellRegistry, StateChangeNotifier, TerminalWorkspace,
    },
    terminal_workspace::PaneOccupancy,
    value::{Pid, ProjectRoot},
};
use muster_os::{no_state_dir::NoStateDir, private_dir::claimed_by};
use muster_store::SqliteStore;
use rustix::process::geteuid;
use tempfile::TempDir;

use crate::{
    agents::{AgentMarkerFiles, ScratchMarkers},
    cli::{
        command_line::cli_ports::CliPorts,
        mcp::mcp_launch::McpLaunch,
        session::signals::ending_signal::EndingSignal,
        view::{view_launch::ViewLaunch, view_started::ViewStarted},
    },
    error::MusterError,
    shell::ShellFiles,
};

/// The state directory's name under the scratch folder standing for its
/// parent.
const STATE_DIR: &str = "muster";

/// Ports over a scratch database, a [`FakeService`], a
/// [`RecordingNotifier`], shell files in a scratch state directory and
/// agent markers in a scratch runtime directory, serving nothing, run as
/// this process's user or another, outside a terminal workspace or in a
/// [`RecordingWorkspace`].
pub(crate) struct FakePorts {
    store: SqliteStore,
    service: Arc<FakeService>,
    notifier: Arc<RecordingNotifier>,
    /// The scratch folder standing for the state directory's parent.
    state_home: TempDir,
    /// The agent markers, in a scratch runtime directory of their own.
    markers: ScratchMarkers,
    /// The mail flags, in memory.
    mail_flags: Arc<FakeMailFlags>,
    /// What every mail waker these ports hand out records its wakes in.
    waker: Arc<RecordingWaker>,
    /// What says which session runs in a pane.
    occupant: Arc<FakePaneOccupant>,
    /// The effective user the ports run as.
    user: u32,
    /// The terminal workspace the ports run in, if any.
    workspace: Option<Arc<RecordingWorkspace>>,
    /// The hooked shell the ports run straight from, if any, and the folder
    /// it works in.
    hooked: Option<(Pid, PathBuf)>,
}

impl FakePorts {
    /// Ports over `store`, a fresh [`FakeService`], a fresh notifier and a
    /// fresh scratch state directory.
    pub(crate) fn new(store: SqliteStore) -> Self {
        Self::with_service(store, FakeService::default())
    }

    /// Ports over `store` and `service`, a fresh notifier and a fresh
    /// scratch state directory.
    pub(crate) fn with_service(store: SqliteStore, service: FakeService) -> Self {
        let state_home = TempDir::new().unwrap();
        fs::create_dir(state_home.path().join(STATE_DIR)).unwrap();
        Self {
            store,
            service: Arc::new(service),
            notifier: Arc::new(RecordingNotifier::default()),
            state_home,
            markers: ScratchMarkers::new(),
            mail_flags: Arc::new(FakeMailFlags::default()),
            waker: Arc::new(RecordingWaker::default()),
            occupant: Arc::new(FakePaneOccupant::default()),
            user: geteuid().as_raw(),
            workspace: None,
            hooked: None,
        }
    }

    /// These ports find `occupancy` in every terminal pane they are asked
    /// about.
    pub(crate) fn with_pane_running(self, occupancy: PaneOccupancy) -> Self {
        Self {
            occupant: Arc::new(FakePaneOccupant::running(occupancy)),
            ..self
        }
    }

    /// These ports run straight from the hooked shell `pid`, working in
    /// `folder`.
    pub(crate) fn hooked_from(self, pid: Pid, folder: &Path) -> Self {
        Self {
            hooked: Some((pid, folder.to_path_buf())),
            ..self
        }
    }

    /// These ports run as the user `uid`, as a root shell that kept this
    /// user's home would.
    pub(crate) fn running_as(self, uid: u32) -> Self {
        Self { user: uid, ..self }
    }

    /// These ports with no state directory yet, as on a fresh install.
    pub(crate) fn fresh_install(self) -> Self {
        fs::remove_dir_all(self.state_dir()).unwrap();
        self
    }

    /// The state directory, which may not exist yet.
    pub(crate) fn state_dir(&self) -> PathBuf {
        self.state_home.path().join(STATE_DIR)
    }

    /// These ports run inside `workspace`.
    pub(super) fn in_workspace(self, workspace: RecordingWorkspace) -> Self {
        Self {
            workspace: Some(Arc::new(workspace)),
            ..self
        }
    }

    /// The workspace these ports run in, to read what it was asked.
    pub(super) fn workspace(&self) -> Option<&RecordingWorkspace> {
        self.workspace.as_deref()
    }

    /// The notifier these ports hand out, to read what it was told.
    pub(super) fn notifier(&self) -> &RecordingNotifier {
        &self.notifier
    }

    /// The occupant check these ports hand out, to set what runs in a pane
    /// and read which panes were asked about.
    pub(crate) fn occupant(&self) -> &FakePaneOccupant {
        &self.occupant
    }

    /// The wakes of every mail waker these ports handed out, oldest first.
    pub(crate) fn waker(&self) -> &RecordingWaker {
        &self.waker
    }

    /// The database every command of these ports reads and writes.
    pub(crate) fn store(&self) -> &SqliteStore {
        &self.store
    }

    /// The service these ports hand out, to read what it was told.
    pub(crate) fn fake_service(&self) -> &FakeService {
        &self.service
    }
}

impl CliPorts for FakePorts {
    fn open_state(&self) -> Result<Arc<dyn LocalState>, ConfigError> {
        Ok(Arc::new(self.store.clone()))
    }

    fn existing_state(&self) -> Result<OpenedState, ConfigError> {
        Ok(OpenedState::Current(Arc::new(self.store.clone())))
    }

    fn service(&self) -> Arc<dyn ServiceAccess> {
        self.service.clone()
    }

    fn change_notifier(&self) -> Arc<dyn StateChangeNotifier> {
        self.notifier.clone()
    }

    fn shell_registry(&self) -> Result<Arc<dyn ShellRegistry>, NoStateDir> {
        Ok(Arc::new(ShellFiles::under(&self.state_dir())))
    }

    fn agent_markers(&self) -> Arc<dyn AgentMarkers> {
        Arc::new(AgentMarkerFiles::clone(&self.markers))
    }

    fn pane_occupant(&self) -> Arc<dyn PaneOccupant> {
        self.occupant.clone()
    }

    fn mail_flags(&self) -> Arc<dyn MailFlags> {
        self.mail_flags.clone()
    }

    fn mail_waker(&self, _settings: Arc<dyn SettingsReader + Send + Sync>) -> Arc<dyn MailWaker> {
        self.waker.clone()
    }

    fn hooked_shell_in(&self, root: &ProjectRoot) -> Option<Pid> {
        self.hooked
            .as_ref()
            .filter(|(_, folder)| root.contains(folder))
            .map(|(pid, _)| *pid)
    }

    fn claim_state_dir(&self) -> bool {
        claimed_by(&self.state_dir(), self.user)
    }

    fn terminal_workspace(&self) -> Option<Arc<dyn TerminalWorkspace>> {
        self.workspace
            .clone()
            .map(|workspace| workspace as Arc<dyn TerminalWorkspace>)
    }

    fn serve_mcp(&self, _launch: McpLaunch) -> Result<(), MusterError> {
        Ok(())
    }

    fn mcp_config(&self, _executable: &Path) -> String {
        String::new()
    }

    fn serve_view(
        &self,
        _launch: ViewLaunch,
        _started: &dyn Fn(&ViewStarted),
    ) -> Result<Option<EndingSignal>, MusterError> {
        Ok(None)
    }

    fn run_service(&self) -> Result<(), MusterError> {
        Ok(())
    }

    fn run_holder(&self, _spec: &Path) -> Result<(), MusterError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use muster_domain::terminal_workspace::{PaneCommand, PaneFocus, PaneRequest};
    use muster_store::test_support::fresh_store;

    use super::*;

    /// Ports outside a workspace hand the CLI none; ports in one hand it the
    /// workspace whose asks the test then reads.
    #[test]
    fn ports_hand_the_cli_the_workspace_they_run_in() {
        let (store, _scratch) = fresh_store();
        let outside = FakePorts::new(store.clone());
        let inside = FakePorts::new(store).in_workspace(RecordingWorkspace::opening("w1:p4"));
        let request = PaneRequest::builder()
            .cwd(PathBuf::from("/srv/shop"))
            .command(
                PaneCommand::builder()
                    .program(PathBuf::from("muster"))
                    .args(Vec::new())
                    .build(),
            )
            .focus(PaneFocus::Take)
            .direction(None)
            .build();

        assert!(outside.terminal_workspace().is_none());
        assert!(outside.workspace().is_none());
        let opened = inside
            .terminal_workspace()
            .unwrap()
            .open_beside(&request)
            .unwrap();
        assert_eq!(opened.pane().as_ref(), "w1:p4");
        assert_eq!(inside.workspace().unwrap().requests(), [request]);
    }
}
