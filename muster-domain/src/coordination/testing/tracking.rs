use crate::{
    coordination::{
        AgentId, EntryPosition, JiraSite, LedgerDetail, LedgerEntry, LedgerKind, TeamKey,
        TokenCommand, Tracker, TrackerConnection,
    },
    value::{EpochSeconds, ProjectRoot},
};

/// A connection to Linear's `team`, whose token `command` prints.
pub fn linear_connection(team: &str, command: &str) -> TrackerConnection {
    connection(Tracker::Linear, team, command)
}

/// A connection to the project `team` of the Jira at `site`, whose token
/// `print-token` prints.
pub fn jira_connection(site: &str, team: &str) -> TrackerConnection {
    let site = JiraSite::try_new(site).unwrap();
    connection(Tracker::Jira(site), team, "print-token")
}

/// A connection to `team` of `tracker`, whose token `command` prints.
fn connection(tracker: Tracker, team: &str, command: &str) -> TrackerConnection {
    TrackerConnection::builder()
        .tracker(tracker)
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
