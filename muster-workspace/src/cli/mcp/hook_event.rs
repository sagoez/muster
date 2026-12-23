use muster_application::MailCheck;
use serde_json::json;
use strum::{EnumIter, EnumString, IntoStaticStr};

use crate::cli::mcp::hook_run::{EVENT_NAME, SPECIFIC_OUTPUT};

/// What the agent is told, inside [`SPECIFIC_OUTPUT`].
const ADDITIONAL_CONTEXT: &str = "additionalContext";
/// A Stop hook's verdict.
const DECISION: &str = "decision";
/// Keeps the agent going instead of stopping.
const BLOCK: &str = "block";
/// Why a Stop hook kept the agent going, which the agent reads.
const REASON: &str = "reason";

/// The hook events muster's plugin hooks answer, named as the agent sends
/// them in `hook_event_name`: the agent's own names, so each variant spells
/// its own rather than following a case.
#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumIter, EnumString, IntoStaticStr)]
pub enum HookEvent {
    /// A tool call is about to run, which the guard judges.
    #[strum(serialize = "PreToolUse")]
    PreToolUse,
    /// A session starts, resumes, clears or compacts.
    #[strum(serialize = "SessionStart")]
    SessionStart,
    /// The user sends a prompt.
    #[strum(serialize = "UserPromptSubmit")]
    UserPromptSubmit,
    /// A tool call returned.
    #[strum(serialize = "PostToolUse")]
    PostToolUse,
    /// The agent is about to end its turn.
    #[strum(serialize = "Stop")]
    Stop,
}

impl HookEvent {
    /// When this event's inbox reads the mailbox, none for one the inbox
    /// does not run on: a session start and a stop always do, so mail whose
    /// flag was lost still arrives within a turn, and the hooks run after
    /// every call or prompt only when the flag is raised.
    pub fn mail_check(self) -> Option<MailCheck> {
        match self {
            Self::SessionStart | Self::Stop => Some(MailCheck::Always),
            Self::UserPromptSubmit | Self::PostToolUse => Some(MailCheck::WhenFlagged),
            Self::PreToolUse => None,
        }
    }

    /// The JSON this event's hook prints to show the agent `text`: added
    /// context under the event's name, or for a stop a block whose reason
    /// is `text`, so the agent reads it before it ends the turn.
    pub fn reply(self, text: &str) -> String {
        match self {
            Self::Stop => json!({ DECISION: BLOCK, REASON: text }),
            Self::PreToolUse | Self::SessionStart | Self::UserPromptSubmit | Self::PostToolUse => {
                json!({
                    SPECIFIC_OUTPUT: {
                        EVENT_NAME: <&'static str>::from(self),
                        ADDITIONAL_CONTEXT: text,
                    }
                })
            },
        }
        .to_string()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    /// The reply `event` prints for `text`, as JSON.
    fn reply(event: HookEvent, text: &str) -> Value {
        serde_json::from_str(&event.reply(text)).unwrap()
    }

    /// A stop blocks with the mail as its reason; every other event adds it
    /// as context under its own name.
    #[test]
    fn a_stop_blocks_and_the_rest_add_context() {
        assert_eq!(
            reply(HookEvent::Stop, "mail"),
            json!({"decision": "block", "reason": "mail"})
        );
        assert_eq!(
            reply(HookEvent::PostToolUse, "mail"),
            json!({"hookSpecificOutput": {
                "hookEventName": "PostToolUse",
                "additionalContext": "mail",
            }})
        );
        assert_eq!("UserPromptSubmit".parse(), Ok(HookEvent::UserPromptSubmit));
        assert!("SubagentStop".parse::<HookEvent>().is_err());
    }

    /// The inbox runs on every event but the guard's.
    #[test]
    fn the_inbox_runs_on_every_event_but_the_guards() {
        assert_eq!(HookEvent::PreToolUse.mail_check(), None);
        assert_eq!(HookEvent::Stop.mail_check(), Some(MailCheck::Always));
        assert_eq!(
            HookEvent::PostToolUse.mail_check(),
            Some(MailCheck::WhenFlagged)
        );
    }
}
