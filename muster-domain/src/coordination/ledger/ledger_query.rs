use getset::Getters;
use typed_builder::TypedBuilder;

use crate::{
    coordination::{AgentId, LedgerKind, TodoId},
    value::ProjectRoot,
};

/// Which ledger entries a read keeps: those of one project, narrowed to a
/// thread, an agent or a kind when given.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct LedgerQuery {
    /// The registered project whose entries are read.
    project: ProjectRoot,
    /// Only the entries of this thread.
    #[builder(default)]
    todo: Option<TodoId>,
    /// Only the entries this agent wrote.
    #[builder(default)]
    agent: Option<AgentId>,
    /// Only entries of this kind.
    #[builder(default)]
    kind: Option<LedgerKind>,
}
