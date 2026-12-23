//! The JSON a PreToolUse hook prints to refuse a call, in the shape Claude
//! Code and Codex both read.

use std::fmt::{self, Display, Formatter};

use serde_json::json;

use crate::cli::mcp::{
    hook_event::HookEvent,
    hook_run::{EVENT_NAME, SPECIFIC_OUTPUT},
};

/// The key of a PreToolUse decision.
const DECISION: &str = "permissionDecision";
/// The decision refusing the call.
const DENY: &str = "deny";
/// The key of the reason the agent is shown for a decision.
const DECISION_REASON: &str = "permissionDecisionReason";

/// The PreToolUse answer refusing the call for the reason it holds, printed
/// as that JSON.
#[derive(Clone, Copy, Debug)]
pub struct Denial<'a>(pub &'a str);

impl Display for Denial<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let answer = json!({
            SPECIFIC_OUTPUT: {
                EVENT_NAME: <&str>::from(HookEvent::PreToolUse),
                DECISION: DENY,
                DECISION_REASON: self.0,
            }
        });
        write!(f, "{answer}")
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    /// A denial is the hook JSON both agents read.
    #[test]
    fn a_denial_is_the_agents_hook_json() {
        let denial: Value = serde_json::from_str(&Denial("why").to_string()).unwrap();
        assert_eq!(
            denial,
            json!({"hookSpecificOutput": {
                "hookEventName": "PreToolUse",
                "permissionDecision": "deny",
                "permissionDecisionReason": "why",
            }})
        );
    }
}
