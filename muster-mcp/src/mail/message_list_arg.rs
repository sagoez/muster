use getset::{CopyGetters, Getters};
use schemars::JsonSchema;
use serde::Deserialize;
use typed_builder::TypedBuilder;

/// A page of the messages sent to this agent, or by it for `message_sent`.
#[derive(Debug, Default, Deserialize, JsonSchema, Getters, CopyGetters, TypedBuilder)]
#[serde(deny_unknown_fields)]
pub struct MessageListArg {
    /// Most messages listed, default <default-list-limit>, at most <max-list-limit>.
    #[builder(default)]
    #[getset(get_copy = "pub")]
    limit: Option<usize>,
    /// The cursor a previous page returned, to list the messages after it.
    #[builder(default)]
    #[getset(get = "pub")]
    cursor: Option<String>,
}
