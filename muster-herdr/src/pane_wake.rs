use muster_domain::coordination::NoticeReason;

use crate::reply::{AgentStatus, PaneReply};

/// How mail is made known to the agent in a herdr pane, from what herdr says
/// of the pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaneWake {
    /// Submit a short prompt to it, once its input line shows empty: the
    /// agent waits at its prompt and the user is looking elsewhere.
    Nudge,
    /// Tell the user instead: the user may be typing there, or herdr knows
    /// no agent in it, and a line typed into a shell would run.
    Notify(NoticeReason),
    /// Nothing yet: a working agent's hooks show the mail on its next step,
    /// and a blocked one waits on a prompt no typed line may answer; either
    /// may idle later, so the wake is tried again.
    Busy,
    /// Nothing: herdr says the pane or its server is gone.
    Leave,
}

impl PaneWake {
    /// The wake for the pane `reply` describes.
    pub(crate) fn of(reply: &PaneReply) -> Self {
        let pane = reply.result().pane();
        match (pane.agent_status(), pane.focused()) {
            (Some(AgentStatus::Idle | AgentStatus::Done), Some(false)) => Self::Nudge,
            (Some(AgentStatus::Idle | AgentStatus::Done), Some(true)) => {
                Self::Notify(NoticeReason::Focused)
            },
            (Some(AgentStatus::Working | AgentStatus::Blocked), _) => Self::Busy,
            _ => Self::Notify(NoticeReason::NotWaiting),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The wake for a pane herdr describes with `fields` beside its id.
    fn wake(fields: &str) -> PaneWake {
        let reply = format!(
            r#"{{"id":"1","result":{{"type":"pane_info","pane":{{"pane_id":"w1:p2"{fields}}}}}}}"#
        );
        PaneWake::of(&serde_json::from_str(&reply).unwrap())
    }

    /// Only an agent waiting at its prompt, its last turn seen or not, in a
    /// pane the user is not looking at is typed to.
    #[test]
    fn only_an_idle_agent_out_of_focus_is_nudged() {
        let cases = [
            (r#","agent_status":"idle","focused":false"#, PaneWake::Nudge),
            (r#","agent_status":"done","focused":false"#, PaneWake::Nudge),
            (
                r#","agent_status":"done","focused":true"#,
                PaneWake::Notify(NoticeReason::Focused),
            ),
            (
                r#","agent_status":"idle","focused":true"#,
                PaneWake::Notify(NoticeReason::Focused),
            ),
            (
                r#","agent_status":"idle""#,
                PaneWake::Notify(NoticeReason::NotWaiting),
            ),
            (
                r#","agent_status":"working","focused":false"#,
                PaneWake::Busy,
            ),
            (
                r#","agent_status":"blocked","focused":false"#,
                PaneWake::Busy,
            ),
            (
                r#","agent_status":"unknown","focused":false"#,
                PaneWake::Notify(NoticeReason::NotWaiting),
            ),
            (
                r#","agent_status":"dreaming","focused":false"#,
                PaneWake::Notify(NoticeReason::NotWaiting),
            ),
            (
                r#","focused":false"#,
                PaneWake::Notify(NoticeReason::NotWaiting),
            ),
        ];
        for (fields, expected) in cases {
            assert_eq!(wake(fields), expected, "{fields}");
        }
    }
}
