use muster_domain::{
    coordination::{
        CommentId, IssueReference, NewComment, SoughtComments, TrackedIssue, TrackerFailure,
        TrackerIssueId, TrackerToken,
    },
    port::IssueTracker,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{answer::LinearAnswer, markdown::comment_body};
use crate::{
    described_issue::{DescribedIssue, ODD_ISSUE},
    http::HttpClient,
};

/// Where Linear's API answers.
const ENDPOINT: &str = "https://api.linear.app/graphql";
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
/// Why a comment Linear says it did not add is refused.
const NOT_ADDED: &str = "it did not add the comment";

/// Linear.
pub(crate) struct Linear {
    /// Where it answers.
    endpoint: String,
    /// What sends the requests.
    http: HttpClient,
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
            http: HttpClient::new(ANSWER_MAX_BYTES),
        }
    }
}

impl Linear {
    /// Linear as a stand-in at `endpoint` plays it.
    #[cfg(test)]
    pub(super) fn at(endpoint: String) -> Self {
        Self {
            endpoint,
            http: HttpClient::loopback(ANSWER_MAX_BYTES),
        }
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
        let body = json!({ "query": query, "variables": variables });
        LinearAnswer(self.http.post(&self.endpoint, token.as_ref(), &body)?).data()
    }
}

impl Linear {
    /// Whether the comment `id` is on `issue`. Linear answers an id no
    /// comment has with an error, so a refusal means there is none.
    ///
    /// # Errors
    /// Returns a [`TrackerFailure`] when Linear cannot say.
    fn holds(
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

impl TryFrom<IssueAnswer> for TrackedIssue {
    type Error = TrackerFailure;

    /// Refuses an id, a team or an address out of form, and an address that
    /// is not Linear's own.
    fn try_from(answer: IssueAnswer) -> Result<Self, TrackerFailure> {
        if !answer.url.starts_with(ISSUE_ADDRESS) {
            return Err(TrackerFailure::Refused(ODD_ISSUE.to_string()));
        }
        DescribedIssue::builder()
            .id(answer.id)
            .url(answer.url)
            .team(answer.team.key)
            .build()
            .try_into()
    }
}

impl IssueTracker for &Linear {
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

    fn has_any(
        &self,
        token: &TrackerToken,
        sought: &SoughtComments,
    ) -> Result<bool, TrackerFailure> {
        for id in sought.ids() {
            if self.holds(token, sought.issue(), id)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use muster_domain::{
        coordination::{IssueKey, testing::decision},
        value::{EpochSeconds, ProjectRoot},
    };

    use super::*;
    use crate::fake_server::FakeServer;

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

    /// The comment `id`, looked for on the issue.
    fn sought(id: &CommentId) -> SoughtComments {
        SoughtComments::builder()
            .issue(issue())
            .ids(vec![id.clone()])
            .since(EpochSeconds::new(1))
            .build()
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
        let fake = FakeServer::answering(
            200,
            r#"{"data":{"issue":{"id":"u","url":"https://linear.app/x/issue/ENG-1","team":{"key":"ENG"}}}}"#,
        );
        let issue = (&Linear::at(fake.endpoint()))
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
            let fake = FakeServer::answering(200, &answer.to_string());
            let refused =
                (&Linear::at(fake.endpoint())).issue(&token(), IssueReference::Key(&key()));
            assert_eq!(refused, Err(TrackerFailure::Refused(ODD_ISSUE.to_string())));
        }
    }

    /// A comment goes out under the id it was given, subscribing no one.
    #[test]
    fn a_comment_carries_its_own_id() {
        let fake = FakeServer::answering(200, r#"{"data":{"commentCreate":{"success":true}}}"#);
        let comment = comment("use @x");
        (&Linear::at(fake.endpoint()))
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
            let fake = FakeServer::answering(200, &answer.to_string());
            assert_eq!(
                (&Linear::at(fake.endpoint())).has_any(&token(), &sought(&id)),
                Ok(found)
            );
        }
    }

    /// An id no comment has is not found, while a failure says nothing.
    #[test]
    fn a_comment_is_missing_only_when_linear_says_so() {
        let id = CommentId::generate().unwrap();
        let missing = FakeServer::answering(
            200,
            r#"{"errors":[{"message":"Entity not found","extensions":{"type":"invalid input"}}]}"#,
        );
        assert_eq!(
            (&Linear::at(missing.endpoint())).has_any(&token(), &sought(&id)),
            Ok(false)
        );
        let forbidden = r#"{"errors":[{"message":"no","extensions":{"type":"forbidden"}}]}"#;
        for (status, body) in [(503, ""), (403, "<html>"), (200, forbidden)] {
            let fake = FakeServer::answering(status, body);
            assert!(
                (&Linear::at(fake.endpoint()))
                    .has_any(&token(), &sought(&id))
                    .is_err(),
                "{status} {body}"
            );
        }
    }

    /// The public client refuses plain HTTP before anything is sent.
    #[test]
    fn a_token_never_travels_in_the_clear() {
        let fake = FakeServer::answering(200, "{}");
        let linear = Linear {
            endpoint: fake.endpoint(),
            ..Linear::default()
        };
        assert!(
            (&linear)
                .issue(&token(), IssueReference::Key(&key()))
                .is_err()
        );
        assert!(!fake.was_asked());
    }
}
