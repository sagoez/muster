use std::{
    io::{self, IsTerminal},
    thread,
    time::Duration,
};

use crossbeam_channel::bounded;
use getset::Getters;
use muster_os::bounded_read::read_capped;
use serde::Deserialize;
use serde_json::Value;
use typed_builder::TypedBuilder;

use crate::cli::mcp::{hook_session::HookSession, session_start::session_source::SessionSource};

/// The most bytes of a session start's hook input read: past any the agent
/// sends.
const INPUT_MAX_BYTES: u64 = 64 * 1024;
/// How long `muster mcp context` waits for its hook input, inside its own
/// deadline: an agent writes it before the hook is even waited on.
pub const SESSION_INPUT_WAIT: Duration = Duration::from_millis(500);

/// The part of a SessionStart hook's JSON input the context reads, as Claude
/// Code and Codex both send it. Other fields are ignored, and both read
/// fields are kept as any JSON value, so one of another shape only reads as
/// absent, as the guard reads its own input.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Getters, TypedBuilder)]
pub struct SessionStartInput {
    /// The agent's session, absent from an older agent's input. Read
    /// through [`Self::session`].
    #[getset(skip)]
    session_id: Option<HookSession>,
    /// Why the session started, absent from an agent that does not say.
    /// Read through [`Self::marker_wait`].
    #[getset(skip)]
    source: Option<Value>,
}

impl SessionStartInput {
    /// The agent's session id, none when the input sends none or no string.
    pub fn session(&self) -> Option<&str> {
        self.session_id.as_ref().and_then(HookSession::id)
    }

    /// Why the session started, none when the input does not say in a form
    /// muster reads.
    fn source(&self) -> Option<SessionSource> {
        self.source
            .clone()
            .and_then(|source| serde_json::from_value(source).ok())
    }

    /// How long to wait for the agent's server to mark it: `wait` while it
    /// may still be starting, none for a session the server already serves.
    pub fn marker_wait(&self, wait: Duration) -> Duration {
        if self
            .source()
            .is_none_or(SessionSource::may_precede_the_server)
        {
            wait
        } else {
            Duration::ZERO
        }
    }

    /// The input on stdin, none from a terminal, as when a person runs
    /// `muster mcp context`, and when it does not arrive within `wait` or
    /// does not read. It is read on a helper thread, so an open stdin that
    /// sends nothing never holds the context back.
    pub fn from_stdin(wait: Duration) -> Option<Self> {
        if io::stdin().is_terminal() {
            return None;
        }
        let (sender, receiver) = bounded(1);
        thread::spawn(move || {
            let _ = sender.send(read_capped(io::stdin().lock(), INPUT_MAX_BYTES));
        });
        let raw = receiver.recv_timeout(wait).ok()?.ok()?;
        Self::parse(&raw)
    }

    /// The input `raw` holds, none when it is no JSON object.
    pub fn parse(raw: &str) -> Option<Self> {
        serde_json::from_str(raw).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The input `raw` holds, failing when it does not read.
    fn input(raw: &str) -> SessionStartInput {
        SessionStartInput::parse(raw).unwrap()
    }

    /// The session id reads from a session start's input, which may lack it
    /// or send another shape; input that is no JSON object reads as none.
    #[test]
    fn the_session_id_reads_when_sent() {
        let sent =
            input(r#"{"session_id":"abc","hook_event_name":"SessionStart","source":"resume"}"#);

        assert_eq!(sent.session(), Some("abc"));
        assert_eq!(input("{}").session(), None);
        assert_eq!(input(r#"{"session_id":12345,"source":7}"#).session(), None);
        assert_eq!(SessionStartInput::parse("not json"), None);
    }

    /// A compaction waits for no server; a session start that gives no
    /// source, or one muster cannot read, waits.
    #[test]
    fn the_source_decides_the_wait() {
        let compacted = input(r#"{"session_id":"a","source":"compact"}"#);
        let unsaid = input(r#"{"session_id":"a"}"#);
        let odd = input(r#"{"session_id":"a","source":7}"#);

        assert_eq!(compacted.marker_wait(SESSION_INPUT_WAIT), Duration::ZERO);
        assert_eq!(unsaid.marker_wait(SESSION_INPUT_WAIT), SESSION_INPUT_WAIT);
        assert_eq!(odd.marker_wait(SESSION_INPUT_WAIT), SESSION_INPUT_WAIT);
    }
}
