use getset::{CopyGetters, Getters};
use schemars::JsonSchema;
use serde::Deserialize;
use typed_builder::TypedBuilder;

/// The todo `todo_delete` removes.
#[derive(Debug, Deserialize, JsonSchema, Getters, CopyGetters, TypedBuilder)]
#[serde(deny_unknown_fields)]
pub struct TodoDeleteArg {
    /// A registered project's name or a folder; defaults to the project
    /// containing the server's working directory.
    #[builder(default)]
    #[getset(get = "pub")]
    project: Option<String>,
    /// The todo's id.
    #[getset(get = "pub")]
    id: String,
    /// Delete it even though another agent holds it.
    #[builder(default)]
    #[getset(get_copy = "pub")]
    force: Option<bool>,
}
