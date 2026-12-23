use std::{env, ffi::c_int, path::Path, process, sync::Arc};

use muster::{
    agents::{AgentMarkerFiles, MailFlagFiles, MailImageFiles},
    cli::{
        Args, CliPorts, Dispatcher, EndingSignal, ExportedShell, McpLaunch, RawModeGuard,
        ViewLaunch, ViewStarted,
    },
    error::MusterError,
    listening::OsListeningPorts,
    mail_notice::DesktopMailNotice,
    manifest_files::ManifestFiles,
    metrics::SysinfoMetrics,
    notifier::DesktopNotifier,
    pause_notice::DesktopPauseNotice,
    port_occupants::OsPortOccupants,
    shell::ShellFiles,
    worktrees::GitWorktrees,
};
use muster_client::{
    OpenedState, RunningServiceNotifier, ServiceAccess, ServiceWakeRetry, UserService, this_binary,
};
use muster_domain::{
    config::ConfigError,
    port::{
        AgentMarkers, LocalState, MailFlags, MailImages, MailWaker, NoWakeRetry, Notifier,
        PaneOccupant, PortOccupants, SettingsReader, ShellRegistry, StateChangeNotifier,
        TerminalWorkspace, WakeRetry, Worktrees,
    },
    value::{Pid, ProjectRoot},
};
use muster_herdr::{HerdrMailWaker, HerdrPaneOccupant, HerdrWorkspace};
use muster_holder::{ExecHolderLauncher, pty::PortablePtyRunner, run_holder};
use muster_mcp::{McpDeps, Scope, ServedAgent, connection_config, run_stdio};
use muster_os::{
    child_group,
    no_state_dir::NoStateDir,
    open_files::OpenFilesLimit,
    path::home_dir,
    private_dir::{claimed_by_effective_user, prepare_state_dir, socket_dir, state_dir},
};
use muster_protocol::{
    holder::HolderDirs,
    service::{ServiceVersion, endpoint},
};
use muster_service::{
    HolderRunner, ProjectPorts, ServiceDeps, ServiceError, ServiceRuntime, Singleton, TrackerDeps,
    WakeDeps, redirect_stderr,
};
use muster_store::{DATABASE_FILE, ExistingDatabase, SqliteStore};
use muster_tracker::{PublicTrackers, ShellToken};
use muster_web::{ViewDeps, ViewServer, WebError};
use signal_hook::{
    consts::{SIGHUP, SIGTERM},
    iterator::Signals,
};

/// What a service started beside a running one records before it exits, so
/// each start that lost the race is visible in the service log.
const SERVICE_ALREADY_RUNNING: &str =
    "another muster service already runs for this state directory; this one exits";
/// The signals that stop the service as a client's stop does, its records
/// flushed: a kill, a logout or an OS shutdown.
const SERVICE_EXIT_SIGNALS: [c_int; 2] = [SIGTERM, SIGHUP];

/// The adapters every command of this binary runs on.
static PORTS: LocalPorts = LocalPorts;

/// Entry point: parses the command line and runs it on the concrete
/// adapters wired here.
fn main() {
    RawModeGuard::restore_on_panic();
    let args = Args::from_command_line(&PORTS);
    Dispatcher::run(args, &PORTS);
}

/// The concrete adapters this binary runs on: the user's own database,
/// desktop and process table.
struct LocalPorts;

impl LocalPorts {
    /// What the service sends ledgers to their trackers through, over
    /// `store`, a database connection of its own.
    fn trackers(store: SqliteStore) -> TrackerDeps {
        TrackerDeps::builder()
            .queue(Arc::new(store.clone()))
            .trackers(Arc::new(PublicTrackers::default()))
            .tokens(Arc::new(ShellToken))
            .pauses(Arc::new(DesktopPauseNotice::new(Arc::new(store))))
            .build()
    }

    /// The agent this MCP server serves, found as its hooks find theirs,
    /// marked beside the service socket; none when the agent cannot be
    /// identified.
    fn served_agent(&self) -> Option<ServedAgent> {
        let markers = self.agent_markers();
        let agent = markers.agent_of(Pid::try_new(process::id()).ok()?)?;
        Some(ServedAgent::builder().markers(markers).agent(agent).build())
    }

    /// What wakes an agent mail was sent to: a nudge submitted to its herdr
    /// pane when it waits idle there, else a desktop notice while `settings`
    /// allow. An agent mid-turn is asked again through `retry` once it idles.
    fn waker(
        settings: Arc<dyn SettingsReader + Send + Sync>,
        retry: Arc<dyn WakeRetry + Send + Sync>,
    ) -> HerdrMailWaker {
        HerdrMailWaker::from_env(
            |name| env::var_os(name),
            Arc::new(DesktopMailNotice::new(settings)),
            retry,
        )
    }

    /// What the database at `database` holds, opened read-only, creating and
    /// migrating nothing, as the view and the CLI's lookups read it.
    ///
    /// # Errors
    /// Returns what [`SqliteStore::existing`] returns.
    fn opened_state(database: &Path) -> Result<OpenedState, ConfigError> {
        Ok(match SqliteStore::existing(database)? {
            ExistingDatabase::Absent => OpenedState::Absent,
            ExistingDatabase::Older => OpenedState::Older,
            ExistingDatabase::Current(store) => OpenedState::Current(Arc::new(store)),
        })
    }
}

impl CliPorts for LocalPorts {
    fn open_state(&self) -> Result<Arc<dyn LocalState>, ConfigError> {
        Ok(Arc::new(SqliteStore::open_default()?))
    }

    fn existing_state(&self) -> Result<OpenedState, ConfigError> {
        state_dir().map_or(Ok(OpenedState::Absent), |dir| {
            Self::opened_state(&dir.join(DATABASE_FILE))
        })
    }

    fn service(&self) -> Arc<dyn ServiceAccess> {
        Arc::new(UserService)
    }

    fn change_notifier(&self) -> Arc<dyn StateChangeNotifier> {
        Arc::new(RunningServiceNotifier::new(CliPorts::service(self)))
    }

    fn shell_registry(&self) -> Result<Arc<dyn ShellRegistry>, NoStateDir> {
        Ok(Arc::new(ShellFiles::under(&state_dir()?)))
    }

    /// The markers of every running agent, kept beside the service socket that
    /// the agent's server and its hooks both find.
    fn agent_markers(&self) -> Arc<dyn AgentMarkers> {
        Arc::new(AgentMarkerFiles::under(&socket_dir()))
    }

    fn pane_occupant(&self) -> Arc<dyn PaneOccupant> {
        Arc::new(HerdrPaneOccupant::from_env(|name| env::var_os(name)))
    }

    fn worktrees(&self) -> Arc<dyn Worktrees> {
        Arc::new(GitWorktrees)
    }

    /// Every agent's mail flag, kept beside the service socket that a sender's
    /// server and the recipient's hooks both find.
    fn mail_flags(&self) -> Arc<dyn MailFlags> {
        Arc::new(MailFlagFiles::under(&socket_dir()))
    }

    fn mail_images(&self) -> Result<Arc<dyn MailImages>, NoStateDir> {
        Ok(Arc::new(MailImageFiles::under(&state_dir()?)))
    }

    fn mail_waker(&self, settings: Arc<dyn SettingsReader + Send + Sync>) -> Arc<dyn MailWaker> {
        Arc::new(Self::waker(
            settings,
            Arc::new(ServiceWakeRetry::new(CliPorts::service(self))),
        ))
    }

    fn hooked_shell_in(&self, root: &ProjectRoot) -> Option<Pid> {
        ExportedShell::working_in(root)
    }

    fn claim_state_dir(&self) -> bool {
        state_dir().is_ok_and(|dir| claimed_by_effective_user(&dir))
    }

    /// The terminal workspace this process runs in: the herdr pane its
    /// environment names, or none outside one.
    fn terminal_workspace(&self) -> Option<Arc<dyn TerminalWorkspace>> {
        HerdrWorkspace::from_env(|name| env::var_os(name))
            .map(|workspace| Arc::new(workspace) as Arc<dyn TerminalWorkspace>)
    }

    /// Serves muster to an agent over MCP on stdio, on this user's database and
    /// service, until the agent disconnects or a signal ends it; a herdr
    /// call still in flight then is killed with everything it started.
    ///
    /// # Errors
    /// Returns a [`MusterError`] when the database cannot be opened or the
    /// server fails.
    fn serve_mcp(&self, launch: McpLaunch) -> Result<(), MusterError> {
        let store = SqliteStore::open_default()?;
        let service: Arc<dyn ServiceAccess> = Arc::new(UserService);
        let deps = McpDeps::builder()
            .scope(
                Scope::builder()
                    .cwd(launch.cwd().clone())
                    .base(launch.base().clone())
                    .home(home_dir())
                    .build(),
            )
            .agent(launch.agent().clone())
            .service(service.clone())
            .projects(Arc::new(store.clone()))
            .coordination(Arc::new(store.clone()))
            .mailbox(Arc::new(store.clone()))
            .ledger(Arc::new(store.clone()))
            .trackers(Arc::new(store.clone()))
            .mail_flags(self.mail_flags())
            .mail_images(Arc::new(MailImageFiles::under(&state_dir()?)))
            .mail_waker(Arc::new(Self::waker(
                Arc::new(store.clone()),
                Arc::new(ServiceWakeRetry::new(service.clone())),
            )))
            .stacks(Arc::new(store.clone()))
            .settings(Arc::new(store.clone()))
            .edits(Arc::new(store))
            .notifier(Arc::new(RunningServiceNotifier::new(service)))
            .terminal_workspace(self.terminal_workspace())
            .served(self.served_agent())
            .binary(Arc::new(this_binary))
            .build();
        let served = run_stdio(deps);
        child_group::end_all();
        Ok(served?)
    }

    fn mcp_config(&self, executable: &Path) -> String {
        connection_config(executable)
    }

    /// Serves `muster view` on this user's state, read-only, and service, which
    /// it never starts: listens and starts serving, opens the browser at a
    /// one-time address when `launch` asks, tells `started` the address and any
    /// failure to open, then serves until a signal ends it. Returns the
    /// terminate or hangup that did, or none for a Ctrl-C.
    ///
    /// # Errors
    /// Returns a [`MusterError`] when there is no state directory, or the view
    /// cannot listen or serve.
    fn serve_view(
        &self,
        launch: ViewLaunch,
        started: &dyn Fn(&ViewStarted),
    ) -> Result<Option<EndingSignal>, MusterError> {
        let state_dir = state_dir().map_err(WebError::from)?;
        let database = state_dir.join(DATABASE_FILE);
        let opened = database.clone();
        let deps = ViewDeps::builder()
            .port(*launch.port())
            .cwd(launch.cwd().clone())
            .floor(launch.floor().clone())
            .home(home_dir())
            .service(Arc::new(UserService))
            .state(Arc::new(move || Self::opened_state(&opened)))
            .database(database)
            .manifests(Arc::new(ManifestFiles))
            .holder_dirs(HolderDirs::placed(&state_dir))
            .build();
        let view = ViewServer::bind(deps)?.start()?;
        let browser_failure = if *launch.open() {
            view.open_in_browser().err().map(|error| error.to_string())
        } else {
            None
        };
        started(
            &ViewStarted::builder()
                .url(view.url())
                .browser_failure(browser_failure)
                .build(),
        );
        Ok(EndingSignal::from_number(view.wait()?))
    }

    /// Runs this user's service until a client stops or replaces it, unless one
    /// already runs, in which case it returns at once. Its own stderr goes to the
    /// service log first, so a failure to start is recorded even when it was
    /// spawned with no terminal. Every process runs under a holder launched from
    /// this binary, with its logs under the state directory, and starts at the
    /// open-files limit the service started with, read before `sysinfo` raises it.
    /// What the service records as runs end goes through a database connection
    /// of its own, so its wait for another writer never holds the loop's.
    ///
    /// # Errors
    /// Returns a [`MusterError`] when the state directory, database or service
    /// cannot be set up.
    fn run_service(&self) -> Result<(), MusterError> {
        let open_files = OpenFilesLimit::current();
        let state_dir = state_dir().map_err(ServiceError::from)?;
        prepare_state_dir(&state_dir)?;
        redirect_stderr(&endpoint::log_path(&state_dir))?;
        let Some(singleton) = Singleton::acquire(&state_dir)? else {
            eprintln!("{SERVICE_ALREADY_RUNNING} (pid {})", process::id());
            return Ok(());
        };
        let store = SqliteStore::open_default()?;
        let recorder_store = SqliteStore::open_default()?;
        let wake_store = SqliteStore::open_default()?;
        let tracker_store = SqliteStore::open_default()?;
        let binary = env::current_exe()?;
        let launcher = ExecHolderLauncher::builder()
            .binary(binary.clone())
            .open_files(open_files)
            .build();
        let runner = HolderRunner::new(Box::new(launcher), HolderDirs::placed(&state_dir));
        let deps = ServiceDeps::builder()
            .version(ServiceVersion::current())
            .binary(binary)
            .socket(endpoint::socket_path(&socket_dir(), &state_dir))
            .holders(Arc::new(runner))
            .ports(Box::new(LocalPorts))
            .metrics(Some(Box::new(SysinfoMetrics::default())))
            .stacks(Box::new(store.clone()))
            .settings(Box::new(store.clone()))
            .runs(Box::new(store.clone()))
            .raised(Box::new(store.clone()))
            .idle_stops(Box::new(store.clone()))
            .run_writes(Box::new(recorder_store.clone()))
            .raised_writes(Box::new(recorder_store.clone()))
            .idle_stop_writes(Box::new(recorder_store))
            .edits(Box::new(store))
            .listening(Some(Box::new(OsListeningPorts::default())))
            .shells(Arc::new(ShellFiles::under(&state_dir)))
            .wakes(Some(
                WakeDeps::builder()
                    .waker(Arc::new(Self::waker(
                        Arc::new(wake_store.clone()),
                        Arc::new(NoWakeRetry),
                    )))
                    .mailbox(Arc::new(wake_store))
                    .build(),
            ))
            .trackers(Some(Self::trackers(tracker_store)))
            .exit_signals(Some(Signals::new(SERVICE_EXIT_SIGNALS)?))
            .build();
        let ran = ServiceRuntime::run(singleton, deps);
        // A token command or herdr call still running would outlive its bound.
        child_group::end_all();
        Ok(ran?)
    }

    fn run_holder(&self, spec: &Path) -> Result<(), MusterError> {
        Ok(run_holder(spec, &PortablePtyRunner)?)
    }
}

impl ProjectPorts for LocalPorts {
    fn notifier(&self) -> Option<Box<dyn Notifier>> {
        Some(Box::new(DesktopNotifier::new()))
    }

    fn port_occupants(&self) -> Option<Box<dyn PortOccupants>> {
        Some(Box::new(OsPortOccupants::default()))
    }
}
