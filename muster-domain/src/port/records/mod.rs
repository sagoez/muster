//! Ports for what muster records outside the stack: run ends, raised edits,
//! pending idle stops, shells, the agents MCP servers serve, the flags
//! telling an agent mail waits and the images messages carry.

mod agent_markers;
mod delivery_queue;
mod mail_flags;
mod mail_images;
mod pending_idle_stops;
mod raised_edits;
mod run_history;
mod shell_registry;

pub use agent_markers::*;
pub use delivery_queue::*;
pub use mail_flags::*;
pub use mail_images::*;
pub use pending_idle_stops::*;
pub use raised_edits::*;
pub use run_history::*;
pub use shell_registry::*;
