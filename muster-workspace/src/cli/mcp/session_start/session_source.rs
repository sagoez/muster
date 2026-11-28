use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;
use strum::{EnumIter, EnumProperty};

/// The property marking a source the agent's MCP server may still be
/// starting at.
const MAY_PRECEDE_THE_SERVER: &str = "may_precede_the_server";
/// The property marking a source that puts another conversation under the
/// agent's name.
const CHANGES_THE_CONVERSATION: &str = "changes_the_conversation";

/// Why an agent started a session, as its SessionStart hook input says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, EnumIter, EnumProperty)]
#[serde(rename_all = "kebab-case")]
pub enum SessionSource {
    /// A new agent process.
    #[strum(props(may_precede_the_server = true, changes_the_conversation = true))]
    Startup,
    /// A session taken up again, by a new process or the same one.
    #[strum(props(may_precede_the_server = true, changes_the_conversation = true))]
    Resume,
    /// `/clear`: a new session id in the same process.
    #[strum(props(changes_the_conversation = true))]
    Clear,
    /// Compaction, which keeps the session id.
    Compact,
    /// Codex's fork: a new session copying another's history.
    #[strum(props(may_precede_the_server = true, changes_the_conversation = true))]
    Fork,
    /// A source muster does not know.
    #[serde(other)]
    #[strum(props(may_precede_the_server = true))]
    Other,
}

impl SessionSource {
    /// Whether the agent's MCP server may still be starting, so the session
    /// start waits for it to mark the agent: only as a process starts or a
    /// session is taken up, when servers start beside the hooks.
    pub fn may_precede_the_server(self) -> bool {
        self.get_bool(MAY_PRECEDE_THE_SERVER).unwrap_or_default()
    }

    /// Whether a session started for this reason holds another conversation
    /// than the one mail sent before it was written to: a start, a resume,
    /// a clear or a fork, never a compaction or a source muster does not
    /// know.
    pub fn changes_the_conversation(self) -> bool {
        self.get_bool(CHANGES_THE_CONVERSATION).unwrap_or_default()
    }

    /// How long a session start whose input names `raw` as its source
    /// waits for the server to mark the agent: `wait` while the server may
    /// still be starting, or when no source reads, and none for a session
    /// the server already serves. Shared by every SessionStart hook.
    pub fn marker_wait(raw: Option<&Value>, wait: Duration) -> Duration {
        let source = raw.and_then(|source| Self::deserialize(source).ok());
        if source.is_none_or(Self::may_precede_the_server) {
            wait
        } else {
            Duration::ZERO
        }
    }
}

#[cfg(test)]
mod tests {
    use strum::IntoEnumIterator;

    use super::*;

    /// Only a start, a resume, a fork or a source muster does not know
    /// waits for the server to mark the agent.
    #[test]
    fn only_a_start_or_resume_waits_for_the_server() {
        let waiting: Vec<SessionSource> = SessionSource::iter()
            .filter(|source| source.may_precede_the_server())
            .collect();

        assert_eq!(waiting, [
            SessionSource::Startup,
            SessionSource::Resume,
            SessionSource::Fork,
            SessionSource::Other
        ]);
    }

    /// A compaction keeps the conversation, and a source muster does not
    /// know is not taken to change it.
    #[test]
    fn a_compaction_keeps_the_conversation() {
        let changing: Vec<SessionSource> = SessionSource::iter()
            .filter(|source| source.changes_the_conversation())
            .collect();

        assert_eq!(changing, [
            SessionSource::Startup,
            SessionSource::Resume,
            SessionSource::Clear,
            SessionSource::Fork
        ]);
    }

    /// Codex's fork reads as [`SessionSource::Fork`].
    #[test]
    fn a_fork_reads_as_one() {
        let source: SessionSource = serde_json::from_str(r#""fork""#).unwrap();

        assert_eq!(source, SessionSource::Fork);
    }

    /// A source muster does not know reads as [`SessionSource::Other`].
    #[test]
    fn an_unknown_source_reads_as_other() {
        let source: SessionSource = serde_json::from_str(r#""something-new""#).unwrap();

        assert_eq!(source, SessionSource::Other);
    }
}
