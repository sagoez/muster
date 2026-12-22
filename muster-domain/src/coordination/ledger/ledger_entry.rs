use std::time::Duration;

use getset::Getters;
use typed_builder::TypedBuilder;

use crate::{
    coordination::{AgentId, EntryPosition, LedgerDetail, LedgerKind, TodoId},
    value::{EpochSeconds, ONE_DAY, ProjectRoot},
};

/// How long a ledger entry is kept unless its todo is in progress under a
/// live claim; longer than any pause between sessions of one piece of work.
pub const LEDGER_RETENTION: Duration = Duration::from_secs(90 * ONE_DAY.as_secs());
/// The most entries kept per project, open threads included, the oldest
/// dropped past it, so an agent writing in a loop cannot grow the database.
pub const LEDGER_KEPT_MAX: usize = 5_000;

/// One thing an agent recorded about its work, as kept until it ages out.
/// Its position orders every entry on the machine, so a read resumes after
/// one.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct LedgerEntry {
    /// Where it stands among every entry written.
    position: EntryPosition,
    /// When it was written.
    at: EpochSeconds,
    /// The agent that wrote it, by its bare id.
    agent: AgentId,
    /// The registered project the work is in.
    project: ProjectRoot,
    /// The todo the entry belongs to, its thread, when the agent held one.
    todo: Option<TodoId>,
    /// What the entry records.
    kind: LedgerKind,
    /// What it says.
    detail: LedgerDetail,
}
