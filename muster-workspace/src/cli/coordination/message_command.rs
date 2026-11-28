use clap::Subcommand;
use muster_client::PageSize;

/// Message actions under `muster message`. Absent, the messages kept are
/// listed.
#[derive(Subcommand)]
pub enum MessageCommand {
    /// Send an agent a message, which its hooks show it.
    ///
    /// It arrives on the agent's next tool call, prompt or stop, credited
    /// to the muster CLI, which anyone on this machine can run.
    Send {
        /// The agent's name, as `muster message agents` lists it.
        to: String,
        /// What to tell it.
        body: String,
    },
    /// List the agents seen lately, the most recently seen first.
    Agents {
        /// Agents listed.
        #[arg(long, default_value_t)]
        limit: PageSize,
    },
}
