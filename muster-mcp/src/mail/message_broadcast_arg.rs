use getset::Getters;
use schemars::JsonSchema;
use serde::Deserialize;
use typed_builder::TypedBuilder;

/// What to tell every agent of a project.
#[derive(Debug, Deserialize, JsonSchema, Getters, TypedBuilder)]
#[serde(deny_unknown_fields)]
#[getset(get = "pub")]
pub struct MessageBroadcastArg {
    /// What to tell them, at most <message-body-max-bytes> bytes.
    body: String,
    /// The registered project whose agents it is for, by name or folder;
    /// defaults to the project containing the server's working directory.
    #[builder(default)]
    project: Option<String>,
}
