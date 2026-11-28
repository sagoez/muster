use getset::Getters;
use schemars::JsonSchema;
use serde::Deserialize;
use typed_builder::TypedBuilder;

/// The agent a message is for and what it says.
#[derive(Debug, Deserialize, JsonSchema, Getters, TypedBuilder)]
#[serde(deny_unknown_fields)]
#[getset(get = "pub")]
pub struct MessageSendArg {
    /// The agent's name, as message_agents lists it.
    to: String,
    /// What to tell it, at most <message-body-max-bytes> bytes.
    body: String,
}
