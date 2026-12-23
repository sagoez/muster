use getset::{CopyGetters, Getters};
use schemars::JsonSchema;
use serde::Deserialize;
use typed_builder::TypedBuilder;

/// Which ledger entries to read, and how many.
#[derive(Debug, Default, Deserialize, JsonSchema, Getters, CopyGetters, TypedBuilder)]
#[serde(deny_unknown_fields)]
pub struct LedgerReadArg {
    /// A registered project's name or a folder; defaults to the project
    /// containing the server's working directory.
    #[builder(default)]
    #[getset(get = "pub")]
    project: Option<String>,
    /// Only the entries of this todo, its thread.
    #[builder(default)]
    #[getset(get = "pub")]
    todo: Option<String>,
    /// Only the entries this agent wrote, by the name message_agents lists.
    #[builder(default)]
    #[getset(get = "pub")]
    agent: Option<String>,
    /// Only entries of this kind: <ledger-kinds>.
    #[builder(default)]
    #[getset(get = "pub")]
    kind: Option<String>,
    /// Most entries listed, default <default-list-limit>, at most <max-list-limit>.
    #[builder(default)]
    #[getset(get_copy = "pub")]
    limit: Option<usize>,
    /// The cursor a previous page returned, to list the entries after it.
    #[builder(default)]
    #[getset(get = "pub")]
    cursor: Option<String>,
}
