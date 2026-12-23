use std::{
    fs::{self, Permissions},
    io::{self, ErrorKind, Write as _},
    os::{fd::OwnedFd, unix::fs::PermissionsExt as _},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use muster_domain::{
    coordination::{AgentId, AgentMarkerError, AgentProcess},
    port::AgentMarkers,
    terminal_workspace::AgentSessionId,
    value::Pid,
};
use muster_os::{
    bounded_read::read_bounded, private_subdir::PrivateSubdir,
    process_identity::LocalProcessIdentity, signal_target::SignalTarget,
};
use rustix::{
    fs::{FlockOperation, Mode, OFlags, flock, open},
    io::Errno,
};
use tempfile::Builder;

use crate::{
    agents::{marker_record::MarkerRecord, marker_state::MarkerState, marker_text::MarkerText},
    process_tree::ProcessTable,
};

/// The folder under the runtime folder that holds every agent's marker.
const AGENTS_DIR: &str = "agents";
/// Mode of every marker file: its owner's alone.
const PRIVATE_FILE_MODE: u32 = 0o600;
/// The file in the agents folder every marker's lock is taken on; its name
/// never reads as a marker's.
const LOCK_FILE: &str = ".lock";
/// Mode of the lock file: its owner's alone.
const LOCK_FILE_MODE: Mode = Mode::RUSR.union(Mode::WUSR);
/// The most bytes of a marker read: past any name, so a file grown by
/// anything else reads as no name.
const MARKER_MAX_BYTES: u64 = 1024;
/// The longest a marker's lock is waited for, past any read and rewrite
/// another holder makes.
const LOCK_WAIT: Duration = Duration::from_millis(250);
/// How often a held lock is tried again.
const LOCK_POLL: Duration = Duration::from_millis(5);

/// The agents MCP servers serve, kept as one file each under
/// `<runtime dir>/agents/`: `<pid>-<start>.agent`, named by the whole
/// process so a later process on a reused pid is never taken for it, and
/// holding the name the agent's server writes as, once it has one.
#[derive(Debug, Clone)]
pub struct AgentMarkerFiles {
    /// The agents folder in the runtime folder, which a reboot clears; a
    /// marker is only ever read or written while both are private.
    folder: PrivateSubdir,
}

impl AgentMarkerFiles {
    /// The agent markers under `runtime_dir`, the service socket's folder,
    /// so no marker outlives the boot whose processes it names.
    pub fn under(runtime_dir: &Path) -> Self {
        Self {
            folder: PrivateSubdir::under(runtime_dir, AGENTS_DIR),
        }
    }

    /// The process running as `pid` now, with its start token; none once it
    /// has gone or exited.
    pub fn identify(&self, pid: Pid) -> Option<AgentProcess> {
        if !Self::is_running(pid) {
            return None;
        }
        let start = LocalProcessIdentity::portable_start_token(pid)?;
        Some(AgentProcess::builder().pid(pid).start(start).build())
    }

    /// The marker file of `agent`.
    fn path(&self, agent: &AgentProcess) -> PathBuf {
        self.folder.dir().join(MarkerText::file_name(agent))
    }

    /// Every agent a marker names, live or not; none in a folder others may
    /// enter, and a file whose name does not read, such as a write's
    /// temporary file, is skipped.
    fn marked(&self) -> Vec<AgentProcess> {
        if !self.folder.is_private().unwrap_or(false) {
            return Vec::new();
        }
        let Ok(entries) = fs::read_dir(self.folder.dir()) else {
            return Vec::new();
        };
        entries
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter_map(|name| MarkerText::file_agent(&name))
            .collect()
    }

    /// What `agent`'s marker holds. A marker in a folder others may enter
    /// is unreadable, as it is to every write.
    fn read(&self, agent: &AgentProcess) -> MarkerState {
        match self.folder.is_private() {
            Ok(true) => MarkerState::of(read_bounded(&self.path(agent), MARKER_MAX_BYTES)),
            Err(error) if error.kind() == ErrorKind::NotFound => MarkerState::Absent,
            Ok(false) | Err(_) => MarkerState::Unreadable,
        }
    }

    /// Writes `text` as `agent`'s marker, atomically and owner-only,
    /// creating the agents folder owner-only.
    ///
    /// # Errors
    /// Returns [`AgentMarkerError::Write`] naming the agent when it fails.
    fn write(&self, agent: &AgentProcess, text: &str) -> Result<(), AgentMarkerError> {
        self.write_file(agent, text)
            .map_err(|error| Self::failed(agent, &error))
    }

    /// The I/O of [`Self::write`]: a temporary file renamed into place with
    /// no fsync, as no marker outlives a reboot, so the markers lock is
    /// never held through a disk flush.
    ///
    /// # Errors
    /// Returns the I/O error from readying the folder or writing the file.
    fn write_file(&self, agent: &AgentProcess, text: &str) -> io::Result<()> {
        self.folder.ready()?;
        let mut file = Builder::new()
            .permissions(Permissions::from_mode(PRIVATE_FILE_MODE))
            .tempfile_in(self.folder.dir())?;
        file.write_all(text.as_bytes())?;
        file.persist(self.path(agent))
            .map(drop)
            .map_err(|failed| failed.error)
    }

    /// Takes the lock every marker's read and rewrite are made under, so a
    /// session start and a tool hook never interleave theirs: an exclusive
    /// `flock` on the folder's lock file, opened for writing as NFS needs.
    /// Dropping the fd releases it. It waits at most [`LOCK_WAIT`], so a
    /// holder that stopped, as a suspended agent's hook does, never stalls
    /// another agent's server.
    ///
    /// # Errors
    /// Returns the I/O error from creating, opening or locking the file, of
    /// kind [`ErrorKind::WouldBlock`] when the wait runs out.
    fn lock(&self) -> io::Result<OwnedFd> {
        self.folder.ready()?;
        let file = open(
            self.folder.dir().join(LOCK_FILE),
            OFlags::RDWR | OFlags::CREATE | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            LOCK_FILE_MODE,
        )?;
        let deadline = Instant::now() + LOCK_WAIT;
        loop {
            match flock(&file, FlockOperation::NonBlockingLockExclusive) {
                Ok(()) => return Ok(file),
                Err(Errno::WOULDBLOCK) if Instant::now() < deadline => thread::sleep(LOCK_POLL),
                Err(error) => return Err(error.into()),
            }
        }
    }

    /// Every marked agent no longer running: gone, exited, or another
    /// process on its pid. A start token that does not read keeps the
    /// agent, so a live one is never unmarked by a failed read. It probes
    /// processes, so it runs before the lock is taken.
    fn ended(&self) -> Vec<AgentProcess> {
        self.marked()
            .into_iter()
            .filter(|agent| {
                let pid = agent.pid();
                !Self::is_running(pid)
                    || !LocalProcessIdentity::same_start(
                        Some(agent.start()),
                        LocalProcessIdentity::portable_start_token(pid),
                    )
            })
            .collect()
    }

    /// The markers of the running agents other than `agent`: those of
    /// `ended` agents are passed by, so what an agent left behind never
    /// counts as held.
    fn others(&self, agent: &AgentProcess, ended: &[AgentProcess]) -> Vec<MarkerState> {
        self.marked()
            .into_iter()
            .filter(|other| other != agent && !ended.contains(other))
            .map(|other| self.read(&other))
            .collect()
    }

    /// Whether the marker of a running agent other than `agent` holds
    /// `name`.
    fn holds(&self, agent: &AgentProcess, name: &AgentId, ended: &[AgentProcess]) -> bool {
        self.others(agent, ended)
            .iter()
            .any(|other| other.name() == Some(name))
    }

    /// Removes the markers of `ended`, agents [`Self::ended`] found gone.
    fn prune(&self, ended: &[AgentProcess]) {
        for agent in ended {
            let _ = fs::remove_file(self.path(agent));
        }
    }

    /// Whether `pid` runs now: alive and not exited waiting to be reaped.
    fn is_running(pid: Pid) -> bool {
        SignalTarget::Process(pid).is_alive() && !LocalProcessIdentity::has_exited(pid)
    }

    /// The write failure of `agent`'s marker for `error`.
    fn failed(agent: &AgentProcess, error: &dyn ToString) -> AgentMarkerError {
        AgentMarkerError::Write {
            pid: agent.pid(),
            reason: error.to_string(),
        }
    }
}

impl AgentMarkers for AgentMarkerFiles {
    /// Found as [`ProcessTable::agent_above`] finds it.
    fn agent_of(&self, pid: Pid) -> Option<AgentProcess> {
        self.identify(ProcessTable::agent_above(pid)?)
    }

    /// The ended agents are found before the lock and removed under it.
    fn serve(&self, agent: &AgentProcess, name: Option<&AgentId>) -> Result<(), AgentMarkerError> {
        let ended = self.ended();
        let _lock = self.lock().map_err(|error| Self::failed(agent, &error))?;
        self.prune(&ended);
        if !self.read(agent).may_be_served() {
            return Ok(());
        }
        let text = name.map_or_else(String::new, |name| {
            MarkerRecord::builder().name(name.clone()).build().to_text()
        });
        self.write(agent, &text)
    }

    fn name(&self, agent: &AgentProcess) -> Option<AgentId> {
        self.read(agent).name().cloned()
    }

    /// Only a marker read as unnamed takes the markers lock, so a named
    /// agent's every guarded call never contends for it; the read is made
    /// again under the lock before the rewrite.
    fn name_session(&self, agent: &AgentProcess, name: &AgentId) -> Result<bool, AgentMarkerError> {
        if self.read(agent) != MarkerState::Unnamed {
            return Ok(false);
        }
        let _lock = self.lock().map_err(|error| Self::failed(agent, &error))?;
        if self.read(agent) != MarkerState::Unnamed {
            return Ok(false);
        }
        let record = MarkerRecord::builder().name(name.clone()).build();
        self.write(agent, &record.to_text())?;
        Ok(true)
    }

    /// The marker is the one of `agent`'s whole process, so one left on a
    /// pid now reused is never taken for it.
    fn is_served(&self, agent: &AgentProcess) -> bool {
        self.read(agent).is_marked()
    }

    /// The check and the write run under one hold of the markers lock, so
    /// two agents racing for a pane's name never both take it; the ended
    /// agents are found before the lock, as every probe of processes is.
    fn name_session_unless_held(
        &self,
        agent: &AgentProcess,
        name: &AgentId,
        fallback: &AgentId,
    ) -> Result<bool, AgentMarkerError> {
        if self.read(agent) != MarkerState::Unnamed {
            return Ok(false);
        }
        let ended = self.ended();
        let _lock = self.lock().map_err(|error| Self::failed(agent, &error))?;
        if self.read(agent) != MarkerState::Unnamed {
            return Ok(false);
        }
        let chosen = if self.holds(agent, name, &ended) {
            fallback
        } else {
            name
        };
        let record = MarkerRecord::builder().name(chosen.clone()).build();
        self.write(agent, &record.to_text())?;
        Ok(true)
    }

    /// Only a marker whose session differs takes the markers lock, so the
    /// hooks of an agent that ran no `/clear` never contend for it.
    fn note_session(
        &self,
        agent: &AgentProcess,
        session: &AgentSessionId,
    ) -> Result<bool, AgentMarkerError> {
        if self.read(agent).session() == Some(session) {
            return Ok(false);
        }
        let _lock = self.lock().map_err(|error| Self::failed(agent, &error))?;
        match self.read(agent) {
            MarkerState::Named(record) if record.session().as_ref() != Some(session) => {
                self.write(agent, &record.with_session(session.clone()).to_text())?;
                Ok(true)
            },
            _ => Ok(false),
        }
    }

    fn session_held_by_another(&self, agent: &AgentProcess, session: &AgentSessionId) -> bool {
        let ended = self.ended();
        self.others(agent, &ended)
            .iter()
            .any(|other| other.session() == Some(session))
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs::Permissions,
        os::unix::fs::{PermissionsExt, symlink},
        process::{self, Child, Command},
    };

    use muster_domain::{terminal_workspace::AgentSessionId, value::StartToken};
    use muster_os::{
        private_dir::{PRIVATE_DIR_MODE, create_private_dir_all, is_owned_private_dir},
        test_scratch::SHARED_DIR_MODE,
        test_wait::wait_until,
    };
    use rustix::process::Signal;
    use sysinfo::{Pid as SysinfoPid, ProcessesToUpdate, System};

    use super::*;
    use crate::{agents::scratch_markers::ScratchMarkers, sleeper::Sleeper};

    /// The permission bits of a mode.
    const PERMISSION_BITS: u32 = 0o777;
    /// A start token no live process has.
    const WRONG_START: u64 = 1;
    /// The extension of the folder a planted runtime link points to.
    const LINK_TARGET: &str = "target";
    /// Marker contents no name reads from, as another program might leave.
    const GARBLED_MARKER: &str = "not a name at all";
    /// The shell a hook runs under.
    const SHELL: &str = "sh";
    /// Its flag running the command that follows.
    const SHELL_COMMAND: &str = "-c";
    /// A program, no shell, that stays the parent of the shell it runs.
    const WRAPPER: &str = "awk";

    /// This test process as an agent, identified for real.
    fn this_agent(files: &AgentMarkerFiles) -> AgentProcess {
        files
            .identify(Pid::try_new(process::id()).unwrap())
            .unwrap()
    }

    /// The agent above `pid` when a server marked it, as a hook finds it.
    fn served_above(files: &AgentMarkerFiles, pid: Pid) -> Option<AgentProcess> {
        files.agent_of(pid).filter(|agent| files.is_served(agent))
    }

    /// `agent` with a start token no live process has.
    fn gone(agent: AgentProcess) -> AgentProcess {
        AgentProcess::builder()
            .pid(agent.pid())
            .start(StartToken::try_new(WRONG_START).unwrap())
            .build()
    }

    /// `raw` as an id.
    fn id(raw: &str) -> AgentId {
        AgentId::parse(raw).unwrap()
    }

    /// The child `parent` started, once it has one.
    fn child_of(parent: &Child) -> Pid {
        let parent = SysinfoPid::from_u32(parent.id());
        let mut system = System::new();
        let mut child = None;
        wait_until("the wrapper to start its child", || {
            system.refresh_processes(ProcessesToUpdate::All, true);
            child = system
                .processes()
                .values()
                .find(|process| process.parent() == Some(parent))
                .map(|process| process.pid().as_u32());
            child.is_some()
        });
        Pid::try_new(child.unwrap()).unwrap()
    }

    /// Kills `pid`, a sleeper a wrapper started, so no test leaves it running.
    fn end(pid: Pid) {
        let _ = SignalTarget::Process(pid).send(Signal::KILL);
    }

    /// A served agent has an owner-only marker with no name until a hook
    /// names it, and a later server keeps the name the hook gave, with a
    /// name of its own or without.
    #[test]
    fn a_served_agent_keeps_its_hook_s_name_across_servers() {
        let files = ScratchMarkers::new();
        let agent = this_agent(&files);

        files.serve(&agent, None).unwrap();
        let mode = fs::metadata(files.path(&agent))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & PERMISSION_BITS, PRIVATE_FILE_MODE);
        assert_eq!(files.name(&agent), None);

        let named = files.name_session(&agent, &id("agent-1")).unwrap();
        assert!(named);
        assert_eq!(files.name(&agent), Some(id("agent-1")));

        files.serve(&agent, None).unwrap();
        assert_eq!(files.name(&agent), Some(id("agent-1")));
        files.serve(&agent, Some(&id("lead"))).unwrap();
        assert_eq!(files.name(&agent), Some(id("agent-1")));
    }

    /// A server with a name of its own names an unnamed agent, and a later
    /// server keeps that name.
    #[test]
    fn a_server_names_only_an_unnamed_agent() {
        let files = ScratchMarkers::new();
        let agent = this_agent(&files);

        files.serve(&agent, Some(&id("lead"))).unwrap();
        files.serve(&agent, None).unwrap();
        files.serve(&agent, Some(&id("reviewer"))).unwrap();

        assert_eq!(files.name(&agent), Some(id("lead")));
    }

    /// A marker that does not read, or holds what reads as no name, is
    /// never written over by a hook.
    #[test]
    fn a_hook_leaves_an_unreadable_marker() {
        let files = ScratchMarkers::new();
        let agent = this_agent(&files);
        files.serve(&agent, None).unwrap();
        fs::write(files.path(&agent), GARBLED_MARKER).unwrap();

        assert!(!files.name_session(&agent, &id("agent-1")).unwrap());
        assert_eq!(
            fs::read_to_string(files.path(&agent)).unwrap(),
            GARBLED_MARKER
        );

        fs::remove_file(files.path(&agent)).unwrap();
        fs::create_dir(files.path(&agent)).unwrap();

        assert!(!files.name_session(&agent, &id("agent-1")).unwrap());
        assert!(files.path(&agent).is_dir());
    }

    /// A server writes a garbled marker anew but leaves one it could not
    /// read, which may hold a name.
    #[test]
    fn a_server_leaves_a_marker_it_cannot_read() {
        let files = ScratchMarkers::new();
        let agent = this_agent(&files);
        files.serve(&agent, None).unwrap();
        fs::write(files.path(&agent), GARBLED_MARKER).unwrap();

        files.serve(&agent, Some(&id("lead"))).unwrap();
        assert_eq!(files.name(&agent), Some(id("lead")));

        fs::remove_file(files.path(&agent)).unwrap();
        fs::create_dir(files.path(&agent)).unwrap();
        files.serve(&agent, Some(&id("lead"))).unwrap();
        assert!(files.path(&agent).is_dir());
    }

    /// A marker in an agents folder others may enter reads as no name, as
    /// the folder refuses every write.
    #[test]
    fn a_marker_in_a_loose_folder_names_nothing() {
        let files = ScratchMarkers::new();
        let agent = this_agent(&files);
        files.serve(&agent, Some(&id("lead"))).unwrap();

        fs::set_permissions(files.folder.dir(), Permissions::from_mode(SHARED_DIR_MODE)).unwrap();

        assert_eq!(files.name(&agent), None);
    }

    /// A marker under a runtime folder others may enter, as
    /// `/tmp/muster-<uid>` another user made first would be, reads as no
    /// name and takes no write.
    #[test]
    fn a_marker_under_a_loose_runtime_folder_names_nothing() {
        let files = ScratchMarkers::new();
        let agent = this_agent(&files);
        files.serve(&agent, Some(&id("lead"))).unwrap();

        fs::set_permissions(files.folder.root(), Permissions::from_mode(SHARED_DIR_MODE)).unwrap();

        assert_eq!(files.name(&agent), None);
        assert!(files.serve(&agent, Some(&id("other"))).is_err());
    }

    /// A runtime folder others may enter that holds no agents folder yet
    /// gets none made in it, and lists no agent.
    #[test]
    fn a_loose_runtime_folder_gets_no_agents_folder() {
        let files = ScratchMarkers::new();
        let agent = this_agent(&files);
        fs::create_dir(files.folder.root()).unwrap();
        fs::set_permissions(files.folder.root(), Permissions::from_mode(SHARED_DIR_MODE)).unwrap();

        assert!(files.serve(&agent, None).is_err());
        assert!(!files.folder.dir().exists());
        assert_eq!(files.marked(), Vec::new());
    }

    /// A runtime folder that is a link, as another user may plant at
    /// `/tmp/muster-<uid>`, is never followed: nothing is made where it
    /// points.
    #[test]
    fn a_linked_runtime_folder_is_never_followed() {
        let files = ScratchMarkers::new();
        let agent = this_agent(&files);
        let target = files.folder.root().with_extension(LINK_TARGET);
        fs::create_dir(&target).unwrap();
        symlink(&target, files.folder.root()).unwrap();

        assert!(files.serve(&agent, None).is_err());
        assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
    }

    /// The lock file the folder keeps is never taken for a marked agent.
    #[test]
    fn the_lock_file_marks_no_agent() {
        let files = ScratchMarkers::new();
        let agent = this_agent(&files);
        files.serve(&agent, None).unwrap();

        assert!(files.folder.dir().join(LOCK_FILE).is_file());
        assert_eq!(files.marked(), vec![agent]);
    }

    /// A hook under shells finds the served agent above them, but one under
    /// another program, as an agent a tool started, does not take the
    /// marker of the agent above it.
    #[test]
    fn only_the_hook_s_own_agent_counts() {
        let files = ScratchMarkers::new();
        let agent = this_agent(&files);
        files.serve(&agent, None).unwrap();
        let mut shell = Command::new(SHELL)
            .args([SHELL_COMMAND, &format!("{}; :", Sleeper::shell_line())])
            .spawn()
            .unwrap();
        let mut nested = Command::new(WRAPPER)
            .arg(format!("BEGIN {{ system(\"{}\") }}", Sleeper::shell_line()))
            .spawn()
            .unwrap();

        let sleepers = [child_of(&shell), child_of(&nested)];
        let under_shell = served_above(&files, sleepers[0]);
        let under_agent = served_above(&files, sleepers[1]);
        for sleeper in sleepers {
            end(sleeper);
        }
        for child in [&mut shell, &mut nested] {
            child.kill().unwrap();
            child.wait().unwrap();
        }

        assert_eq!(under_shell, Some(agent));
        assert_eq!(under_agent, None);
    }

    /// A hook names only an unnamed agent: once named, by a session or by
    /// its server, the name lasts as long as the agent.
    #[test]
    fn a_named_agent_is_never_renamed_by_a_hook() {
        let files = ScratchMarkers::new();
        let agent = this_agent(&files);
        files.serve(&agent, None).unwrap();
        assert!(files.name_session(&agent, &id("agent-1")).unwrap());

        assert!(!files.name_session(&agent, &id("agent-2")).unwrap());
        assert_eq!(files.name(&agent), Some(id("agent-1")));

        files.serve(&agent, Some(&id("lead"))).unwrap();
        assert!(!files.name_session(&agent, &id("agent-3")).unwrap());
        assert_eq!(files.name(&agent), Some(id("agent-1")));
    }

    /// A child finds this process as its agent once it is served, and no
    /// agent before; a marker left on this pid by an earlier process is
    /// passed by.
    #[test]
    fn a_child_finds_the_served_agent_above_it() {
        let files = ScratchMarkers::new();
        let agent = this_agent(&files);
        let mut child = Sleeper::start();
        let child_pid = child.pid();

        let before = served_above(&files, child_pid);
        files.write(&gone(agent), "").unwrap();
        let stale = served_above(&files, child_pid);
        files.serve(&agent, None).unwrap();
        let found = served_above(&files, child_pid);
        child.stop();

        assert_eq!(before, None);
        assert_eq!(stale, None);
        assert_eq!(found, Some(agent));
    }

    /// A marker that does not read, garbled or in a folder others may
    /// enter, finds no served agent, so the hook names it as its
    /// environment does, if at all.
    #[test]
    fn a_marker_that_does_not_read_serves_no_agent() {
        let files = ScratchMarkers::new();
        let agent = this_agent(&files);
        let mut child = Sleeper::start();
        let child_pid = child.pid();
        files.serve(&agent, Some(&id("lead"))).unwrap();

        fs::set_permissions(files.folder.dir(), Permissions::from_mode(SHARED_DIR_MODE)).unwrap();
        let loose = served_above(&files, child_pid);
        fs::set_permissions(files.folder.dir(), Permissions::from_mode(PRIVATE_DIR_MODE)).unwrap();
        fs::write(files.path(&agent), GARBLED_MARKER).unwrap();
        let garbled = served_above(&files, child_pid);
        child.stop();

        assert_eq!(loose, None);
        assert_eq!(garbled, None);
    }

    /// Serving forgets the markers of agents no longer running, and keeps
    /// live ones.
    #[test]
    fn serving_prunes_the_markers_of_ended_agents() {
        let files = ScratchMarkers::new();
        let agent = this_agent(&files);
        let ended = gone(agent);
        files.write(&ended, "").unwrap();

        files.serve(&agent, None).unwrap();

        assert!(!files.path(&ended).exists());
        assert!(files.path(&agent).exists());
        assert_eq!(files.marked(), vec![agent]);
    }

    /// No marker is written into an agents folder others may enter, under a
    /// runtime folder that is private.
    #[test]
    fn a_loose_agents_folder_is_refused() {
        let files = ScratchMarkers::new();
        let agent = this_agent(&files);
        create_private_dir_all(files.folder.dir()).unwrap();
        fs::set_permissions(files.folder.dir(), Permissions::from_mode(SHARED_DIR_MODE)).unwrap();

        assert!(is_owned_private_dir(files.folder.root()).unwrap());
        assert!(files.serve(&agent, None).is_err());
        assert!(!files.path(&agent).exists());
    }

    /// A pane's name goes to the first agent to ask for it: a later one
    /// asking while the first runs gets its fallback, an agent never holds
    /// its own name against itself, and a name an ended agent left behind
    /// is free.
    #[test]
    fn a_name_goes_to_one_running_agent() {
        let files = ScratchMarkers::new();
        let me = this_agent(&files);
        let mut sleeper = Sleeper::start();
        let other = files.identify(sleeper.pid()).unwrap();
        files.serve(&me, None).unwrap();
        files.serve(&other, None).unwrap();

        let first = files
            .name_session_unless_held(&other, &id("herdr-pane-3"), &id("agent-b"))
            .unwrap();
        let second = files
            .name_session_unless_held(&me, &id("herdr-pane-3"), &id("agent-a"))
            .unwrap();
        let again = files
            .name_session_unless_held(&me, &id("herdr-pane-3"), &id("agent-c"))
            .unwrap();

        assert!(first && second);
        assert!(!again);
        assert_eq!(files.name(&other), Some(id("herdr-pane-3")));
        assert_eq!(files.name(&me), Some(id("agent-a")));

        let left_behind = MarkerRecord::builder().name(id("herdr-pane-9")).build();
        files.write(&gone(me), &left_behind.to_text()).unwrap();
        let mut third_sleeper = Sleeper::start();
        let third = files.identify(third_sleeper.pid()).unwrap();
        files.serve(&third, None).unwrap();
        let freed = files
            .name_session_unless_held(&third, &id("herdr-pane-9"), &id("agent-d"))
            .unwrap();
        third_sleeper.stop();
        sleeper.stop();

        assert!(freed);
        assert_eq!(files.name(&third), Some(id("herdr-pane-9")));
    }

    /// A session is noted only for a named agent and rewritten only when it
    /// changes, and a running agent's session is held against every other
    /// agent while an ended agent's, and the agent's own, never are.
    #[test]
    fn a_session_is_noted_and_held_by_running_agents_alone() {
        let files = ScratchMarkers::new();
        let me = this_agent(&files);
        let mut sleeper = Sleeper::start();
        let other = files.identify(sleeper.pid()).unwrap();
        let first = AgentSessionId::try_new("session-one").unwrap();
        let second = AgentSessionId::try_new("session-two").unwrap();
        files.serve(&me, None).unwrap();
        files.serve(&other, Some(&id("designer"))).unwrap();

        assert!(!files.note_session(&me, &first).unwrap());
        files.name_session(&me, &id("agent-a")).unwrap();
        assert!(files.note_session(&me, &first).unwrap());
        assert!(!files.note_session(&me, &first).unwrap());
        assert!(files.note_session(&other, &second).unwrap());

        assert_eq!(files.name(&me), Some(id("agent-a")));
        assert!(files.session_held_by_another(&me, &second));
        assert!(!files.session_held_by_another(&me, &first));
        assert!(files.session_held_by_another(&other, &first));
        sleeper.stop();
        assert!(!files.session_held_by_another(&me, &second));
    }
}
