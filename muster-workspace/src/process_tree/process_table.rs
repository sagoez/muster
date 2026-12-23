use std::path::PathBuf;

use muster_domain::value::Pid;
use sysinfo::{
    Pid as SysinfoPid, Process, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind,
};

use super::Ancestor;

/// The most ancestors climbed looking for the agent above a process, past
/// any chain of shells an agent runs its hooks or servers under.
const MAX_AGENT_DEPTH: usize = 32;
/// Between the arguments of a command line read from the process table.
const ARGUMENT_SEPARATOR: &str = " ";

/// The processes read so far, each refreshed only as it is asked about.
#[derive(Debug)]
pub struct ProcessTable {
    /// What was read.
    system: System,
}

impl Default for ProcessTable {
    /// A table with nothing read yet.
    fn default() -> Self {
        Self {
            system: System::new(),
        }
    }
}

impl ProcessTable {
    /// The agent `pid` runs under: its nearest ancestor that is no shell, as an
    /// agent runs its hooks, and may run its MCP servers, under `sh -c`. The
    /// hooks and the server find it by this one rule, so they meet in one
    /// marker. None when the ancestors do not read, or the first that is no
    /// shell may be one whose name did not read.
    pub fn agent_above(pid: Pid) -> Option<Pid> {
        Self::default()
            .ancestors(pid, MAX_AGENT_DEPTH)
            .into_iter()
            .find(|ancestor| ancestor.name().is_empty() || !ancestor.is_shell())
            .filter(|ancestor| !ancestor.name().is_empty())
            .map(|ancestor| ancestor.pid())
    }

    /// The parent of `pid`, its parent and so on, at most `limit` of them,
    /// each refreshed as it is reached.
    pub fn ancestors(&mut self, pid: Pid, limit: usize) -> Vec<Ancestor> {
        let mut ancestors = Vec::new();
        let mut current = SysinfoPid::from_u32(pid.into_inner());
        self.refresh(current);
        while ancestors.len() < limit {
            let Some(parent) = self.system.process(current).and_then(Process::parent) else {
                break;
            };
            let Ok(parent_pid) = Pid::try_new(parent.as_u32()) else {
                break;
            };
            self.refresh(parent);
            let name = self
                .system
                .process(parent)
                .map(|process| process.name().to_string_lossy().into_owned())
                .unwrap_or_default();
            ancestors.push(Ancestor::builder().pid(parent_pid).name(name).build());
            current = parent;
        }
        ancestors
    }

    /// The folder `pid` works in now, none when it cannot be read.
    pub fn working_dir(pid: Pid) -> Option<PathBuf> {
        let pid = SysinfoPid::from_u32(pid.into_inner());
        let mut table = Self::default();
        table.refresh_as(
            pid,
            ProcessRefreshKind::nothing().with_cwd(UpdateKind::Always),
        );
        table.system.process(pid)?.cwd().map(PathBuf::from)
    }

    /// The command line of `pid`, its arguments joined by spaces, none when it
    /// does not read.
    pub fn command_line(&mut self, pid: Pid) -> Option<String> {
        let pid = SysinfoPid::from_u32(pid.into_inner());
        self.refresh_as(
            pid,
            ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always),
        );
        self.system
            .process(pid)
            .map(|process| {
                process
                    .cmd()
                    .iter()
                    .map(|argument| argument.to_string_lossy())
                    .collect::<Vec<_>>()
                    .join(ARGUMENT_SEPARATOR)
            })
            .filter(|command| !command.is_empty())
    }

    /// Reads `pid`'s entry, with its parent.
    fn refresh(&mut self, pid: SysinfoPid) {
        self.refresh_as(pid, ProcessRefreshKind::nothing());
    }

    /// Reads what `kind` names of `pid`'s entry, its threads aside.
    fn refresh_as(&mut self, pid: SysinfoPid, kind: ProcessRefreshKind) {
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            kind.without_tasks(),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::process;

    use tempfile::TempDir;

    use super::*;
    use crate::sleeper::Sleeper;

    /// Ancestors any test walk may read.
    const LIMIT: usize = 64;

    /// The agent above a child run straight from this test process, no
    /// shell between them, is this process.
    #[test]
    fn the_agent_above_a_child_is_its_nearest_non_shell_parent() {
        let mut child = Sleeper::start();

        let above = ProcessTable::agent_above(child.pid());
        child.stop();

        assert_eq!(above, Some(Pid::try_new(process::id()).unwrap()));
    }

    /// A child's ancestors start with this test process, and the walk stops
    /// at its limit.
    #[test]
    fn a_child_s_ancestors_start_with_its_parent_and_stop_at_the_limit() {
        let mut child = Sleeper::start();
        let pid = child.pid();
        let this = Pid::try_new(process::id()).unwrap();

        let all = ProcessTable::default().ancestors(pid, LIMIT);
        let one = ProcessTable::default().ancestors(pid, 1);
        child.stop();

        assert_eq!(all.first().map(Ancestor::pid), Some(this), "{all:?}");
        assert_eq!(one.iter().map(Ancestor::pid).collect::<Vec<_>>(), [this]);
    }

    /// A process's working folder is the one it was started in.
    #[test]
    fn a_process_s_working_dir_is_read() {
        let scratch = TempDir::new().unwrap();
        let mut child = Sleeper::start_in(scratch.path());
        let pid = child.pid();

        let dir = ProcessTable::working_dir(pid);
        child.stop();

        assert_eq!(dir, Some(scratch.path().canonicalize().unwrap()));
    }

    /// Each ancestor comes with its process name.
    #[test]
    fn named_ancestors_name_each_process() {
        let mut child = Sleeper::start();
        let pid = child.pid();
        let this = Pid::try_new(process::id()).unwrap();

        let named = ProcessTable::default().ancestors(pid, 1);
        child.stop();

        let [parent] = &named[..] else {
            panic!("one ancestor: {named:?}");
        };
        assert_eq!(parent.pid(), this);
        assert!(!parent.name().is_empty());
    }
}
