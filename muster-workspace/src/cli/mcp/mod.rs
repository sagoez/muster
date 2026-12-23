//! `muster mcp`: serving the MCP server, setting it up with an agent
//! through the agent's own plugin commands, the context the plugin's
//! session-start hook prints, the guard its tool hook runs, the inbox its
//! mail hooks run, the stdin, watchdog and output plumbing those hooks
//! share, and their quoting.

pub(crate) mod context;
pub(crate) mod guard;
pub(crate) mod hook_agent;
pub(crate) mod hook_event;
pub(crate) mod hook_run;
pub(crate) mod hook_session;
pub(crate) mod inbox;
pub(crate) mod mcp_command;
pub(crate) mod mcp_launch;
pub(crate) mod quoted;
pub(crate) mod registration;
pub(crate) mod session_start;

pub use context::{bounds::CONTEXT_MAX_BYTES, session_context::CONTEXT_DEADLINE};
pub use mcp_launch::*;
pub use registration::plugin_commands::{MARKETPLACE_REPO, PLUGIN_ID, RELEASE_BRANCH};
