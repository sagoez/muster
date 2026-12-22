use getset::{CopyGetters, Getters};
use schemars::JsonSchema;
use serde::Deserialize;
use typed_builder::TypedBuilder;

/// The todo `todo_claim` takes, and for how long.
#[derive(Debug, Default, Deserialize, JsonSchema, Getters, CopyGetters, TypedBuilder)]
#[serde(deny_unknown_fields)]
pub struct TodoClaimArg {
    /// A registered project's name or a folder; defaults to the project
    /// containing the server's working directory.
    #[builder(default)]
    #[getset(get = "pub")]
    project: Option<String>,
    /// The todo's id; without it, the oldest claimable todo.
    #[builder(default)]
    #[getset(get = "pub")]
    id: Option<String>,
    /// Seconds the claim lasts, default <default-lease-s>, at most <max-lease-s>.
    #[builder(default)]
    #[getset(get_copy = "pub")]
    lease_s: Option<u64>,
    /// What you will do and why, at most <ledger-detail-max-bytes> bytes; a
    /// claim that succeeds records it in the project's ledger as an intent
    /// entry on the todo, each time it is passed.
    #[builder(default)]
    #[getset(get = "pub")]
    intent: Option<String>,
}
