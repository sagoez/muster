use getset::{CopyGetters, Getters};
use schemars::JsonSchema;
use serde::Deserialize;
use typed_builder::TypedBuilder;

/// The todo `todo_wait` waits on, or stops waiting on.
#[derive(Debug, Deserialize, JsonSchema, Getters, CopyGetters, TypedBuilder)]
#[serde(deny_unknown_fields)]
pub struct TodoWaitArg {
    /// A registered project's name or a folder; defaults to the project
    /// containing the server's working directory.
    #[builder(default)]
    #[getset(get = "pub")]
    project: Option<String>,
    /// The todo's id.
    #[getset(get = "pub")]
    id: String,
    /// Stop waiting on the todo instead.
    #[builder(default)]
    #[getset(get_copy = "pub")]
    cancel: Option<bool>,
}
