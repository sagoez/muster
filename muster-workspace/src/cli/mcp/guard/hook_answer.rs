use std::{path::Path, str::FromStr, time::Duration};

use getset::CopyGetters;
use muster_domain::value::Pid;
use muster_os::clock::epoch_now;
use typed_builder::TypedBuilder;

use crate::cli::{
    command_line::cli_ports::CliPorts,
    mcp::{
        guard::{
            guarded_call::GuardedCall,
            hook::{hook_input::HookInput, hook_reply::Denial, hook_tool::HookTool},
            memory::claude_dir::ClaudeDir,
            refusal::Refusal,
        },
        hook_agent::HookAgent,
    },
};

/// What `muster mcp guard` answers an agent's PreToolUse hook: a denial as
/// hook JSON, or none to let the call run. It is built once per hook run
/// from the environment.
#[derive(CopyGetters, TypedBuilder)]
#[getset(get_copy = "pub")]
pub struct HookAnswer<'a> {
    /// What reaches the database and the agent markers.
    ports: &'a dyn CliPorts,
    /// The hook's environment, naming the agent when no marker does.
    env: &'a dyn Fn(&str) -> Option<String>,
    /// The hook's own process, below the agent calling.
    hook: Pid,
    /// The folder `MUSTER_PROJECT` names.
    env_project: Option<&'a Path>,
    /// The user's home folder, for `~` in a command.
    home: Option<&'a Path>,
    /// Claude Code's config folder, holding its memory files.
    claude_dir: Option<&'a ClaudeDir>,
}

impl HookAnswer<'_> {
    /// The answer to the PreToolUse input `raw`, for the agent [`HookAgent`]
    /// finds, which this hook names from the input's session when no hook
    /// has yet. A fact about the work bound for Claude Code's memory is
    /// sent to the notes of the project [`GuardedCall::shared_fact_project`]
    /// names; otherwise the call needs the todos and locks
    /// [`GuardedCall::scopes`] names. None on input that does not read, for
    /// a call touching nothing guarded, for an agent no name is found for,
    /// without a current database, or on any other failure.
    pub fn answer(&self, raw: &str) -> Option<String> {
        let input: HookInput = serde_json::from_str(raw).ok()?;
        let tool = HookTool::from_str(input.tool_name()).ok()?;
        let touched = tool.touched(input.tool_input(), input.cwd(), self.home());
        if touched.is_empty() {
            return None;
        }
        let markers = self.ports().agent_markers();
        let occupant = self.ports().pane_occupant();
        let me = HookAgent::builder()
            .markers(markers.as_ref())
            .occupant(occupant.as_ref())
            .env(self.env())
            .session(input.session())
            .hook(self.hook())
            .wait(Duration::ZERO)
            .build()
            .resolve()?;
        let state = self.ports().existing_state().ok()?.current()?;
        let call = GuardedCall::builder()
            .store(state.as_ref())
            .tool(tool)
            .input(&input)
            .touched(touched)
            .env_project(self.env_project())
            .build();
        if let Some(project) = self
            .claude_dir()
            .and_then(|claude_dir| call.shared_fact_project(claude_dir))
        {
            return Some(Denial(&Refusal::for_memory(&project)).to_string());
        }
        let scopes = call.scopes()?;
        Refusal::builder()
            .me(&me)
            .now(epoch_now())
            .build()
            .of(scopes.todo_scopes(), scopes.checkouts())
            .map(|reason| Denial(&reason).to_string())
    }
}
