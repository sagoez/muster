use std::{
    fmt::{self, Display, Formatter},
    io,
};

use muster_client::FailureView;
use serde::Serialize;

use crate::cli::failure::error::CliError;

/// Printed if a failure could not be turned into JSON, which keeps `--json`
/// output parseable even then.
const FALLBACK_FAILURE_JSON: &str =
    r#"{"error":{"kind":"io","message":"the failure could not be described","candidates":[]}}"#;

/// The stable, pretty-printed JSON a `--json` command prints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonText(String);

impl JsonText {
    /// `value` as JSON.
    ///
    /// # Errors
    /// Returns a [`CliError`] when `value` cannot be serialized.
    pub fn of<T: Serialize>(value: &T) -> Result<Self, CliError> {
        serde_json::to_string_pretty(value)
            .map(Self)
            .map_err(|error| CliError::Output(io::Error::other(error)))
    }

    /// `error` as the object a command prints when it fails: its kind, its
    /// message and the process names the person could have meant.
    pub fn of_failure(error: &CliError) -> Self {
        let failure = FailureView::builder()
            .kind(error.kind())
            .message(error.to_string())
            .candidates(error.candidates().to_vec())
            .build();
        Self(
            serde_json::to_string_pretty(&failure.to_json())
                .unwrap_or_else(|_| FALLBACK_FAILURE_JSON.to_string()),
        )
    }
}

impl Display for JsonText {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for JsonText {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use muster_client::{ClientError, ProjectView};
    use muster_domain::value::ProjectName;

    use super::*;
    use crate::cli::status::testing::*;

    #[test]
    fn ps_json_is_stable() {
        let views: Vec<ProjectView> = [shop()].iter().map(ProjectView::from).collect();
        insta::assert_snapshot!("ps_json", JsonText::of(&views).unwrap().to_string());
    }

    /// An unknown name prints the valid names, quoted so the spaces in one
    /// show, and `--json` carries them as candidates.
    #[test]
    fn unknown_name_prints_valid_names() {
        let error = CliError::from(ClientError::UnknownProcess {
            name: "dev".to_string(),
            project: ProjectName::try_new("shop").unwrap(),
            valid: vec![name("dev server"), name("café"), name("it's")],
        });

        insta::assert_snapshot!("unknown_name", error.to_string());
        insta::assert_snapshot!(
            "unknown_name_json",
            JsonText::of_failure(&error).to_string()
        );
    }
}
