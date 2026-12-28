use clap::Subcommand;

use super::registration::mcp_registration::McpRegistration;

/// The subcommand of `muster mcp` that prints a session's context.
pub const CONTEXT_SUBCOMMAND: &str = "context";
/// The hidden subcommand of `muster mcp` the plugin's tool hooks run.
pub const GUARD_SUBCOMMAND: &str = "guard";
/// The hidden subcommand of `muster mcp` the plugin's mail hooks run.
pub const INBOX_SUBCOMMAND: &str = "inbox";

/// What `muster mcp` does instead of serving.
#[derive(Subcommand)]
pub enum McpCommand {
    /// Set muster up with an agent, through the agent's own plugins.
    ///
    /// For claude and codex this runs the agent's own plugin commands, their
    /// output shown, to install muster's plugin from the latest release: its
    /// MCP server, its skill, a SessionStart hook running `muster mcp
    /// context`, and a PreToolUse hook running `muster mcp guard`. muster
    /// edits no config file itself, and fails with the agent's exit code.
    /// For opencode this prints the OpenCode 2 plugin to save as
    /// .opencode/plugins/muster.js. For zed it prints the server entry.
    Add(McpRegistration),
    /// Take muster's plugin out of an agent.
    ///
    /// Runs the agent's own plugin uninstall, its output shown, and exits as
    /// it does. The marketplace stays. For opencode and zed this prints
    /// removal instructions.
    Remove(McpRegistration),
    /// Print this project's notes, todos and locks for an agent's session.
    ///
    /// muster's plugin runs this when a session starts, resumes, clears or
    /// compacts. It names the agent from the session id its hook input on
    /// stdin carries and says that name first. Then it prints a fenced,
    /// labelled block of at most a few thousand bytes, a hint outside a
    /// project and nothing on any failure, always exiting 0.
    #[command(name = CONTEXT_SUBCOMMAND)]
    Context,
    /// Answer an agent's PreToolUse hook, read on stdin.
    ///
    /// muster's plugin runs this before edits and shell commands. It
    /// refuses an edit to a project's file, or a git or gh command changing
    /// or publishing a checkout, until the agent holds an in-progress todo,
    /// and the git one until it holds the checkout's lock. It only reads,
    /// and prints nothing, letting the call run, for a call touching no
    /// project, for an agent it cannot identify and on any failure, always
    /// exiting 0.
    #[command(name = GUARD_SUBCOMMAND, hide = true)]
    Guard,
    /// Answer an agent's mail hook, read on stdin.
    ///
    /// muster's plugin runs this when a session starts, on each prompt,
    /// after each tool call and when the agent would stop. It shows the
    /// messages other agents sent this one, fenced as unverified and marked
    /// delivered, at most a few at a time; a stop is kept going once so the
    /// agent reads them. After a call or a prompt it opens the database only
    /// when the agent's mail flag is up. It prints nothing for a subagent,
    /// for an agent it cannot identify and on any failure, always exiting 0.
    #[command(name = INBOX_SUBCOMMAND, hide = true)]
    Inbox,
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use crate::cli::command_line::args::Args;

    /// `mcp add`'s help says the plugin comes from the latest release, as
    /// the marketplace tracks the release branch, not this binary.
    #[test]
    fn the_add_help_names_the_latest_release() {
        let command = Args::command();
        let help = command
            .find_subcommand("mcp")
            .and_then(|mcp| mcp.find_subcommand("add"))
            .and_then(|add| add.get_long_about())
            .map(ToString::to_string)
            .unwrap_or_default();
        assert!(
            help.contains("latest release") && !help.contains("this release"),
            "{help}"
        );
    }
}
