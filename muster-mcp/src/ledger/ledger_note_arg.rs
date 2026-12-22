use getset::Getters;
use schemars::JsonSchema;
use serde::Deserialize;
use typed_builder::TypedBuilder;

/// What an agent records about its work.
#[derive(Debug, Deserialize, JsonSchema, Getters, TypedBuilder)]
#[serde(deny_unknown_fields)]
#[getset(get = "pub")]
pub struct LedgerNoteArg {
    /// A registered project's name or a folder; defaults to the project
    /// containing the server's working directory.
    #[builder(default)]
    project: Option<String>,
    /// The id of the todo this belongs to, its thread; leave it out for
    /// work no todo covers.
    #[builder(default)]
    todo: Option<String>,
    /// What it records: <ledger-kinds>.
    kind: String,
    /// What it says, at most <ledger-detail-max-bytes> bytes.
    detail: String,
}
