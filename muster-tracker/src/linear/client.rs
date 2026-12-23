use std::time::Duration;

use muster_domain::{
    coordination::{
        CommentId, FoundIssue, IssueReference, IssueUrl, NewComment, TeamKey, TrackedIssue,
        TrackerFailure, TrackerIssueId, TrackerToken,
    },
    port::IssueTracker,
};
use serde::Deserialize;
use serde_json::{Value, json};
use ureq::{
    Agent, Error as HttpError,
    http::header::{AUTHORIZATION, CONTENT_TYPE, RETRY_AFTER},
};

use super::{answer::RawAnswer, markdown::comment_body};

/// Where Linear's API answers.
const ENDPOINT: &str = "https://api.linear.app/graphql";
/// What every request body is.
const JSON: &str = "application/json";
/// Longest one request may take, its answer read.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
/// The most bytes read of an answer.
const ANSWER_MAX_BYTES: u64 = 256 * 1024;
/// What the address of every issue of Linear's starts with.
const ISSUE_ADDRESS: &str = "https://linear.app/";
/// Asks for an issue by its key or id.
const ISSUE_QUERY: &str = "\
query Issue($id: String!) { issue(id: $id) { id url team { key } } }";
/// Asks which issue a comment is on.
const COMMENT_QUERY: &str = "query Comment($id: String!) { comment(id: $id) { id issueId } }";
/// Adds a comment.
const COMMENT_MUTATION: &str = "\
mutation Comment($input: CommentCreateInput!) { commentCreate(input: $input) { success } }";
/// Why an issue whose id, team or address is out of form is refused.
const ODD_ISSUE: &str = "it described the issue in a form muster does not read";
/// Why a comment Linear says it did not add is refused.
const NOT_ADDED: &str = "it did not add the comment";
/// Why a request that got no answer failed, when nothing more is known.
const NO_ANSWER: &str = "the request failed";

/// Linear, asked over HTTPS alone and following no redirect, so a token goes
/// nowhere else.
pub struct Linear {
    /// Where it answers.
    endpoint: String,
    /// What sends the requests.
    agent: Agent,
}

/// An answered [`ISSUE_QUERY`].
#[derive(Deserialize)]
struct IssueData {
    /// The issue.
    issue: IssueAnswer,
}

/// An issue as Linear describes it.
#[derive(Deserialize)]
struct IssueAnswer {
    /// Its own id.
    id: String,
    /// Where people open it.
    url: String,
    /// The team it belongs to.
    team: TeamAnswer,
}

/// A team as Linear describes it.
#[derive(Deserialize)]
struct TeamAnswer {
    /// Its key.
    key: String,
}

/// An answered [`COMMENT_QUERY`].
#[derive(Deserialize)]
struct CommentData {
    /// The comment.
    comment: Option<CommentAnswer>,
}

/// A comment as Linear describes it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommentAnswer {
    /// Its id.
    id: String,
    /// The id of the issue it is on, none when it is on something else.
    issue_id: Option<String>,
}

/// An answered [`COMMENT_MUTATION`].
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommentCreated {
    /// How it went.
    comment_create: Outcome,
}

/// How a mutation went.
#[derive(Deserialize)]
struct Outcome {
    /// Whether it was carried out.
    success: bool,
}

impl Default for Linear {
    /// Linear at its public address.
    fn default() -> Self {
        Self {
            endpoint: ENDPOINT.to_string(),
            agent: Self::agent(Transport::HttpsOnly),
        }
    }
}

/// What a request may travel over.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Transport {
    /// HTTPS and nothing else.
    HttpsOnly,
    /// Plain HTTP too, for a stand-in on this machine.
    #[cfg(test)]
    Loopback,
}

impl Linear {
    /// Linear as a stand-in at `endpoint` plays it.
    #[cfg(test)]
    pub(super) fn at(endpoint: String) -> Self {
        Self {
            endpoint,
            agent: Self::agent(Transport::Loopback),
        }
    }

    /// What sends the requests, over `transport`.
    fn agent(transport: Transport) -> Agent {
        Agent::config_builder()
            .https_only(transport == Transport::HttpsOnly)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(REQUEST_TIMEOUT))
            .build()
            .into()
    }

    /// What Linear answers `query` with `variables`.
    ///
    /// # Errors
    /// Returns a [`TrackerFailure`], never naming the token.
    fn ask<T: for<'de> Deserialize<'de>>(
        &self,
        token: &TrackerToken,
        query: &str,
        variables: &Value,
    ) -> Result<T, TrackerFailure> {
        self.send(token, &json!({ "query": query, "variables": variables }))
            .map_err(|error| TrackerFailure::Unanswered(unanswered(&error).to_string()))?
            .data()
    }

    /// Sends `body` and reads the whole answer.
    ///
    /// # Errors
    /// Returns an [`HttpError`] when it is not sent or not answered in full.
    fn send(&self, token: &TrackerToken, body: &Value) -> Result<RawAnswer, HttpError> {
        let mut answer = self
            .agent
            .post(&self.endpoint)
            .header(AUTHORIZATION, token.as_ref())
            .header(CONTENT_TYPE, JSON)
            .send(body.to_string())?;
        Ok(RawAnswer {
            status: answer.status().as_u16(),
            retry_after: answer
                .headers()
                .get(RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|seconds| seconds.trim().parse().ok())
                .map(Duration::from_secs),
            body: answer
                .body_mut()
                .with_config()
                .limit(ANSWER_MAX_BYTES)
                .read_to_vec()?,
        })
    }
}

/// What a request that failed with `error` met, in words that quote nothing
/// of the request.
fn unanswered(error: &HttpError) -> &'static str {
    match error {
        HttpError::Timeout(_) => "it took too long",
        HttpError::HostNotFound => "its address was not found",
        HttpError::ConnectionFailed | HttpError::Io(_) => "the connection failed",
        HttpError::Tls(_) | HttpError::Rustls(_) => "the connection could not be secured",
        HttpError::BodyExceedsLimit(_) => "its answer was too long",
        _ => NO_ANSWER,
    }
}

impl TryFrom<IssueAnswer> for TrackedIssue {
    type Error = TrackerFailure;

    /// Refuses an id, a team or an address out of form, and an address that
    /// is not Linear's own.
    fn try_from(answer: IssueAnswer) -> Result<Self, TrackerFailure> {
        let odd = TrackerFailure::Refused(ODD_ISSUE.to_string());
        if !answer.url.starts_with(ISSUE_ADDRESS) {
            return Err(odd);
        }
        match (
            TrackerIssueId::try_new(answer.id),
            IssueUrl::try_new(answer.url),
            TeamKey::try_new(answer.team.key),
        ) {
            (Ok(id), Ok(url), Ok(team)) => Ok(TrackedIssue::builder()
                .found(FoundIssue::builder().id(id).url(url).build())
                .team(team)
                .build()),
            _ => Err(odd),
        }
    }
}

impl IssueTracker for Linear {
    fn issue(
        &self,
        token: &TrackerToken,
        reference: IssueReference<'_>,
    ) -> Result<TrackedIssue, TrackerFailure> {
        self.ask::<IssueData>(token, ISSUE_QUERY, &json!({ "id": reference.as_ref() }))?
            .issue
            .try_into()
    }

    fn comment(&self, token: &TrackerToken, comment: &NewComment) -> Result<(), TrackerFailure> {
        let input = json!({
            "id": comment.id().as_ref(),
            "issueId": comment.issue_id().as_ref(),
            "body": comment_body(comment.entry()),
            "doNotSubscribeToIssue": true,
        });
        let created: CommentCreated =
            self.ask(token, COMMENT_MUTATION, &json!({ "input": input }))?;
        if created.comment_create.success {
            Ok(())
        } else {
            Err(TrackerFailure::Refused(NOT_ADDED.to_string()))
        }
    }

    /// Linear answers an id no comment has with an error, so a refusal means
    /// there is none.
    fn has_comment(
        &self,
        token: &TrackerToken,
        issue: &TrackerIssueId,
        id: &CommentId,
    ) -> Result<bool, TrackerFailure> {
        match self.ask::<CommentData>(token, COMMENT_QUERY, &json!({ "id": id.as_ref() })) {
            Ok(found) => Ok(found.comment.is_some_and(|comment| {
                comment.id == id.as_ref() && comment.issue_id.as_deref() == Some(issue.as_ref())
            })),
            Err(TrackerFailure::Refused(_)) => Ok(false),
            Err(failure) => Err(failure),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use muster_domain::{
        coordination::{IssueKey, testing::decision},
        value::ProjectRoot,
    };

    use super::*;
    use crate::linear::fake_linear::FakeLinear;

    /// A token.
    fn token() -> TrackerToken {
        TrackerToken::try_new("lin_secret").unwrap()
    }

    /// The key an issue is asked for by.
    fn key() -> IssueKey {
        IssueKey::try_new("ENG-1").unwrap()
    }

    /// The issue comments are looked for on.
    fn issue() -> TrackerIssueId {
        TrackerIssueId::try_new("issue-uuid").unwrap()
    }

    /// A comment carrying a decision that says `text`.
    fn comment(text: &str) -> NewComment {
        NewComment::builder()
            .id(CommentId::generate().unwrap())
            .issue_id(issue())
            .entry(decision(
                &ProjectRoot::try_new(PathBuf::from("/shop")).unwrap(),
                text,
            ))
            .build()
    }

    /// An issue is asked for by its key with the bare token, and read whole.
    #[test]
    fn an_issue_is_looked_up_by_its_key() {
        let fake = FakeLinear::answering(
            200,
            r#"{"data":{"issue":{"id":"u","url":"https://linear.app/x/issue/ENG-1","team":{"key":"ENG"}}}}"#,
        );
        let issue = Linear::at(fake.endpoint())
            .issue(&token(), IssueReference::Key(&key()))
            .unwrap();
        assert_eq!(
            (issue.found().id().as_ref(), issue.team().as_ref()),
            ("u", "ENG")
        );

        let request = fake.request();
        assert!(
            request
                .head()
                .to_lowercase()
                .contains("authorization: lin_secret\r\n")
        );
        assert_eq!(request.body()["variables"]["id"], "ENG-1");
    }

    /// An issue whose address is not a plain one of Linear's is refused, so
    /// no view links it.
    #[test]
    fn an_issue_with_an_odd_address_is_refused() {
        let long = format!("{ISSUE_ADDRESS}{}", "a".repeat(100_000));
        for url in [
            "javascript:x",
            "https://evil.example/ENG-1",
            "https://linear.app/\u{202e}x",
            long.as_str(),
        ] {
            let answer = json!({ "data": { "issue": {
                "id": "u", "url": url, "team": { "key": "ENG" }
            } } });
            let fake = FakeLinear::answering(200, &answer.to_string());
            let refused = Linear::at(fake.endpoint()).issue(&token(), IssueReference::Key(&key()));
            assert_eq!(refused, Err(TrackerFailure::Refused(ODD_ISSUE.to_string())));
        }
    }

    /// A comment goes out under the id it was given, subscribing no one.
    #[test]
    fn a_comment_carries_its_own_id() {
        let fake = FakeLinear::answering(200, r#"{"data":{"commentCreate":{"success":true}}}"#);
        let comment = comment("use @x");
        Linear::at(fake.endpoint())
            .comment(&token(), &comment)
            .unwrap();

        let input = fake.request().body()["variables"]["input"].clone();
        assert_eq!(input["id"], comment.id().as_ref());
        assert_eq!(input["issueId"], "issue-uuid");
        assert_eq!(input["doNotSubscribeToIssue"], true);
        assert_eq!(
            input["body"],
            "**decision** by designer (muster)\n\nuse \\@\u{2060}x"
        );
    }

    /// A comment counts only on the issue it is asked for on.
    #[test]
    fn a_comment_is_found_only_on_its_issue() {
        let id = CommentId::generate().unwrap();
        for (held_by, found) in [
            (json!("issue-uuid"), true),
            (json!("other"), false),
            (json!(null), false),
        ] {
            let answer =
                json!({ "data": { "comment": { "id": id.as_ref(), "issueId": held_by } } });
            let fake = FakeLinear::answering(200, &answer.to_string());
            assert_eq!(
                Linear::at(fake.endpoint()).has_comment(&token(), &issue(), &id),
                Ok(found)
            );
        }
    }

    /// An id no comment has is not found, while a failure says nothing.
    #[test]
    fn a_comment_is_missing_only_when_linear_says_so() {
        let id = CommentId::generate().unwrap();
        let missing = FakeLinear::answering(
            200,
            r#"{"errors":[{"message":"Entity not found","extensions":{"type":"invalid input"}}]}"#,
        );
        assert_eq!(
            Linear::at(missing.endpoint()).has_comment(&token(), &issue(), &id),
            Ok(false)
        );
        let forbidden = r#"{"errors":[{"message":"no","extensions":{"type":"forbidden"}}]}"#;
        for (status, body) in [(503, ""), (403, "<html>"), (200, forbidden)] {
            let fake = FakeLinear::answering(status, body);
            assert!(
                Linear::at(fake.endpoint())
                    .has_comment(&token(), &issue(), &id)
                    .is_err(),
                "{status} {body}"
            );
        }
    }

    /// The public client refuses plain HTTP before anything is sent.
    #[test]
    fn a_token_never_travels_in_the_clear() {
        let fake = FakeLinear::answering(200, "{}");
        let linear = Linear {
            endpoint: fake.endpoint(),
            ..Linear::default()
        };
        assert!(linear.issue(&token(), IssueReference::Key(&key())).is_err());
        assert!(!fake.was_asked());
    }
}
