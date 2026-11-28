use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

use muster_domain::value::Pid;
use sysinfo::{
    Pid as SysinfoPid, Process, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind,
};

/// Names of the programs that are shells. Finding the shell a process runs
/// in passes over wrappers such as `env`, `timeout` or `mise`; finding the
/// agent above it ([`agent_above`]) passes over only shells, so a wrapper
/// is taken for the agent.
const SHELL_NAMES: &[&str] = &[
    "bash", "zsh", "fish", "sh", "dash", "ash", "ksh", "ksh93", "mksh", "oksh", "pdksh", "yash",
    "posh", "csh", "tcsh", "nu", "elvish", "xonsh", "pwsh", "osh", "ysh", "rc", "es",
];
/// What a login shell's name starts with.
const LOGIN_SHELL_MARK: char = '-';
/// The most ancestors climbed looking for the agent above a process, past
/// any chain of shells an agent runs its hooks or servers under.
const MAX_AGENT_DEPTH: usize = 32;

/// Whether a process named `name` runs a shell, a login shell's leading
/// mark aside.
pub fn is_shell(name: &str) -> bool {
    SHELL_NAMES.contains(&name.trim_start_matches(LOGIN_SHELL_MARK))
}

/// The agent `pid` runs under: its nearest ancestor that is no shell, as an
/// agent runs its hooks, and may run its MCP servers, under `sh -c`. The
/// hooks and the server find it by this one rule, so they meet in one
/// marker. None when the ancestors do not read, or the first that is no
/// shell may be one whose name did not read.
pub fn agent_above(pid: Pid) -> Option<Pid> {
    named_ancestors(&mut System::new(), pid, MAX_AGENT_DEPTH)
        .into_iter()
        .find(|(_, name)| name.is_empty() || !is_shell(name))
        .filter(|(_, name)| !name.is_empty())
        .map(|(ancestor, _)| ancestor)
}

/// The parent-to-children links of every process `sysinfo` last refreshed,
/// for walking the tree under a supervised root.
pub struct ProcessTree {
    /// Each parent's direct children.
    children: HashMap<SysinfoPid, Vec<SysinfoPid>>,
}

impl ProcessTree {
    /// The tree of the processes `system` holds; their parents must have been
    /// refreshed, which every `sysinfo` process refresh does.
    pub fn of(system: &System) -> Self {
        let mut children: HashMap<SysinfoPid, Vec<SysinfoPid>> = HashMap::new();
        for (pid, process) in system.processes() {
            if let Some(parent) = process.parent() {
                children.entry(parent).or_default().push(*pid);
            }
        }
        Self { children }
    }

    /// `root` and every process below it, each once even if the links loop.
    pub fn subtree(&self, root: Pid) -> Vec<SysinfoPid> {
        let mut seen = HashSet::new();
        let mut order = Vec::new();
        let mut stack = vec![SysinfoPid::from_u32(root.into_inner())];
        while let Some(pid) = stack.pop() {
            if !seen.insert(pid) {
                continue;
            }
            order.push(pid);
            if let Some(kids) = self.children.get(&pid) {
                stack.extend(kids);
            }
        }
        order
    }
}

/// The parent of `pid`, its parent and so on, at most `limit` of them,
/// each refreshed in `system` as it is reached.
pub fn ancestors(system: &mut System, pid: Pid, limit: usize) -> Vec<Pid> {
    named_ancestors(system, pid, limit)
        .into_iter()
        .map(|(ancestor, _)| ancestor)
        .collect()
}

/// [`ancestors`] of `pid`, each with its process name, empty when it does
/// not read.
pub fn named_ancestors(system: &mut System, pid: Pid, limit: usize) -> Vec<(Pid, String)> {
    let mut ancestors = Vec::new();
    let mut current = SysinfoPid::from_u32(pid.into_inner());
    refresh_one(system, current);
    while ancestors.len() < limit {
        let Some(parent) = system.process(current).and_then(Process::parent) else {
            break;
        };
        let Ok(parent_pid) = Pid::try_new(parent.as_u32()) else {
            break;
        };
        refresh_one(system, parent);
        let name = system
            .process(parent)
            .map(|process| process.name().to_string_lossy().into_owned())
            .unwrap_or_default();
        ancestors.push((parent_pid, name));
        current = parent;
    }
    ancestors
}

/// The folder `pid` works in now, none when it cannot be read.
pub fn working_dir(pid: Pid) -> Option<PathBuf> {
    let pid = SysinfoPid::from_u32(pid.into_inner());
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing()
            .without_tasks()
            .with_cwd(UpdateKind::Always),
    );
    system.process(pid)?.cwd().map(PathBuf::from)
}

/// Reads `pid`'s entry, with its parent, into `system`.
fn refresh_one(system: &mut System, pid: SysinfoPid) {
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing().without_tasks(),
    );
}

#[cfg(test)]
mod tests {
    use std::process;

    use tempfile::TempDir;

    use super::*;
    use crate::sleeper::Sleeper;

    /// Ancestors any test walk may read.
    const LIMIT: usize = 64;

    /// A process is a shell by its name, a login shell's leading mark
    /// aside; wrappers and other programs are not.
    #[test]
    fn shells_are_told_by_name() {
        for shell in ["bash", "zsh", "fish", "sh", "dash", "ksh", "-bash", "-zsh"] {
            assert!(is_shell(shell), "{shell}");
        }
        for other in ["env", "timeout", "mise", "muster", "sudo", ""] {
            assert!(!is_shell(other), "{other}");
        }
    }

    /// The agent above a child run straight from this test process, no
    /// shell between them, is this process.
    #[test]
    fn the_agent_above_a_child_is_its_nearest_non_shell_parent() {
        let mut child = Sleeper::start();

        let above = agent_above(child.pid());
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

        let all = ancestors(&mut System::new(), pid, LIMIT);
        let one = ancestors(&mut System::new(), pid, 1);
        child.stop();

        assert_eq!(all.first(), Some(&this), "{all:?}");
        assert_eq!(one, [this]);
    }

    /// A process's working folder is the one it was started in.
    #[test]
    fn a_process_s_working_dir_is_read() {
        let scratch = TempDir::new().unwrap();
        let mut child = Sleeper::start_in(scratch.path());
        let pid = child.pid();

        let dir = working_dir(pid);
        child.stop();

        assert_eq!(dir, Some(scratch.path().canonicalize().unwrap()));
    }

    /// Each ancestor comes with its process name.
    #[test]
    fn named_ancestors_name_each_process() {
        let mut child = Sleeper::start();
        let pid = child.pid();
        let this = Pid::try_new(process::id()).unwrap();

        let named = named_ancestors(&mut System::new(), pid, 1);
        child.stop();

        let [(parent, name)] = &named[..] else {
            panic!("one ancestor: {named:?}");
        };
        assert_eq!(*parent, this);
        assert!(!name.is_empty());
    }
}
