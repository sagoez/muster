use std::iter;

use getset::{CopyGetters, Getters};

use crate::cli::mcp::registration::{agent_cli::AgentCli, plugin_change::PluginChange};

/// The repository on GitHub that is muster's marketplace, whose
/// `.claude-plugin/marketplace.json` lists the plugin.
pub const MARKETPLACE_REPO: &str = "sagoez/muster";
/// muster's plugin as the agents name it: the plugin, then the marketplace
/// it comes from, as `.claude-plugin/marketplace.json` names both.
pub const PLUGIN_ID: &str = "muster@muster";
/// The branch every release fast-forwards, which the marketplace is pinned
/// to, so one source serves every muster.
pub const RELEASE_BRANCH: &str = "release";
/// The marketplace's name, as `.claude-plugin/marketplace.json` gives it.
pub const MARKETPLACE_NAME: &str = "muster";
/// The agents' subcommand for plugins.
pub const PLUGIN: &str = "plugin";
/// The agents' subcommand, under [`PLUGIN`], for marketplaces.
pub const MARKETPLACE: &str = "marketplace";
/// The agents' verb that adds a marketplace.
const MARKETPLACE_ADD: &str = "add";
/// Joins the commands of one add as a person would type them in a row.
const COMMAND_SEPARATOR: &str = " && ";
/// Between the words of a command shlex cannot quote.
const WORD_SEPARATOR: &str = " ";

/// The commands an agent's own CLI runs to change muster's plugin.
#[derive(Clone, Debug, PartialEq, Eq, Getters, CopyGetters)]
pub struct PluginCommands {
    /// The agent's program.
    #[getset(get_copy = "pub")]
    program: &'static str,
    /// The arguments of each, in the order they run.
    #[getset(get = "pub")]
    each: Vec<Vec<String>>,
}

impl PluginCommands {
    /// What `cli` runs for `change`.
    pub fn of(cli: AgentCli, change: PluginChange) -> Self {
        Self {
            program: cli.program(),
            each: match change {
                PluginChange::Add => Self::adding(cli),
                PluginChange::Remove => Self::removing(cli),
            },
        }
    }

    /// `commands` of the agent's program as a person would type them, in a row.
    pub fn typed(&self, commands: &[Vec<String>]) -> String {
        commands
            .iter()
            .map(|words| {
                let words: Vec<&str> = iter::once(self.program)
                    .chain(words.iter().map(String::as_str))
                    .collect();
                shlex::try_join(words.iter().copied())
                    .unwrap_or_else(|_| words.join(WORD_SEPARATOR))
            })
            .collect::<Vec<_>>()
            .join(COMMAND_SEPARATOR)
    }

    /// The arguments of the commands `cli` runs to add the plugin: the
    /// marketplace pinned to [`RELEASE_BRANCH`], a refresh of it, the plugin
    /// from it, and, where installing again keeps the old version, an update.
    fn adding(cli: AgentCli) -> Vec<Vec<String>> {
        let pinned = format!("{MARKETPLACE_REPO}{}{RELEASE_BRANCH}", cli.ref_mark());
        let mut commands = vec![
            Self::words(&[PLUGIN, MARKETPLACE, MARKETPLACE_ADD, &pinned]),
            Self::words(&[PLUGIN, MARKETPLACE, cli.refresh(), MARKETPLACE_NAME]),
            Self::words(&[PLUGIN, cli.install(), PLUGIN_ID]),
        ];
        commands.extend(
            cli.update()
                .map(|update| Self::words(&[PLUGIN, update, PLUGIN_ID])),
        );
        commands
    }

    /// The arguments of the command `cli` runs to uninstall the plugin; the
    /// marketplace stays.
    fn removing(cli: AgentCli) -> Vec<Vec<String>> {
        vec![Self::words(&[PLUGIN, cli.uninstall(), PLUGIN_ID])]
    }

    /// `words` as owned arguments.
    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_owned()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::mcp::registration::mcp_agent::McpAgent;

    /// Claude Code adds the marketplace pinned with `#release`, refreshes it,
    /// installs and updates the plugin, and uninstalls it; nothing removes
    /// the marketplace.
    #[test]
    fn claude_pins_the_release_branch_and_updates_and_uninstalls_the_plugin() {
        let cli = McpAgent::Claude.cli().unwrap();
        assert_eq!(*PluginCommands::of(cli, PluginChange::Add).each(), [
            vec!["plugin", "marketplace", "add", "sagoez/muster#release"],
            vec!["plugin", "marketplace", "update", "muster"],
            vec!["plugin", "install", "muster@muster"],
            vec!["plugin", "update", "muster@muster"],
        ]);
        assert_eq!(*PluginCommands::of(cli, PluginChange::Remove).each(), [
            vec!["plugin", "uninstall", "muster@muster"]
        ]);
    }

    /// Codex adds the marketplace pinned with `@release`, upgrades it, adds
    /// the plugin, which moves it to the marketplace's version, and removes
    /// it.
    #[test]
    fn codex_pins_the_release_branch_and_adds_and_removes_the_plugin() {
        let cli = McpAgent::Codex.cli().unwrap();
        assert_eq!(*PluginCommands::of(cli, PluginChange::Add).each(), [
            vec!["plugin", "marketplace", "add", "sagoez/muster@release"],
            vec!["plugin", "marketplace", "upgrade", "muster"],
            vec!["plugin", "add", "muster@muster"],
        ]);
        assert_eq!(*PluginCommands::of(cli, PluginChange::Remove).each(), [
            vec!["plugin", "remove", "muster@muster"]
        ]);
    }

    /// An add is named as a person types it, each command in a row.
    #[test]
    fn an_add_is_named_as_a_person_types_it() {
        let commands = PluginCommands::of(McpAgent::Codex.cli().unwrap(), PluginChange::Add);
        assert_eq!(
            commands.typed(commands.each()),
            "codex plugin marketplace add sagoez/muster@release && codex plugin marketplace upgrade muster && codex plugin add muster@muster"
        );
    }
}
