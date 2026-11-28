use std::{path::Path, time::Duration};

use getset::Getters;
use serde::Deserialize;
use serde_json::Value;
use typed_builder::TypedBuilder;

use crate::cli::mcp::{
    hook_agent::SESSION_MARKER_WAIT, hook_event::HookEvent, hook_session::HookSession,
    session_start::session_source::SessionSource,
};

/// The part of a hook's JSON input the inbox reads, as Claude Code and Codex
/// both send it. Other fields are ignored, and each read field is kept as
/// any JSON value, so one of another shape only reads as absent.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Getters, TypedBuilder)]
pub struct InboxInput {
    /// The event the hook runs for. Read through [`Self::event`].
    #[getset(skip)]
    hook_event_name: Option<Value>,
    /// The agent's session. Read through [`Self::session`].
    #[getset(skip)]
    session_id: Option<HookSession>,
    /// The folder the session works in. Read through [`Self::cwd`].
    #[getset(skip)]
    cwd: Option<Value>,
    /// Whether this stop follows one a hook already blocked. Read through
    /// [`Self::continues_a_stop`].
    #[getset(skip)]
    stop_hook_active: Option<Value>,
    /// The subagent the call ran in, absent for the main agent. Read
    /// through [`Self::in_subagent`].
    #[getset(skip)]
    agent_id: Option<Value>,
    /// Why a session started, on a session start alone. Read through
    /// [`Self::marker_wait`] and [`Self::changes_the_conversation`].
    #[getset(skip)]
    source: Option<Value>,
}

impl InboxInput {
    /// The event, none for one the inbox does not answer.
    pub fn event(&self) -> Option<HookEvent> {
        self.hook_event_name.as_ref()?.as_str()?.parse().ok()
    }

    /// The agent's session id, none when the input sends none or no string.
    pub fn session(&self) -> Option<&str> {
        self.session_id.as_ref().and_then(HookSession::id)
    }

    /// The session's folder, none when the input sends none or no string.
    pub fn cwd(&self) -> Option<&Path> {
        self.cwd.as_ref()?.as_str().map(Path::new)
    }

    /// Whether this stop follows one a hook already blocked, so blocking it
    /// again could keep the agent from ever stopping.
    pub fn continues_a_stop(&self) -> bool {
        self.stop_hook_active
            .as_ref()
            .is_some_and(|active| active.as_bool() == Some(true))
    }

    /// Whether the call ran in a subagent, whose context is not the one the
    /// mail is for.
    pub fn in_subagent(&self) -> bool {
        self.agent_id.as_ref().is_some_and(|id| !id.is_null())
    }

    /// How long to wait for the agent's server to mark it: on a session
    /// start the server may not be up yet, by the rule every SessionStart
    /// hook shares ([`SessionSource::marker_wait`]); every later event runs
    /// after it, so none.
    pub fn marker_wait(&self) -> Duration {
        match self.event() {
            Some(HookEvent::SessionStart) => {
                SessionSource::marker_wait(self.source.as_ref(), SESSION_MARKER_WAIT)
            },
            _ => Duration::ZERO,
        }
    }

    /// Whether this is a session start that puts another conversation under
    /// the agent's name ([`SessionSource::changes_the_conversation`]), so
    /// mail sent before it may be meant for an earlier one.
    pub fn changes_the_conversation(&self) -> bool {
        self.event() == Some(HookEvent::SessionStart)
            && self
                .source
                .as_ref()
                .and_then(|source| SessionSource::deserialize(source).ok())
                .is_some_and(SessionSource::changes_the_conversation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The input `raw` holds.
    fn read(raw: &str) -> InboxInput {
        serde_json::from_str(raw).unwrap()
    }

    /// Each field reads as the agent sends it, and one of another shape as
    /// absent, never failing the input.
    #[test]
    fn fields_of_another_shape_read_as_absent() {
        let main = read(
            r#"{"hook_event_name":"Stop","session_id":"s","cwd":"/w","stop_hook_active":true}"#,
        );
        assert_eq!(main.event(), Some(HookEvent::Stop));
        assert_eq!(main.session(), Some("s"));
        assert_eq!(main.cwd(), Some(Path::new("/w")));
        assert!(main.continues_a_stop());
        assert!(!main.in_subagent());

        let odd =
            read(r#"{"hook_event_name":7,"cwd":[],"stop_hook_active":"yes","agent_id":"sub-1"}"#);
        assert_eq!(odd.event(), None);
        assert_eq!(odd.cwd(), None);
        assert!(!odd.continues_a_stop());
        assert!(odd.in_subagent());
    }

    /// Only a session start that may precede the server waits for its
    /// marker: a compaction does not, nor does any later event.
    #[test]
    fn only_a_start_before_the_server_waits_for_its_marker() {
        let started = read(r#"{"hook_event_name":"SessionStart","source":"startup"}"#);
        let unsaid = read(r#"{"hook_event_name":"SessionStart"}"#);
        let compacted = read(r#"{"hook_event_name":"SessionStart","source":"compact"}"#);
        let stop = read(r#"{"hook_event_name":"Stop","source":"startup"}"#);

        assert_eq!(started.marker_wait(), SESSION_MARKER_WAIT);
        assert_eq!(unsaid.marker_wait(), SESSION_MARKER_WAIT);
        assert_eq!(compacted.marker_wait(), Duration::ZERO);
        assert_eq!(stop.marker_wait(), Duration::ZERO);
    }

    /// Only a session start naming a source that changes the conversation
    /// starts one: not a compaction, a start naming no source, or another
    /// event carrying a source.
    #[test]
    fn only_a_new_conversation_starts_a_session() {
        let started = read(r#"{"hook_event_name":"SessionStart","source":"startup"}"#);
        let cleared = read(r#"{"hook_event_name":"SessionStart","source":"clear"}"#);
        let unsaid = read(r#"{"hook_event_name":"SessionStart"}"#);
        let compacted = read(r#"{"hook_event_name":"SessionStart","source":"compact"}"#);
        let stop = read(r#"{"hook_event_name":"Stop","source":"startup"}"#);

        assert!(started.changes_the_conversation());
        assert!(cleared.changes_the_conversation());
        assert!(!unsaid.changes_the_conversation());
        assert!(!compacted.changes_the_conversation());
        assert!(!stop.changes_the_conversation());
    }
}
