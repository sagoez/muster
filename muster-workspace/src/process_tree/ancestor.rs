use getset::{CopyGetters, Getters};
use muster_domain::value::Pid;
use typed_builder::TypedBuilder;

/// Names of the programs that are shells. Finding the shell a process runs
/// in passes over wrappers such as `env`, `timeout` or `mise`; finding the
/// agent above it ([`ProcessTable::agent_above`](super::ProcessTable::agent_above)) passes over only shells, so a wrapper
/// is taken for the agent.
const SHELL_NAMES: &[&str] = &[
    "bash", "zsh", "fish", "sh", "dash", "ash", "ksh", "ksh93", "mksh", "oksh", "pdksh", "yash",
    "posh", "csh", "tcsh", "nu", "elvish", "xonsh", "pwsh", "osh", "ysh", "rc", "es",
];
/// What a login shell's name starts with.
const LOGIN_SHELL_MARK: char = '-';

/// A process that another runs under.
#[derive(Clone, Debug, PartialEq, Eq, Getters, CopyGetters, TypedBuilder)]
pub struct Ancestor {
    /// Its pid.
    #[getset(get_copy = "pub")]
    pid: Pid,
    /// Its process name, empty when it does not read.
    #[getset(get = "pub")]
    name: String,
}

impl Ancestor {
    /// Whether it runs a shell, a login shell's leading mark aside.
    pub fn is_shell(&self) -> bool {
        SHELL_NAMES.contains(&self.name.trim_start_matches(LOGIN_SHELL_MARK))
    }

    /// The ancestors `raw` names, each a pid and its process name.
    #[cfg(test)]
    pub(crate) fn listed(raw: &[(u32, &str)]) -> Vec<Self> {
        raw.iter()
            .map(|(pid, name)| Self {
                pid: Pid::try_new(*pid).unwrap(),
                name: (*name).to_string(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Any pid a process may have; pid 1 is none.
    const PID: u32 = 2;

    /// A process is a shell by its name, a login shell's leading mark
    /// aside; wrappers and other programs are not.
    #[test]
    fn shells_are_told_by_name() {
        for shell in ["bash", "zsh", "fish", "sh", "dash", "ksh", "-bash", "-zsh"] {
            assert!(Ancestor::listed(&[(PID, shell)])[0].is_shell(), "{shell}");
        }
        for other in ["env", "timeout", "mise", "muster", "sudo", ""] {
            assert!(!Ancestor::listed(&[(PID, other)])[0].is_shell(), "{other}");
        }
    }
}
