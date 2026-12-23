use getset::CopyGetters;
use typed_builder::TypedBuilder;

use crate::value::{Pid, StartToken};

/// One running agent, such as a Claude Code or Codex process: its pid and
/// that process's start token, so a later process reusing the pid is a
/// different agent. Its MCP server and its hooks are its children.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, CopyGetters, TypedBuilder)]
#[getset(get_copy = "pub")]
pub struct AgentProcess {
    /// The agent's process id.
    pid: Pid,
    /// When that process started, as the OS marks it.
    start: StartToken,
}
