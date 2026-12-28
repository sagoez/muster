//! Registration through the agent's marketplace commands, or a printed
//! plugin for OpenCode and server entry for Zed.
//! muster edits no agent config file.

use std::{
    io::{self, ErrorKind},
    os::unix::process::ExitStatusExt,
    process::{Command, ExitStatus},
    slice,
};

use muster_client::{runnable, this_binary};
use muster_domain::constants::{APP_NAME, MCP_CONNECTION_KEY, MCP_SUBCOMMAND};
use serde_json::json;
use typed_builder::TypedBuilder;

use crate::cli::{
    failure::error::CliError,
    mcp::registration::{
        mcp_agent::McpAgent,
        plugin_change::PluginChange,
        plugin_commands::{MARKETPLACE, MARKETPLACE_NAME, PLUGIN, PluginCommands},
    },
    present::output::Output,
    rows::row::Row,
};

/// The exit code a shell gives a command a signal ended, plus the signal.
const SIGNAL_EXIT_BASE: i32 = 128;
/// The exit code for an agent that ended with neither a code nor a signal.
const AGENT_FAILED: i32 = 1;
/// Why `--project` is refused: the plugin is installed for the user.
const PROJECT_REFUSED: &str =
    "`muster mcp add` and `remove` set muster up for every project, so they take no --project";
/// Leads the command that failed, after the agent's own error.
const FAILED_COMMAND: &str = "muster stopped after this command failed:";
/// The agents' verb that removes a marketplace, which muster only names.
const MARKETPLACE_REMOVE: &str = "remove";
/// `muster mcp`'s subcommand that adds the plugin.
const ADD_SUBCOMMAND: &str = "add";
/// Leads the command that clears a marketplace named muster from another
/// source, which muster never removes itself, after a failed add. Only
/// that cause calls for it, so it names the agent's words for it.
const CONFLICT_LEAD: &str = "only if the error above says a marketplace named muster is already added from a different source, or its source doesn't match, run:";
/// Between that command and the add to run after it.
const CONFLICT_THEN: &str = ", then";
/// OpenCode loads this module directly, with the same skill the marketplace ships.
const OPENCODE_PLUGIN: &str = include_str!("opencode.js");
pub(crate) const PLUGIN_SKILL: &str = include_str!("../../../../plugin/skills/muster/SKILL.md");
const SKILL_SLOT: &str = "/* muster skill */ null";
const OPENCODE_ADD_NOTE: &str = "Save stdout as .opencode/plugins/muster.js in the project, \
    or ~/.config/opencode/plugins/muster.js for every project. Restart OpenCode 2.6.7 or later.";
const OPENCODE_REMOVE_NOTE: &str = "Move muster.js out of .opencode/plugins/ or \
    ~/.config/opencode/plugins/ and restart OpenCode.";
/// What to do with the printed entry in Zed, which has no command for it.
const ZED_ADD_NOTE: &str = "Zed has no command for this: paste the entry above as a key inside the \"context_servers\" object of Zed's settings.json; see https://zed.dev/docs/ai/mcp";
/// What to delete in Zed to unregister muster.
const ZED_REMOVE_NOTE: &str = "Zed has no command for this: delete the \"muster\" key from the \"context_servers\" object of Zed's settings.json; see https://zed.dev/docs/ai/mcp";

/// One `muster mcp add` or `remove`.
#[derive(Clone, Copy, Debug, TypedBuilder)]
pub struct McpRegister {
    /// The agent whose plugin changes.
    agent: McpAgent,
    /// Whether the plugin goes in or out.
    change: PluginChange,
    /// Whether the command named a project, which it takes none of.
    project_given: bool,
}

impl McpRegister {
    /// Runs the agent's own plugin commands for the change, their output passed
    /// through, or prints the OpenCode plugin or Zed entry. An add pins the
    /// marketplace to the release branch, the same source every time, refreshes
    /// it, and installs the plugin from it, so a plugin already installed moves
    /// to the latest release; nothing is ever removed. When a command fails,
    /// nothing more runs and [`Self::run`] says why. Returns the code to exit
    /// with then: the command's own, or for a signal what a shell reports.
    ///
    /// # Errors
    /// Returns [`CliError::Usage`] when a project was given, as the plugin is
    /// the user's, [`CliError::BinaryGone`] when Zed's entry cannot name this
    /// binary, and [`CliError::AgentMissing`] or [`CliError::AgentNotRunnable`]
    /// when the agent cannot be run.
    pub fn carry_out(self) -> Result<Option<i32>, CliError> {
        if self.project_given {
            return Err(CliError::Usage(PROJECT_REFUSED.to_owned()));
        }
        let Some(cli) = self.agent.cli() else {
            if self.agent == McpAgent::OpenCode {
                self.opencode();
            } else {
                self.zed()?;
            }
            return Ok(None);
        };
        let failed = self.run(&PluginCommands::of(cli, self.change))?;
        if failed.is_none()
            && self.change == PluginChange::Add
            && let Some(note) = cli.after_add()
        {
            Row::warning(note).print_on_stderr();
        }
        Ok(failed)
    }

    /// Runs each of the agent's `commands` in turn, on muster's own terminal,
    /// stopping at the first that fails. A failed command is named, and for a failed marketplace add, so is the remove to
    /// run when the agent's error says a marketplace named muster is there from
    /// another source. Returns the code to exit with.
    ///
    /// # Errors
    /// Returns what [`Self::not_run`] makes of a failure to start the agent,
    /// naming every command to run once it is installed.
    fn run(self, commands: &PluginCommands) -> Result<Option<i32>, CliError> {
        let program = commands.program();
        for (index, words) in commands.each().iter().enumerate() {
            let status = Command::new(program)
                .args(words)
                .status()
                .map_err(|source| {
                    Self::not_run(program, source, &commands.typed(commands.each()))
                })?;
            if status.success() {
                continue;
            }
            Row::warning(format!(
                "{FAILED_COMMAND} {}",
                commands.typed(slice::from_ref(words))
            ))
            .print_on_stderr();
            if self.change == PluginChange::Add && index == 0 {
                Row::warning(format!(
                    "{CONFLICT_LEAD} {program} {PLUGIN} {MARKETPLACE} {MARKETPLACE_REMOVE} {MARKETPLACE_NAME}{CONFLICT_THEN} {APP_NAME} {MCP_SUBCOMMAND} {ADD_SUBCOMMAND} {agent}",
                    agent = self.agent
                )).print_on_stderr();
            }
            return Ok(Some(Self::exit_code(status)));
        }
        Ok(None)
    }

    /// Why `program` did not start: missing, naming `missing` to run once it is
    /// installed, else not runnable.
    fn not_run(program: &'static str, source: io::Error, missing: &str) -> CliError {
        if source.kind() == ErrorKind::NotFound {
            CliError::AgentMissing {
                program,
                source,
                command: missing.to_owned(),
            }
        } else {
            CliError::AgentNotRunnable { program, source }
        }
    }

    /// Prints the standalone OpenCode plugin or tells the user how to remove it.
    fn opencode(self) {
        match self.change {
            PluginChange::Add => {
                let skill = json!(PLUGIN_SKILL).to_string();
                let plugin = OPENCODE_PLUGIN.replacen(SKILL_SLOT, &skill, 1);
                Output::Raw(plugin.as_bytes()).emit();
                Row::warning(OPENCODE_ADD_NOTE).print_on_stderr();
            },
            PluginChange::Remove => Row::warning(OPENCODE_REMOVE_NOTE).print_on_stderr(),
        }
    }

    /// Prints Zed's server entry naming this binary for an add, or what to
    /// delete for a remove: Zed has no plugin with hooks, so it gets the server
    /// alone.
    ///
    /// # Errors
    /// Returns [`CliError::BinaryGone`] when the binary was replaced or removed
    /// since it started and nothing runnable is left at its path.
    fn zed(self) -> Result<(), CliError> {
        if self.change == PluginChange::Remove {
            Row::warning(ZED_REMOVE_NOTE).print_on_stderr();
            return Ok(());
        }
        let binary = this_binary();
        let binary = runnable(&binary).ok_or(CliError::BinaryGone(binary))?;
        let entry = json!({
            "command": binary.display().to_string(),
            "args": [MCP_SUBCOMMAND],
        });
        let entry = serde_json::to_string_pretty(&entry).unwrap_or_default();
        Output::Line(&format!("\"{MCP_CONNECTION_KEY}\": {entry}")).emit();
        Row::warning(ZED_ADD_NOTE).print_on_stderr();
        Ok(())
    }

    /// The code muster exits with for an agent that ended by `status`: its own
    /// code, or for a signal what a shell reports.
    fn exit_code(status: ExitStatus) -> i32 {
        status.code().unwrap_or_else(|| {
            status
                .signal()
                .map_or(AGENT_FAILED, |signal| SIGNAL_EXIT_BASE + signal)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, fs, path::Path};

    use muster_domain::{
        constants::{APP_NAME, APP_VERSION, MCP_CONNECTION_KEY, MCP_SUBCOMMAND},
        coordination::{HERDR_PANE_ENV, MUSTER_AGENT_ENV},
    };
    use muster_os::private_dir::{RUNTIME_DIR_ENV, STATE_HOME_ENV};
    use serde_json::Value;
    use strum::IntoEnumIterator;

    use super::*;
    use crate::cli::mcp::{
        context::session_context::CONTEXT_DEADLINE,
        guard::hook::hook_tool::HookTool,
        hook_event::HookEvent,
        hook_run::HOOK_DEADLINE,
        mcp_command::{CONTEXT_SUBCOMMAND, GUARD_SUBCOMMAND, INBOX_SUBCOMMAND},
        registration::plugin_commands::{MARKETPLACE_REPO, PLUGIN_ID},
    };

    /// Separates the tool names of a hook's matcher, as both agents read it.
    const MATCHER_SEPARATOR: char = '|';
    /// The repository root, which is the plugin's marketplace, from this
    /// crate's folder.
    const REPOSITORY: &str = "..";
    /// The marketplace manifest both agents read.
    const MARKETPLACE_MANIFEST: &str = ".claude-plugin/marketplace.json";
    /// The plugin's manifest, under its folder.
    const PLUGIN_MANIFEST: &str = ".claude-plugin/plugin.json";
    /// The plugin's MCP servers file, under its folder.
    const PLUGIN_SERVERS: &str = ".mcp.json";
    /// The plugin's hooks file, under its folder.
    const PLUGIN_HOOKS: &str = "hooks/hooks.json";
    /// The repository this plugin is published from, as GitHub names it.
    const GITHUB: &str = "https://github.com/";

    /// The JSON of `path` under the repository root.
    fn manifest(path: &Path) -> Value {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(REPOSITORY)
            .join(path);
        let text = fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path:?}: {error}"));
        serde_json::from_str(&text).unwrap_or_else(|error| panic!("{path:?}: {error}"))
    }

    /// The manifests parse and agree with the code and with this release:
    /// the marketplace and plugin names make [`PLUGIN_ID`], the repository
    /// is [`MARKETPLACE_REPO`], both versions are this crate's, so the
    /// release branch holds the plugin of the release on it, the server
    /// runs the bare `muster mcp`, and the one SessionStart group, matching
    /// every start, runs `muster mcp context` first, so it never fails or
    /// prints an error, within a limit past the context's own deadline, and
    /// then the inbox, which
    /// [`the_plugin_runs_the_inbox_on_every_mail_event`] checks. It runs under
    /// `sh`, as Codex hands a hook to the user's login shell, which may not
    /// be POSIX.
    #[test]
    fn the_plugin_manifests_name_the_server_and_the_session_start_hook() {
        let marketplace = manifest(Path::new(MARKETPLACE_MANIFEST));
        let (plugin_name, marketplace_name) = PLUGIN_ID.split_once('@').unwrap();
        assert_eq!(marketplace["name"], marketplace_name);
        assert_eq!(marketplace_name, MARKETPLACE_NAME);
        let [entry] = marketplace["plugins"].as_array().unwrap().as_slice() else {
            panic!("one plugin: {marketplace}");
        };
        assert_eq!(entry["name"], plugin_name);
        assert_eq!(entry["version"], APP_VERSION);
        assert_eq!(entry["repository"], format!("{GITHUB}{MARKETPLACE_REPO}"));
        let folder = Path::new(entry["source"].as_str().unwrap());

        let plugin = manifest(&folder.join(PLUGIN_MANIFEST));
        assert_eq!(plugin["name"], plugin_name);
        assert_eq!(plugin["version"], APP_VERSION);

        let servers = manifest(&folder.join(PLUGIN_SERVERS));
        assert_eq!(
            servers["mcpServers"][MCP_CONNECTION_KEY],
            json!({
                "command": APP_NAME,
                "args": [MCP_SUBCOMMAND],
                "env_vars": [MUSTER_AGENT_ENV, HERDR_PANE_ENV, STATE_HOME_ENV, RUNTIME_DIR_ENV],
            }),
            "the bare muster from PATH, handed the variables its id comes from and those \
             placing its state and socket, which Codex clears for a server, so the server, \
             the hooks and the CLI share one database and name one agent alike"
        );

        let hooks = manifest(&folder.join(PLUGIN_HOOKS));
        let [group] = hooks["hooks"]["SessionStart"]
            .as_array()
            .unwrap()
            .as_slice()
        else {
            panic!("one SessionStart group: {hooks}");
        };
        assert!(
            group.get("matcher").is_none(),
            "every session start: {group}"
        );
        let [hook, _inbox] = group["hooks"].as_array().unwrap().as_slice() else {
            panic!("the context, then the inbox: {group}");
        };
        assert_eq!(hook["type"], "command");
        assert_eq!(
            hook["command"],
            format!(
                "sh -c '{{ {APP_NAME} {MCP_SUBCOMMAND} {CONTEXT_SUBCOMMAND} || true; }} 2>/dev/null'"
            ),
            "a hook that never fails or prints an error"
        );
        assert!(
            hook["timeout"].as_u64().unwrap() > CONTEXT_DEADLINE.as_secs(),
            "the context ends well inside the hook's limit: {hook}"
        );
    }

    /// Every event the inbox answers runs `muster mcp inbox` on its every
    /// occurrence, so it never fails or prints an error, within a limit past
    /// the inbox's own deadline; the plugin hooks no other event but the
    /// guard's.
    #[test]
    fn the_plugin_runs_the_inbox_on_every_mail_event() {
        let marketplace = manifest(Path::new(MARKETPLACE_MANIFEST));
        let folder = Path::new(marketplace["plugins"][0]["source"].as_str().unwrap());
        let hooks = manifest(&folder.join(PLUGIN_HOOKS));
        let inbox = format!(
            "sh -c '{{ {APP_NAME} {MCP_SUBCOMMAND} {INBOX_SUBCOMMAND} || true; }} 2>/dev/null'"
        );
        let hooked: BTreeSet<&str> = hooks["hooks"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        let answered: BTreeSet<&str> = HookEvent::iter().map(Into::into).collect();
        assert_eq!(hooked, answered);
        let mail = HookEvent::iter()
            .filter(|event| event.mail_check().is_some())
            .map(<&str>::from);
        for event in mail {
            let [group] = hooks["hooks"][event].as_array().unwrap().as_slice() else {
                panic!("one {event} group: {hooks}");
            };
            assert!(group.get("matcher").is_none(), "every {event}: {group}");
            let hook = group["hooks"]
                .as_array()
                .unwrap()
                .iter()
                .find(|hook| hook["command"] == inbox.as_str())
                .unwrap_or_else(|| panic!("{event} runs the inbox: {group}"));
            assert!(
                hook["timeout"].as_u64().unwrap() > HOOK_DEADLINE.as_secs(),
                "the inbox ends well inside the hook's limit: {hook}"
            );
        }
    }

    /// The one PreToolUse hook matches every tool the guard holds and runs
    /// `muster mcp guard` so it never fails or prints an error, within a
    /// limit past the guard's own deadline; no other tool hook runs before
    /// a call.
    #[test]
    fn the_plugin_hook_runs_the_guard_on_every_guarded_tool() {
        let marketplace = manifest(Path::new(MARKETPLACE_MANIFEST));
        let folder = Path::new(marketplace["plugins"][0]["source"].as_str().unwrap());
        let hooks = manifest(&folder.join(PLUGIN_HOOKS));
        let guarded = <&str>::from(HookEvent::PreToolUse);
        let [group] = hooks["hooks"][guarded].as_array().unwrap().as_slice() else {
            panic!("one PreToolUse group: {hooks}");
        };
        let matched: Vec<&str> = group["matcher"]
            .as_str()
            .unwrap()
            .split(MATCHER_SEPARATOR)
            .collect();
        let tools: Vec<&'static str> = HookTool::iter().map(Into::into).collect();
        assert_eq!(matched, tools);
        let [hook] = group["hooks"].as_array().unwrap().as_slice() else {
            panic!("one hook: {group}");
        };
        assert_eq!(
            hook["command"],
            format!(
                "sh -c '{{ {APP_NAME} {MCP_SUBCOMMAND} {GUARD_SUBCOMMAND} || true; }} 2>/dev/null'"
            ),
            "a hook that never fails or prints an error"
        );
        assert!(
            hook["timeout"].as_u64().unwrap() > HOOK_DEADLINE.as_secs(),
            "the guard ends well inside the hook's limit: {hook}"
        );
    }
}
