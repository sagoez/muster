use getset::Getters;
use typed_builder::TypedBuilder;

use crate::{
    coordination::{AgentId, LedgerDetail, LedgerKind, TodoId},
    value::ProjectRoot,
};

/// One entry an agent writes in the ledger, before it is stamped and kept.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct NewLedgerEntry {
    /// The agent writing it, by its bare id.
    agent: AgentId,
    /// The registered project the work is in.
    project: ProjectRoot,
    /// The todo the entry belongs to, when the agent holds one.
    todo: Option<TodoId>,
    /// What the entry records.
    kind: LedgerKind,
    /// What it says.
    detail: LedgerDetail,
}
