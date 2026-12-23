use std::time::Duration;

use muster_domain::{coordination::TrackerFailure, value::printable};
use serde::Deserialize;

use super::error_type::LinearErrorType;

/// The status Linear answers a token it does not accept with.
const UNAUTHORIZED: u16 = 401;
/// The status Linear answers one request too many with.
const TOO_MANY_REQUESTS: u16 = 429;
/// The first status that is not a success.
const NOT_SUCCESS: u16 = 300;
/// The code Linear gives one request too many in `extensions.code`.
const RATE_LIMITED_CODE: &str = "RATELIMITED";
/// Most characters kept of what Linear says about a failure.
const MESSAGE_MAX_CHARS: usize = 200;
/// Why an answer that is not the JSON asked for is no answer.
const UNREADABLE: &str = "its answer could not be read";

/// What Linear answered: its status, how long it asked to be left alone and
/// its body.
pub(super) struct RawAnswer {
    /// The HTTP status.
    pub(super) status: u16,
    /// What `Retry-After` said, in seconds.
    pub(super) retry_after: Option<Duration>,
    /// The body.
    pub(super) body: Vec<u8>,
}

/// A GraphQL answer: data, errors, or both.
#[derive(Deserialize)]
struct GraphQlAnswer<T> {
    /// What was asked for.
    data: Option<T>,
    /// What went wrong, whatever the status.
    errors: Option<Vec<GraphQlError>>,
}

/// One error of a GraphQL answer.
#[derive(Deserialize)]
struct GraphQlError {
    /// What it says.
    message: Option<String>,
    /// What Linear adds to it.
    extensions: Option<ErrorExtensions>,
}

/// What Linear adds to an error.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ErrorExtensions {
    /// Its type, see [`LinearErrorType`].
    r#type: Option<String>,
    /// Its code.
    code: Option<String>,
    /// What it says in words meant for people.
    user_presentable_message: Option<String>,
}

impl RawAnswer {
    /// The data asked for. Errors are read whatever the status, since Linear
    /// may send them with a success. Only an error Linear itself describes is
    /// a refusal: a bare status may come from anything in between.
    ///
    /// # Errors
    /// Returns the [`TrackerFailure`] the status or the first error means.
    pub(super) fn data<T: for<'de> Deserialize<'de>>(self) -> Result<T, TrackerFailure> {
        match self.status {
            UNAUTHORIZED => return Err(TrackerFailure::TokenRejected),
            TOO_MANY_REQUESTS => return Err(self.rate_limited()),
            _ => {},
        }
        let read = serde_json::from_slice::<GraphQlAnswer<T>>(&self.body);
        if let Ok(GraphQlAnswer {
            errors: Some(errors),
            ..
        }) = &read
            && let Some(error) = errors.first()
        {
            return Err(self.failure(error));
        }
        if self.status >= NOT_SUCCESS {
            return Err(TrackerFailure::Unanswered(format!(
                "status {}",
                self.status
            )));
        }
        read.ok()
            .and_then(|answer| answer.data)
            .ok_or_else(|| TrackerFailure::Unanswered(UNREADABLE.to_string()))
    }

    /// What `error` means.
    fn failure(&self, error: &GraphQlError) -> TrackerFailure {
        let extensions = error.extensions.as_ref();
        if extensions.and_then(|more| more.code.as_deref()) == Some(RATE_LIMITED_CODE) {
            return self.rate_limited();
        }
        let kind = extensions
            .and_then(|more| more.r#type.as_deref())
            .and_then(|kind| kind.parse::<LinearErrorType>().ok());
        match kind {
            Some(LinearErrorType::Authentication) => TrackerFailure::TokenRejected,
            Some(LinearErrorType::RateLimited) => self.rate_limited(),
            Some(
                LinearErrorType::Forbidden
                | LinearErrorType::FeatureNotAccessible
                | LinearErrorType::UsageLimitExceeded,
            ) => TrackerFailure::NotAllowed(error.words()),
            Some(LinearErrorType::InvalidInput | LinearErrorType::UserError) => {
                TrackerFailure::Refused(error.words())
            },
            None => TrackerFailure::Unanswered(error.words()),
        }
    }

    /// One request too many, and how long to wait.
    fn rate_limited(&self) -> TrackerFailure {
        TrackerFailure::RateLimited {
            retry_after: self.retry_after,
        }
    }
}

impl GraphQlError {
    /// What it says, made printable and short.
    fn words(&self) -> String {
        let said = self
            .extensions
            .as_ref()
            .and_then(|more| more.user_presentable_message.as_deref())
            .or(self.message.as_deref())
            .unwrap_or(UNREADABLE);
        printable(&said.chars().take(MESSAGE_MAX_CHARS).collect::<String>())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    /// What an answer of `status` with `body` fails as.
    fn failure(status: u16, body: &str) -> TrackerFailure {
        RawAnswer {
            status,
            retry_after: Some(Duration::from_secs(7)),
            body: body.as_bytes().to_vec(),
        }
        .data::<Value>()
        .unwrap_err()
    }

    /// The status and the first error's type say what a failure means, an
    /// error sent with a success included.
    #[test]
    fn a_failure_is_told_by_its_status_and_type() {
        let limited = TrackerFailure::RateLimited {
            retry_after: Some(Duration::from_secs(7)),
        };
        assert_eq!(failure(401, ""), TrackerFailure::TokenRejected);
        assert_eq!(failure(429, ""), limited);
        for status in [403, 404, 408, 502] {
            assert_eq!(
                failure(status, "<html>"),
                TrackerFailure::Unanswered(format!("status {status}"))
            );
        }
        assert_eq!(
            failure(200, "{}"),
            TrackerFailure::Unanswered(UNREADABLE.into())
        );
        assert_eq!(
            failure(400, r#"{"errors":[{"extensions":{"code":"RATELIMITED"}}]}"#),
            limited
        );
        assert_eq!(
            failure(
                200,
                r#"{"errors":[{"extensions":{"type":"authentication error"}}]}"#
            ),
            TrackerFailure::TokenRejected
        );
        assert_eq!(
            failure(
                200,
                r#"{"data":{},"errors":[{"message":"no","extensions":{"type":"internal error"}}]}"#
            ),
            TrackerFailure::Unanswered("no".into())
        );
        assert_eq!(
            failure(
                200,
                r#"{"errors":[{"message":"x","extensions":{"type":"invalid input","userPresentableMessage":"too long"}}]}"#
            ),
            TrackerFailure::Refused("too long".into())
        );
    }

    /// What the token may not do is told apart from a refusal of the entry,
    /// and an error of no known type is no refusal.
    #[test]
    fn only_a_fault_of_the_request_refuses_it() {
        for kind in [
            "forbidden",
            "feature not accessible",
            "usage limit exceeded",
        ] {
            let body =
                format!(r#"{{"errors":[{{"message":"no","extensions":{{"type":"{kind}"}}}}]}}"#);
            assert_eq!(
                failure(200, &body),
                TrackerFailure::NotAllowed("no".into()),
                "{kind}"
            );
        }
        // A query Linear no longer takes is muster's fault, not the entry's.
        for body in [
            r#"{"errors":[{"message":"no"}]}"#,
            r#"{"errors":[{"message":"no","extensions":{"type":"graphql error"}}]}"#,
        ] {
            assert_eq!(failure(200, body), TrackerFailure::Unanswered("no".into()));
        }
    }
}
