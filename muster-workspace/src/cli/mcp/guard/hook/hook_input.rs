use std::path::PathBuf;

use getset::Getters;
use serde::Deserialize;
use serde_json::Value;
use typed_builder::TypedBuilder;

use crate::cli::mcp::hook_session::HookSession;

/// The part of a PreToolUse hook's JSON input the guard reads, as Claude
/// Code and Codex both send it. Other fields are ignored, as either agent
/// may add more; the plugin wires the guard to PreToolUse alone.
#[derive(Clone, Debug, PartialEq, Deserialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct HookInput {
    /// The tool called, such as `Bash` or `Edit`.
    tool_name: String,
    /// The tool's arguments: a file edit's `file_path` or `notebook_path`,
    /// and the `command` of `Bash` and of Codex's `apply_patch`.
    tool_input: Value,
    /// The folder the call runs in: the session's, or Codex's `workdir`
    /// for the call when one is given.
    cwd: PathBuf,
    /// The agent's session, absent from an older agent's input; one that
    /// is no string never turns the guard off.
    #[getset(skip)]
    session_id: Option<HookSession>,
}

impl HookInput {
    /// The agent's session id, none when the input sends none or no string.
    pub fn session(&self) -> Option<&str> {
        self.session_id.as_ref().and_then(HookSession::id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A session id that is no string still reads, as no session.
    #[test]
    fn a_session_id_that_is_no_string_reads_as_none() {
        let input: HookInput = serde_json::from_str(
            r#"{"tool_name":"Edit","tool_input":{},"cwd":"/","session_id":12345}"#,
        )
        .unwrap();
        assert_eq!(input.session(), None);

        let named: HookInput = serde_json::from_str(
            r#"{"tool_name":"Edit","tool_input":{},"cwd":"/","session_id":"abc"}"#,
        )
        .unwrap();
        assert_eq!(named.session(), Some("abc"));
    }
}
