use getset::CopyGetters;
use schemars::JsonSchema;
use serde::Deserialize;
use typed_builder::TypedBuilder;

/// How many of the agents around to list.
#[derive(Debug, Default, Deserialize, JsonSchema, CopyGetters, TypedBuilder)]
#[serde(deny_unknown_fields)]
#[getset(get_copy = "pub")]
pub struct MessageAgentsArg {
    /// Most agents listed, default <default-list-limit>, at most <max-list-limit>.
    #[builder(default)]
    limit: Option<usize>,
}
