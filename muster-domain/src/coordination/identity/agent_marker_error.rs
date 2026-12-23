use thiserror::Error;

use crate::value::Pid;

/// Why an agent's marker could not be written.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AgentMarkerError {
    /// The marker file could not be written.
    #[error("cannot write the agent marker for pid {pid}: {reason}")]
    Write {
        /// The agent whose marker it was.
        pid: Pid,
        /// What the filesystem said.
        reason: String,
    },
}
