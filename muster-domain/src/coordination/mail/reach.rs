use strum::Display;

use crate::coordination::{NoticeReason, ReachKind, Woken};

/// How far a send got in making its mail known to the recipient.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Display)]
#[strum(serialize_all = "kebab-case")]
pub enum Reach {
    /// No wake was tried: the mail waits for the agent's hooks, as a wake
    /// for the batch of unread mail was already made, the agent was never
    /// seen, or a broadcast left it unwoken.
    Queued,
    /// The agent was prompted to read it.
    Prompted,
    /// The agent could not be prompted, so the user was told, for the
    /// reason.
    NotifiedUser(NoticeReason),
    /// The agent is mid-turn: its hooks show the mail on its next step, and
    /// the service prompts it once it idles.
    MidTurn,
    /// Nothing could reach the agent or the user, so the mail waits for the
    /// agent's hooks.
    Unreachable,
}

impl Reach {
    /// The reach of a wake that answered `woken`, or of no wake at all.
    pub fn of(woken: Option<Woken>) -> Self {
        match woken {
            None | Some(Woken::Untried) => Self::Queued,
            Some(Woken::Agent) => Self::Prompted,
            Some(Woken::User(reason)) => Self::NotifiedUser(reason),
            Some(Woken::Busy) => Self::MidTurn,
            Some(Woken::Nobody) => Self::Unreachable,
        }
    }

    /// How far the send got, without any reason.
    pub fn kind(self) -> ReachKind {
        match self {
            Self::Queued => ReachKind::Queued,
            Self::Prompted => ReachKind::Prompted,
            Self::NotifiedUser(_) => ReachKind::NotifiedUser,
            Self::MidTurn => ReachKind::MidTurn,
            Self::Unreachable => ReachKind::Unreachable,
        }
    }

    /// The reach `kind` names, with `reason` for a notice; none for a notice
    /// without one.
    pub fn from_parts(kind: ReachKind, reason: Option<NoticeReason>) -> Option<Self> {
        match (kind, reason) {
            (ReachKind::NotifiedUser, reason) => reason.map(Self::NotifiedUser),
            (ReachKind::Queued, _) => Some(Self::Queued),
            (ReachKind::Prompted, _) => Some(Self::Prompted),
            (ReachKind::MidTurn, _) => Some(Self::MidTurn),
            (ReachKind::Unreachable, _) => Some(Self::Unreachable),
        }
    }

    /// Why the user was told instead of the agent, when that is how far
    /// the send got.
    pub fn reason(self) -> Option<NoticeReason> {
        match self {
            Self::NotifiedUser(reason) => Some(reason),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each answer of a wake, or none, is its own reach, and only a notice
    /// carries a reason.
    #[test]
    fn a_wake_answer_maps_to_how_far_the_send_got() {
        let notified = Reach::NotifiedUser(NoticeReason::Focused);
        let cases = [
            (None, Reach::Queued),
            (Some(Woken::Agent), Reach::Prompted),
            (Some(Woken::User(NoticeReason::Focused)), notified),
            (Some(Woken::Busy), Reach::MidTurn),
            (Some(Woken::Nobody), Reach::Unreachable),
            (Some(Woken::Untried), Reach::Queued),
        ];
        for (woken, reach) in cases {
            assert_eq!(Reach::of(woken), reach, "{woken:?}");
        }
        assert_eq!(notified.reason(), Some(NoticeReason::Focused));
        assert_eq!(Reach::Prompted.reason(), None);
        assert_eq!(notified.to_string(), "notified-user");
    }
}
