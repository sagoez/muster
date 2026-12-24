//! The rmcp server and its runtime: what it works with, what it tells
//! agents, and how long a call may block.

pub(crate) mod always_load;
pub(crate) mod arg_field;
pub(crate) mod bounds;
mod described;
mod ending_signals;
mod in_flight;
pub(crate) mod mcp_deps;
mod mcp_error;
mod placeholder;
pub(crate) mod progress;
#[cfg(test)]
pub(crate) mod recorders;
pub(crate) mod server;
mod stdio_runtime;
#[cfg(test)]
pub(crate) mod test_support;
mod tool_name;
mod wakes_in_flight;

pub use arg_field::ArgField;
pub use in_flight::InFlight;
pub use mcp_deps::*;
pub use mcp_error::*;
pub use server::{MusterMcp, connection_config};
pub use stdio_runtime::*;
pub use tool_name::ToolName;
pub use wakes_in_flight::WakesInFlight;
