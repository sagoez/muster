use std::path::PathBuf;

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
    /// An image to go with it, by absolute path: a <image-formats> file of
    /// at most <mail-image-max-mib> MiB. muster keeps its own copy, which the message names on its last
    /// line for the recipient to open.
    #[builder(default)]
    image: Option<PathBuf>,
    /// The registered project whose agents it is for, by name or folder;
    /// defaults to the project containing the server's working directory.
    #[builder(default)]
    project: Option<String>,
}
