use std::collections::BTreeMap;

use muster_domain::{coordination::TrackerFailure, value::printable};
use serde::Deserialize;

use crate::http::{
    MESSAGE_MAX_CHARS, NOT_SUCCESS, RawAnswer, TOO_MANY_REQUESTS, UNAUTHORIZED, UNREADABLE,
};

/// The status of a request that does not do.
const BAD_REQUEST: u16 = 400;
/// The status of what the token may not do.
const FORBIDDEN: u16 = 403;
/// The status of an issue that is not there or that the token may not see.
const NOT_FOUND: u16 = 404;
/// The status of a comment past the most an issue holds.
const TOO_LARGE: u16 = 413;
/// What a [`NOT_FOUND`] means.
const NO_SUCH_ISSUE: &str = "it finds no such issue, or the token may not see it";

/// What Jira answered.
pub(super) struct JiraAnswer(pub(super) RawAnswer);

/// What Jira says about a failure.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ErrorCollection {
    /// What went wrong.
    error_messages: Option<Vec<String>>,
    /// What is wrong with each field sent.
    errors: Option<BTreeMap<String, String>>,
}

impl JiraAnswer {
    /// Nothing, for a request that was carried out. An issue not found is
    /// asked for again later, not refused: Jira says the same of one the
    /// token may not see, so an expired token would refuse a whole ledger. A
    /// refusal is only what Jira itself explains.
    ///
    /// # Errors
    /// Returns the [`TrackerFailure`] the status means.
    pub(super) fn done(&self) -> Result<(), TrackerFailure> {
        match self.0.status {
            UNAUTHORIZED => Err(TrackerFailure::TokenRejected),
            TOO_MANY_REQUESTS => Err(self.0.rate_limited()),
            FORBIDDEN => Err(self
                .words()
                .map_or_else(|| self.0.unexplained(), TrackerFailure::NotAllowed)),
            NOT_FOUND => Err(TrackerFailure::Unanswered(NO_SUCH_ISSUE.to_string())),
            BAD_REQUEST | TOO_LARGE => Err(self
                .words()
                .map_or_else(|| self.0.unexplained(), TrackerFailure::Refused)),
            NOT_SUCCESS.. => Err(self.0.unexplained()),
            _ => Ok(()),
        }
    }

    /// The data asked for.
    ///
    /// # Errors
    /// Returns the [`TrackerFailure`] of [`Self::done`], or that the answer
    /// does not read.
    pub(super) fn data<T: for<'de> Deserialize<'de>>(&self) -> Result<T, TrackerFailure> {
        self.done()?;
        serde_json::from_slice(&self.0.body)
            .map_err(|_| TrackerFailure::Unanswered(UNREADABLE.to_string()))
    }

    /// The first thing Jira says went wrong, made printable and short.
    fn words(&self) -> Option<String> {
        let said: ErrorCollection = serde_json::from_slice(&self.0.body).ok()?;
        let first = said
            .error_messages
            .into_iter()
            .flatten()
            .chain(said.errors.into_iter().flat_map(BTreeMap::into_values))
            .find(|message| !message.trim().is_empty())?;
        Some(printable(
            &first.chars().take(MESSAGE_MAX_CHARS).collect::<String>(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// How an answer of `status` and `body` fails.
    fn failure(status: u16, body: &str) -> TrackerFailure {
        JiraAnswer(RawAnswer {
            status,
            retry_after: Some(Duration::from_secs(7)),
            body: body.as_bytes().to_vec(),
        })
        .done()
        .unwrap_err()
    }

    /// Only what Jira explains refuses an entry or pauses a project; a bare
    /// status and an issue not found are tried again.
    #[test]
    fn only_what_jira_explains_is_final() {
        let said = r#"{"errorMessages":[],"errors":{"comment":"too long"}}"#;
        assert_eq!(
            failure(400, said),
            TrackerFailure::Refused("too long".into())
        );
        assert_eq!(
            failure(413, said),
            TrackerFailure::Refused("too long".into())
        );
        assert_eq!(
            failure(403, r#"{"errorMessages":["no"]}"#),
            TrackerFailure::NotAllowed("no".into())
        );
        for status in [302, 400, 403, 404, 413, 500, 503] {
            assert!(
                matches!(failure(status, "<html>"), TrackerFailure::Unanswered(_)),
                "{status}"
            );
        }
        assert!(matches!(
            failure(404, r#"{"errorMessages":["Issue does not exist"]}"#),
            TrackerFailure::Unanswered(_)
        ));
        assert_eq!(failure(401, ""), TrackerFailure::TokenRejected);
        assert_eq!(failure(429, ""), TrackerFailure::RateLimited {
            retry_after: Some(Duration::from_secs(7))
        });
    }
}
