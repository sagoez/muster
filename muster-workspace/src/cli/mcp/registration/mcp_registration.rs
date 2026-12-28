use getset::CopyGetters;

use crate::cli::{command_line::args::mcp_agent_parser, mcp::registration::mcp_agent::McpAgent};

/// The agent `muster mcp add` or `remove` asks.
#[derive(clap::Args, CopyGetters)]
pub struct McpRegistration {
    /// The agent to set up or remove muster from.
    #[arg(value_parser = mcp_agent_parser())]
    #[getset(get_copy = "pub")]
    agent: McpAgent,
}
