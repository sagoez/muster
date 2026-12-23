use std::io;

use muster_domain::{config::ConfigError, pty::PtyError};
use muster_mcp::McpError;
use muster_os::no_state_dir::NoStateDir;
use muster_protocol::holder::HolderError;
use muster_service::ServiceError;
use muster_web::WebError;
use thiserror::Error;

/// Top-level error type for muster.
///
/// Domain and adapter modules define their own error enums; this aggregates
/// them transparently so each error's `Display` speaks for itself.
#[derive(Debug, Error)]
pub enum MusterError {
    /// An I/O failure while driving the terminal or a child process.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// No state directory can be resolved.
    #[error(transparent)]
    NoStateDir(#[from] NoStateDir),
    /// A failure reading or writing muster's stored state.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// A PTY / process-spawning failure.
    #[error(transparent)]
    Pty(#[from] PtyError),
    /// A process holder failure.
    #[error(transparent)]
    Holder(#[from] HolderError),
    /// A service failure.
    #[error(transparent)]
    Service(#[from] ServiceError),
    /// An MCP server failure.
    #[error(transparent)]
    Mcp(#[from] McpError),
    /// A `muster view` failure.
    #[error(transparent)]
    View(#[from] WebError),
}
