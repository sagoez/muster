use getset::Getters;
use muster_domain::coordination::TrackerConnection;
use serde::Serialize;
use strum::EnumMessage;
use typed_builder::TypedBuilder;

/// The tracker a project is connected to. Its token command is never shown,
/// in case a token was written into it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct TrackerView {
    /// Which tracker it is.
    kind: String,
    /// The site it answers at, for one that has several.
    site: Option<String>,
    /// The team whose issues its todos may be linked to.
    team: String,
    /// Why nothing is sent until the user resumes it, when it is paused.
    #[serde(skip_serializing_if = "Option::is_none")]
    paused: Option<String>,
}

impl From<&TrackerConnection> for TrackerView {
    fn from(connection: &TrackerConnection) -> Self {
        Self {
            kind: connection.tracker().kind().to_string(),
            site: connection.tracker().site().map(ToString::to_string),
            team: connection.team().to_string(),
            paused: connection
                .paused()
                .and_then(|reason| reason.get_message())
                .map(ToString::to_string),
        }
    }
}
