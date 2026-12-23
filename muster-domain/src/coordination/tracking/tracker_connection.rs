use getset::Getters;
use typed_builder::TypedBuilder;

use crate::coordination::{PauseReason, TeamKey, TokenCommand, TrackerKind};

/// The tracker one project's ledger is sent to.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct TrackerConnection {
    /// Which tracker it is.
    kind: TrackerKind,
    /// The one team whose issues the project's todos may be linked to.
    team: TeamKey,
    /// The command that prints its token.
    token_command: TokenCommand,
    /// Why nothing is sent until the user resumes it, when it is paused.
    paused: Option<PauseReason>,
}
