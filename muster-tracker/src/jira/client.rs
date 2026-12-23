use base64::{Engine, engine::general_purpose::STANDARD};
use muster_domain::{
    coordination::{
        CommentId, FoundIssue, IssueKey, IssueReference, IssueUrl, JiraSite, NewComment, TeamKey,
        TrackedIssue, TrackerFailure, TrackerIssueId, TrackerToken,
    },
    port::IssueTracker,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{answer::JiraAnswer, document::comment_document};
use crate::http::HttpClient;

/// The most bytes read of an answer: a page of the longest comments.
const ANSWER_MAX_BYTES: u64 = 16 * 1024 * 1024;
/// Where a site's API answers, under its address.
const API: &str = "rest/api/3";
/// The property of a comment that holds muster's own id of it.
const PROPERTY: &str = "muster";
/// How many comments are looked through at a time.
const COMMENT_PAGE: usize = 50;
/// The most pages looked through, past any number of comments an issue holds.
const COMMENT_PAGES_MAX: usize = 200;
/// What parts the email from the token in what the token command prints.
const EMAIL_END: char = ':';
/// The project type whose comments its customers read.
const SERVICE_DESK: &str = "service_desk";
/// Why an issue of such a project is refused.
const CUSTOMERS_READ: &str = "it is in a service project, whose customers would read the comments";
/// Why an issue whose id, key or project is out of form is refused.
const ODD_ISSUE: &str = "it described the issue in a form muster does not read";
/// Why a token with no email does not do.
const NO_EMAIL: &str = "Jira needs the token command to print email:token";
/// Where comments are read with what was kept with them.
const COMMENTS_WITH_PROPERTIES: &str = "comment/list?expand=properties";
/// Why a comment left out of an answer is not taken for missing.
const COMMENTS_LEFT_OUT: &str = "it left comments out of its answer";
/// Why a comment was not looked for to the end.
const TOO_MANY_COMMENTS: &str = "the issue has too many comments to look through";

/// Jira Cloud, whichever the site.
pub(crate) struct Jira {
    /// What sends the requests.
    http: HttpClient,
}

/// Jira at one site.
pub(crate) struct JiraAt<'a> {
    /// What sends the requests.
    http: &'a HttpClient,
    /// The site.
    site: &'a JiraSite,
    /// Where it answers.
    address: String,
}

/// An issue as Jira describes it.
#[derive(Deserialize)]
struct IssueAnswer {
    /// Its own id.
    id: String,
    /// The key it has now.
    key: String,
    /// The fields asked for.
    fields: IssueFields,
}

/// The fields of an issue muster asks for.
#[derive(Deserialize)]
struct IssueFields {
    /// The project it is in.
    project: ProjectAnswer,
}

/// A project as Jira describes it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectAnswer {
    /// Its key.
    key: String,
    /// What it is for.
    project_type_key: String,
}

/// A page of an issue's comments.
#[derive(Deserialize)]
struct CommentPage {
    /// The comments.
    comments: Vec<CommentAnswer>,
    /// How many the issue has.
    total: usize,
}

/// Comments asked for by their ids.
#[derive(Deserialize)]
struct CommentList {
    /// The comments.
    values: Vec<CommentAnswer>,
}

/// A comment as Jira describes it.
#[derive(Deserialize)]
struct CommentAnswer {
    /// Its own id, a number.
    id: String,
    /// What was kept with it, when it was asked for.
    properties: Option<Vec<PropertyAnswer>>,
}

/// Something kept with a comment.
#[derive(Deserialize)]
struct PropertyAnswer {
    /// Its key.
    key: String,
    /// Its value.
    value: Value,
}

impl Default for Jira {
    fn default() -> Self {
        Self {
            http: HttpClient::new(ANSWER_MAX_BYTES),
        }
    }
}

impl Jira {
    /// Jira at `site`.
    pub(crate) fn at<'a>(&'a self, site: &'a JiraSite) -> JiraAt<'a> {
        JiraAt {
            http: &self.http,
            site,
            address: format!("https://{site}"),
        }
    }
}

impl JiraAt<'_> {
    /// What the API answers a read of `path`.
    ///
    /// # Errors
    /// Returns a [`TrackerFailure`], never naming the token.
    fn get<T: for<'de> Deserialize<'de>>(
        &self,
        token: &TrackerToken,
        path: &str,
    ) -> Result<T, TrackerFailure> {
        let url = format!("{}/{API}/{path}", self.address);
        JiraAnswer(self.http.get(&url, &authorization(token)?)?).data()
    }

    /// What the API answers `body` sent to `path`.
    ///
    /// # Errors
    /// Returns a [`TrackerFailure`], never naming the token.
    fn post(
        &self,
        token: &TrackerToken,
        path: &str,
        body: &Value,
    ) -> Result<JiraAnswer, TrackerFailure> {
        let url = format!("{}/{API}/{path}", self.address);
        Ok(JiraAnswer(self.http.post(
            &url,
            &authorization(token)?,
            body,
        )?))
    }

    /// Whether one of `comments` was posted by muster as `id`.
    ///
    /// # Errors
    /// Returns a [`TrackerFailure`] when Jira cannot say.
    fn holds(
        &self,
        token: &TrackerToken,
        comments: &[CommentAnswer],
        id: &CommentId,
    ) -> Result<bool, TrackerFailure> {
        let ids: Vec<u64> = comments
            .iter()
            .filter_map(|comment| comment.id.parse().ok())
            .collect();
        let list: CommentList = self
            .post(token, COMMENTS_WITH_PROPERTIES, &json!({ "ids": ids }))?
            .data()?;
        if list.values.len() < comments.len() {
            return Err(TrackerFailure::Unanswered(COMMENTS_LEFT_OUT.to_string()));
        }
        Ok(list
            .values
            .iter()
            .flat_map(|comment| comment.properties.iter().flatten())
            .any(|property| property.key == PROPERTY && property.value == property_value(id)))
    }

    /// `answer` as an issue of this site.
    ///
    /// # Errors
    /// Returns [`TrackerFailure::Refused`] for an issue whose comments
    /// customers read, or one out of form.
    fn tracked(&self, answer: IssueAnswer) -> Result<TrackedIssue, TrackerFailure> {
        let project = answer.fields.project;
        if project.project_type_key == SERVICE_DESK {
            return Err(TrackerFailure::Refused(CUSTOMERS_READ.to_string()));
        }
        let url = IssueKey::try_new(answer.key)
            .ok()
            .and_then(|key| IssueUrl::try_new(format!("https://{}/browse/{key}", self.site)).ok());
        match (
            TrackerIssueId::try_new(answer.id),
            url,
            TeamKey::try_new(project.key),
        ) {
            (Ok(id), Some(url), Ok(team)) => Ok(TrackedIssue::builder()
                .found(FoundIssue::builder().id(id).url(url).build())
                .team(team)
                .build()),
            _ => Err(TrackerFailure::Refused(ODD_ISSUE.to_string())),
        }
    }
}

/// What `token`, an email and an API token, authorizes a request with.
///
/// # Errors
/// Returns [`TrackerFailure::NotAllowed`] when it holds no email.
fn authorization(token: &TrackerToken) -> Result<String, TrackerFailure> {
    token
        .as_ref()
        .split_once(EMAIL_END)
        .filter(|(email, secret)| !email.is_empty() && !secret.is_empty())
        .map(|_| format!("Basic {}", STANDARD.encode(token.as_ref())))
        .ok_or_else(|| TrackerFailure::NotAllowed(NO_EMAIL.to_string()))
}

/// What the property of the comment muster knows as `id` holds.
fn property_value(id: &CommentId) -> Value {
    json!({ "id": id.as_ref() })
}

/// `reference` as one segment of a path.
///
/// # Errors
/// Returns [`TrackerFailure::Refused`] when it could name another path.
fn segment(reference: &str) -> Result<&str, TrackerFailure> {
    reference
        .chars()
        .all(|char| char.is_ascii_alphanumeric() || char == '-')
        .then_some(reference)
        .ok_or_else(|| TrackerFailure::Refused(ODD_ISSUE.to_string()))
}

impl IssueTracker for JiraAt<'_> {
    fn issue(
        &self,
        token: &TrackerToken,
        reference: IssueReference<'_>,
    ) -> Result<TrackedIssue, TrackerFailure> {
        let path = format!("issue/{}?fields=project", segment(reference.as_ref())?);
        self.tracked(self.get(token, &path)?)
    }

    /// Jira gives a comment its own id, so muster's goes with it as a
    /// property.
    fn comment(&self, token: &TrackerToken, comment: &NewComment) -> Result<(), TrackerFailure> {
        let path = format!("issue/{}/comment", segment(comment.issue_id().as_ref())?);
        let body = json!({
            "body": comment_document(comment.entry()),
            "properties": [{ "key": PROPERTY, "value": property_value(comment.id()) }],
        });
        self.post(token, &path, &body)?.done()
    }

    /// Looks through the issue's comments, newest first.
    fn has_comment(
        &self,
        token: &TrackerToken,
        issue: &TrackerIssueId,
        id: &CommentId,
    ) -> Result<bool, TrackerFailure> {
        let issue = segment(issue.as_ref())?;
        let mut seen = 0;
        for _ in 0..COMMENT_PAGES_MAX {
            let page: CommentPage = self.get(
                token,
                &format!(
                    "issue/{issue}/comment?orderBy=-created&maxResults={COMMENT_PAGE}&startAt={seen}"
                ),
            )?;
            if page.comments.is_empty() {
                return Ok(false);
            }
            if self.holds(token, &page.comments, id)? {
                return Ok(true);
            }
            seen += page.comments.len();
            if seen >= page.total {
                return Ok(false);
            }
        }
        Err(TrackerFailure::Unanswered(TOO_MANY_COMMENTS.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use muster_domain::{coordination::testing::decision, value::ProjectRoot};

    use super::*;
    use crate::fake_server::FakeServer;

    /// What the token command prints.
    const TOKEN: &str = "ana@example.com:secret";

    /// Jira as a stand-in plays it.
    struct Fixture {
        /// The stand-in.
        server: FakeServer,
        /// What asks it.
        jira: Jira,
        /// The site it plays.
        site: JiraSite,
    }

    impl Fixture {
        /// A stand-in that gives each request in turn one of `answers`.
        fn answering(answers: &[(u16, &str)]) -> Self {
            Self {
                server: FakeServer::answering_each(answers),
                jira: Jira {
                    http: HttpClient::loopback(ANSWER_MAX_BYTES),
                },
                site: JiraSite::try_new("acme.atlassian.net").unwrap(),
            }
        }

        /// What asks the stand-in.
        fn jira(&self) -> JiraAt<'_> {
            JiraAt {
                address: self.server.endpoint(),
                ..self.jira.at(&self.site)
            }
        }

        /// What it says of `SHOP-1`.
        fn issue(&self) -> Result<TrackedIssue, TrackerFailure> {
            let key = IssueKey::try_new("SHOP-1").unwrap();
            self.jira().issue(&token(TOKEN), IssueReference::Key(&key))
        }

        /// Whether it holds the comment `id`.
        fn has(&self, id: &CommentId) -> Result<bool, TrackerFailure> {
            self.jira().has_comment(&token(TOKEN), &issue_id(), id)
        }
    }

    /// The token `printed` reads as.
    fn token(printed: &str) -> TrackerToken {
        TrackerToken::try_new(printed).unwrap()
    }

    /// The id Jira knows the issue by.
    fn issue_id() -> TrackerIssueId {
        TrackerIssueId::try_new("10010").unwrap()
    }

    /// An issue of a project of the type `kind`, as Jira answers it.
    fn issue_of(kind: &str) -> String {
        json!({ "id": "10010", "key": "SHOP-2", "fields": {
            "project": { "key": "SHOP", "projectTypeKey": kind }
        } })
        .to_string()
    }

    /// A page of `total` comments holding the comment `id`.
    fn page(id: &str, total: usize) -> String {
        json!({ "comments": [{ "id": id }], "total": total }).to_string()
    }

    /// The comment 7 with muster's `id` of it, as a list answers it.
    fn listed(id: &CommentId) -> String {
        json!({ "values": [{ "id": "7", "properties": [
            { "key": PROPERTY, "value": { "id": id.as_ref() } }
        ] }] })
        .to_string()
    }

    /// An issue is asked for with the email and token, and opens under the
    /// key it has now.
    #[test]
    fn an_issue_is_looked_up_by_its_key() {
        let fixture = Fixture::answering(&[(200, &issue_of("software"))]);
        let issue = fixture.issue().unwrap();
        assert_eq!(*issue.found().id(), issue_id());
        assert_eq!(
            issue.found().url().as_ref(),
            "https://acme.atlassian.net/browse/SHOP-2"
        );
        assert_eq!(issue.team().as_ref(), "SHOP");

        let request = fixture.server.request();
        let head = request.head();
        assert!(
            head.starts_with("GET /rest/api/3/issue/SHOP-1?fields=project "),
            "{head}"
        );
        let expected = format!("Basic {}", STANDARD.encode(TOKEN));
        assert!(head.contains(&expected), "{head}");
    }

    /// An issue whose comments customers read is refused.
    #[test]
    fn a_service_project_is_refused() {
        let fixture = Fixture::answering(&[(200, &issue_of(SERVICE_DESK))]);
        assert_eq!(
            fixture.issue(),
            Err(TrackerFailure::Refused(CUSTOMERS_READ.to_string()))
        );
    }

    /// An issue whose project does not say what it is for is not taken for
    /// one no customer reads.
    #[test]
    fn a_project_of_no_known_type_is_not_sent_to() {
        let fixture = Fixture::answering(&[(
            200,
            r#"{"id":"1","key":"SHOP-1","fields":{"project":{"key":"SHOP"}}}"#,
        )]);
        assert!(fixture.issue().is_err());
    }

    /// A comment carries muster's id as a property.
    #[test]
    fn a_comment_carries_its_own_id() {
        let fixture = Fixture::answering(&[(201, "{}")]);
        let root = ProjectRoot::try_new(PathBuf::from("/shop")).unwrap();
        let comment = NewComment::builder()
            .id(CommentId::generate().unwrap())
            .issue_id(issue_id())
            .entry(decision(&root, "use @x"))
            .build();
        fixture.jira().comment(&token(TOKEN), &comment).unwrap();

        let request = fixture.server.request();
        assert!(
            request
                .head()
                .starts_with("POST /rest/api/3/issue/10010/comment ")
        );
        let body = request.body();
        assert_eq!(body["properties"][0]["key"], PROPERTY);
        assert_eq!(body["properties"][0]["value"]["id"], comment.id().as_ref());
        assert_eq!(body["body"]["content"][1]["content"][0]["text"], "use @x");
    }

    /// A comment is looked for page after page, by muster's id alone.
    #[test]
    fn a_comment_is_found_by_its_property() {
        let id = CommentId::generate().unwrap();
        let other = CommentId::generate().unwrap();
        let answers = [
            (200, page("8", 2)),
            (200, r#"{"values":[{"id":"8"}]}"#.to_string()),
            (200, page("7", 2)),
            (200, listed(&id)),
        ];
        let answers = answers
            .each_ref()
            .map(|(status, body)| (*status, body.as_str()));

        let found = Fixture::answering(&answers);
        assert_eq!(found.has(&id), Ok(true));
        found.server.request();
        assert_eq!(found.server.request().body()["ids"], json!([8]));
        assert!(found.server.request().head().contains("startAt=1 "));
        assert_eq!(Fixture::answering(&answers).has(&other), Ok(false));
    }

    /// An issue with no comment holds none, while a failure says nothing.
    #[test]
    fn a_comment_is_missing_only_when_jira_says_so() {
        let id = CommentId::generate().unwrap();
        let empty = Fixture::answering(&[(200, r#"{"comments":[],"total":0}"#)]);
        assert_eq!(empty.has(&id), Ok(false));
        for (status, body) in [(404, "{}"), (503, ""), (200, "<html>")] {
            assert!(
                Fixture::answering(&[(status, body)]).has(&id).is_err(),
                "{status}"
            );
        }
        for (comment, listed) in [("7", r#"{"values":[]}"#), ("odd", r#"{"values":[]}"#)] {
            let page = page(comment, 1);
            let left_out = Fixture::answering(&[(200, &page), (200, listed)]);
            assert!(left_out.has(&id).is_err(), "{comment}");
        }
        let unlisted = page("7", 1);
        assert!(
            Fixture::answering(&[(200, &unlisted), (500, "")])
                .has(&id)
                .is_err()
        );
    }

    /// A token with no email is told apart, before anything is sent and
    /// without being repeated.
    #[test]
    fn a_token_with_no_email_sends_nothing() {
        let fixture = Fixture::answering(&[(200, "{}")]);
        for printed in ["secret", ":secret", "ana@example.com:"] {
            let refused = fixture
                .jira()
                .has_comment(
                    &token(printed),
                    &issue_id(),
                    &CommentId::generate().unwrap(),
                )
                .unwrap_err();
            assert_eq!(refused, TrackerFailure::NotAllowed(NO_EMAIL.to_string()));
        }
        assert!(!fixture.server.was_asked());
    }

    /// Nothing but an issue's key or id stands in a path.
    #[test]
    fn a_reference_names_no_other_path() {
        assert_eq!(segment("SHOP-1"), Ok("SHOP-1"));
        for odd in ["../user", "1/comment", "1?x", "1%2f"] {
            assert!(segment(odd).is_err(), "{odd}");
        }
    }
}
