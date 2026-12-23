//! The binary driven as a person or an agent would: a PTY, an interactive
//! shell, an MCP session and a running view.

mod mcp_session;
mod pty;
mod session_start;
pub(crate) mod shell_session;
mod start_source;
mod view_session;

pub use mcp_session::*;
pub use pty::*;
pub use session_start::*;
pub use shell_session::*;
pub use start_source::*;
pub use view_session::*;
