use crate::{
    coordination::{
        AgentId, EntryPosition, LedgerDetail, LedgerEntry, LedgerKind, TeamKey, TokenCommand,
        TrackerConnection, TrackerKind,
    },
    value::{EpochSeconds, ProjectRoot},
};

/// A connection to `team`, whose token `command` prints.
pub fn linear_connection(team: &str, command: &str) -> TrackerConnection {
    TrackerConnection::builder()
        .kind(TrackerKind::Linear)
        .team(TeamKey::try_new(team).unwrap())
        .token_command(TokenCommand::try_new(command).unwrap())
        .paused(None)
        .build()
}

/// A decision of the ledger of the project at `root`, saying `text`.
pub fn decision(root: &ProjectRoot, text: &str) -> LedgerEntry {
    LedgerEntry::builder()
        .position(EntryPosition::try_new(1).unwrap())
        .at(EpochSeconds::new(1))
        .agent(AgentId::parse("designer").unwrap())
        .project(root.clone())
        .todo(None)
        .kind(LedgerKind::Decision)
        .detail(LedgerDetail::try_new(text).unwrap())
        .build()
}
