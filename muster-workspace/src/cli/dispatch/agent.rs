//! `muster mcp`: the server, and the answers the agent's hooks print.

use std::{
    env,
    io::{self, Write},
    path::PathBuf,
    process::{exit, id as own_pid},
    thread,
    time::Duration,
};

use muster_client::{OpenedState, env_project, this_binary};
use muster_domain::{constants::MUSTER_PROJECT_ENV, coordination::AgentId, value::Pid};
use muster_herdr::OCCUPANT_CALL_TIMEOUT;
use muster_os::{clock::epoch_now, path::home_dir};

use super::dispatcher::Dispatcher;
use crate::cli::{
    command_line::cli_exit::CliExit,
    failure::error::CliError,
    mcp::{
        context::{
            agent_line::AgentLine,
            fence::Fence,
            printed_lines::PrintedLines,
            session_context::{CONTEXT_DEADLINE, NOT_A_PROJECT, SessionContext},
        },
        guard::{
            hook_answer::HookAnswer,
            memory::claude_dir::{CLAUDE_CONFIG_DIR_ENV, ClaudeDir},
        },
        hook_agent::{HookAgent, SESSION_MARKER_WAIT},
        hook_run::{HOOK_DEADLINE, HookLine, HookRun},
        inbox::inbox_answer::InboxAnswer,
        mcp_command::McpCommand,
        mcp_launch::McpLaunch,
        registration::{
            mcp_agent::McpAgent, mcp_register::McpRegister, plugin_change::PluginChange,
        },
        session_start::session_start_input::{SESSION_INPUT_WAIT, SessionStartInput},
    },
    present::{answer_form::AnswerForm, output::Output},
};

/// What the context's deadline keeps beyond its waits, in milliseconds: the
/// marker's lock wait, a poll's overshoot and reading the state.
const CONTEXT_HEADROOM_MS: u128 = 1000;

/// A hook's wait for its agent's marker, the one herdr call that names the
/// agent, and their headroom fit the hook's deadline.
const _: () = assert!(
    SESSION_MARKER_WAIT.as_millis() + OCCUPANT_CALL_TIMEOUT.as_millis() + CONTEXT_HEADROOM_MS
        <= HOOK_DEADLINE.as_millis()
);

/// The context's waits for its input and its agent's marker, the one herdr
/// call that names the agent, and their headroom fit its deadline, so the
/// watchdog never ends a healthy run.
const _: () = assert!(
    SESSION_INPUT_WAIT.as_millis()
        + SESSION_MARKER_WAIT.as_millis()
        + OCCUPANT_CALL_TIMEOUT.as_millis()
        + CONTEXT_HEADROOM_MS
        <= CONTEXT_DEADLINE.as_millis()
);

impl Dispatcher<'_> {
    /// `muster mcp context`: names the agent from the session id its
    /// SessionStart hook input carries, read from stdin when that is no
    /// terminal, and prints the line saying the name muster knows it by, then
    /// the session context of the project `--project`, `MUSTER_PROJECT` or the
    /// current folder names, rendered whole, all in one `write_all`, the state
    /// read-only. In a folder no project contains that `muster projects add`
    /// would register, the context is [`NOT_A_PROJECT`]. It prints no context in
    /// a folder registration refuses, without a current database, or on any
    /// other failure, and no name for an agent none is found for. A watchdog
    /// ends it, exiting with success, at [`CONTEXT_DEADLINE`]; a thread stuck
    /// in uninterruptible I/O is bounded only by the hook's own time limit. The
    /// fence is fresh for each run.
    fn print_session_context(&self) {
        thread::spawn(|| {
            thread::sleep(CONTEXT_DEADLINE);
            exit(CliExit::Success.code());
        });
        let printed: Vec<String> = self
            .session_agent()
            .as_ref()
            .map(AgentLine::naming)
            .into_iter()
            .chain(self.project_context())
            .collect();
        if !printed.is_empty() {
            let _ = io::stdout()
                .lock()
                .write_all(PrintedLines(&printed).to_string().as_bytes());
        }
    }

    /// The agent a session start names from its hook input on stdin, when it
    /// has no name yet, waiting for the agent's server to mark it only while
    /// that server may still be starting; none without a marked agent, as no
    /// other name is sure to be the one its server writes as.
    fn session_agent(&self) -> Option<AgentId> {
        let input = SessionStartInput::from_stdin(SESSION_INPUT_WAIT);
        let markers = self.invocation.ports().agent_markers();
        let occupant = self.invocation.ports().pane_occupant();
        let hook = Pid::try_new(own_pid()).ok()?;
        HookAgent::builder()
            .markers(markers.as_ref())
            .occupant(occupant.as_ref())
            .env(&|key| env::var(key).ok())
            .session(input.as_ref().and_then(SessionStartInput::session))
            .hook(hook)
            .wait(input.as_ref().map_or(Duration::ZERO, |input| {
                input.marker_wait(SESSION_MARKER_WAIT)
            }))
            .build()
            .resolve_marked()
    }

    /// The session context of the project the invocation names, or
    /// [`NOT_A_PROJECT`] in a folder `muster projects add` would register;
    /// none in a folder registration refuses, without a current database, or
    /// on any other failure.
    fn project_context(&self) -> Option<String> {
        let store = self
            .invocation
            .ports()
            .existing_state()
            .ok()
            .and_then(OpenedState::current)?;
        match self.invocation.project(store.as_ref()) {
            Ok(project) => SessionContext::builder()
                .store(store.as_ref())
                .project(&project)
                .now(epoch_now())
                .fence(&Fence::fresh())
                .build()
                .text()
                .ok(),
            Err(CliError::NotAProject { .. }) => self
                .invocation
                .target(store.as_ref())
                .ok()?
                .registrable_alone(home_dir().as_deref(), store.as_ref())
                .ok()
                .map(|_| NOT_A_PROJECT.to_owned()),
            Err(_) => None,
        }
    }

    /// `muster mcp guard`: answers the agent's PreToolUse hook read on stdin,
    /// as the agent its MCP server writes as, and prints the answer, if any, in
    /// one `write_all`. It reads its input first, so the agent never writes
    /// into a closed pipe, and prints nothing for an agent no name is found
    /// for; a watchdog ends it, exiting with success and so letting the call
    /// run, at [`HOOK_DEADLINE`](crate::cli::mcp::hook_run::HOOK_DEADLINE).
    fn print_guard_answer(&self) {
        let Some(run) = HookRun::read() else {
            return;
        };
        let env_root = env_project(env::var_os(MUSTER_PROJECT_ENV).map(PathBuf::from));
        let home = home_dir();
        let claude = ClaudeDir::of(
            env::var_os(CLAUDE_CONFIG_DIR_ENV).map(PathBuf::from),
            home.as_deref(),
        );
        let answer = HookAnswer::builder()
            .ports(self.invocation.ports())
            .env(&|key| env::var(key).ok())
            .hook(run.hook())
            .env_project(env_root.as_deref())
            .home(home.as_deref())
            .claude_dir(claude.as_ref())
            .build()
            .answer(run.raw());
        if let Some(answer) = answer {
            let _ = HookLine(&answer).print();
        }
    }

    /// `muster mcp inbox`: answers the agent's mail hook read on stdin with the
    /// mail waiting for it, and marks that mail delivered only once the reply
    /// was printed whole, so a hook cut short shows it again later. It reads
    /// its input first, so the agent never writes into a closed pipe, and a
    /// watchdog ends it, showing nothing, at [`HOOK_DEADLINE`](crate::cli::mcp::hook_run::HOOK_DEADLINE).
    fn print_inbox(&self) {
        let Some(run) = HookRun::read() else {
            return;
        };
        let reply = InboxAnswer::builder()
            .ports(self.invocation.ports())
            .env(&|key| env::var(key).ok())
            .hook(run.hook())
            .build()
            .answer(run.raw());
        if let Some(reply) = reply
            && HookLine(reply.text()).print().is_ok()
        {
            reply.shown();
        }
    }

    /// Serves muster to agents as an MCP server over stdio, blocking until the
    /// connecting agent disconnects or a signal ends it; with `print_config`,
    /// prints the paste-in config snippet, which names no project, instead.
    /// Each call resolves its project from the folder `--project` names, or
    /// else the current one, so a folder registered later is found and one
    /// entry serves every project.
    pub(super) fn serve_mcp(&self, print_config: bool, agent: Option<String>) {
        if print_config {
            Output::Line(&self.invocation.ports().mcp_config(&this_binary())).emit();
            return;
        }
        let launch = self.invocation.store().and_then(|store| {
            let cwd = self.invocation.cwd()?;
            let base = if self.invocation.names_project() {
                self.invocation
                    .target(store.as_ref())?
                    .root()
                    .as_ref()
                    .clone()
            } else {
                cwd.clone()
            };
            Ok(McpLaunch::builder()
                .cwd(cwd)
                .base(base)
                .agent(agent)
                .build())
        });
        let launch = match launch {
            Ok(launch) => launch,
            Err(error) => AnswerForm::Lines.fail(&error),
        };
        if let Err(error) = self.invocation.ports().serve_mcp(launch) {
            Self::fail_with(&error);
        }
    }

    /// Runs the `muster mcp` action `command`: what an agent's hooks run, or its
    /// plugin added or removed.
    pub(super) fn mcp(&self, command: McpCommand) {
        match command {
            McpCommand::Context => self.print_session_context(),
            McpCommand::Guard => self.print_guard_answer(),
            McpCommand::Inbox => self.print_inbox(),
            McpCommand::Add(args) => {
                self.change_plugin(args.agent(), PluginChange::Add);
            },
            McpCommand::Remove(args) => {
                self.change_plugin(args.agent(), PluginChange::Remove);
            },
        }
    }

    /// `muster mcp add` or `remove`: runs `change` for `agent`, and ends with
    /// the code of the agent's command that failed, or with muster's own
    /// failure.
    fn change_plugin(&self, agent: McpAgent, change: PluginChange) {
        let outcome = McpRegister::builder()
            .agent(agent)
            .change(change)
            .project_given(self.invocation.project_flag().is_some())
            .build()
            .carry_out();
        match outcome {
            Ok(None) => {},
            Ok(Some(code)) => exit(code),
            Err(error) => AnswerForm::Lines.fail(&error),
        }
    }
}
