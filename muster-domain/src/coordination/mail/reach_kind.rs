use strum::{Display, EnumString};

/// How far a send got, without the reason a notice carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Display, EnumString)]
#[strum(serialize_all = "kebab-case")]
pub enum ReachKind {
    /// No wake was tried.
    Queued,
    /// The agent was prompted.
    Prompted,
    /// The user was told instead.
    NotifiedUser,
    /// The agent was mid-turn.
    MidTurn,
    /// Nothing could be reached.
    Unreachable,
}
