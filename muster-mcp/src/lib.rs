//! The MCP server an agent launches over stdio: each project's stack
//! definition, its live processes through the muster service, the machine's
//! settings, the shared notes, todos, key-values and locks, and the messages
//! agents send each other. Each call resolves its own project.

mod caller;
mod config;
mod coordination;
mod ledger;
mod mail;
mod open;
mod process;
mod project;
mod result;
mod runtime;
mod stack;
mod tracking;

pub use caller::*;
pub use result::*;
pub use runtime::*;
